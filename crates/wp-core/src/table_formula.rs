//! Table Pro spreadsheet formula parser, evaluator, deterministic number formatter,
//! and recalculation report structures.

use crate::portable_math;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Number type of a table cell or floating cell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellNumberFormat {
    #[default]
    General,
    Fixed(u8),
    Currency(u8),
    Commas(u8),
    Percent(u8),
    Integer,
    Accounting(u8),
    Scientific(u8),
    /// Date, with the number of WP's date format.
    Date(u8),
    Text,
}

impl CellNumberFormat {
    pub fn to_bytes(self) -> [u8; 2] {
        match self {
            Self::General => [0, 0],
            Self::Fixed(d) => [1, d.min(6)],
            Self::Currency(d) => [2, d.min(6)],
            Self::Commas(d) => [3, d.min(6)],
            Self::Percent(d) => [4, d.min(6)],
            Self::Integer => [5, 0],
            Self::Accounting(d) => [6, d.min(6)],
            Self::Scientific(d) => [7, d.min(6)],
            Self::Date(d) => [8, d],
            Self::Text => [9, 0],
        }
    }

    pub fn from_bytes(tag: u8, dec: u8) -> Self {
        let d = dec.min(6);
        match tag {
            1 => Self::Fixed(d),
            2 => Self::Currency(d),
            3 => Self::Commas(d),
            4 => Self::Percent(d),
            5 => Self::Integer,
            6 => Self::Accounting(d),
            7 => Self::Scientific(d),
            8 => Self::Date(dec),
            9 => Self::Text,
            _ => Self::General,
        }
    }
}

/// Summary returned by `Document::recalculate_tables()`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecalcReport {
    pub tables_recalculated: usize,
    pub cells_evaluated: usize,
    pub floating_cells_evaluated: usize,
    pub errors: Vec<String>,
}

/// Result of a formula that uses something wordexact cannot calculate. The cell then keeps the
/// text and result it has.
pub(crate) const NOT_CALCULATED: &str = "#N/S";
/// Result of a formula that needs more nested cells than one pass follows.
pub(crate) const TOO_DEEP: &str = "#DEPTH";

/// Text of `val` the way WP 8.1 shows it, bit-identical across systems. Dates and text have no
/// number form here and are shown as general numbers.
pub fn format_cell_number(val: f64, fmt: CellNumberFormat) -> String {
    if !val.is_finite() {
        return "??".into();
    }
    match fmt {
        CellNumberFormat::General | CellNumberFormat::Date(_) | CellNumberFormat::Text => {
            if val.abs() >= 1e22 {
                return format_cell_number(val, CellNumberFormat::Scientific(11));
            }
            if val.abs() < 1e15 && val == val.trunc() {
                return format!("{}", val as i64);
            }
            // WP 8.1 has twelve digits. Below 1 every zero behind the point takes one digit more with
            // it: 1/3 is 0.33333333333, 1/15 is 0.0666666667 and 1/15000 is 0.0000667.
            let digits = format!("{:.11e}", val.abs());
            let power: i32 = digits.split_once('e').and_then(|(_, e)| e.parse().ok()).unwrap_or(0);
            let decimals = if power >= 0 { 11 - power } else { 12 + power };
            if decimals < 0 || val == val.trunc() {
                return format!("{val:.0}");
            }
            // Halves go up: 12345678901.25 is 12345678901.3.
            let text = format!("{:.*}", decimals as usize, val + val * 1e-15);
            let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
            if text == "-0" { "0".into() } else { text.to_string() }
        }
        CellNumberFormat::Integer => format_fixed_int_scaled(val, 0),
        CellNumberFormat::Fixed(d) => format_fixed_int_scaled(val, d),
        CellNumberFormat::Percent(d) => format!("{}%", format_fixed_int_scaled(val * 100.0, d)),
        CellNumberFormat::Scientific(d) => {
            let text = format!("{val:.*e}", usize::from(d.min(15)));
            let (digits, exp) = text.split_once('e').unwrap_or((&text, "0"));
            let (sign, exp) = exp.strip_prefix('-').map_or(('+', exp), |e| ('-', e));
            format!("{digits}e{sign}{exp:0>2}")
        }
        CellNumberFormat::Currency(_) | CellNumberFormat::Commas(_) | CellNumberFormat::Accounting(_) => {
            crate::native_table::NumberType::encode(fmt).format(val).unwrap_or_default()
        }
    }
}

fn format_fixed_int_scaled(val: f64, decimals: u8) -> String {
    let d = decimals.min(15) as u32;
    let scale = 10i64.pow(d);
    let neg = val < 0.0;
    let scaled_f = val.abs() * (scale as f64);
    let rounded = if scaled_f >= (i64::MAX / 2) as f64 {
        return format!("{:.*}", d as usize, val);
    } else {
        // Explicit half-away-from-zero matching spreadsheet convention.
        (scaled_f + 0.5).floor() as i64
    };
    if rounded == 0 {
        return if d == 0 {
            "0".into()
        } else {
            format!("0.{}", "0".repeat(d as usize))
        };
    }
    let whole = rounded / scale;
    let frac = rounded % scale;
    let sign = if neg { "-" } else { "" };
    if d == 0 {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{frac:0width$}", width = d as usize)
    }
}

pub(crate) fn add_commas(num: &str) -> String {
    let (neg, rest) = match num.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", num),
    };
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    let mut out = String::with_capacity(num.len() + 4);
    out.push_str(neg);
    let bytes = int_part.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if idx > 0 && (bytes.len() - idx) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    if let Some(f) = frac_part {
        out.push('.');
        out.push_str(f);
    }
    out
}

/// Parse a cell's visible text into a numeric value (strips `$`, `,`, `%`, accounting `(...)`).
pub fn parse_numeric_cell_text(text: &str) -> Option<f64> {
    let mut t = text.trim();
    if t.is_empty() {
        return None;
    }
    let mut neg = false;
    if t.starts_with('(') && t.ends_with(')') && t.len() >= 2 {
        neg = true;
        t = &t[1..t.len() - 1];
    }
    let mut pct = false;
    if let Some(r) = t.strip_suffix('%') {
        pct = true;
        t = r.trim();
    }
    let mut cleaned = String::with_capacity(t.len());
    for ch in t.chars() {
        if ch == '$' || ch == ',' || ch.is_whitespace() {
            continue;
        }
        cleaned.push(ch);
    }
    if cleaned.is_empty() {
        return None;
    }
    let mut v: f64 = cleaned.parse().ok()?;
    if neg {
        v = -v;
    }
    if pct {
        v /= 100.0;
    }
    Some(v)
}

/// Spreadsheet table snapshot used during multi-table recalculation.
#[derive(Debug, Clone)]
pub struct CalcTable {
    pub name: String,
    pub rows: usize,
    pub cols: usize,
    pub values: Vec<Vec<Option<f64>>>,
    pub formulas: Vec<Vec<Option<String>>>,
    /// What the cells show; rows and cells that are missing show nothing.
    pub texts: Vec<Vec<String>>,
}

impl CalcTable {
    pub fn col_label(mut col: usize) -> String {
        let mut s = String::new();
        loop {
            s.insert(0, (b'A' + (col % 26) as u8) as char);
            if col < 26 {
                break;
            }
            col = col / 26 - 1;
        }
        s
    }

    pub fn parse_cell_ref(s: &str) -> Option<(usize, usize)> {
        let cleaned: String = s.chars().filter(|&c| c != '$').collect();
        let split = cleaned.find(|c: char| c.is_ascii_digit())?;
        let col_s = &cleaned[..split];
        let row_s = &cleaned[split..];
        if col_s.is_empty() || !col_s.bytes().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        let row_1: usize = row_s.parse().ok()?;
        if row_1 == 0 {
            return None;
        }
        let mut col = 0usize;
        for b in col_s.bytes() {
            col = col * 26 + ((b.to_ascii_uppercase() - b'A') as usize + 1);
        }
        Some((row_1 - 1, col - 1))
    }
}

/// The result of a formula.
#[derive(Debug, Clone, PartialEq)]
pub enum FormulaValue {
    Number(f64),
    Text(String),
    /// `NA()`: no value.
    Nothing,
}

/// The time that `TIME`, `DATE` and the like give, and the date format in force at a table.
#[derive(Debug, Clone, Default)]
pub struct FormulaClock {
    pub now: Option<crate::dates::DateTime>,
    /// For each table; the usual one for a table that is not named here.
    pub date_formats: Vec<Vec<u16>>,
}

/// Evaluation environment holding all tables and named floating cells.
pub struct FormulaEnv<'a> {
    pub tables: &'a mut [CalcTable],
    pub floating: &'a BTreeMap<String, (Option<String>, Option<f64>)>,
    pub cur_table: Option<usize>,
    pub cur_row: usize,
    pub cur_col: usize,
    pub visiting: BTreeSet<(usize, usize, usize)>,
    /// Results of the formulas calculated so far.
    pub results: BTreeMap<(usize, usize, usize), Result<FormulaValue, String>>,
    pub clock: &'a FormulaClock,
    /// Cells read; bounds the work a damaged file can cause.
    pub cells_read: usize,
}

/// Most cells one calculation reads, and most cells or parentheses it follows into each other.
const MAX_CELLS_READ: usize = 20_000_000;
pub(crate) const MAX_DEPTH: usize = 100;

impl FormulaEnv<'_> {
    pub(crate) fn remember(&mut self, key: (usize, usize, usize), res: &Result<FormulaValue, String>) {
        // A cycle has to be reported by every cell in it.
        if !matches!(res, Err(e) if e == TOO_DEEP || e == "#CYCLE!") {
            self.results.insert(key, res.clone());
        }
    }
}

/// `true` when another pass, with more cells calculated, can still give a result.
pub(crate) fn needs_another_pass(res: &Result<FormulaValue, String>) -> bool {
    matches!(res, Err(e) if e == TOO_DEEP)
}

/// Evaluate a formula that gives a number.
pub fn eval_formula(formula: &str, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
    match eval_formula_value(formula, env)? {
        FormulaValue::Number(n) => Ok(n),
        _ => Err("#VALUE!".into()),
    }
}

/// Evaluate a formula string against `env`. Errors are names like those of other spreadsheets; see
/// [`wp_error_number`].
pub fn eval_formula_value(formula: &str, env: &mut FormulaEnv<'_>) -> Result<FormulaValue, String> {
    // `Table A.A1` as WP's users write it is `TABLE_A.A1` here.
    let formula = crate::native_formula::join_names(formula);
    let trimmed = formula.trim();
    if trimmed.is_empty() {
        return Err("#ERR!".into());
    }
    // WP column shortcuts: "+", "=", "*"
    let total = match trimmed {
        "+" => Some(eval_wp_subtotal(env, false)),
        "=" => Some(eval_wp_subtotal(env, true)),
        "*" => Some(eval_wp_grandtotal(env)),
        _ => None,
    };
    if let Some(total) = total {
        return total.map(FormulaValue::Number);
    }
    let expr = trimmed.strip_prefix('=').unwrap_or(trimmed).trim();
    let value = crate::formula_eval::evaluate(expr, env)?;
    match value {
        FormulaValue::Number(n) if !n.is_finite() => Err("#OVER!".into()),
        value => Ok(value),
    }
}

/// The number WP stores in a cell for an error, read from cells of live WP 8.1. `None`: the cell stays as it is.
pub(crate) fn wp_error_number(error: &str) -> Option<u16> {
    Some(match error {
        "#DIV/0!" => 0x01,
        "#OVER!" => 0x02,
        // A number that the function does not take.
        "#NUM!" => 0x05,
        // A number was wanted, and a text was wanted.
        "#NUMBER!" => 0x06,
        "#TEXT!" => 0x07,
        // Too few arguments, and too many.
        "#FEW!" => 0x08,
        "#MANY!" => 0x09,
        "#CONV!" => 0x0A,
        "#REF!" => 0x0D,
        "#CELL!" => 0x12,
        "#INDEX!" => 0x13,
        "#VALUE!" => 0x16,
        "#DATE!" => 0x17,
        "#TIME!" => 0x18,
        "#CYCLE!" => 0x19,
        "#ERR!" => 0x1D,
        "#ARG!" => 0x23,
        "#RANGE!" => 0x25,
        _ => return None,
    })
}

pub(crate) fn eval_wp_subtotal(env: &mut FormulaEnv<'_>, is_total: bool) -> Result<f64, String> {
    let ti = env.cur_table.ok_or_else(|| "#REF!".to_string())?;
    let col = env.cur_col;
    let mut sum = 0.0;
    for r in (0..env.cur_row).rev() {
        let has_formula = env.tables[ti]
            .formulas
            .get(r)
            .and_then(|row| row.get(col))
            .and_then(|f| f.as_ref())
            .is_some();
        if has_formula {
            if is_total {
                let f = env.tables[ti].formulas[r][col].clone().unwrap_or_default();
                if f.trim() == "+" || f.to_ascii_uppercase().contains("SUBTOTAL") {
                    sum += eval_table_cell(ti, r, col, env)?;
                }
            } else {
                break;
            }
        } else if !is_total {
            if let Ok(v) = eval_table_cell(ti, r, col, env) {
                sum += v;
            }
        }
    }
    Ok(sum)
}

pub(crate) fn eval_wp_grandtotal(env: &mut FormulaEnv<'_>) -> Result<f64, String> {
    let ti = env.cur_table.ok_or_else(|| "#REF!".to_string())?;
    let col = env.cur_col;
    let mut sum = 0.0;
    for r in 0..env.cur_row {
        let is_tot = env.tables[ti]
            .formulas
            .get(r)
            .and_then(|row| row.get(col))
            .and_then(|f| f.as_ref())
            .is_some_and(|f| f.trim() == "=" || f.to_ascii_uppercase().contains("TOTAL"));
        if is_tot {
            sum += eval_table_cell(ti, r, col, env)?;
        }
    }
    Ok(sum)
}

fn eval_table_cell(ti: usize, r: usize, c: usize, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
    Ok(match eval_cell(ti, r, c, env)? {
        CellValue::Number(n, _) => n,
        _ => 0.0,
    })
}

/// What is in a cell.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CellValue {
    /// A number, with the text that shows it.
    Number(f64, String),
    Text(String),
    Empty,
}

pub(crate) fn eval_cell(ti: usize, r: usize, c: usize, env: &mut FormulaEnv<'_>) -> Result<CellValue, String> {
    if ti >= env.tables.len() || r >= env.tables[ti].rows || c >= env.tables[ti].cols {
        return Err("#CELL!".into());
    }
    let key = (ti, r, c);
    let of_formula = |v: FormulaValue| match v {
        FormulaValue::Number(n) => CellValue::Number(n, format_cell_number(n, CellNumberFormat::General)),
        FormulaValue::Text(t) => CellValue::Text(t),
        FormulaValue::Nothing => CellValue::Empty,
    };
    if let Some(done) = env.results.get(&key) {
        // WP gives a cell that refers to a cell with an error an error of its own.
        return done.clone().map(of_formula).map_err(|e| match e.as_str() {
            NOT_CALCULATED => e,
            _ => "#VALUE!".into(),
        });
    }
    env.cells_read += 1;
    if env.cells_read > MAX_CELLS_READ {
        return Err(NOT_CALCULATED.into());
    }
    if env.visiting.contains(&key) {
        return Err("#CYCLE!".into());
    }
    if let Some(formula) = env.tables[ti].formulas[r][c].clone() {
        if env.visiting.len() >= MAX_DEPTH {
            return Err(TOO_DEEP.into());
        }
        env.visiting.insert(key);
        let saved = (env.cur_table, env.cur_row, env.cur_col);
        env.cur_table = Some(ti);
        env.cur_row = r;
        env.cur_col = c;
        let res = eval_formula_value(&formula, env);
        env.cur_table = saved.0;
        env.cur_row = saved.1;
        env.cur_col = saved.2;
        env.visiting.remove(&key);
        env.remember(key, &res);
        let v = res?;
        env.tables[ti].values[r][c] = if let FormulaValue::Number(n) = v { Some(n) } else { None };
        return Ok(of_formula(v));
    }
    let table = &env.tables[ti];
    let text = table.texts.get(r).and_then(|row| row.get(c)).cloned().unwrap_or_default();
    Ok(match table.values[r][c] {
        Some(n) => CellValue::Number(n, if text.is_empty() { format_cell_number(n, CellNumberFormat::General) } else { text }),
        None if text.trim().is_empty() => CellValue::Empty,
        None => CellValue::Text(text),
    })
}

pub(crate) fn variance(args: &[f64], less: f64) -> Result<f64, String> {
    let n = args.len() as f64;
    if n <= less {
        return Err("#DIV/0!".into());
    }
    let mean = args.iter().sum::<f64>() / n;
    Ok(args.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (n - less))
}

/// WP's loan functions: `PMT(Rate, PV, Periods, FV)`, `PV(Rate, Payment, Periods, FV)` and
/// `FV(Rate, PV, Payment, Periods)`, each with an optional type (1 = payment at the start).
/// Without a type WP gives the size of the amount; with one, also 0, the opposite sign.
pub(crate) fn loan_value(name: &str, args: &[f64]) -> Result<f64, String> {
    let (rate, a, b, c, kind) = match *args {
        [rate, a, b, c] => (rate, a, b, c, None),
        [rate, a, b, c, kind] => (rate, a, b, c, Some(kind)),
        _ => return Err("#ERR!".into()),
    };
    let periods = if name == "FV" { c } else { b };
    let growth = portable_math::pow(1.0 + rate, periods);
    let at_start = if kind.is_some_and(|k| k != 0.0) { 1.0 + rate } else { 1.0 };
    // Value at the end of all payments of 1.
    let series = at_start * if rate == 0.0 { periods } else { (growth - 1.0) / rate };
    if growth == 0.0 || series == 0.0 && name != "FV" {
        return Err("#DIV/0!".into());
    }
    let v = match name {
        "PMT" => (a * growth + c) / series,
        "PV" => (a * series + c) / growth,
        _ => a * growth + b * series,
    };
    Ok(if kind.is_some() { -v } else { v.abs() })
}

/// `TABLE A` is written `TABLE_A` in formulas.
fn same_table_name(name: &str, in_formula: &str) -> bool {
    let plain = |s: &str| s.replace(' ', "_").to_uppercase();
    plain(name) == plain(in_formula)
}

pub(crate) fn resolve_ref(raw: &str, env: &FormulaEnv<'_>) -> Result<(usize, usize, usize), String> {
    if let Some((tname, cell)) = raw.split_once('.') {
        let ti = env
            .tables
            .iter()
            .position(|t| same_table_name(&t.name, tname))
            // `Table2` is the second table, whatever its name is.
            .or_else(|| {
                let n: usize = tname.to_ascii_uppercase().strip_prefix("TABLE")?.parse().ok()?;
                n.checked_sub(1).filter(|&i| i < env.tables.len())
            })
            .ok_or_else(|| "#REF!".to_string())?;
        let (r, c) = CalcTable::parse_cell_ref(cell).ok_or_else(|| "#REF!".to_string())?;
        return Ok((ti, r, c));
    }
    if let Some((r, c)) = CalcTable::parse_cell_ref(raw) {
        let ti = env.cur_table.ok_or_else(|| "#REF!".to_string())?;
        return Ok((ti, r, c));
    }
    if floating_name(env, raw).is_some() {
        return Ok((usize::MAX, 0, 0));
    }
    Err("#REF!".into())
}

/// The floating cell that a formula calls `name`, by the name it has in the document.
pub(crate) fn floating_name(env: &FormulaEnv<'_>, name: &str) -> Option<String> {
    if env.floating.contains_key(name) {
        return Some(name.to_string());
    }
    env.floating.keys().find(|k| same_table_name(k, name)).cloned()
}

/// Shift cell references in `formula` when a row or column is inserted/deleted.
pub fn shift_formula_refs(formula: &str, is_row: bool, at_idx: usize, delta: isize) -> String {
    let mut out = String::with_capacity(formula.len() + 8);
    let chars: Vec<char> = formula.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i].is_ascii_alphabetic() || chars[i] == '$' {
            let st = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '$') {
                i += 1;
            }
            let word: String = chars[st..i].iter().collect();
            if chars.get(i) != Some(&'(') {
                if let Some((r, c)) = CalcTable::parse_cell_ref(&word) {
                    let abs_col = word.starts_with('$');
                    let abs_row = word[1..].contains('$');
                    let mut nr = r;
                    let mut nc = c;
                    if is_row && !abs_row && r >= at_idx {
                        nr = (r as isize + delta).max(0) as usize;
                    } else if !is_row && !abs_col && c >= at_idx {
                        nc = (c as isize + delta).max(0) as usize;
                    }
                    let mut rep = String::new();
                    if abs_col { rep.push('$'); }
                    rep.push_str(&CalcTable::col_label(nc));
                    if abs_row { rep.push('$'); }
                    rep.push_str(&(nr + 1).to_string());
                    out.push_str(&rep);
                    continue;
                }
            }
            out.push_str(&word);
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_formatting_financial_and_cycle_detection() {
        let mut tables = vec![CalcTable {
            name: "Table1".into(),
            rows: 4,
            cols: 2,
            values: vec![
                vec![Some(10.0), Some(20.0)],
                vec![Some(30.0), None],
                vec![None, None],
                vec![None, None],
            ],
            formulas: vec![
                vec![None, None],
                vec![None, Some("=A1+A2".into())],
                vec![Some("SUM(A1:A2)".into()), Some("AVE(A1:A2)".into())],
                vec![Some("IF(A3>30, 1, 0)".into()), Some("=PMT(0.05/12, 1000, 12, 0)".into())],
            ],
            texts: Vec::new(),
        }];
        let floating = BTreeMap::new();
        let clock = FormulaClock::default();
        let mut env = FormulaEnv {
            clock: &clock,
            tables: &mut tables,
            floating: &floating,
            cur_table: Some(0),
            cur_row: 2,
            cur_col: 0,
            visiting: BTreeSet::new(),
            results: BTreeMap::new(),
            cells_read: 0,
        };
        assert_eq!(eval_formula("SUM(A1:A2)", &mut env).unwrap(), 40.0);
        assert_eq!(eval_formula("AVE(A1:A2)", &mut env).unwrap(), 20.0);
        assert_eq!(eval_formula("IF(A3>30, 1, 0)", &mut env).unwrap(), 1.0);
        let pmt = eval_formula("PMT(0.05/12, 1000, 12, 0)", &mut env).unwrap();
        assert!((pmt - 85.6075).abs() < 0.01, "pmt={pmt}");
        assert_eq!(format_cell_number(pmt, CellNumberFormat::Currency(2)), "$85.61");
        assert_eq!(format_cell_number(-1234.5, CellNumberFormat::Accounting(2)), "($1,234.50)");
        assert_eq!(format_cell_number(0.125, CellNumberFormat::Percent(1)), "12.5%");

        // Cycle detection.
        env.tables[0].formulas[0][0] = Some("=B1".into());
        env.tables[0].formulas[0][1] = Some("=A1".into());
        assert_eq!(eval_table_cell(0, 0, 0, &mut env), Err("#CYCLE!".into()));
    }
}
