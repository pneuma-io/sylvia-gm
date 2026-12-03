//! Sylvia's dice stream: MT19937 (`rand_mt`) and the few draws the dice make from it.
//!
//! A package tool's dice are reproducible: its stream is seeded from its action
//! ([`seed_from_basis`]). Resolving a pending mechanics choice runs the tool again from the start
//! with the same seed and must show the same prompt, so these draws are fixed. They are the same
//! as 0.4.1's (`tests/pyrandom_vectors.rs` and `tests/dice_choice_replay.rs`):
//!
//! - **Seeding** an integer seed `s`: MT19937's `init_by_array` with the 32-bit limbs of `|s|`,
//!   least significant first, as many as `|s|` needs and one for zero.
//! - **`getrandbits(k)`**, `k <= 128`: `ceil(k / 32)` raw outputs, least significant limb first;
//!   the last (most significant) one keeps only its top `k mod 32` bits when that is not zero.
//!   `k == 0` draws nothing.
//! - **`randbelow(n)`**: `getrandbits(bit length of n)` until the draw is below `n`.
//! - **`randint(a, b)`**: `a + randbelow(b - a + 1)`; **`choice`** picks `randbelow(len)`;
//!   **`shuffle`** swaps item `i` with `randbelow(i + 1)` for `i` from the last down to 1.
//!
//! An unseeded stream (fresh dice outside a package tool, shuffles) is keyed from OS entropy.
//! The type kept its old name, `PyRandom`, until the final clean-up sweep (#636) renames it.

use crate::pyerror::{PyError, PyResult};
use rand_mt::Mt;
use sylvia_base::Json;

/// One dice stream.
#[derive(Clone)]
pub struct DiceStream {
    mt: Mt,
}

/// The old name of [`DiceStream`].
pub type PyRandom = DiceStream;

impl std::fmt::Debug for DiceStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiceStream").finish_non_exhaustive()
    }
}

impl DiceStream {
    /// The stream for an integer seed (the module documentation's seeding).
    pub fn from_i128(seed: i128) -> Self {
        let magnitude = seed.unsigned_abs();
        let used = (4 - magnitude.leading_zeros() as usize / 32).max(1);
        // Truncation is intended: these are the 32-bit limbs.
        #[allow(clippy::cast_possible_truncation)]
        let key = (0..used).map(|limb| (magnitude >> (32 * limb)) as u32);
        Self { mt: Mt::new_with_key(key) }
    }

    /// The stream for a non-negative seed.
    pub fn from_u64(seed: u64) -> Self {
        Self::from_i128(i128::from(seed))
    }

    /// The stream for a seed in the `i64` range (its absolute value is used).
    pub fn from_i64(seed: i64) -> Self {
        Self::from_i128(i128::from(seed))
    }

    /// An unseeded stream, keyed from 16 bytes of OS entropy.
    pub fn from_entropy() -> Self {
        let mut bytes = [0u8; 16];
        getrandom::getrandom(&mut bytes).expect("the operating system supplies random bytes");
        let key = bytes.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word));
        Self { mt: Mt::new_with_key(key) }
    }

    /// The next raw 32-bit output.
    pub fn next_u32(&mut self) -> u32 {
        self.mt.next_u32()
    }

    /// `k` random bits, `k <= 128` (the module documentation).
    pub fn getrandbits(&mut self, k: u32) -> u128 {
        assert!(k <= 128, "at most 128 bits at a time");
        let mut value = 0u128;
        let mut remaining = k;
        for limb in 0..k.div_ceil(32) {
            let word = self.next_u32();
            let word = if remaining < 32 { word >> (32 - remaining) } else { word };
            value |= u128::from(word) << (32 * limb);
            remaining = remaining.saturating_sub(32);
        }
        value
    }

    /// Uniform in `0..n` by rejection. `n` must be positive.
    pub fn randbelow(&mut self, n: u128) -> u128 {
        assert!(n > 0, "randbelow needs a positive bound");
        let k = 128 - n.leading_zeros();
        loop {
            let r = self.getrandbits(k);
            if r < n {
                return r;
            }
        }
    }

    /// Uniform in `start..stop`; an empty range is refused as `empty range in randrange(start,
    /// stop)` (the text a refused roll shows).
    pub fn randrange(&mut self, start: i128, stop: i128) -> PyResult<i128> {
        let width = stop.checked_sub(start).expect("randrange width fits in i128");
        if width > 0 {
            let offset = self.randbelow(u128::try_from(width).expect("positive width"));
            return Ok(start + i128::try_from(offset).expect("below a positive i128 width"));
        }
        Err(PyError::value(format!("empty range in randrange({start}, {stop})")))
    }

    /// Uniform in `a..=b`: `randrange(a, b + 1)`.
    pub fn randint(&mut self, a: i128, b: i128) -> PyResult<i128> {
        self.randrange(a, b.checked_add(1).expect("randint bound fits in i128"))
    }

    /// The index [`Self::choice`] picks from `len` items.
    pub fn choice_index(&mut self, len: usize) -> PyResult<usize> {
        if len == 0 {
            return Err(PyError::index("Cannot choose from an empty sequence"));
        }
        let index = self.randbelow(len as u128);
        Ok(usize::try_from(index).expect("choice index is below the sequence length"))
    }

    /// One item of `seq`.
    pub fn choice<'a, T>(&mut self, seq: &'a [T]) -> PyResult<&'a T> {
        let index = self.choice_index(seq.len())?;
        Ok(&seq[index])
    }

    /// Fisher-Yates from the end.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = usize::try_from(self.randbelow(i as u128 + 1)).expect("index within slice");
            items.swap(i, j);
        }
    }
}

/// The integer seed for SHA-256 digest bytes: the first eight bytes, big-endian.
pub fn seed_from_digest(digest: &[u8; 32]) -> u64 {
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(first)
}

/// A package tool's dice seed: [`seed_from_digest`] of the SHA-256 of the canonical JSON of the
/// action's basis (campaign, turn, action, package identity, tool and parameters).
pub fn seed_from_basis(basis: &Json) -> u64 {
    let bytes = sylvia_base::json::canonical_bytes(basis);
    seed_from_digest(&sylvia_base::hash::sha256(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_uses_as_many_limbs_as_it_needs() {
        let draws = |stream: &mut DiceStream| (0..8).map(|_| stream.next_u32()).collect::<Vec<_>>();
        for (seed, key) in [
            (0i128, vec![0u32]),
            (1, vec![1]),
            (-1, vec![1]),
            (0xffff_ffff, vec![0xffff_ffff]),
            (0x1_0000_0000, vec![0, 1]),
            (i128::from(u64::MAX), vec![u32::MAX, u32::MAX]),
            (1 << 64, vec![0, 0, 1]),
            (i128::MIN + 1, vec![u32::MAX, u32::MAX, u32::MAX, 0x7fff_ffff]),
        ] {
            let mut ours = DiceStream::from_i128(seed);
            let mut direct = DiceStream { mt: Mt::new_with_key(key) };
            assert_eq!(draws(&mut ours), draws(&mut direct), "seed {seed}");
        }
    }

    #[test]
    fn bits_come_from_the_top_of_the_last_draw() {
        let mut a = DiceStream::from_u64(7);
        let mut b = DiceStream::from_u64(7);
        let (low, high) = (b.next_u32(), b.next_u32());
        assert_eq!(a.getrandbits(40), u128::from(low) | (u128::from(high >> 24) << 32));
        assert_eq!(a.getrandbits(0), 0);
        assert_eq!(a.getrandbits(5), u128::from(b.next_u32() >> 27));
    }

    #[test]
    fn empty_ranges_are_refused_with_their_bounds() {
        let mut stream = DiceStream::from_u64(1);
        assert_eq!(stream.randint(3, 2).unwrap_err().message, "empty range in randrange(3, 3)");
        assert_eq!(stream.choice::<u8>(&[]).unwrap_err().message, "Cannot choose from an empty sequence");
        assert_eq!(stream.randint(4, 4).unwrap(), 4);
    }
}
