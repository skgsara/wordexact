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
const TOO_DEEP: &str = "#DEPTH";

/// Text of `val` the way WP 8.1 shows it, bit-identical across systems. Dates and text have no
/// number form here and are shown as general numbers.
pub fn format_cell_number(val: f64, fmt: CellNumberFormat) -> String {
    if !val.is_finite() {
        return "??".into();
    }
    match fmt {
        CellNumberFormat::General | CellNumberFormat::Date(_) | CellNumberFormat::Text => {
            if val.abs() < 1e15 && val == val.trunc() {
                return format!("{}", val as i64);
            }
            // Twelve significant digits.
            let short: f64 = format!("{val:.11e}").parse().unwrap_or(val);
            format!("{short}")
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

/// Evaluation environment holding all tables and named floating cells.
pub struct FormulaEnv<'a> {
    pub tables: &'a mut [CalcTable],
    pub floating: &'a BTreeMap<String, (Option<String>, Option<f64>)>,
    pub cur_table: Option<usize>,
    pub cur_row: usize,
    pub cur_col: usize,
    pub visiting: BTreeSet<(usize, usize, usize)>,
    /// Results of the formulas calculated so far.
    pub results: BTreeMap<(usize, usize, usize), Result<f64, String>>,
    /// Cells read; bounds the work a damaged file can cause.
    pub cells_read: usize,
}

/// Most cells one calculation reads, and most cells or parentheses it follows into each other.
const MAX_CELLS_READ: usize = 20_000_000;
const MAX_DEPTH: usize = 100;

impl FormulaEnv<'_> {
    pub(crate) fn remember(&mut self, key: (usize, usize, usize), res: &Result<f64, String>) {
        // A cycle has to be reported by every cell in it.
        if !matches!(res, Err(e) if e == TOO_DEEP || e == "#CYCLE!") {
            self.results.insert(key, res.clone());
        }
    }
}

/// `true` when another pass, with more cells calculated, can still give a result.
pub(crate) fn needs_another_pass(res: &Result<f64, String>) -> bool {
    matches!(res, Err(e) if e == TOO_DEEP)
}

/// Evaluate a formula string against `env`. Returns `Ok(number)` or an Excel/WP error code string.
pub fn eval_formula(formula: &str, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
    // `Table A.A1` as WP's users write it is `TABLE_A.A1` here.
    let formula = crate::native_formula::join_names(formula);
    let trimmed = formula.trim();
    if trimmed.is_empty() {
        return Err("#ERR!".into());
    }
    // WP column shortcuts: "+", "=", "*"
    match trimmed {
        "+" => return eval_wp_subtotal(env, false),
        "=" => return eval_wp_subtotal(env, true),
        "*" => return eval_wp_grandtotal(env),
        _ => {}
    }
    let expr = trimmed.strip_prefix('=').unwrap_or(trimmed).trim();
    let toks = tokenize_formula(expr)?;
    let mut parser = FormulaParser { toks, pos: 0, depth: 0 };
    let val = parser.parse_cmp(env)?;
    if parser.pos < parser.toks.len() {
        return Err("#ERR!".into());
    }
    if !val.is_finite() {
        return Err("#DIV/0!".into());
    }
    Ok(val)
}

fn eval_wp_subtotal(env: &mut FormulaEnv<'_>, is_total: bool) -> Result<f64, String> {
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

fn eval_wp_grandtotal(env: &mut FormulaEnv<'_>) -> Result<f64, String> {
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
    Ok(eval_cell_if_filled(ti, r, c, env)?.unwrap_or(0.0))
}

/// The number in a cell, or `None` for a cell that is empty or holds text.
fn eval_cell_if_filled(ti: usize, r: usize, c: usize, env: &mut FormulaEnv<'_>) -> Result<Option<f64>, String> {
    if ti >= env.tables.len() || r >= env.tables[ti].rows || c >= env.tables[ti].cols {
        return Err("#REF!".into());
    }
    let key = (ti, r, c);
    if let Some(done) = env.results.get(&key) {
        // WP gives a cell that refers to a cell with an error an error of its own.
        return done.clone().map(Some).map_err(|e| match e.as_str() {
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
        let res = eval_formula(&formula, env);
        env.cur_table = saved.0;
        env.cur_row = saved.1;
        env.cur_col = saved.2;
        env.visiting.remove(&key);
        env.remember(key, &res);
        let v = res?;
        env.tables[ti].values[r][c] = Some(v);
        Ok(Some(v))
    } else {
        Ok(env.tables[ti].values[r][c])
    }
}

#[derive(Debug, Clone, PartialEq)]
enum FTok {
    Num(f64),
    Ident(String),
    Op(String),
    LParen,
    RParen,
    Comma,
    Colon,
    Percent,
}

fn tokenize_formula(src: &str) -> Result<Vec<FTok>, String> {
    let mut out = Vec::new();
    // `[A]1`, `A[1]` and `[A1]` mark absolute references; the value is the same.
    let chars: Vec<char> = src.chars().filter(|c| !matches!(c, '[' | ']')).collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            return Err(NOT_CALCULATED.into());
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit()) {
            let st = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                if chars[i] == '.' && i + 1 < chars.len() && chars[i + 1] == '.' {
                    break; // WP range operator `..`
                }
                i += 1;
            }
            let num: f64 = chars[st..i]
                .iter()
                .collect::<String>()
                .parse()
                .map_err(|_| "#ERR!".to_string())?;
            out.push(FTok::Num(num));
            continue;
        }
        if c.is_ascii_alphabetic() || c == '$' || c == '_' {
            let st = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric()
                    || chars[i] == '$'
                    || chars[i] == '_'
                    || (chars[i] == '.'
                        && i + 1 < chars.len()
                        && chars[i + 1] != '.'))
            {
                i += 1;
            }
            out.push(FTok::Ident(chars[st..i].iter().collect()));
            continue;
        }
        if c == '.' && i + 1 < chars.len() && chars[i + 1] == '.' {
            out.push(FTok::Colon);
            i += 2;
            continue;
        }
        match c {
            '(' => { out.push(FTok::LParen); i += 1; }
            ')' => { out.push(FTok::RParen); i += 1; }
            ',' | ';' => { out.push(FTok::Comma); i += 1; }
            '&' | '|' | '!' if chars.get(i + 1) != Some(&'=') => {
                out.push(FTok::Op(c.to_string()));
                i += 1;
            }
            ':' => { out.push(FTok::Colon); i += 1; }
            '%' => { out.push(FTok::Percent); i += 1; }
            '+' | '-' | '*' | '/' | '^' => { out.push(FTok::Op(c.to_string())); i += 1; }
            '=' => { out.push(FTok::Op("=".into())); i += 1; }
            '<' => {
                if i + 1 < chars.len() && (chars[i + 1] == '=' || chars[i + 1] == '>') {
                    out.push(FTok::Op(chars[i..i + 2].iter().collect()));
                    i += 2;
                } else {
                    out.push(FTok::Op("<".into()));
                    i += 1;
                }
            }
            '>' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    out.push(FTok::Op(">=".into()));
                    i += 2;
                } else {
                    out.push(FTok::Op(">".into()));
                    i += 1;
                }
            }
            '!' if i + 1 < chars.len() && chars[i + 1] == '=' => {
                out.push(FTok::Op("!=".into()));
                i += 2;
            }
            _ => return Err("#ERR!".into()),
        }
    }
    Ok(out)
}

struct FormulaParser {
    toks: Vec<FTok>,
    pos: usize,
    depth: usize,
}

impl FormulaParser {
    fn peek(&self) -> Option<&FTok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<FTok> {
        if self.pos < self.toks.len() {
            let t = self.toks[self.pos].clone();
            self.pos += 1;
            Some(t)
        } else {
            None
        }
    }

    fn parse_cmp(&mut self, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
        if self.depth >= MAX_DEPTH {
            return Err("#ERR!".into());
        }
        self.depth += 1;
        let mut lhs = self.parse_relation(env)?;
        while let Some(FTok::Op(op)) = self.peek().cloned() {
            if op != "&" && op != "|" {
                break;
            }
            self.next();
            let rhs = self.parse_relation(env)?;
            let both = if op == "&" { lhs != 0.0 && rhs != 0.0 } else { lhs != 0.0 || rhs != 0.0 };
            lhs = f64::from(u8::from(both));
        }
        self.depth -= 1;
        Ok(lhs)
    }

    fn parse_relation(&mut self, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
        let mut lhs = self.parse_add(env)?;
        while let Some(FTok::Op(op)) = self.peek().cloned() {
            if matches!(op.as_str(), "=" | "<>" | "!=" | "<" | "<=" | ">" | ">=") {
                self.next();
                let rhs = self.parse_add(env)?;
                let b = match op.as_str() {
                    "=" => (lhs - rhs).abs() < 1e-12,
                    "<>" | "!=" => (lhs - rhs).abs() >= 1e-12,
                    "<" => lhs < rhs,
                    "<=" => lhs <= rhs,
                    ">" => lhs > rhs,
                    ">=" => lhs >= rhs,
                    _ => false,
                };
                lhs = if b { 1.0 } else { 0.0 };
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_add(&mut self, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
        let mut lhs = self.parse_mul(env)?;
        while let Some(FTok::Op(op)) = self.peek().cloned() {
            if op == "+" || op == "-" {
                self.next();
                let rhs = self.parse_mul(env)?;
                lhs = if op == "+" { lhs + rhs } else { lhs - rhs };
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
        let mut lhs = self.parse_pow(env)?;
        loop {
            let op = match self.peek() {
                Some(FTok::Op(op)) => op.clone(),
                // A `%` that parse_unary left stands between two values: remainder.
                Some(FTok::Percent) => {
                    self.next();
                    let rhs = self.parse_pow(env)?;
                    if rhs == 0.0 {
                        return Err("#DIV/0!".into());
                    }
                    lhs %= rhs;
                    continue;
                }
                _ => break,
            };
            if op == "*" || op == "/" {
                self.next();
                let rhs = self.parse_pow(env)?;
                if op == "/" {
                    if rhs.abs() == 0.0 {
                        return Err("#DIV/0!".into());
                    }
                    lhs /= rhs;
                } else {
                    lhs *= rhs;
                }
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_pow(&mut self, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
        let base = self.parse_unary(env)?;
        if matches!(self.peek(), Some(FTok::Op(op)) if op == "^") {
            self.next();
            let exp = self.parse_pow(env)?;
            Ok(portable_math::pow(base, exp))
        } else {
            Ok(base)
        }
    }

    fn parse_unary(&mut self, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
        if let Some(FTok::Op(op)) = self.peek().cloned() {
            if matches!(op.as_str(), "-" | "+" | "!") {
                if self.depth >= MAX_DEPTH {
                    return Err("#ERR!".into());
                }
                self.next();
                self.depth += 1;
                let v = self.parse_unary(env)?;
                self.depth -= 1;
                return Ok(match op.as_str() {
                    "-" => -v,
                    "+" => v,
                    _ => f64::from(u8::from(v == 0.0)),
                });
            }
        }
        let mut val = self.parse_primary(env)?;
        let before_value = |t: Option<&FTok>| matches!(t, Some(FTok::Num(_) | FTok::Ident(_) | FTok::LParen));
        while matches!(self.peek(), Some(FTok::Percent)) && !before_value(self.toks.get(self.pos + 1)) {
            self.next();
            val /= 100.0;
        }
        Ok(val)
    }

    fn parse_primary(&mut self, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
        match self.next() {
            Some(FTok::Num(n)) => Ok(n),
            Some(FTok::LParen) => {
                let v = self.parse_cmp(env)?;
                if !matches!(self.next(), Some(FTok::RParen)) {
                    return Err("#ERR!".into());
                }
                Ok(v)
            }
            Some(FTok::Ident(name)) => {
                if matches!(self.peek(), Some(FTok::LParen)) {
                    self.next(); // consume '('
                    self.eval_func(&name.to_ascii_uppercase(), env)
                } else {
                    let (ti, r, c) = resolve_ref(&name, env)?;
                    if ti == usize::MAX {
                        // Floating cell reference; `FLOATING_CELL_A` is the cell `FLOATING CELL A`.
                        let name = floating_name(env, &name).unwrap_or(name);
                        if let Some((Some(f), _)) = env.floating.get(&name) {
                            // A floating cell can refer to itself.
                            let key = (usize::MAX, env.visiting.len(), 0);
                            if env.visiting.len() >= MAX_DEPTH {
                                return Err("#CYCLE!".into());
                            }
                            env.visiting.insert(key);
                            let res = eval_formula(f, env);
                            env.visiting.remove(&key);
                            return res;
                        }
                        if let Some((_, Some(v))) = env.floating.get(&name) {
                            return Ok(*v);
                        }
                        return Err("#REF!".into());
                    }
                    eval_table_cell(ti, r, c, env)
                }
            }
            _ => Err("#ERR!".into()),
        }
    }

    fn read_arg_values(&mut self, env: &mut FormulaEnv<'_>) -> Result<Vec<f64>, String> {
        let mut vals = Vec::new();
        if matches!(self.peek(), Some(FTok::RParen)) {
            self.next();
            return Ok(vals);
        }
        loop {
            // Check for range `Ref1 : Ref2`
            if let Some(FTok::Ident(a)) = self.peek().cloned() {
                if matches!(self.toks.get(self.pos + 1), Some(FTok::Colon)) {
                    if let Some(FTok::Ident(b)) = self.toks.get(self.pos + 2).cloned() {
                        self.pos += 3;
                        let (ti1, r1, c1) = resolve_ref(&a, env)?;
                        let (_, r2, c2) = resolve_ref(&b, env)?;
                        if ti1 == usize::MAX {
                            return Err("#REF!".into());
                        }
                        for r in r1.min(r2)..=r1.max(r2) {
                            for c in c1.min(c2)..=c1.max(c2) {
                                vals.extend(eval_cell_if_filled(ti1, r, c, env)?);
                            }
                        }
                        if matches!(self.peek(), Some(FTok::Comma)) {
                            self.next();
                            continue;
                        }
                        if matches!(self.next(), Some(FTok::RParen)) {
                            return Ok(vals);
                        }
                        return Err("#ERR!".into());
                    }
                }
            }
            vals.push(self.parse_cmp(env)?);
            match self.next() {
                Some(FTok::Comma) => continue,
                Some(FTok::RParen) => break,
                _ => return Err("#ERR!".into()),
            }
        }
        Ok(vals)
    }

    fn eval_func(&mut self, name: &str, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
        if matches!(name, "ISVALUE" | "ISERR") {
            return self.eval_test(name, env);
        }
        let args = self.read_arg_values(env)?;
        match name {
            "SUM" => Ok(args.iter().sum()),
            "AVE" | "AVG" | "AVERAGE" => {
                if args.is_empty() { Err("#DIV/0!".into()) } else { Ok(args.iter().sum::<f64>() / args.len() as f64) }
            }
            "MIN" => args.iter().copied().reduce(f64::min).ok_or_else(|| "#ERR!".into()),
            "MAX" => args.iter().copied().reduce(f64::max).ok_or_else(|| "#ERR!".into()),
            "COUNT" => Ok(args.len() as f64),
            "PRODUCT" => Ok(args.iter().product()),
            "MEDIAN" => {
                if args.is_empty() {
                    return Err("#ERR!".into());
                }
                let mut s = args;
                s.sort_by(|a, b| a.total_cmp(b));
                let m = s.len() / 2;
                Ok(if s.len() % 2 == 1 { s[m] } else { (s[m - 1] + s[m]) / 2.0 })
            }
            "STDEV" => {
                if args.len() < 2 {
                    return Err("#DIV/0!".into());
                }
                let mean = args.iter().sum::<f64>() / args.len() as f64;
                let var = args.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (args.len() as f64 - 1.0);
                Ok(var.sqrt())
            }
            "ABS" => Ok(args.first().copied().unwrap_or(0.0).abs()),
            "INT" => Ok(args.first().copied().unwrap_or(0.0).trunc()),
            "TRUNC" => Ok(args.first().copied().unwrap_or(0.0).trunc()),
            "ROUND" => {
                let v = args.first().copied().unwrap_or(0.0);
                let d = args.get(1).copied().unwrap_or(0.0).clamp(-6.0, 10.0);
                let p = portable_math::pow(10.0, d);
                Ok((v * p).round() / p)
            }
            "MOD" => {
                let a = args.first().copied().unwrap_or(0.0);
                let b = args.get(1).copied().unwrap_or(0.0);
                if b == 0.0 { Err("#DIV/0!".into()) } else { Ok(a % b) }
            }
            "SQRT" => {
                let v = args.first().copied().unwrap_or(0.0);
                if v < 0.0 { Err("#ERR!".into()) } else { Ok(v.sqrt()) }
            }
            "POWER" => {
                let a = args.first().copied().unwrap_or(0.0);
                let b = args.get(1).copied().unwrap_or(1.0);
                Ok(portable_math::pow(a, b))
            }
            "SIGN" => {
                let v = args.first().copied().unwrap_or(0.0);
                Ok(if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { 0.0 })
            }
            "PI" => Ok(std::f64::consts::PI),
            "IF" => {
                let cond = args.first().copied().unwrap_or(0.0);
                Ok(if cond != 0.0 {
                    args.get(1).copied().unwrap_or(0.0)
                } else {
                    args.get(2).copied().unwrap_or(0.0)
                })
            }
            "AND" => Ok(if args.iter().all(|&v| v != 0.0) { 1.0 } else { 0.0 }),
            "OR" => Ok(if args.iter().any(|&v| v != 0.0) { 1.0 } else { 0.0 }),
            "NOT" => Ok(if args.first().copied().unwrap_or(0.0) == 0.0 { 1.0 } else { 0.0 }),
            "PMT" | "PV" | "FV" => loan_value(name, &args),
            "NPV" => {
                // NPV(cash flows, rate)
                let Some((rate, flows)) = args.split_last() else {
                    return Err("#ERR!".into());
                };
                let mut factor = 1.0;
                Ok(flows.iter().fold(0.0, |sum, flow| {
                    factor /= 1.0 + rate;
                    sum + flow * factor
                }))
            }
            "MINUS" => Ok(-args.first().copied().unwrap_or(0.0)),
            "SUBTRACT" | "QUOTIENT" => {
                let Some((first, rest)) = args.split_first() else {
                    return Err("#ERR!".into());
                };
                if name == "SUBTRACT" {
                    return Ok(first - rest.iter().sum::<f64>());
                }
                if rest.contains(&0.0) {
                    return Err("#DIV/0!".into());
                }
                Ok(rest.iter().fold(*first, |q, v| q / v))
            }
            "VAR" => variance(&args, 1.0),
            "VARP" => variance(&args, 0.0),
            "STDEVP" => variance(&args, 0.0).map(f64::sqrt),
            "FACT" => {
                let n = args.first().copied().unwrap_or(0.0).trunc();
                if !(0.0..=170.0).contains(&n) {
                    return Err("#ERR!".into());
                }
                Ok((1..=n as u32).map(f64::from).product())
            }
            "TRUE" => Ok(1.0),
            "FALSE" => Ok(0.0),
            "ROW" => Ok(env.cur_row as f64 + 1.0),
            "COL" => Ok(env.cur_col as f64 + 1.0),
            "EXP" => Ok(portable_math::exp(args.first().copied().unwrap_or(0.0))),
            "LN" | "LOG" => {
                let v = args.first().copied().unwrap_or(0.0);
                if v <= 0.0 {
                    return Err("#ERR!".into());
                }
                Ok(match (name, args.get(1)) {
                    ("LN", _) => portable_math::ln(v),
                    (_, Some(&base)) => portable_math::log(v, base),
                    _ => portable_math::log(v, 10.0),
                })
            }
            "SIN" => Ok(portable_math::sin(args.first().copied().unwrap_or(0.0))),
            "COS" => Ok(portable_math::cos(args.first().copied().unwrap_or(0.0))),
            "TAN" => Ok(portable_math::tan(args.first().copied().unwrap_or(0.0))),
            "ATAN" => Ok(portable_math::atan(args.first().copied().unwrap_or(0.0))),
            "RADIANS" => Ok(args.first().copied().unwrap_or(0.0).to_radians()),
            "DEGREES" => Ok(args.first().copied().unwrap_or(0.0).to_degrees()),
            "SLN" => match args[..] {
                [cost, salvage, life, ..] if life != 0.0 => Ok((cost - salvage) / life),
                _ => Err("#DIV/0!".into()),
            },
            "SYD" => match args[..] {
                [cost, salvage, life, period, ..] if life > 0.0 => {
                    Ok((cost - salvage) * (life - period + 1.0) * 2.0 / (life * (life + 1.0)))
                }
                _ => Err("#DIV/0!".into()),
            },
            "CHOOSE" => {
                let n = args.first().copied().unwrap_or(0.0);
                let chosen = (n >= 1.0).then(|| args.get(n as usize)).flatten();
                chosen.copied().ok_or_else(|| "#ERR!".into())
            }
            "NA" => Err("#N/A".into()),
            "SUBTOTAL" => eval_wp_subtotal(env, false),
            "TOTAL" => eval_wp_subtotal(env, true),
            "GRANDTOTAL" => eval_wp_grandtotal(env),
            _ if crate::native_formula::is_function(name) => Err(NOT_CALCULATED.into()),
            _ => Err("#ERR!".into()),
        }
    }

    /// `ISVALUE(list)`: do all cells hold a number? `ISERR(cell)`: does it hold an error?
    fn eval_test(&mut self, name: &str, env: &mut FormulaEnv<'_>) -> Result<f64, String> {
        let is_error = name == "ISERR";
        let mut all = true;
        loop {
            let cell = match self.next() {
                Some(FTok::Ident(a)) => {
                    let (ti, r, c) = resolve_ref(&a, env)?;
                    if ti == usize::MAX {
                        return Err(NOT_CALCULATED.into());
                    }
                    eval_cell_if_filled(ti, r, c, env)
                }
                _ => return Err(NOT_CALCULATED.into()),
            };
            all &= match cell {
                Err(e) if e == TOO_DEEP || e == NOT_CALCULATED => return Err(e),
                Err(_) => is_error,
                Ok(v) => !is_error && v.is_some(),
            };
            match self.next() {
                Some(FTok::Comma) => continue,
                Some(FTok::RParen) => return Ok(f64::from(u8::from(all))),
                _ => return Err(NOT_CALCULATED.into()),
            }
        }
    }
}

fn variance(args: &[f64], less: f64) -> Result<f64, String> {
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
fn loan_value(name: &str, args: &[f64]) -> Result<f64, String> {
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
    if series == 0.0 || growth == 0.0 {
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

fn resolve_ref(raw: &str, env: &FormulaEnv<'_>) -> Result<(usize, usize, usize), String> {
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
fn floating_name(env: &FormulaEnv<'_>, name: &str) -> Option<String> {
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
        }];
        let floating = BTreeMap::new();
        let mut env = FormulaEnv {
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
