//! Powers, logarithms and trigonometry for table formulas. Those of the standard library come from the operating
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

/// The first 1280 bits of the fraction 2/pi.
const TWO_OVER_PI: [u64; 20] = [
    0xa2f9836e4e441529, 0xfc2757d1f534ddc0, 0xdb6295993c439041, 0xfe5163abdebbc561,
    0xb7246e3a424dd2e0, 0x06492eea09d1921c, 0xfe1deb1cb129a73e, 0xe88235f52ebb4484,
    0xe99c7026b45f7e41, 0x3991d639835339f4, 0x9c845f8bbdf9283b, 0x1ff897ffde05980f,
    0xef2f118b5a0a6d1f, 0x6d367ecf27cb09b7, 0x4f463f669e5fea2d, 0x7527bac7ebe5f17b,
    0x3d0739f78a5292ea, 0x6bfb5fb11f8d5d08, 0x56033046fc7b6bab, 0xf0cfbc209af4361d,
];
const HALF_PI: f64 = std::f64::consts::FRAC_PI_2;
/// What `HALF_PI` lacks of pi/2.
const HALF_PI_REST: f64 = 6.123_233_995_736_766e-17;

/// `a * b` and what the rounded product lacks.
fn exact_product(a: f64, b: f64) -> (f64, f64) {
    let split = |x: f64| {
        let c = 134_217_729.0 * x;
        let high = c - (c - x);
        (high, x - high)
    };
    let product = a * b;
    let ((ah, al), (bh, bl)) = (split(a), split(b));
    (product, ((ah * bh - product) + ah * bl + al * bh) + al * bl)
}

/// The quarter turn nearest to the finite angle `x >= 0.5`, modulo 4, and what is left of the angle
/// as a sum of two numbers. Exact for any size of `x`: it uses the bits of 2/pi that matter.
fn quarter_turns(x: f64) -> (u32, f64, f64) {
    let bits = x.to_bits();
    let mantissa = u128::from((bits & ((1 << 52) - 1)) | (1 << 52));
    let exponent = ((bits >> 52) & 0x7FF) as i32 - 1075;
    // Bits of 2/pi worth whole turns do not count.
    let skip = (exponent - 2).max(0);
    let (word, shift) = ((skip / 64) as usize, skip % 64);
    let window = |i: usize| {
        let pair = (u128::from(TWO_OVER_PI[word + i]) << 64) | u128::from(TWO_OVER_PI[word + i + 1]);
        ((pair << shift) >> 64) & u128::from(u64::MAX)
    };
    // mantissa * 192 bits of 2/pi, as a 256 bit number (high, low).
    let low = mantissa * window(2);
    let middle = mantissa * window(1) + (low >> 64);
    let high = mantissa * window(0) + (middle >> 64);
    let low = (middle << 64) | (low & u128::from(u64::MAX));
    // Its binary point stands below bit `point`; 173 <= point - 17 for all angles >= 0.5.
    let point = (192 + skip - exponent) as u32;
    let mut quarter = if point >= 256 { 0 } else { (high >> (point - 128)) as u32 & 3 };
    let above = 256 - point;
    let mut fraction = if above == 0 { high } else { (high << above) | (low >> (128 - above)) };
    let negative = fraction >> 127 == 1;
    if negative {
        quarter = (quarter + 1) & 3;
        fraction = fraction.wrapping_neg();
    }
    if fraction == 0 {
        return (quarter, 0.0, 0.0);
    }
    let zeros = fraction.leading_zeros();
    let normal = fraction << zeros;
    let scale = power_of_two(-(zeros as i32));
    let first = (normal >> 75) as f64 * power_of_two(-53) * scale;
    let second = ((normal >> 22) & ((1 << 53) - 1)) as f64 * power_of_two(-106) * scale;
    let (rest, tail) = exact_product(first, HALF_PI);
    let tail = tail + first * HALF_PI_REST + second * HALF_PI;
    if negative { (quarter, -rest, -tail) } else { (quarter, rest, tail) }
}

/// Sum of `x^k/k!` with alternating signs, for `k` from `first` in steps of 2 up to 22.
fn factorial_series(square: f64, first: u32) -> f64 {
    let last = first + 2 * ((22 - first) / 2);
    let mut sum = 1.0;
    let mut k = last;
    while k > first {
        sum = 1.0 - sum * square / f64::from(k * (k - 1));
        k -= 2;
    }
    sum
}

/// Sine of `x + tail`, `|x| <= pi/4`.
fn small_sin(x: f64, tail: f64) -> f64 {
    let square = x * x;
    // x - x^3/6 * (1 - x^2/20 * (1 - ...))
    let cubic = x * square / 6.0 * factorial_series(square, 3);
    x - (cubic - tail * (1.0 - square / 2.0))
}

/// Cosine of `x + tail`, `|x| <= pi/4`.
fn small_cos(x: f64, tail: f64) -> f64 {
    let square = x * x;
    let half = square / 2.0;
    let whole = 1.0 - half;
    let lost = (1.0 - whole) - half;
    whole + (lost + (square * square / 24.0 * factorial_series(square, 4) - x * tail))
}

/// Sine and cosine of an angle in radians.
fn sin_cos(x: f64) -> (f64, f64) {
    if !x.is_finite() {
        return (f64::NAN, f64::NAN);
    }
    let size = x.abs();
    let (quarter, rest, tail) = if size < 0.5 { (0, size, 0.0) } else { quarter_turns(size) };
    let (sin, cos) = (small_sin(rest, tail), small_cos(rest, tail));
    let (sin, cos) = match quarter {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    };
    (if x < 0.0 { -sin } else { sin }, cos)
}

pub(crate) fn sin(x: f64) -> f64 {
    sin_cos(x).0
}

pub(crate) fn cos(x: f64) -> f64 {
    sin_cos(x).1
}

pub(crate) fn tan(x: f64) -> f64 {
    let (sin, cos) = sin_cos(x);
    sin / cos
}

pub(crate) fn atan(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    let size = x.abs();
    // atan(x) = atan(c) + atan((x - c) / (1 + c x)), with atan(c) as a sum of two numbers.
    let (base, base_rest, part) = if size < 0.4375 {
        (0.0, 0.0, size)
    } else if size < 0.6875 {
        (0.463_647_609_000_806_1, 2.269_877_745_296_168_7e-17, (2.0 * size - 1.0) / (2.0 + size))
    } else if size < 1.1875 {
        (std::f64::consts::FRAC_PI_4, 3.061_616_997_868_383e-17, (size - 1.0) / (size + 1.0))
    } else if size < 2.4375 {
        (0.982_793_723_247_329, 1.390_331_103_123_099_8e-17, (size - 1.5) / (1.0 + 1.5 * size))
    } else {
        (HALF_PI, HALF_PI_REST, -1.0 / size)
    };
    let square = part * part;
    let mut sum = 0.0;
    for k in (1..=24u32).rev() {
        sum = 1.0 / f64::from(2 * k + 1) - sum * square;
    }
    let result = base - ((part * square * sum - base_rest) - part);
    if x < 0.0 { -result } else { result }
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

    #[test]
    fn angles_agree_with_the_standard_library() {
        let same = |a: f64, b: f64| (a - b).abs() <= 6e-16 * b.abs();
        let mut angles: Vec<f64> = (-40_000..40_000).map(|i| f64::from(i) * 0.013_7).collect();
        // `powi` differs between platforms for the smallest numbers.
        let power = |k: i32| if k < -1022 { f64::from_bits(1 << (k + 1074)) } else { f64::from_bits(((k + 1023) as u64) << 52) };
        angles.extend((-1070..1023).map(|k| 1.234_567 * power(k)));
        angles.extend([HALF_PI, 2.0 * HALF_PI, 3.0 * HALF_PI, 22.0, 355.0, f64::MAX]);
        // The tan of 32-bit Windows is less exact than this, so there only the bits below are checked.
        let exact_library = !cfg!(all(windows, target_arch = "x86"));
        let mut bits = Vec::new();
        for x in angles {
            for value in [sin(x), cos(x), tan(x), atan(x)] {
                bits.extend_from_slice(&value.to_bits().to_le_bytes());
            }
            if exact_library {
                assert!(same(sin(x), x.sin()), "sin {x:e}: {} {}", sin(x), x.sin());
                assert!(same(cos(x), x.cos()), "cos {x:e}: {} {}", cos(x), x.cos());
                assert!((tan(x) - x.tan()).abs() <= 1e-15 * x.tan().abs(), "tan {x:e}: {} {}", tan(x), x.tan());
                assert!(same(atan(x), x.atan()), "atan {x:e}: {} {}", atan(x), x.atan());
            }
        }
        // All the results above are the same on every platform.
        assert_eq!(crate::sha256_hex(&bits), "d1deac4f383a9ffc4607a9a8e61ec75fce4200efac6af8f30a77f673481bfa28");
        // Angle, sine, cosine, tangent and arctangent, calculated with 1400 bits.
        #[allow(clippy::excessive_precision, clippy::approx_constant)]
        let exact = [
            (0.0137, 0.01369957144518846, 0.9999061564678048, 0.013700857182020522, 0.013699142978843844),
            (0.5, 0.479425538604203, 0.8775825618903728, 0.5463024898437905, 0.4636476090008061),
            (0.7853981633974483, 0.7071067811865475, 0.7071067811865476, 0.9999999999999999, 0.6657737500283538),
            (1.5707963267948966, 1.0, 6.123233995736766e-17, 1.633123935319537e+16, 1.0038848218538872),
            (3.0, 0.1411200080598672, -0.9899924966004454, -0.1425465430742778, 1.2490457723982544),
            (22.0, -0.008851309290403876, -0.9999608263946371, 0.00885165604168446, 1.5253730473733196),
            (355.0, -3.014435335948845e-05, -0.999999999545659, 3.0144353373184265e-05, 1.5679794328370522),
            (547.9863, 0.9755430652398226, 0.21980838897205707, 4.4381521096714724, 1.5689714656807403),
            (20227.145728, 0.9999989806050624, -0.0014278616305570166, -700.3472599897214, 1.5707468882822844),
            (-1234.5678, -0.07803344920002027, -0.9969507414140119, 0.07827212113744211, -1.5699863269056236),
            (1000000000000000.0, 0.8582727931702359, -0.5131937377869703, -1.672414782127583, 1.5707963267948957),
            (1.234567e+100, -0.8755593331669651, 0.48311060235128295, -1.8123372347980928, 1.5707963267948966),
            (1.7976931348623157e+308, 0.004961954789184062, -0.9999876894265599, -0.004962015874444895, 1.5707963267948966),
        ];
        for (x, sine, cosine, tangent, arc) in exact {
            assert!(same(sin(x), sine) && same(cos(x), cosine) && same(atan(x), arc), "{x:e}");
            assert!((tan(x) - tangent).abs() <= 1e-15 * tangent.abs(), "tan {x:e}: {}", tan(x));
        }
        // Of all numbers this one is nearest to a multiple of pi/2. Its cosine was calculated with
        // 700 digits.
        assert!(same(cos(5.319_372_648_326_541e255), -4.687_165_924_254_627_6e-19));
        assert_eq!((sin(0.0), cos(0.0), atan(f64::INFINITY)), (0.0, 1.0, HALF_PI));
        assert!(sin(f64::INFINITY).is_nan() && cos(f64::NAN).is_nan() && atan(f64::NAN).is_nan());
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
