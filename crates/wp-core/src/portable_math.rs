//! Powers and logarithms for table formulas. Those of the standard library come from the operating
//! system and may differ in the last digit; these use only `+ - * /`, whose results are the same
//! everywhere, so that a calculated document has the same bytes on every platform.

const LN2: f64 = std::f64::consts::LN_2;
/// The first 32 bits of `LN2` and the rest of ln 2, so that `k * LN2_HIGH` is exact.
const LN2_HIGH: f64 = f64::from_bits(0x3FE6_2E42_FEE0_0000);
const LN2_LOW: f64 = 1.908_214_929_270_587_7e-10;

/// `2^k` for the exponents of normal numbers.
fn power_of_two(k: i32) -> f64 {
    f64::from_bits(((k.clamp(-1022, 1023) + 1023) as u64) << 52)
}

/// `base` to a whole power.
fn whole_pow(base: f64, exponent: u64) -> f64 {
    let (mut result, mut square, mut n) = (1.0, base, exponent);
    while n > 0 {
        if n & 1 == 1 {
            result *= square;
        }
        square *= square;
        n >>= 1;
    }
    result
}

pub(crate) fn exp(x: f64) -> f64 {
    if x.is_nan() || x > 710.0 {
        return x + f64::INFINITY;
    }
    if x < -746.0 {
        return 0.0;
    }
    let k = (x / LN2).round();
    let r = (x - k * LN2_HIGH) - k * LN2_LOW;
    // Taylor series; `r` is at most 0.35, so the last term is far below the precision.
    let sum = (1..=16).rev().fold(1.0, |sum, n| 1.0 + r / f64::from(n) * sum);
    // In two steps, because `2^k` itself may be out of range.
    let half = k as i32 / 2;
    sum * power_of_two(half) * power_of_two(k as i32 - half)
}

/// Natural logarithm of a number above 0.
pub(crate) fn ln(x: f64) -> f64 {
    if x.is_nan() || x <= 0.0 {
        return if x == 0.0 { f64::NEG_INFINITY } else { f64::NAN };
    }
    if x.is_infinite() {
        return x;
    }
    // x = m * 2^k with m near 1.
    let (scaled, shift) = if x < f64::MIN_POSITIVE { (x * power_of_two(60), 60) } else { (x, 0) };
    let bits = scaled.to_bits();
    let mut k = (bits >> 52) as i32 - 1023;
    let mut m = f64::from_bits(bits & 0x000F_FFFF_FFFF_FFFF | 1023 << 52);
    if m > std::f64::consts::SQRT_2 {
        m /= 2.0;
        k += 1;
    }
    let k = f64::from(k - shift);
    // ln m = 2 (s + s^3/3 + s^5/5 + ...); `s` is at most 0.172.
    let s = (m - 1.0) / (m + 1.0);
    let tail = (1..=12).rev().fold(0.0, |sum, n| s * s * (sum + 1.0 / f64::from(2 * n + 1)));
    k * LN2_HIGH + (2.0 * s + (2.0 * s * tail + k * LN2_LOW))
}

/// Logarithm of `x` to `base`, exact for whole powers of `base`.
pub(crate) fn log(x: f64, base: f64) -> f64 {
    let result = ln(x) / ln(base);
    let whole = result.round();
    if (result - whole).abs() < 1e-9 && pow(base, whole) == x { whole } else { result }
}

pub(crate) fn pow(base: f64, exponent: f64) -> f64 {
    let whole = exponent.trunc();
    let part = exponent - whole;
    let n = whole.abs() as u64;
    let power = if whole < 0.0 { 1.0 / whole_pow(base, n) } else { whole_pow(base, n) };
    if exponent.is_infinite() || part == 0.0 {
        power
    } else if base == 0.0 {
        if exponent > 0.0 { 0.0 } else { f64::INFINITY }
    } else {
        power * exp(part * ln(base))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        a == b || (a - b).abs() <= 4e-15 * b.abs()
    }

    #[test]
    fn results_agree_with_the_standard_library() {
        for i in -2000..2000 {
            let x = f64::from(i) * 0.3517;
            assert!(close(exp(x), x.exp()), "exp {x}");
            let y = x.abs() * 1e3 + 1e-3;
            assert!((ln(y) - y.ln()).abs() <= 1e-15 * y.ln().abs().max(1.0), "ln {y}");
        }
        for base in [0.25f64, 0.999, 1.005, 1.08, 7.5, 1e10] {
            for e in [-12.5, -3.0, -0.1, 0.0, 0.5, 1.0, 2.75, 12.0, 30.5] {
                assert!(close(pow(base, e), base.powf(e)), "{base} ^ {e}");
            }
        }
        assert!((pow(1.005, 360.0) - 6.022_575_212_263_208).abs() < 1e-12);
    }

    /// The bytes must be the same on every platform.
    #[test]
    fn results_have_fixed_bits() {
        let bits = [
            exp(1.0),
            ln(10.0),
            pow(1.0 + 0.07 / 12.0, 360.0),
            pow(1.0725, 12.5),
            pow(3.0, -2.25),
        ]
        .map(f64::to_bits);
        let expected = [
            0x4005_BF0A_8B14_576A,
            0x4002_6BB1_BBB5_5516,
            0x4020_3BA5_8E9D_78FE,
            0x4003_306D_9C75_AD4D,
            0x3FB5_9CF4_615B_3B09,
        ];
        assert_eq!(bits, expected);
    }

    #[test]
    fn special_values() {
        assert_eq!(log(1000.0, 10.0), 3.0);
        assert_eq!(log(0.125, 2.0), -3.0);
        assert_eq!(pow(-2.0, 3.0), -8.0);
        assert_eq!(pow(10.0, -2.0), 0.01);
        assert_eq!(pow(0.0, 0.5), 0.0);
        assert_eq!(pow(0.0, -1.0), f64::INFINITY);
        assert!(pow(-2.0, 0.5).is_nan());
        assert_eq!(exp(1000.0), f64::INFINITY);
        assert_eq!(exp(-1000.0), 0.0);
        assert!(exp(f64::NAN).is_nan() && ln(-1.0).is_nan());
        assert!(close(ln(f64::MIN_POSITIVE / 1024.0), (f64::MIN_POSITIVE / 1024.0).ln()));
    }
}
