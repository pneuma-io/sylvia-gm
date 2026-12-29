//! Distances and the float helpers the spatial engine and Ruleset expressions use, rounded as
//! 0.4.1 rounded them. Kept as Sylvia's own: the rounding decides results such as whether a
//! target is exactly 30 ft away.
//!
//! [`hypot`] and [`dist`] are almost always correctly rounded, which a naive `sqrt` of a sum of
//! squares (or Rust's `f64::hypot`) is not: they scale by a power of two, square exactly with
//! `fma`, sum with Neumaier compensation and correct the square root by one Newton step (the
//! `vector_norm` of CPython 3.12's `mathmodule.c`, which 0.4.1's results came from).

/// For a positive finite `x`, the exponent `e` with `x = m * 2**e`, `0.5 <= m < 1`.
fn frexp_exponent(x: f64) -> i32 {
    let bits = x.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    if biased == 0 {
        // Subnormal: the exponent of its leading bit.
        let mantissa = bits & ((1u64 << 52) - 1);
        let leading = 63 - mantissa.leading_zeros() as i32;
        leading - 1074 + 1
    } else {
        biased - 1022
    }
}

/// `2**exponent`, exact for every exponent with a representable result.
fn power_of_two(exponent: i32) -> f64 {
    if exponent >= -1022 {
        f64::from_bits(((exponent + 1023) as u64) << 52)
    } else {
        f64::from_bits(1u64 << (exponent + 1074))
    }
}

/// The product and its exact rounding error.
fn dl_mul(x: f64, y: f64) -> (f64, f64) {
    let z = x * y;
    (z, x.mul_add(y, -z))
}

/// The sum and its exact rounding error, for `|a| >= |b|`.
fn dl_fast_sum(a: f64, b: f64) -> (f64, f64) {
    let x = a + b;
    (x, (a - x) + b)
}

/// The Euclidean norm of non-negative magnitudes whose largest is `max`.
fn vector_norm(values: &mut [f64], max: f64, found_nan: bool) -> f64 {
    if max.is_infinite() {
        return max;
    }
    if found_nan {
        return f64::NAN;
    }
    if max == 0.0 || values.len() <= 1 {
        return max;
    }
    let max_e = frexp_exponent(max);
    if max_e < -1023 {
        for value in values.iter_mut() {
            *value /= f64::MIN_POSITIVE;
        }
        return f64::MIN_POSITIVE * vector_norm(values, max / f64::MIN_POSITIVE, found_nan);
    }
    let scale = power_of_two(-max_e);
    let (mut csum, mut frac1, mut frac2) = (1.0f64, 0.0f64, 0.0f64);
    for value in values.iter() {
        let x = value * scale;
        let (hi, lo) = dl_mul(x, x);
        let (sum, error) = dl_fast_sum(csum, hi);
        csum = sum;
        frac1 += lo;
        frac2 += error;
    }
    let mut h = (csum - 1.0 + (frac1 + frac2)).sqrt();
    let (hi, lo) = dl_mul(-h, h);
    let (sum, error) = dl_fast_sum(csum, hi);
    csum = sum;
    frac1 += lo;
    frac2 += error;
    let x = csum - 1.0 + (frac1 + frac2);
    h += x / (2.0 * h);
    h / scale
}

/// The Euclidean norm of a vector.
pub fn hypot(coordinates: &[f64]) -> f64 {
    let mut values: Vec<f64> = coordinates.iter().map(|x| x.abs()).collect();
    let found_nan = values.iter().any(|x| x.is_nan());
    let max = values.iter().fold(0.0f64, |max, x| if *x > max { *x } else { max });
    vector_norm(&mut values, max, found_nan)
}

/// The Euclidean distance between points of the same dimension.
pub fn dist(p: &[f64], q: &[f64]) -> f64 {
    assert_eq!(p.len(), q.len(), "both points must have the same number of dimensions");
    let mut values: Vec<f64> = p.iter().zip(q).map(|(a, b)| (a - b).abs()).collect();
    let found_nan = values.iter().any(|x| x.is_nan());
    let max = values.iter().fold(0.0f64, |max, x| if *x > max { *x } else { max });
    vector_norm(&mut values, max, found_nan)
}

/// `x` rounded to `digits` decimal places (`0 <= digits <= 22`): the exact binary value rounded
/// half to even at that place, then read back.
pub fn round_digits(x: f64, digits: u32) -> f64 {
    assert!(digits <= 22, "the decimal scale must fit u128 arithmetic");
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let bits = x.abs().to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i64;
    let fraction = bits & ((1u64 << 52) - 1);
    let (mantissa, exponent) =
        if biased == 0 { (fraction, -1074) } else { (fraction | (1u64 << 52), biased - 1075) };
    if exponent >= 0 {
        // An integer: no digits to round.
        return x;
    }
    let scaled = u128::from(mantissa) * 10u128.pow(digits);
    let shift = (-exponent) as u32;
    let rounded = if shift >= 128 {
        0
    } else {
        let quotient = scaled >> shift;
        let remainder = scaled & ((1u128 << shift) - 1);
        let half = 1u128 << (shift - 1);
        match remainder.cmp(&half) {
            std::cmp::Ordering::Greater => quotient + 1,
            std::cmp::Ordering::Less => quotient,
            std::cmp::Ordering::Equal => quotient + (quotient & 1),
        }
    };
    let magnitude: f64 = format!("{rounded}e-{digits}").parse().expect("a decimal literal");
    magnitude.copysign(x)
}

/// A compensated float sum ([`crate::json_sum`]).
pub fn sum_floats(values: impl IntoIterator<Item = f64>) -> f64 {
    match crate::json_sum::sum_numbers(values.into_iter().map(crate::json_sum::JsonNumber::Float)) {
        crate::json_sum::JsonNumber::Float(total) => total,
        crate::json_sum::JsonNumber::Int(total) => total as f64,
    }
}

/// `x % y` with the result taking the divisor's sign.
pub fn float_mod(x: f64, y: f64) -> f64 {
    let modulo = x % y;
    if modulo != 0.0 {
        if (y < 0.0) != (modulo < 0.0) {
            modulo + y
        } else {
            modulo
        }
    } else {
        0.0f64.copysign(y)
    }
}

/// The IEEE 754 remainder of `x / y` (rounded to nearest, ties to even) for finite `x` and finite
/// nonzero `y`.
pub fn remainder(x: f64, y: f64) -> f64 {
    let (absx, absy) = (x.abs(), y.abs());
    let m = absx % absy;
    let c = absy - m;
    let r = if m < c {
        m
    } else if m > c {
        -c
    } else {
        m - 2.0 * ((0.5 * (absx - m)) % absy)
    };
    1.0f64.copysign(x) * r
}

/// The first of the largest values.
pub fn max_first(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut values = values.into_iter();
    let first = values.next().expect("max() of an empty sequence");
    values.fold(first, |best, value| if value > best { value } else { best })
}

/// The first of the smallest values.
pub fn min_first(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut values = values.into_iter();
    let first = values.next().expect("min() of an empty sequence");
    values.fold(first, |best, value| if value < best { value } else { best })
}

/// `cos`, computed by the program itself: the systems' maths libraries round the last digit
/// differently, and a fight must come out the same on each. So [`sin`], [`atan2`] and [`pow`].
pub fn cos(x: f64) -> f64 {
    libm::cos(x)
}

/// `sin`, as [`cos`].
pub fn sin(x: f64) -> f64 {
    libm::sin(x)
}

/// `atan2`, as [`cos`].
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

/// `x` to the power `y`, as [`cos`]. A square, a root and an inverse are correctly rounded.
pub fn pow(x: f64, y: f64) -> f64 {
    if y == 2.0 {
        x * x
    } else if y == 0.5 {
        x.sqrt()
    } else if y == -1.0 {
        1.0 / x
    } else {
        libm::pow(x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Angles where the systems' own libraries round the last digit another way.
    #[test]
    fn an_angle_is_the_same_on_every_system() {
        for (x, expected) in [(0.06785, 0.9976990716703411), (0.09735, 0.9952652298161654)] {
            assert_eq!(cos(x), expected, "cos {x}");
        }
        for (x, expected) in [(0.03699, 0.036981565253550536), (0.04088, 0.040868614683138814)] {
            assert_eq!(sin(x), expected, "sin {x}");
        }
        for (y, expected) in [(0.00479, 0.004789963366424647), (0.01408, 0.014079069674220403)] {
            assert_eq!(atan2(y, 1.0), expected, "atan2 {y}");
        }
    }
}
