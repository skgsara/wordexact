//! Measurements in macros. In WP 8.1 a number with a unit (`1.5"`, `72p`) keeps its unit: it is
//! counted, compared and written with it. The rules, odd ones included, were read from macros
//! played in the live program (docs/re/10-macros-and-preferences.md).

use crate::macro_engine::MacroValue;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeasureUnit {
    Inches,
    Centimeters,
    Millimeters,
    Points,
    WpUnits,
}

impl MeasureUnit {
    /// The unit a letter behind a number means.
    pub fn from_letter(letter: char) -> Option<Self> {
        Some(match letter.to_ascii_lowercase() {
            'i' | '"' => Self::Inches,
            'c' => Self::Centimeters,
            'm' => Self::Millimeters,
            'p' => Self::Points,
            'w' => Self::WpUnits,
            _ => return None,
        })
    }

    /// The unit an enumeration such as `Inches!` means.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.trim_end_matches('!').to_ascii_lowercase().as_str() {
            "inches" | "inchesmark" => Self::Inches,
            "centimeters" => Self::Centimeters,
            "millimeters" => Self::Millimeters,
            "points" => Self::Points,
            "wpunits" | "wp1200ths" => Self::WpUnits,
            _ => return None,
        })
    }

    fn wpu(self) -> f64 {
        match self {
            Self::Inches => 1200.0,
            Self::Centimeters => 1200.0 / 2.54,
            Self::Millimeters => 1200.0 / 25.4,
            Self::Points => 1200.0 / 72.0,
            Self::WpUnits => 1.0,
        }
    }

    fn sign(self) -> char {
        match self {
            Self::Inches => '"',
            Self::Centimeters => 'c',
            Self::Millimeters => 'm',
            Self::Points => 'p',
            Self::WpUnits => 'w',
        }
    }

    pub fn to_wpu(self, value: f64) -> f64 {
        value * self.wpu()
    }

    pub fn from_wpu(self, wpu: f64) -> f64 {
        wpu / self.wpu()
    }
}

/// A number as WP writes it: 15 digits at most, no zero in front of the point, none at the end.
pub fn number_text(value: f64) -> String {
    if !value.is_finite() {
        return "0".into();
    }
    if value == 0.0 {
        return "0".into();
    }
    let whole = value.abs().log10().floor() as i32 + 1;
    let decimals = (15 - whole.max(0)).clamp(0, 15) as usize;
    let text = format!("{value:.decimals$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    match text.strip_prefix("0.") {
        Some(rest) => format!(".{rest}"),
        None => match text.strip_prefix("-0.") {
            Some(rest) => format!("-.{rest}"),
            None if text == "-0" => "0".into(),
            None => text.to_string(),
        },
    }
}

/// The number, and its unit, that a text stands for in a calculation: blanks, a sign, digits with a fraction and
/// an exponent. Live WP 8.1 needs a digit in front of the point; a sign alone and `.5` count as 0.
pub(crate) fn number_in_text(text: &str) -> Option<(f64, Option<MeasureUnit>)> {
    let t = text.trim();
    let unsigned = t.strip_prefix(['-', '+']).unwrap_or(t);
    if t.is_empty() {
        return None;
    }
    if unsigned.is_empty() || unsigned.starts_with('.') && unsigned[1..].bytes().all(|b| b.is_ascii_digit()) {
        return Some((0.0, None));
    }
    if !unsigned.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if let Ok(v) = t.parse() {
        return Some((v, None));
    }
    let unit = t.chars().last().and_then(MeasureUnit::from_letter)?;
    Some((t[..t.len() - 1].parse().ok()?, Some(unit)))
}

pub fn measure_text(value: f64, unit: MeasureUnit) -> String {
    format!("{}{}", number_text(value), unit.sign())
}

/// `UnitStr (Value; Units)`: six decimals and the letter of the unit.
pub fn unit_str(wpu: f64, unit: MeasureUnit) -> String {
    let sign = if unit == MeasureUnit::Inches { 'i' } else { unit.sign() };
    format!("{:.6}{sign}", unit.from_wpu(wpu))
}

/// `StrUnit (String)`.
pub fn str_unit(text: &str, usual: MeasureUnit) -> MacroValue {
    let text = text.trim();
    let (number, unit) = match text.chars().last().and_then(MeasureUnit::from_letter) {
        Some(unit) => (&text[..text.len() - 1], unit),
        None => (text, usual),
    };
    MacroValue::Measure(number.trim().parse().unwrap_or(0.0), unit)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sum {
    Add,
    Sub,
    Mul,
    Div,
}

/// A calculation with at least one measurement in it. `usual`: the unit of numbers that have none
/// (`DefaultUnits`). Live WP 8.1: `1.5" + 3` is `1.5025"`, `1.5" / 0.5"` is `3"`, and a product
/// takes the left number as it stands, so that `1.5" * 2` is three WP units.
pub fn calculate(op: Sum, left: &MacroValue, right: &MacroValue, usual: MeasureUnit) -> MacroValue {
    let unit_of = |v: &MacroValue| match v {
        MacroValue::Measure(_, unit) => Some(*unit),
        _ => None,
    };
    let unit = unit_of(left).or(unit_of(right)).unwrap_or(usual);
    let wpu = |v: &MacroValue| unit_of(v).unwrap_or(usual).to_wpu(v.as_number());
    let (l, r) = (wpu(left), wpu(right));
    MacroValue::Measure(
        match op {
            Sum::Add => unit.from_wpu(l + r),
            Sum::Sub => unit.from_wpu(l - r),
            Sum::Mul => unit.from_wpu(left.as_number() * r),
            Sum::Div => l / r,
        },
        unit,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use MeasureUnit::*;

    #[test]
    fn measurements_are_counted_as_live_wp_does() {
        let text = |op, a: &MacroValue, b: &MacroValue| calculate(op, a, b, WpUnits).as_string();
        let a = MacroValue::Measure(1.5, Inches);
        let inches = |v| MacroValue::Measure(v, Inches);
        assert_eq!(text(Sum::Add, &a, &inches(1.0)), "2.5\"");
        assert_eq!(text(Sum::Sub, &a, &inches(0.25)), "1.25\"");
        assert_eq!(text(Sum::Mul, &a, &MacroValue::Int(2)), ".0025\"");
        assert_eq!(text(Sum::Mul, &a, &MacroValue::Measure(200.0, WpUnits)), ".25\"");
        assert_eq!(text(Sum::Mul, &MacroValue::Int(200), &MacroValue::Measure(2.0, WpUnits)), "400w");
        assert_eq!(text(Sum::Div, &a, &MacroValue::Int(2)), "900\"");
        assert_eq!(text(Sum::Div, &a, &inches(0.5)), "3\"");
        assert_eq!(text(Sum::Div, &a, &MacroValue::Int(7)), "257.142857142857\"");
        assert_eq!(text(Sum::Add, &a, &MacroValue::Int(3)), "1.5025\"");
    }

    #[test]
    fn numbers_are_written_as_live_wp_does() {
        for (value, text) in [(1.0 / 3.0, ".333333333333333"), (0.1 + 0.2, ".3"), (-0.5, "-.5"), (3.5, "3.5"), (100.0, "100"), (1234567.891, "1234567.891"), (0.0, "0")] {
            assert_eq!(number_text(value), text);
        }
        assert_eq!(unit_str(1500.0, Centimeters), "3.175000c");
        assert_eq!(unit_str(1800.0, Inches), "1.500000i");
        assert_eq!(str_unit("2i", WpUnits).as_string(), "2\"");
    }
}
