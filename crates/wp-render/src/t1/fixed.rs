//! Signed 32-bit fixed point with 16 fraction bits, as note 29 section 1 describes it.
//!
//! `1 px` (or one font unit) is `ONE`. Every operation works on `i64` in between and gives the
//! same result on every platform.

/// A value with 16 fraction bits.
pub type Fx = i32;

pub const ONE: Fx = 1 << 16;
pub const HALF: Fx = 1 << 15;

fn saturate(v: i64) -> Fx {
    v.clamp(i32::MIN as i64 + 1, i32::MAX as i64) as Fx
}

/// `a * b / 65536`, rounded to nearest, halves away from zero.
pub fn mul(a: Fx, b: Fx) -> Fx {
    let p = a as i64 * b as i64;
    let mag = (p.abs() + (1 << 15)) >> 16;
    saturate(if p < 0 { -mag } else { mag })
}

/// `65536 * a / b`, rounded to nearest, halves away from zero. Overflow or `b == 0` gives the
/// largest value with the right sign.
pub fn div(a: Fx, b: Fx) -> Fx {
    let negative = (a < 0) != (b < 0);
    if b == 0 {
        return if a < 0 { -i32::MAX } else { i32::MAX };
    }
    let (ua, ub) = ((a as i64).abs(), (b as i64).abs());
    let mag = ((ua << 16) + (ub >> 1)) / ub;
    saturate(if negative { -mag } else { mag })
}

/// `floor(v + 1/2)` as a whole number.
pub fn round_int(v: Fx) -> i32 {
    ((v as i64 + HALF as i64) >> 16) as i32
}

/// `floor(v + 1/2)`, still as fixed point.
pub fn round(v: Fx) -> Fx {
    saturate(((v as i64 + HALF as i64) >> 16) << 16)
}

/// `floor(v)` as a whole number.
pub fn floor_int(v: Fx) -> i32 {
    v >> 16
}

/// `floor(v)`, still as fixed point.
pub fn floor(v: Fx) -> Fx {
    v & !0xFFFF
}

/// A whole number as fixed point; values outside the range are limited.
pub fn from_int(v: i32) -> Fx {
    saturate((v as i64) << 16)
}

/// Decimal text such as `0.039625` or `-12.5` as fixed point, rounded to nearest.
pub fn parse_decimal(text: &str) -> Option<Fx> {
    let t = text.trim();
    let (negative, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    // An exponent is rare in fonts; accept the common `E-n` form.
    let (mantissa, exp) = match t.find(['e', 'E']) {
        Some(i) => (&t[..i], t[i + 1..].parse::<i32>().ok()?),
        None => (t, 0),
    };
    let (whole, frac) = match mantissa.find('.') {
        Some(i) => (&mantissa[..i], &mantissa[i + 1..]),
        None => (mantissa, ""),
    };
    if whole.is_empty() && frac.is_empty() {
        return None;
    }
    if !whole.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // value = digits / 10^scale, with at most 18 digits kept.
    let mut digits: i128 = 0;
    let mut scale: i32 = 0;
    for b in whole.bytes().chain(frac.bytes().take(12)) {
        digits = digits.checked_mul(10)?.checked_add((b - b'0') as i128)?;
    }
    scale += frac.len().min(12) as i32;
    scale -= exp;
    let mut num = digits << 16;
    let mut den: i128 = 1;
    for _ in 0..scale.clamp(0, 30) {
        den *= 10;
    }
    for _ in 0..(-scale).clamp(0, 12) {
        num = num.checked_mul(10)?;
    }
    let mag = (num + den / 2) / den;
    let mag = mag.min(i32::MAX as i128) as i64;
    Some(saturate(if negative { -mag } else { mag }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mul_rounds_halves_away_from_zero() {
        assert_eq!(mul(ONE, ONE), ONE);
        assert_eq!(mul(3, HALF), 2); // 1.5 -> 2
        assert_eq!(mul(-3, HALF), -2);
        assert_eq!(mul(1, HALF), 1); // 0.5 -> 1
        assert_eq!(mul(-1, HALF), -1);
        assert_eq!(mul(662 * ONE, 786), 520332);
    }

    #[test]
    fn div_rounds_and_saturates() {
        assert_eq!(div(ONE, 2 * ONE), HALF);
        assert_eq!(div(1, 2), HALF);
        assert_eq!(div(-1, 2), -HALF);
        assert_eq!(div(ONE, 786), 5464335);
        assert_eq!(div(5, 0), i32::MAX);
        assert_eq!(div(-5, 0), -i32::MAX);
        assert_eq!(div(i32::MAX, 1), i32::MAX);
    }

    #[test]
    fn rounding_is_floor_of_value_plus_half() {
        assert_eq!(round_int(HALF), 1);
        assert_eq!(round_int(HALF - 1), 0);
        assert_eq!(round_int(-HALF), 0);
        assert_eq!(round_int(-HALF - 1), -1);
        assert_eq!(round(3 * HALF), 2 * ONE);
        assert_eq!(floor_int(-1), -1);
        assert_eq!(floor(-1), -ONE);
    }

    #[test]
    fn decimals_parse_to_the_nearest_fraction() {
        assert_eq!(parse_decimal("1"), Some(ONE));
        assert_eq!(parse_decimal("-0.5"), Some(-HALF));
        assert_eq!(parse_decimal(".039625"), Some(2597));
        assert_eq!(parse_decimal("0.0396271"), Some(2597));
        assert_eq!(parse_decimal("41.5"), Some(41 * ONE + HALF));
        assert_eq!(parse_decimal("3.9625E-2"), Some(2597));
        assert_eq!(parse_decimal("x"), None);
    }
}
