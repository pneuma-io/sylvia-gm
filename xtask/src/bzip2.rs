//! A bzip2 decoder, for ZIP members compressed with method 12 (release archives may hold them;
//! one test fixture's nested package has one). Decoding only: the stream header, each block's
//! Huffman-coded MTF/RLE2 symbols, the inverse Burrows-Wheeler transform and the final RLE1,
//! with every block's CRC and the stream CRC checked.

use crate::fail;
use crate::util::{error, Result};

struct Bits<'a> {
    raw: &'a [u8],
    position: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<u32> {
        let byte = *self.raw.get(self.position / 8).ok_or_else(|| error("bzip2 stream is truncated"))?;
        let bit = (byte >> (7 - self.position % 8)) & 1;
        self.position += 1;
        Ok(u32::from(bit))
    }

    fn bits(&mut self, count: u32) -> Result<u32> {
        let mut value = 0;
        for _ in 0..count {
            value = (value << 1) | self.bit()?;
        }
        Ok(value)
    }

    fn at_end(&self) -> bool {
        self.position.div_ceil(8) >= self.raw.len()
    }

    fn align(&mut self) {
        self.position = self.position.div_ceil(8) * 8;
    }
}

/// The CRC-32 bzip2 uses: polynomial 0x04C11DB7, most significant bit first.
fn crc_update(mut crc: u32, byte: u8) -> u32 {
    crc ^= u32::from(byte) << 24;
    for _ in 0..8 {
        crc = if crc & 0x8000_0000 != 0 { (crc << 1) ^ 0x04C1_1DB7 } else { crc << 1 };
    }
    crc
}

/// One Huffman table: (code length, symbol) pairs decoded canonically.
struct Table {
    /// For each length 1..=20: the first code, the number of codes, and their symbols in order.
    limits: Vec<(u32, u32, Vec<u16>)>,
}

impl Table {
    fn new(lengths: &[u8]) -> Result<Self> {
        let mut limits = Vec::new();
        let mut code = 0u32;
        for length in 1..=20u8 {
            let symbols: Vec<u16> =
                lengths.iter().enumerate().filter(|(_, l)| **l == length).map(|(s, _)| s as u16).collect();
            limits.push((code, symbols.len() as u32, symbols.clone()));
            code = (code + symbols.len() as u32) << 1;
        }
        Ok(Self { limits })
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Result<u16> {
        let mut code = 0u32;
        for (first, count, symbols) in &self.limits {
            code = (code << 1) | bits.bit()?;
            if code >= *first && code - first < *count {
                return Ok(symbols[(code - first) as usize]);
            }
        }
        fail!("bzip2 stream has an invalid Huffman code")
    }
}

fn block(bits: &mut Bits<'_>, size: usize, out: &mut Vec<u8>) -> Result<u32> {
    let expected_crc = bits.bits(32)?;
    if bits.bit()? != 0 {
        fail!("randomised bzip2 blocks are not supported");
    }
    let origin = bits.bits(24)? as usize;
    // The byte values used, as sixteen groups of sixteen.
    let groups = bits.bits(16)?;
    let mut used = Vec::new();
    for group in 0..16 {
        if groups & (0x8000 >> group) != 0 {
            let map = bits.bits(16)?;
            for index in 0..16 {
                if map & (0x8000 >> index) != 0 {
                    used.push((group * 16 + index) as u8);
                }
            }
        }
    }
    if used.is_empty() {
        fail!("bzip2 block uses no bytes");
    }
    let alphabet = used.len() + 2;
    let tables_count = bits.bits(3)? as usize;
    let selectors_count = bits.bits(15)? as usize;
    if !(2..=6).contains(&tables_count) || selectors_count == 0 {
        fail!("bzip2 block has bad table counts");
    }
    let mut order: Vec<u8> = (0..tables_count as u8).collect();
    let mut selectors = Vec::with_capacity(selectors_count);
    for _ in 0..selectors_count {
        let mut index = 0;
        while bits.bit()? == 1 {
            index += 1;
            if index >= tables_count {
                fail!("bzip2 selector out of range");
            }
        }
        let table = order.remove(index);
        order.insert(0, table);
        selectors.push(table);
    }
    let mut tables = Vec::with_capacity(tables_count);
    for _ in 0..tables_count {
        let mut length = bits.bits(5)? as i32;
        let mut lengths = Vec::with_capacity(alphabet);
        for _ in 0..alphabet {
            while bits.bit()? == 1 {
                length += if bits.bit()? == 0 { 1 } else { -1 };
            }
            if !(1..=20).contains(&length) {
                fail!("bzip2 code length out of range");
            }
            lengths.push(length as u8);
        }
        tables.push(Table::new(&lengths)?);
    }
    // Symbols: RUNA/RUNB runs of the front byte, MTF indexes, end of block.
    let end = (alphabet - 1) as u16;
    let mut mtf: Vec<u8> = used.clone();
    let mut counts = [0usize; 256];
    let mut decoded: Vec<u8> = Vec::with_capacity(size);
    let (mut run, mut run_weight) = (0usize, 1usize);
    let mut symbol_index = 0usize;
    loop {
        let selector =
            *selectors.get(symbol_index / 50).ok_or_else(|| error("bzip2 block ran out of selectors"))?;
        let symbol = tables[selector as usize].decode(bits)?;
        symbol_index += 1;
        if symbol <= 1 {
            run += run_weight << symbol;
            run_weight <<= 1;
            continue;
        }
        if run > 0 {
            let byte = mtf[0];
            counts[byte as usize] += run;
            decoded.extend(std::iter::repeat_n(byte, run));
            run = 0;
            run_weight = 1;
        }
        if symbol == end {
            break;
        }
        let index = (symbol - 1) as usize;
        let byte = mtf.remove(index);
        mtf.insert(0, byte);
        counts[byte as usize] += 1;
        decoded.push(byte);
        if decoded.len() > size {
            fail!("bzip2 block is larger than its stream allows");
        }
    }
    if origin >= decoded.len() {
        fail!("bzip2 block origin is out of range");
    }
    // Inverse Burrows-Wheeler: the successor of each position in the sorted rotations.
    let mut starts = [0usize; 256];
    let mut total = 0;
    for (byte, count) in counts.iter().enumerate() {
        starts[byte] = total;
        total += count;
    }
    let mut next = vec![0u32; decoded.len()];
    for (position, byte) in decoded.iter().enumerate() {
        next[starts[*byte as usize]] = position as u32;
        starts[*byte as usize] += 1;
    }
    // Undo RLE1 (four equal bytes, then a count of more) while walking the chain.
    let mut crc = 0xFFFF_FFFFu32;
    let mut position = next[origin] as usize;
    let (mut last, mut same) = (None::<u8>, 0usize);
    for _ in 0..decoded.len() {
        let byte = decoded[position];
        position = next[position] as usize;
        if same == 4 {
            for _ in 0..byte {
                out.push(last.unwrap());
                crc = crc_update(crc, last.unwrap());
            }
            same = 0;
            last = None;
            continue;
        }
        if Some(byte) == last {
            same += 1;
        } else {
            last = Some(byte);
            same = 1;
        }
        out.push(byte);
        crc = crc_update(crc, byte);
    }
    let crc = !crc;
    if crc != expected_crc {
        fail!("bzip2 block CRC does not match");
    }
    Ok(crc)
}

/// Every stream in `raw`, decoded.
pub(crate) fn decompress(raw: &[u8]) -> Result<Vec<u8>> {
    let mut bits = Bits { raw, position: 0 };
    let mut out = Vec::new();
    loop {
        if bits.bits(24)? != 0x425A68 {
            fail!("not a bzip2 stream");
        }
        let level = bits.bits(8)?;
        if !(u32::from(b'1')..=u32::from(b'9')).contains(&level) {
            fail!("bzip2 stream has a bad block size");
        }
        let size = (level - u32::from(b'0')) as usize * 100_000;
        let mut combined = 0u32;
        loop {
            let magic = (u64::from(bits.bits(24)?) << 24) | u64::from(bits.bits(24)?);
            match magic {
                0x3141_5926_5359 => {
                    let crc = block(&mut bits, size, &mut out)?;
                    combined = combined.rotate_left(1) ^ crc;
                }
                0x1772_4538_5090 => {
                    if bits.bits(32)? != combined {
                        fail!("bzip2 stream CRC does not match");
                    }
                    break;
                }
                _ => fail!("bzip2 stream has a bad block header"),
            }
        }
        bits.align();
        if bits.at_end() {
            return Ok(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_with_runs_decodes() {
        // `printf 'hello hello hello hello\naaaa...ab\n' | bzip2 -9`, with a run of 59 a's.
        let raw = [
            0x42, 0x5a, 0x68, 0x39, 0x31, 0x41, 0x59, 0x26, 0x53, 0x59, 0x18, 0xbb, 0x39, 0xef, 0x00, 0x00,
            0x09, 0x59, 0x00, 0x00, 0x10, 0x40, 0x00, 0x00, 0x80, 0x32, 0x44, 0xa0, 0x00, 0x21, 0x24, 0x1a,
            0x02, 0x0c, 0x98, 0x8e, 0x70, 0x98, 0x53, 0xd0, 0xc5, 0x5a, 0x1c, 0x07, 0x8b, 0xb9, 0x22, 0x9c,
            0x28, 0x48, 0x0c, 0x5d, 0x9c, 0xf7, 0x80,
        ];
        let expected = format!("hello hello hello hello\n{}b\n", "a".repeat(59));
        assert_eq!(decompress(&raw).unwrap(), expected.as_bytes());
        let mut damaged = raw;
        damaged[30] ^= 0x10;
        assert!(decompress(&damaged).is_err());
    }
}
