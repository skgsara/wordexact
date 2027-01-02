//! Calculates the formulas of tables and floating cells: operators and all functions of WP 8.1, with
//! its own rules for text, empty cells and errors. Every rule was read from cells that live WP
//! calculated (docs/re/25-native-tables.md, "Functions").

use crate::dates::DateTime;
use crate::portable_math as math;
use crate::table_formula::*;
use crate::table_formula::{eval_cell, eval_wp_grandtotal, eval_wp_subtotal, floating_name, loan_value, resolve_ref, variance, CellValue, MAX_DEPTH, NOT_CALCULATED, TOO_DEEP};

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Text(String),
    Ident(String),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
    Colon,
    Percent,
}

fn tokenize(src: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let next = chars.get(i + 1).copied();
        // `[A]1`, `A[1]` and `[A1]` mark absolute references; the value is the same.
        if c.is_whitespace() || matches!(c, '[' | ']') {
            i += 1;
        } else if c == '"' {
            let len = chars[i + 1..].iter().position(|&c| c == '"').ok_or(NOT_CALCULATED)?;
            out.push(Tok::Text(chars[i + 1..i + 1 + len].iter().collect()));
            i += len + 2;
        } else if c.is_ascii_digit() || (c == '.' && next.is_some_and(|n| n.is_ascii_digit())) {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || (chars[i] == '.' && chars.get(i + 1) != Some(&'.'))) {
                i += 1;
            }
            out.push(Tok::Num(chars[start..i].iter().collect::<String>().parse().map_err(|_| "#ERR!")?));
        } else if c.is_ascii_alphabetic() || matches!(c, '$' | '_') {
            let mut word = String::new();
            while let Some(&c) = chars.get(i) {
                let more = c.is_ascii_alphanumeric()
                    || matches!(c, '$' | '_')
                    || (c == '.' && chars.get(i + 1).is_some_and(|n| *n != '.'));
                if more {
                    word.push(c);
                } else if !matches!(c, '[' | ']') {
                    break;
                }
                i += 1;
            }
            out.push(Tok::Ident(word));
        } else {
            let (tok, len) = match (c, next) {
                ('.', Some('.')) => (Tok::Colon, 2),
                ('<', Some('=')) => (Tok::Op("<="), 2),
                ('<', Some('>')) | ('!', Some('=')) => (Tok::Op("<>"), 2),
                ('>', Some('=')) => (Tok::Op(">="), 2),
                ('^', Some('^')) => (Tok::Op("^^"), 2),
                ('(', _) => (Tok::LParen, 1),
                (')', _) => (Tok::RParen, 1),
                (',' | ';', _) => (Tok::Comma, 1),
                (':', _) => (Tok::Colon, 1),
                ('%', _) => (Tok::Percent, 1),
                ('+', _) => (Tok::Op("+"), 1),
                ('-', _) => (Tok::Op("-"), 1),
                ('*', _) => (Tok::Op("*"), 1),
                ('/', _) => (Tok::Op("/"), 1),
                ('^', _) => (Tok::Op("^"), 1),
                ('=', _) => (Tok::Op("="), 1),
                ('<', _) => (Tok::Op("<"), 1),
                ('>', _) => (Tok::Op(">"), 1),
                ('&', _) => (Tok::Op("&"), 1),
                ('|', _) => (Tok::Op("|"), 1),
                ('!', _) => (Tok::Op("!"), 1),
                _ => return Err("#ERR!".into()),
            };
            out.push(tok);
            i += len;
        }
    }
    Ok(out)
}

/// A value while a formula is calculated. What stands in a cell is kept with its text, because a
/// number typed into a cell is a text for the functions of texts.
#[derive(Debug, Clone, PartialEq)]
enum Val {
    Num(f64),
    Text(String),
    Cell(CellValue),
    Nothing,
    /// A cell with an error. A list leaves it out, anything else has the error.
    Bad(String),
}

/// Cells of a table, row by row.
struct Block {
    rows: Vec<Vec<Result<CellValue, String>>>,
}

enum Arg {
    One(Val),
    Block(Block),
}

type Env<'a, 'b> = &'a mut FormulaEnv<'b>;

pub(crate) fn evaluate(expr: &str, env: Env) -> Result<FormulaValue, String> {
    let mut p = Parser { toks: tokenize(expr)?, pos: 0, depth: 0 };
    let value = p.logic(env)?;
    if p.pos < p.toks.len() {
        return Err("#ERR!".into());
    }
    Ok(match value {
        Val::Num(n) | Val::Cell(CellValue::Number(n, _)) if !n.is_finite() => return Err("#OVER!".into()),
        Val::Num(n) | Val::Cell(CellValue::Number(n, _)) => FormulaValue::Number(n),
        Val::Text(t) | Val::Cell(CellValue::Text(t)) => FormulaValue::Text(t),
        Val::Cell(CellValue::Empty) => FormulaValue::Number(0.0),
        Val::Nothing => FormulaValue::Nothing,
        Val::Bad(e) => return Err(e),
    })
}

/// The number of a value: a text in a cell counts as 0, one in the formula is an error.
fn num(v: &Val) -> Result<f64, String> {
    match v {
        Val::Num(n) | Val::Cell(CellValue::Number(n, _)) => Ok(*n),
        Val::Cell(_) => Ok(0.0),
        Val::Text(_) | Val::Nothing => Err("#NUMBER!".into()),
        Val::Bad(e) => Err(e.clone()),
    }
}

fn text(v: &Val) -> Result<String, String> {
    match v {
        Val::Text(t) | Val::Cell(CellValue::Text(t) | CellValue::Number(_, t)) => Ok(t.clone()),
        Val::Bad(e) => Err(e.clone()),
        _ => Err("#TEXT!".into()),
    }
}

fn truth(on: bool) -> Val {
    Val::Num(f64::from(u8::from(on)))
}

/// Order of two values of the same kind; texts without regard to capitals.
fn order(a: &Val, b: &Val) -> Result<std::cmp::Ordering, String> {
    let is_text = |v: &Val| matches!(v, Val::Text(_) | Val::Cell(CellValue::Text(_)));
    if is_text(a) || is_text(b) {
        return Ok(text(a)?.to_lowercase().cmp(&text(b)?.to_lowercase()));
    }
    let (a, b) = (num(a)?, num(b)?);
    Ok(if (a - b).abs() < 1e-12 { std::cmp::Ordering::Equal } else { a.total_cmp(&b) })
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += usize::from(t.is_some());
        t
    }

    /// The operator that stands here, if it is one of `of`; it is taken.
    fn op(&mut self, of: &[&'static str]) -> Option<&'static str> {
        match self.peek() {
            Some(Tok::Op(op)) if of.contains(op) => {
                let op = *op;
                self.pos += 1;
                Some(op)
            }
            _ => None,
        }
    }

    fn deeper<T>(&mut self, env: Env, f: impl FnOnce(&mut Self, Env) -> Result<T, String>) -> Result<T, String> {
        if self.depth >= MAX_DEPTH {
            return Err("#ERR!".into());
        }
        self.depth += 1;
        let out = f(self, env);
        self.depth -= 1;
        out
    }

    fn logic(&mut self, env: Env) -> Result<Val, String> {
        self.deeper(env, |p, env| {
            let mut left = p.relation(env)?;
            while let Some(op) = p.op(&["&", "|", "^^"]) {
                let right = p.relation(env)?;
                let (a, b) = (num(&left)? != 0.0, num(&right)? != 0.0);
                left = truth(match op {
                    "&" => a && b,
                    "|" => a || b,
                    _ => a != b,
                });
            }
            Ok(left)
        })
    }

    fn relation(&mut self, env: Env) -> Result<Val, String> {
        use std::cmp::Ordering::*;
        let mut left = self.sum(env)?;
        while let Some(op) = self.op(&["=", "<>", "<", "<=", ">", ">="]) {
            let right = self.sum(env)?;
            let order = order(&left, &right)?;
            left = truth(match op {
                "=" => order == Equal,
                "<>" => order != Equal,
                "<" => order == Less,
                "<=" => order != Greater,
                ">" => order == Greater,
                _ => order != Less,
            });
        }
        Ok(left)
    }

    fn sum(&mut self, env: Env) -> Result<Val, String> {
        let mut left = self.product(env)?;
        while let Some(op) = self.op(&["+", "-"]) {
            let right = num(&self.product(env)?)?;
            let l = num(&left)?;
            left = Val::Num(if op == "+" { l + right } else { l - right });
        }
        Ok(left)
    }

    fn product(&mut self, env: Env) -> Result<Val, String> {
        let mut left = self.power(env)?;
        loop {
            // A `%` that `unary` left stands between two values: remainder.
            let op = match self.peek() {
                Some(Tok::Percent) => {
                    self.pos += 1;
                    "%"
                }
                _ => match self.op(&["*", "/"]) {
                    Some(op) => op,
                    None => return Ok(left),
                },
            };
            let (a, b) = (num(&left)?, num(&self.power(env)?)?);
            if op != "*" && b == 0.0 {
                return Err("#DIV/0!".into());
            }
            left = Val::Num(match op {
                "*" => a * b,
                "/" => a / b,
                _ => a % b,
            });
        }
    }

    fn power(&mut self, env: Env) -> Result<Val, String> {
        let base = self.unary(env)?;
        if self.op(&["^"]).is_some() {
            let exponent = num(&self.deeper(env, |p, env| p.power(env))?)?;
            return Ok(Val::Num(power(num(&base)?, exponent)?));
        }
        Ok(base)
    }

    fn unary(&mut self, env: Env) -> Result<Val, String> {
        if let Some(op) = self.op(&["-", "+", "!"]) {
            let v = num(&self.deeper(env, |p, env| p.unary(env))?)?;
            return Ok(match op {
                "-" => Val::Num(-v),
                "+" => Val::Num(v),
                _ => truth(v == 0.0),
            });
        }
        let mut value = self.primary(env)?;
        let before_value = |t: Option<&Tok>| matches!(t, Some(Tok::Num(_) | Tok::Ident(_) | Tok::LParen));
        loop {
            match self.peek() {
                Some(Tok::Percent) if !before_value(self.toks.get(self.pos + 1)) => {
                    self.pos += 1;
                    value = Val::Num(num(&value)? / 100.0);
                }
                Some(Tok::Op("!")) => {
                    self.pos += 1;
                    value = Val::Num(factorial(num(&value)?)?);
                }
                _ => return Ok(value),
            }
        }
    }

    fn primary(&mut self, env: Env) -> Result<Val, String> {
        match self.next() {
            Some(Tok::Num(n)) => Ok(Val::Num(n)),
            Some(Tok::Text(t)) => Ok(Val::Text(t)),
            Some(Tok::LParen) => {
                let v = self.logic(env)?;
                if self.next() != Some(Tok::RParen) {
                    return Err("#ERR!".into());
                }
                Ok(v)
            }
            Some(Tok::Ident(name)) if self.peek() == Some(&Tok::LParen) => {
                self.pos += 1;
                self.function(&name.to_ascii_uppercase(), env)
            }
            Some(Tok::Ident(name)) => reference(&name, env),
            _ => Err("#ERR!".into()),
        }
    }

    /// The end of the argument that starts here: the token behind it, a comma or the closing bracket.
    fn argument_end(&self) -> Option<usize> {
        let mut depth = 0usize;
        for (i, t) in self.toks.iter().enumerate().skip(self.pos) {
            match t {
                Tok::LParen => depth += 1,
                Tok::RParen if depth == 0 => return Some(i),
                Tok::RParen => depth -= 1,
                Tok::Comma if depth == 0 => return Some(i),
                _ => {}
            }
        }
        None
    }

    fn argument(&mut self, env: Env) -> Result<Arg, String> {
        if let [Tok::Ident(a), Tok::Colon, Tok::Ident(b)] = self.toks.get(self.pos..self.pos + 3).unwrap_or_default() {
            let (table, r1, c1) = resolve_ref(a, env)?;
            let (_, r2, c2) = resolve_ref(b, env)?;
            self.pos += 3;
            if table == usize::MAX {
                return Err("#REF!".into());
            }
            return Ok(Arg::Block(block(table, r1.min(r2)..=r1.max(r2), c1.min(c2)..=c1.max(c2), env)?));
        }
        if let [Tok::Ident(f), Tok::LParen] = self.toks.get(self.pos..self.pos + 2).unwrap_or_default() {
            if f.eq_ignore_ascii_case("BLOCK") {
                self.pos += 2;
                let args = self.arguments(env)?;
                let at = |i: usize| -> Result<usize, String> {
                    let n = Args(&args).num(i)?;
                    if n < 1.0 { Err("#CELL!".into()) } else { Ok(n as usize - 1) }
                };
                let (c1, r1, c2, r2) = (at(0)?, at(1)?, at(2)?, at(3)?);
                let table = env.cur_table.ok_or("#REF!")?;
                return Ok(Arg::Block(block(table, r1.min(r2)..=r1.max(r2), c1.min(c2)..=c1.max(c2), env)?));
            }
        }
        if let [Tok::Ident(name), Tok::Comma | Tok::RParen] = self.toks.get(self.pos..self.pos + 2).unwrap_or_default() {
            let value = reference(name, env);
            self.pos += 1;
            return match value {
                Err(e) if !matches!(&e[..], TOO_DEEP | NOT_CALCULATED | "#CYCLE!") => Ok(Arg::One(Val::Bad(e))),
                value => value.map(Arg::One),
            };
        }
        Ok(Arg::One(self.logic(env)?))
    }

    /// All arguments up to the closing bracket, which is taken.
    fn arguments(&mut self, env: Env) -> Result<Vec<Arg>, String> {
        let mut out = Vec::new();
        if self.peek() == Some(&Tok::RParen) {
            self.pos += 1;
            return Ok(out);
        }
        loop {
            out.push(self.argument(env)?);
            match self.next() {
                Some(Tok::Comma) => {}
                Some(Tok::RParen) => return Ok(out),
                _ => return Err("#ERR!".into()),
            }
        }
    }

    fn function(&mut self, name: &str, env: Env) -> Result<Val, String> {
        match name {
            "IF" => return self.choice(env),
            "ISERR" | "ISERR2" => return self.holds_error(env),
            _ => {}
        }
        let args = self.arguments(env)?;
        let a = Args(&args);
        if let Some((least, most)) = argument_count(name) {
            if args.len() < least {
                return Err("#FEW!".into());
            }
            if args.len() > most {
                return Err("#MANY!".into());
            }
        }
        call(name, a, env)
    }

    /// `IF (Condition, Val1, Val2)`: the value that is not chosen is not calculated.
    fn choice(&mut self, env: Env) -> Result<Val, String> {
        let condition = num(&self.logic(env)?)? != 0.0;
        let mut value = None;
        for wanted in [condition, !condition] {
            match self.next() {
                Some(Tok::Comma) => {}
                Some(Tok::RParen) => return value.ok_or_else(|| "#FEW!".into()),
                _ => return Err("#ERR!".into()),
            }
            if matches!(self.peek(), Some(Tok::Comma | Tok::RParen)) {
                return Err("#ERR!".into());
            }
            if wanted {
                value = Some(self.logic(env)?);
            } else {
                self.pos = self.argument_end().ok_or("#ERR!")?;
            }
        }
        match self.next() {
            Some(Tok::RParen) => value.ok_or_else(|| "#FEW!".into()),
            Some(Tok::Comma) => Err("#MANY!".into()),
            _ => Err("#ERR!".into()),
        }
    }

    /// `ISERR (Cell)`. A cell with `NA()` holds no error.
    fn holds_error(&mut self, env: Env) -> Result<Val, String> {
        let end = self.argument_end().ok_or("#ERR!")?;
        let cell = match self.toks.get(self.pos..end) {
            Some([Tok::Ident(a)]) => resolve_ref(a, env)?,
            _ => {
                self.logic(env)?;
                return Err("#ARG!".into());
            }
        };
        self.pos = end + 1;
        if self.toks.get(end) != Some(&Tok::RParen) {
            return Err("#MANY!".into());
        }
        if cell.0 == usize::MAX {
            return Err(NOT_CALCULATED.into());
        }
        match eval_cell(cell.0, cell.1, cell.2, env) {
            Err(e) if e == TOO_DEEP || e == NOT_CALCULATED => Err(e),
            found => Ok(truth(found.is_err())),
        }
    }
}

fn reference(name: &str, env: Env) -> Result<Val, String> {
    let (table, r, c) = resolve_ref(name, env)?;
    if table != usize::MAX {
        return eval_cell(table, r, c, env).map(Val::Cell);
    }
    // Floating cell reference; `FLOATING_CELL_A` is the cell `FLOATING CELL A`.
    let name = floating_name(env, name).unwrap_or_else(|| name.to_string());
    match env.floating.get(&name) {
        Some((Some(formula), _)) => {
            // A floating cell can refer to itself.
            let key = (usize::MAX, env.visiting.len(), 0);
            if env.visiting.len() >= MAX_DEPTH {
                return Err("#CYCLE!".into());
            }
            env.visiting.insert(key);
            let res = eval_formula_value(formula, env);
            env.visiting.remove(&key);
            Ok(match res? {
                FormulaValue::Number(n) => Val::Num(n),
                FormulaValue::Text(t) => Val::Cell(CellValue::Text(t)),
                FormulaValue::Nothing => Val::Cell(CellValue::Empty),
            })
        }
        Some((_, Some(v))) => Ok(Val::Num(*v)),
        _ => Err("#REF!".into()),
    }
}

type Span = std::ops::RangeInclusive<usize>;

fn block(table: usize, rows: Span, cols: Span, env: Env) -> Result<Block, String> {
    let (most_rows, most_cols) = env.tables.get(table).map_or((0, 0), |t| (t.rows, t.cols));
    if *rows.end() >= most_rows || *cols.end() >= most_cols {
        return Err("#CELL!".into());
    }
    let mut out = Vec::new();
    for r in rows {
        let mut row = Vec::new();
        for c in cols.clone() {
            let cell = eval_cell(table, r, c, env);
            match &cell {
                Err(e) if matches!(&e[..], TOO_DEEP | NOT_CALCULATED | "#CYCLE!") => return Err(e.clone()),
                _ => row.push(cell),
            }
        }
        out.push(row);
    }
    Ok(Block { rows: out })
}

/// The arguments of a function.
#[derive(Clone, Copy)]
struct Args<'a>(&'a [Arg]);

impl Args<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn one(&self, i: usize) -> Result<&Val, String> {
        match self.0.get(i) {
            Some(Arg::One(v)) => Ok(v),
            Some(Arg::Block(_)) => Err("#NUMBER!".into()),
            None => Err("#FEW!".into()),
        }
    }

    fn num(&self, i: usize) -> Result<f64, String> {
        num(self.one(i)?)
    }

    fn num_or(&self, i: usize, usual: f64) -> Result<f64, String> {
        if i < self.len() { self.num(i) } else { Ok(usual) }
    }

    fn text(&self, i: usize) -> Result<String, String> {
        text(self.one(i)?)
    }

    fn block(&self, i: usize) -> Result<&Block, String> {
        match self.0.get(i) {
            Some(Arg::Block(b)) => Ok(b),
            Some(_) => Err("#NUMBER!".into()),
            None => Err("#FEW!".into()),
        }
    }

    /// Everything in a list. Cells with an error are left out, as live WP does.
    fn values(&self) -> impl Iterator<Item = Val> + '_ {
        self.0.iter().flat_map(|a| -> Vec<Val> {
            match a {
                Arg::One(Val::Bad(_)) => Vec::new(),
                Arg::One(v) => vec![v.clone()],
                Arg::Block(b) => b.rows.iter().flatten().filter_map(|c| c.clone().ok().map(Val::Cell)).collect(),
            }
        })
    }

    /// The numbers in a list; texts do not count.
    fn numbers(&self) -> Vec<f64> {
        self.values()
            .filter_map(|v| match v {
                Val::Num(n) | Val::Cell(CellValue::Number(n, _)) => Some(n),
                _ => None,
            })
            .collect()
    }
}

/// Fewest and most arguments of the functions that take a fixed number.
fn argument_count(name: &str) -> Option<(usize, usize)> {
    Some(match name {
        "TRUE" | "FALSE" | "NA" | "TIME" | "DATE" | "ROW" | "COL" | "PI" | "RANDOM" => (0, 0),
        "MINUS" | "ABS" | "INT" | "SIGN" | "NOT" | "FACT" | "LN" | "SQRT" | "EXP" | "SIN" | "COS" | "TAN" | "ASIN"
        | "ACOS" | "ATAN" | "LENGTH" | "VALUE" | "DATETEXT" | "DATEVALUE" | "CURRENCY" | "RADIANS" | "DEGREES" | "UPPER"
        | "LOWER" | "PROPER" | "CHAR" | "CODE" | "TRIM" | "TIMETEXT" | "TIMEVALUE" => (1, 1),
        "MONTH" | "DAY" | "YEAR" | "HOUR" | "MINUTE" | "SECOND" => (0, 1),
        "LOG" | "TEXT" | "CELL" => (1, 2),
        "POWER" | "MOD" | "ROUND" | "FIND" | "LEFT" | "RIGHT" | "REPEAT" | "ATAN2" => (2, 2),
        "MID" | "INDEX" | "SLN" | "MATCH2" | "LOOKUP2" => (3, 3),
        "LOOKUP" | "MATCH" => (2, 3),
        "REPLACE" | "DDB" | "SYD" => (4, 4),
        "TERM" | "PV" | "PMT" | "FV" => (4, 5),
        "RATE" => (3, 5),
        "HMS" => (0, 3),
        _ => return None,
    })
}

fn power(base: f64, exponent: f64) -> Result<f64, String> {
    let whole = exponent == exponent.trunc();
    if (base == 0.0 && exponent <= 0.0) || (base < 0.0 && !whole) {
        return Err("#NUM!".into());
    }
    Ok(math::pow(base, exponent))
}

fn factorial(n: f64) -> Result<f64, String> {
    match n.trunc() {
        n if n < 0.0 => Err("#NUM!".into()),
        n if n > 170.0 => Err("#OVER!".into()),
        n => Ok((1..=n as u32).map(f64::from).product()),
    }
}

/// Look for `value` among cells. `near`: the last one that is not greater, as long as they rise; a text and
/// a number are not compared and count as not greater. Otherwise the first that is equal.
fn find_cell<'a>(cells: impl Iterator<Item = &'a Result<CellValue, String>>, value: &Val, near: bool) -> Option<usize> {
    let mut found = None;
    for (i, cell) in cells.enumerate() {
        let Ok(cell) = cell else { continue };
        let order = order(&Val::Cell(cell.clone()), value);
        match order {
            Ok(std::cmp::Ordering::Equal) => return Some(i),
            Ok(std::cmp::Ordering::Greater) if near => break,
            _ if near => found = Some(i),
            _ => {}
        }
    }
    found
}

fn cell_of(block: &Block, row: usize, col: usize, error: &str) -> Result<Val, String> {
    match block.rows.get(row).and_then(|r| r.get(col)) {
        Some(cell) => cell.clone().map(Val::Cell),
        None => Err(error.into()),
    }
}

/// Numbers and dates written in a text.
fn value_of(text: &str) -> Result<f64, String> {
    let plain: String = text.chars().filter(|c| !matches!(c, '$' | ',')).collect();
    let known = !plain.is_empty() && plain.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'));
    plain.parse().ok().filter(|_| known).ok_or_else(|| "#NUM!".into())
}

/// Number of a day. The month 13 belongs to the next year, and the day 0 to the month before, as in WP.
fn day_number(month: f64, day: f64, year: f64) -> Result<f64, String> {
    let wrong = || "#DATE!".to_string();
    let (month, day, year) = (month.trunc(), day.trunc(), year.trunc());
    if !(1.0..=13.0).contains(&month) || !(0.0..=31.0).contains(&day) || !(0.0..=9999.0).contains(&year) {
        return Err(wrong());
    }
    let year = match year as i64 {
        y @ 0..=49 => 2000 + y,
        y @ 50..=199 => 1900 + y,
        y => y,
    };
    let (year, month) = if month > 12.0 { (year + 1, month as u8 - 12) } else { (year, month as u8) };
    let first = DateTime { year, month, day: 1, hour: 0, minute: 0, second: 0 }.day_number();
    let number = first + day as i64 - 1;
    if day > 0.0 && DateTime::from_day_number(number).month != month || number < 1 {
        return Err(wrong());
    }
    Ok(number as f64)
}

fn day_of_text(text: &str, this_year: i64) -> Result<f64, String> {
    let wrong = || "#DATE!".to_string();
    let words: Vec<&str> = text.split(|c: char| c.is_whitespace() || matches!(c, '/' | '-')).filter(|w| !w.is_empty()).collect();
    let number = |w: &str| w.parse::<u16>().ok().map(f64::from);
    let name = |w: &str| {
        let w = w.to_lowercase();
        (w.len() >= 3).then(|| crate::dates::MONTHS.iter().position(|m| m.to_lowercase().starts_with(&w))).flatten().map(|m| m as f64 + 1.0)
    };
    let this_year = this_year as f64;
    let (month, day, year) = match words[..] {
        [a, b] if text.contains(['/', '-']) => (number(a), number(b), Some(this_year)),
        [m, d] => (name(m), number(d), Some(this_year)),
        [a, b, c] if text.contains(['/', '-']) => match a.len() {
            4 => (number(b), number(c), number(a)),
            _ => (number(a), number(b), number(c)),
        },
        // `March 1, 2027` needs its comma; `1 March 2027` has none.
        [m, d, y] if d.ends_with(',') => (name(m), number(d.trim_end_matches(',')), number(y)),
        [d, m, y] => (name(m), number(d), number(y)),
        _ => return Err(wrong()),
    };
    match (month, day, year) {
        (Some(m), Some(d), Some(y)) => day_number(m, d, y),
        _ => Err(wrong()),
    }
}

fn time_of(hour: f64, minute: f64, second: f64) -> Result<f64, String> {
    let (h, m, s) = (hour.trunc(), minute.trunc(), second.trunc());
    if !(0.0..24.0).contains(&h) || !(0.0..60.0).contains(&m) || !(0.0..60.0).contains(&s) {
        return Err("#TIME!".into());
    }
    Ok((h * 3600.0 + m * 60.0 + s) / 86_400.0)
}

fn time_of_text(text: &str) -> Result<f64, String> {
    let wrong = || "#TIME!".to_string();
    let text = text.trim().to_lowercase();
    let (clock, half) = match (text.strip_suffix("am"), text.strip_suffix("pm")) {
        (Some(t), _) => (t.trim(), Some(0.0)),
        (_, Some(t)) => (t.trim(), Some(12.0)),
        _ => (&text[..], None),
    };
    let mut parts = clock.split(':').map(|p| p.parse::<u8>().map(f64::from));
    let mut part = || parts.next().transpose().map_err(|_| wrong());
    let (hour, minute, second) = (part()?, part()?, part()?);
    let hour = match (hour, half) {
        (Some(h), Some(half)) if (1.0..=12.0).contains(&h) => h % 12.0 + half,
        (Some(h), None) if minute.is_some() => h,
        _ => return Err(wrong()),
    };
    time_of(hour, minute.unwrap_or(0.0), second.unwrap_or(0.0))
}

/// Hour, minute and second of the part of a day in `n`.
fn clock_of(n: f64) -> (u8, u8, u8) {
    let seconds = ((n - n.floor()) * 86_400.0).round() as u32 % 86_400;
    ((seconds / 3600) as u8, (seconds / 60 % 60) as u8, (seconds % 60) as u8)
}

/// A root of `f` near `guess` by Newton's method, with the slope taken from two places.
fn root(guess: f64, f: impl Fn(f64) -> f64) -> Result<f64, String> {
    let mut x = guess;
    for _ in 0..100 {
        let step = x.abs().max(1.0) * 1e-7;
        let (here, slope) = (f(x), (f(x + step) - f(x - step)) / (2.0 * step));
        let next = x - here / slope;
        if !next.is_finite() {
            break;
        }
        if (next - x).abs() < 1e-13 * next.abs().max(1.0) {
            return Ok(next);
        }
        x = next;
    }
    Err("#CONV!".into())
}

/// `TERM (Rate, PV, Payment, FV, [Type])`: the number of payments.
fn periods(rate: f64, pv: f64, payment: f64, fv: f64, kind: Option<f64>) -> Result<f64, String> {
    let at_start = if kind.is_some_and(|k| k != 0.0) { 1.0 + rate } else { 1.0 };
    let count = |payment: f64| {
        if rate == 0.0 {
            return (pv - fv) / payment;
        }
        math::ln((payment - fv * rate) / (payment - pv * rate)) / math::ln(1.0 + rate)
    };
    let n = match kind {
        // With a type money received and paid have opposite signs.
        Some(_) if rate == 0.0 => -(pv + fv) / payment,
        Some(_) => {
            let payment = payment * at_start;
            math::ln((payment - fv * rate) / (payment + pv * rate)) / math::ln(1.0 + rate)
        }
        None => {
            let n = count(payment);
            if n >= 0.0 { n } else { count(-payment) }
        }
    };
    if n.is_finite() { Ok(n) } else { Err("#NUM!".into()) }
}

/// The part of the cost that is written off in one period, by twice the even rate.
fn declining_balance(cost: f64, salvage: f64, life: f64, period: f64) -> Result<f64, String> {
    if life <= 0.0 {
        return Err("#DIV/0!".into());
    }
    let (mut book, mut part) = (cost, 0.0);
    for _ in 0..period.clamp(0.0, 10_000.0) as u32 {
        part = (book * 2.0 / life).min((book - salvage).max(0.0));
        book -= part;
    }
    Ok(part)
}

fn proper(text: &str) -> String {
    let mut inside = false;
    text.chars()
        .flat_map(|c| {
            let out: Vec<char> = if inside { c.to_lowercase().collect() } else { c.to_uppercase().collect() };
            inside = c.is_alphabetic();
            out
        })
        .collect()
}

/// A number between 0 and 1, another one each time.
fn random(now: &DateTime) -> f64 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static STATE: AtomicU32 = AtomicU32::new(0);
    let seed = (now.day_number() as u32).wrapping_mul(86_400).wrapping_add((now.day_part() * 86_400.0) as u32) | 1;
    let old = STATE.load(Ordering::Relaxed);
    let mut x = if old == 0 { seed } else { old };
    for _ in 0..3 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
    }
    STATE.store(x, Ordering::Relaxed);
    f64::from(x) / 4_294_967_296.0
}

/// The first 31 characters of the IBM PC, as character set and number of WP.
const PICTURES: [(u8, u8); 31] = [
    (5, 0x07), (5, 0x08), (5, 0xAA), (5, 0xA9), (5, 0xA8), (5, 0xAB), (4, 0x00), (5, 0x12), (4, 0x01), (5, 0x13), (5, 0x04), (5, 0x05), (5, 0x09),
    (5, 0x0A), (5, 0x06), (6, 0x1B), (6, 0x1C), (6, 0x1A), (5, 0x0D), (4, 0x05), (4, 0x06), (5, 0x0B), (5, 0x0F), (6, 0x17), (6, 0x18), (6, 0x15),
    (6, 0x16), (5, 0x11), (6, 0x19), (6, 0x1D), (6, 0x1E),
];

/// Longest text a formula gives; longer ones are an error, so that a few cells cannot fill the memory.
const MOST_LETTERS: usize = 30_000;

fn call(name: &str, a: Args, env: Env) -> Result<Val, String> {
    let now = env.clock.now.clone().unwrap_or_else(DateTime::now);
    let number = |n: f64| Ok(Val::Num(n));
    let of = |f: fn(f64) -> f64| -> Result<Val, String> { Ok(Val::Num(f(a.num(0)?))) };
    let words = |t: String| Ok(Val::Text(t));
    let list = || a.numbers();
    match name {
        "SUM" => number(list().iter().sum()),
        "AVE" | "AVG" | "AVERAGE" => {
            let l = list();
            number(if l.is_empty() { 0.0 } else { l.iter().sum::<f64>() / l.len() as f64 })
        }
        "MIN" => Ok(list().into_iter().reduce(f64::min).map_or(Val::Nothing, Val::Num)),
        "MAX" => Ok(list().into_iter().reduce(f64::max).map_or(Val::Nothing, Val::Num)),
        // Texts count too.
        "COUNT" => number(a.values().filter(|v| !matches!(v, Val::Nothing | Val::Cell(CellValue::Empty))).count() as f64),
        "PRODUCT" => number(if list().is_empty() { 0.0 } else { list().iter().product() }),
        // One number has no spread.
        "STDEV" | "VAR" if list().len() < 2 => Ok(Val::Nothing),
        "STDEV" => number(variance(&list(), 1.0)?.sqrt()),
        "STDEVP" => number(variance(&list(), 0.0)?.sqrt()),
        "VAR" => number(variance(&list(), 1.0)?),
        "VARP" => number(variance(&list(), 0.0)?),
        "SUBTRACT" | "QUOTIENT" => {
            let l = list();
            let (first, rest) = l.split_first().ok_or("#FEW!")?;
            if name == "SUBTRACT" {
                return number(first - rest.iter().sum::<f64>());
            }
            if rest.contains(&0.0) {
                return Err("#DIV/0!".into());
            }
            number(rest.iter().fold(*first, |q, v| q / v))
        }
        "AND" => {
            let l = list();
            Ok(truth(!l.is_empty() && l.iter().all(|n| *n != 0.0)))
        }
        "OR" => Ok(truth(list().iter().any(|n| *n != 0.0))),
        "NOT" => Ok(truth(a.num(0)? == 0.0)),
        "TRUE" => Ok(truth(true)),
        "FALSE" => Ok(truth(false)),
        "NA" => Ok(Val::Nothing),
        "ISNA" => Ok(truth(a.values().all(|v| matches!(v, Val::Nothing | Val::Cell(CellValue::Empty))))),
        "ISVALUE" => Ok(truth(a.len() > 0 && a.values().all(|v| matches!(v, Val::Num(_) | Val::Cell(CellValue::Number(..)))))),
        "ISTEXT" => Ok(truth(a.len() > 0 && a.values().all(|v| matches!(v, Val::Text(_) | Val::Cell(CellValue::Text(_)))))),
        "MINUS" => of(|n| -n),
        "ABS" => of(f64::abs),
        "INT" => of(f64::trunc),
        "SIGN" => of(|n| if n == 0.0 { 0.0 } else { n.signum() }),
        "FACT" => number(factorial(a.num(0)?)?),
        "ROW" => number(env.cur_row as f64 + 1.0),
        "COL" => number(env.cur_col as f64 + 1.0),
        "POWER" => number(power(a.num(0)?, a.num(1)?)?),
        "EXP" => of(math::exp),
        "LN" | "LOG" => {
            let v = a.num(0)?;
            let base = a.num_or(1, 10.0)?;
            if v <= 0.0 || base <= 0.0 {
                return Err("#NUM!".into());
            }
            number(if name == "LN" { math::ln(v) } else { math::log(v, base) })
        }
        "SQRT" => {
            let v = a.num(0)?;
            if v < 0.0 { Err("#RANGE!".into()) } else { number(v.sqrt()) }
        }
        "PI" => number(std::f64::consts::PI),
        "SIN" => of(math::sin),
        "COS" => of(math::cos),
        "TAN" => {
            let t = math::tan(a.num(0)?);
            if t.abs() > 1e15 { Err("#RANGE!".into()) } else { number(t) }
        }
        "ATAN" => of(math::atan),
        "ASIN" | "ACOS" => {
            let v = a.num(0)?;
            if v.abs() > 1.0 {
                return Err("#RANGE!".into());
            }
            let quarter = std::f64::consts::FRAC_PI_2;
            let asin = if v.abs() == 1.0 { quarter * v } else { math::atan(v / (1.0 - v * v).sqrt()) };
            number(if name == "ASIN" { asin } else { quarter - asin })
        }
        // The first number lies along, the second across.
        "ATAN2" => {
            use std::f64::consts::{FRAC_PI_2, PI};
            let (x, y) = (a.num(0)?, a.num(1)?);
            number(match (x, y) {
                (0.0, 0.0) => return Err("#NUM!".into()),
                (0.0, y) => FRAC_PI_2 * y.signum(),
                (x, y) if x > 0.0 => math::atan(y / x),
                (x, y) => math::atan(y / x) + if y < 0.0 { -PI } else { PI },
            })
        }
        "RADIANS" => of(f64::to_radians),
        "DEGREES" => of(f64::to_degrees),
        "MOD" => {
            let (n, by) = (a.num(0)?, a.num(1)?);
            if by == 0.0 { Err("#DIV/0!".into()) } else { number(n % by) }
        }
        "ROUND" => {
            let p = math::pow(10.0, a.num(1)?.trunc().clamp(-15.0, 15.0));
            number((a.num(0)? * p).round() / p)
        }
        "RANDOM" => number(random(&now)),
        "PMT" | "PV" | "FV" => {
            let l = (0..a.len()).map(|i| a.num(i)).collect::<Result<Vec<_>, _>>()?;
            number(loan_value(name, &l)?)
        }
        "TERM" => number(periods(a.num(0)?, a.num(1)?, a.num(2)?, a.num(3)?, if a.len() > 4 { Some(a.num(4)?) } else { None })?),
        // `RATE (FV, PV, Periods)` for a growing sum, and the long form for payments.
        "RATE" if a.len() == 3 => {
            let (fv, pv, n) = (a.num(0)?, a.num(1)?, a.num(2)?);
            if pv == 0.0 || n == 0.0 {
                return Err("#DIV/0!".into());
            }
            number(power(fv / pv, 1.0 / n)? - 1.0)
        }
        "RATE" => {
            let (pv, payment, n, fv, kind) = (a.num(0)?, a.num(1)?, a.num(2)?, a.num(3)?, a.num_or(4, 0.0)?);
            let left = |rate: f64| {
                let growth = math::pow(1.0 + rate, n);
                let series = if rate == 0.0 { n } else { (growth - 1.0) / rate };
                pv * growth + payment * series * if kind != 0.0 { 1.0 + rate } else { 1.0 } + fv
            };
            number(root(0.1, left).ok().filter(|r| *r > -1.0).ok_or("#CONV!")?)
        }
        "NPV" | "IRR" => {
            let l = list();
            let (rate, flows) = l.split_last().filter(|l| !l.1.is_empty()).ok_or("#FEW!")?;
            let worth = |rate: f64| {
                let mut factor = 1.0;
                flows.iter().fold(0.0, |sum, flow| {
                    factor /= 1.0 + rate;
                    sum + flow * factor
                })
            };
            number(if name == "NPV" { worth(*rate) } else { root(*rate, |r| worth(r) * math::pow(1.0 + r, flows.len() as f64))? })
        }
        "DDB" => number(declining_balance(a.num(0)?, a.num(1)?, a.num(2)?, a.num(3)?)?),
        "SLN" => {
            let life = a.num(2)?;
            if life == 0.0 { Err("#DIV/0!".into()) } else { number((a.num(0)? - a.num(1)?) / life) }
        }
        "SYD" => {
            let (life, period) = (a.num(2)?, a.num(3)?);
            if life <= 0.0 {
                return Err("#DIV/0!".into());
            }
            number((a.num(0)? - a.num(1)?) * (life - period + 1.0) * 2.0 / (life * (life + 1.0)))
        }
        "CHOOSE" => {
            if a.0.iter().any(|a| matches!(a, Arg::Block(_))) {
                return Err("#MANY!".into());
            }
            let n = a.num(0)?;
            if n < 1.0 || n as usize >= a.len() { Err("#ARG!".into()) } else { a.one(n as usize).cloned() }
        }
        "LOOKUP" | "MATCH" => {
            // The value may also stand in front of the cells.
            let (block, value) = if matches!(a.0[0], Arg::One(_)) { (a.block(1)?, a.one(0)?) } else { (a.block(0)?, a.one(1)?) };
            let wide = block.rows.first().map_or(0, Vec::len);
            let col = a.num_or(2, if wide > 1 { 1.0 } else { 0.0 })?;
            if col < 0.0 || col as usize >= wide {
                return Err("#CELL!".into());
            }
            let row = find_cell(block.rows.iter().filter_map(|r| r.first()), value, name == "LOOKUP");
            row.map_or(Ok(Val::Nothing), |row| cell_of(block, row, col as usize, "#CELL!"))
        }
        // The first value is looked for in the first row, the second in the first column.
        "LOOKUP2" | "MATCH2" => {
            let (block, near) = (a.block(0)?, name == "LOOKUP2");
            let col = find_cell(block.rows.first().into_iter().flatten(), a.one(1)?, near);
            let row = find_cell(block.rows.iter().filter_map(|r| r.first()), a.one(2)?, near);
            match (row, col) {
                (Some(row), Some(col)) => cell_of(block, row, col, "#CELL!"),
                _ => Ok(Val::Nothing),
            }
        }
        "INDEX" => {
            let (col, row) = (a.num(1)?, a.num(2)?);
            if col < 1.0 || row < 1.0 {
                return Err("#INDEX!".into());
            }
            cell_of(a.block(0)?, row as usize - 1, col as usize - 1, "#INDEX!")
        }
        "CELL" if a.len() == 1 => {
            let name = a.text(0)?;
            let known = CalcTable::parse_cell_ref(&name).is_some() || name.contains('.') || floating_name(env, &name).is_some();
            if known { reference(&name, env) } else { Err("#FEW!".into()) }
        }
        "CELL" => {
            let (col, row, table) = (a.num(0)?, a.num(1)?, env.cur_table.ok_or("#REF!")?);
            if col < 1.0 || row < 1.0 {
                return Err("#CELL!".into());
            }
            eval_cell(table, row as usize - 1, col as usize - 1, env).map(Val::Cell)
        }
        // Numbers in the formula itself are left out.
        "CONCAT" => {
            let texts: Vec<String> = a.values().filter_map(|v| text(&v).ok()).collect();
            match texts.iter().map(String::len).sum::<usize>() {
                _ if texts.is_empty() => Err("#TEXT!".into()),
                n if n > MOST_LETTERS => Err("#OVER!".into()),
                _ => words(texts.concat()),
            }
        }
        "BLOCK" => Err("#MANY!".into()),
        "LENGTH" => number(a.text(0)?.chars().count() as f64),
        "UPPER" => words(a.text(0)?.to_uppercase()),
        "LOWER" => words(a.text(0)?.to_lowercase()),
        "PROPER" => words(proper(&a.text(0)?)),
        "TRIM" => words(a.text(0)?.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")),
        "REPEAT" => {
            let (t, n) = (a.text(0)?, a.num(1)?.clamp(0.0, 1000.0) as usize);
            if t.len().saturating_mul(n) > MOST_LETTERS { Err("#OVER!".into()) } else { words(t.repeat(n)) }
        }
        "MID" => {
            let (t, at, n) = (a.text(0)?, a.num(1)?, a.num(2)?);
            if at < 1.0 {
                return Err("#NUM!".into());
            }
            // A number below 0 leaves so many letters at the end out.
            let most = if n < 0.0 { t.chars().count() as f64 + n.trunc() - (at.trunc() - 1.0) } else { n };
            words(t.chars().skip(at as usize - 1).take(most.max(0.0) as usize).collect())
        }
        "LEFT" | "RIGHT" => {
            let t: Vec<char> = a.text(0)?.chars().collect();
            let n = a.num(1)?.trunc();
            // A number below 0 leaves so many letters out.
            let n = if n < 0.0 { t.len() as f64 + n } else { n }.clamp(0.0, t.len() as f64) as usize;
            words(if name == "LEFT" { &t[..n] } else { &t[t.len() - n..] }.iter().collect())
        }
        "REPLACE" => {
            let (t, at, n): (Vec<char>, _, _) = (a.text(0)?.chars().collect(), a.num(1)?, a.num(2)?);
            if at < 1.0 {
                return Err("#NUM!".into());
            }
            let from = (at as usize - 1).min(t.len());
            let to = from.saturating_add(n.max(0.0) as usize).min(t.len());
            words(t[..from].iter().chain(a.text(3)?.chars().collect::<Vec<_>>().iter()).chain(&t[to..]).collect())
        }
        // Without regard to capitals.
        "FIND" => {
            let (what, t) = (a.text(0)?.to_lowercase(), a.text(1)?.to_lowercase());
            number(t.find(&what).map_or(0.0, |at| t[..at].chars().count() as f64 + 1.0))
        }
        "CODE" => number(a.text(0)?.chars().next().map_or(0.0, |c| f64::from(u32::from(c)))),
        "CHAR" => {
            // Below 256 the characters of the IBM PC, above it WP's own: set times 256 plus number.
            let n = a.num(0)?.clamp(0.0, 65_535.0) as u16;
            let [low, set] = n.to_le_bytes();
            let wp = |(set, n): (u8, u8)| crate::wp_charsets::wp_extended_char_to_unicode(set, n);
            let c = match set {
                0 if (1..32).contains(&low) => wp(PICTURES[usize::from(low) - 1]),
                // The Greek letters and not the signs that look like them.
                0 if low == 230 => wp((8, 0x19)),
                0 if low == 233 => wp((8, 0x11)),
                0 if low == 255 => None,
                0 => Some(crate::exchange::codepage::letter(437, low)),
                _ => crate::wp_charsets::wp_extended_char_to_unicode(set, low),
            };
            let c = c.filter(|c| !c.is_control()).ok_or("#ARG!")?;
            words(c.to_string())
        }
        "VALUE" => number(value_of(&a.text(0)?)?),
        "TEXT" => {
            words(match a.num_or(1, 0.0)?.trunc() {
                d if d < -1.0 => return Err("#NUM!".into()),
                d if d < 0.0 => format_cell_number(a.num(0)?, CellNumberFormat::General),
                d => format_cell_number(a.num(0)?, CellNumberFormat::Fixed(d.min(15.0) as u8)),
            })
        }
        "CURRENCY" => {
            let n = a.num(0)?;
            let sign = if n < 0.0 { "-" } else { "" };
            let digits = format_cell_number(n.abs(), CellNumberFormat::Fixed(2));
            words(format!("${sign}{}", add_commas(&digits)))
        }
        "MDY" => {
            let n = |i: usize, usual: i64| a.num_or(i, usual as f64);
            if a.len() == 1 {
                return Err("#FEW!".into());
            }
            number(day_number(n(0, now.month.into())?, n(1, now.day.into())?, n(2, now.year)?)?)
        }
        "MONTH" | "DAY" | "YEAR" => {
            let day = a.num_or(0, now.day_number() as f64)?.floor().clamp(1.0, 3e6);
            let date = DateTime::from_day_number(day as i64);
            number(match name {
                "MONTH" => date.month.into(),
                "DAY" => date.day.into(),
                _ => date.year as f64,
            })
        }
        "DATE" | "DATETEXT" => {
            let date = if name == "DATE" { now } else { DateTime::from_day_number(a.num(0)?.floor().clamp(1.0, 3e6) as i64) };
            let usual = crate::dates::DEFAULT_DATE_FORMAT.to_vec();
            let format = env.cur_table.and_then(|t| env.clock.date_formats.get(t)).unwrap_or(&usual);
            words(date.format(format))
        }
        "DATEVALUE" => number(day_of_text(&a.text(0)?, now.year)?),
        "HOUR" | "MINUTE" | "SECOND" => {
            let (h, m, s) = clock_of(a.num_or(0, now.day_part())?);
            number(match name {
                "HOUR" => h,
                "MINUTE" => m,
                _ => s,
            }
            .into())
        }
        "HMS" if a.len() == 0 => number(now.day_part()),
        "HMS" => number(time_of(a.num(0)?, a.num_or(1, 0.0)?, a.num_or(2, 0.0)?)?),
        "TIME" | "TIMETEXT" => {
            let (hour, minute, second) = clock_of(if name == "TIME" { now.day_part() } else { a.num(0)? });
            // `1:30 pm`
            words(DateTime { hour, minute, second, ..now }.format(&[0xFA17, u16::from(b':'), 0xFA21, u16::from(b' '), 0xFA26]))
        }
        "TIMEVALUE" => number(time_of_text(&a.text(0)?)?),
        "SUBTOTAL" => number(eval_wp_subtotal(env, false)?),
        "TOTAL" => number(eval_wp_subtotal(env, true)?),
        "GRANDTOTAL" => number(eval_wp_grandtotal(env)?),
        _ if crate::native_formula::is_function(name) => Err(NOT_CALCULATED.into()),
        _ => Err("#ERR!".into()),
    }
}
