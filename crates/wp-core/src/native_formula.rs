//! WP 8.1's own formula encoding for table cells and floating cells.
//!
//! WP stores a formula as an infix token stream whose cell references are relative to the cell
//! that holds it. The byte values were read from files that WP 8.1 wrote for each operator and
//! function; see `docs/re/25-native-tables.md`.

use crate::table_formula::CalcTable;

/// Longest token stream read from a file or written (WP's own formulas are far shorter).
const MAX_FORMULA_BYTES: usize = 8 * 1024;

const FUNCTIONS_0C: &[(u8, &str)] = &[
    (0x01, "MINUS"),
    (0x02, "ABS"),
    (0x03, "INT"),
    (0x04, "SIGN"),
    (0x05, "NOT"),
    (0x06, "TRUE"),
    (0x07, "FALSE"),
    (0x08, "AND"),
    (0x09, "OR"),
    (0x0A, "AVE"),
    (0x0B, "COUNT"),
    (0x0C, "MIN"),
    (0x0D, "MAX"),
    (0x0E, "NA"),
    (0x0F, "ISNA"),
    (0x10, "TIME"),
    (0x11, "DATE"),
    (0x12, "FACT"),
    (0x13, "ROW"),
    (0x14, "COL"),
];

const FUNCTIONS_0D: &[(u8, &str)] = &[
    (0x01, "POWER"),
    (0x02, "LN"),
    (0x03, "LOG"),
    (0x04, "SQRT"),
    (0x05, "PI"),
    (0x06, "EXP"),
    (0x07, "SIN"),
    (0x08, "COS"),
    (0x09, "TAN"),
    (0x0A, "MOD"),
    (0x0B, "ASIN"),
    (0x0C, "ACOS"),
    (0x0D, "ATAN"),
    (0x0E, "TERM"),
    (0x0F, "PV"),
    (0x10, "PMT"),
    (0x11, "FV"),
    (0x12, "NPV"),
    (0x13, "LOOKUP"),
    (0x14, "INDEX"),
    (0x15, "ROUND"),
    (0x16, "STDEV"),
    (0x17, "CONCAT"),
    (0x18, "MID"),
    (0x19, "LENGTH"),
    (0x1A, "VALUE"),
    (0x1B, "TEXT"),
    (0x1C, "MDY"),
    (0x1D, "MONTH"),
    (0x1E, "DAY"),
    (0x1F, "YEAR"),
    (0x20, "DATETEXT"),
    (0x21, "DATEVALUE"),
    (0x22, "VAR"),
    (0x23, "RANDOM"),
    (0x24, "CURRENCY"),
    (0x26, "ISVALUE"),
    (0x27, "ISTEXT"),
    (0x28, "REPLACE"),
    (0x29, "RADIANS"),
    (0x2A, "CELL"),
    (0x2B, "SUBTRACT"),
    (0x2C, "IRR"),
    (0x2D, "FIND"),
    (0x2E, "LEFT"),
    (0x2F, "RIGHT"),
    (0x30, "UPPER"),
    (0x31, "LOWER"),
    (0x32, "PROPER"),
    (0x33, "CHAR"),
    (0x34, "CODE"),
    (0x35, "TRIM"),
    (0x36, "REPEAT"),
    (0x37, "BLOCK"),
    (0x39, "DDB"),
    (0x3A, "SLN"),
    (0x3B, "SYD"),
    (0x3C, "RATE"),
    (0x3F, "DEGREES"),
    (0x40, "HOUR"),
    (0x41, "MINUTE"),
    (0x42, "SECOND"),
    (0x43, "HMS"),
    (0x44, "TIMETEXT"),
    (0x45, "TIMEVALUE"),
    (0x46, "PRODUCT"),
    (0x47, "QUOTIENT"),
    (0x48, "VARP"),
    (0x49, "STDEVP"),
    (0x4A, "ATAN2"),
    (0x4B, "MATCH"),
    (0x4C, "MATCH2"),
    (0x4D, "LOOKUP2"),
    (0x4F, "ISERR"),
    (0x50, "ISERR2"),
    (0x51, "CHOOSE"),
];

const COMPARISONS: [&str; 6] = ["=", "<>", ">", ">=", "<", "<="];

/// Functions whose token is followed by `2E 02` in the files WP writes.
const DATE_MODE_FUNCTIONS: [&str; 2] = ["MDY", "DATEVALUE"];

fn function_token(name: &str) -> Option<Vec<u8>> {
    let find = |list: &[(u8, &str)]| list.iter().find(|(_, n)| *n == name).map(|(c, _)| *c);
    let mut out = match name {
        "SUM" => vec![0x07],
        "IF" => vec![0x14],
        "AVG" | "AVERAGE" => vec![0x0C, 0x0A],
        _ => match find(FUNCTIONS_0C) {
            Some(code) => vec![0x0C, code],
            None => vec![0x0D, find(FUNCTIONS_0D)?],
        },
    };
    if DATE_MODE_FUNCTIONS.contains(&name) {
        out.extend([0x2E, 0x02]);
    }
    Some(out)
}

/// `true` for the name of a function that WP knows.
pub(crate) fn is_function(name: &str) -> bool {
    function_token(name).is_some()
}

/// Read a literal number stored the way WP stores a typed number: one number token.
pub fn literal_number(tokens: &[u8]) -> Option<f64> {
    let (number, rest) = match tokens {
        [0x05, rest @ ..] => {
            let (n, rest) = number_token(rest)?;
            (-n, rest)
        }
        _ => number_token(tokens)?,
    };
    match rest {
        [] => Some(number),
        [0x06] => Some(number / 100.0),
        _ => None,
    }
}

fn number_token(tokens: &[u8]) -> Option<(f64, &[u8])> {
    match tokens {
        [0x23, rest @ ..] => Some((0.0, rest)),
        [0x1E, rest @ ..] => {
            let (value, rest) = rest.split_first_chunk::<8>()?;
            let (len, rest) = rest.split_first_chunk::<2>()?;
            Some((f64::from_le_bytes(*value), rest.get(usize::from(u16::from_le_bytes(*len))..)?))
        }
        _ => None,
    }
}

fn push_number(out: &mut Vec<u8>, value: f64, digits: &str) {
    if digits == "0" {
        out.push(0x23);
        return;
    }
    out.push(0x1E);
    out.extend(value.to_le_bytes());
    out.extend((digits.len() as u16).to_le_bytes());
    out.extend(digits.as_bytes());
}

/// Encode a number the user typed into a cell.
pub fn encode_literal(value: f64) -> Vec<u8> {
    let mut out = Vec::new();
    if value < 0.0 {
        out.push(0x05);
    }
    push_number(&mut out, value.abs(), &format!("{}", value.abs()));
    out
}

struct Reader<'a> {
    bytes: &'a [u8],
    /// Position of the cell, for relative references.
    cell: (usize, usize),
}

impl Reader<'_> {
    fn u16(&mut self) -> Option<u16> {
        let (v, rest) = self.bytes.split_first_chunk::<2>()?;
        self.bytes = rest;
        Some(u16::from_le_bytes(*v))
    }

    fn text(&mut self) -> Option<String> {
        let len = usize::from(self.u16()?);
        let (text, rest) = self.bytes.split_at_checked(len)?;
        self.bytes = rest;
        let units: Vec<u16> = text
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&u| u != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    /// A row and column; `absolute` bit 0 marks the column and bit 1 the row as absolute.
    fn reference(&mut self, absolute: u8) -> Option<String> {
        let (row, col) = self.cell;
        let mut at = |abs: bool, base: usize| {
            let v = i64::from(self.u16()? as i16);
            let v = if abs { v } else { v + base as i64 };
            usize::try_from(v).ok().filter(|&v| v < 32_768)
        };
        let row = at(absolute & 2 != 0, row)?;
        let col = at(absolute & 1 != 0, col)?;
        let mark = |on: bool| if on { "$" } else { "" };
        Some(format!(
            "{}{}{}{}",
            mark(absolute & 1 != 0),
            CalcTable::col_label(col),
            mark(absolute & 2 != 0),
            row + 1
        ))
    }
}

/// Decode a formula stored for the cell at `(row, col)`. Absolute references use `$`.
///
/// Returns `None` for tokens that are not understood; the caller then keeps the formula as it is.
pub fn decode_formula(tokens: &[u8], row: usize, col: usize) -> Option<String> {
    if tokens.is_empty() || tokens.len() > MAX_FORMULA_BYTES {
        return None;
    }
    let mut r = Reader { bytes: tokens, cell: (row, col) };
    let mut out = String::new();
    while let [op, rest @ ..] = r.bytes {
        r.bytes = rest;
        match *op {
            0x01 => out.push('+'),
            0x02 | 0x05 => out.push('-'),
            0x03 => out.push('*'),
            0x04 => out.push('/'),
            0x06 | 0x0F => out.push('%'),
            0x07 => out.push_str("SUM("),
            0x09 => {
                out.push('"');
                out.push_str(&r.text()?);
                out.push('"');
            }
            0x0A => out.push_str(&r.text()?.replace(' ', "_")),
            0x1A => out.push_str(&r.text()?),
            0x0B => out.push('^'),
            0x0C | 0x0D => {
                let (code, rest) = r.bytes.split_first()?;
                r.bytes = rest;
                let list = if *op == 0x0C { FUNCTIONS_0C } else { FUNCTIONS_0D };
                out.push_str(list.iter().find(|(c, _)| c == code)?.1);
                out.push('(');
            }
            0x10 | 0x26 => out.push('!'),
            0x11 => out.push('&'),
            0x12 => out.push('|'),
            0x13 => out.push_str("^^"),
            0x14 => out.push_str("IF("),
            0x15 => {
                let (code, rest) = r.bytes.split_first()?;
                r.bytes = rest;
                out.push_str(COMPARISONS.get(usize::from(*code).checked_sub(1)?)?);
            }
            0x16 => out.push(','),
            0x17 => out.push('('),
            0x18 => out.push(')'),
            0x19 => {
                let (n, rest) = r.bytes.split_first()?;
                r.bytes = rest;
                out.extend(std::iter::repeat_n(' ', usize::from(*n)));
            }
            0x1E => {
                let (_, rest) = r.bytes.split_first_chunk::<8>()?;
                r.bytes = rest;
                let len = usize::from(r.u16()?);
                let (digits, rest) = r.bytes.split_at_checked(len)?;
                r.bytes = rest;
                out.push_str(std::str::from_utf8(digits).ok()?);
            }
            0x23 => out.push('0'),
            0x2E => r.bytes = r.bytes.get(1..)?,
            op @ 0x30..=0x3F => {
                let from = r.reference(op >> 2 & 3)?;
                let to = r.reference(op & 3)?;
                out.push_str(&from);
                out.push(':');
                out.push_str(&to);
            }
            op @ 0x40..=0x43 => out.push_str(&r.reference(op & 3)?),
            _ => return None,
        }
    }
    Some(out)
}

/// A cell reference with its absolute marks: `B2`, `$B$2`, `[B]2`, `B[2]` or `[B2]`.
struct Reference {
    absolute: u8,
    row: usize,
    col: usize,
}

fn parse_reference(chars: &[char]) -> Option<(Reference, usize)> {
    let mut absolute = 0;
    let mut i = 0;
    let (mut letters, mut digits) = (String::new(), String::new());
    let mut brackets: Option<(usize, usize)> = None;
    let mut closed = false;
    while let Some(&c) = chars.get(i) {
        match c {
            '$' if digits.is_empty() => absolute |= if letters.is_empty() { 1 } else { 2 },
            '[' if brackets.is_none() && digits.is_empty() => {
                brackets = Some((letters.len(), digits.len()));
                closed = false;
            }
            ']' => {
                let (l, d) = brackets.take()?;
                absolute |= u8::from(letters.len() > l) | u8::from(digits.len() > d) << 1;
                closed = true;
            }
            c if c.is_ascii_alphabetic() && digits.is_empty() => letters.push(c),
            c if c.is_ascii_digit() && !letters.is_empty() => digits.push(c),
            _ => break,
        }
        i += 1;
    }
    let ends = chars.get(i).is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '_' | '(')))
        // `A1.B2` names a cell of another table, `A1..B2` is a range.
        && !(chars.get(i) == Some(&'.') && chars.get(i + 1) != Some(&'.'));
    if !ends || brackets.is_some() || (closed && absolute == 0) || digits.len() > 5 || letters.len() > 3 {
        return None;
    }
    let (row, col) = CalcTable::parse_cell_ref(&format!("{letters}{digits}"))?;
    Some((Reference { absolute, row, col }, i))
}

/// Encode a formula for the cell at `(row, col)`. A formula that does not parse is stored as
/// text, as WP does.
pub fn encode_formula(formula: &str, row: usize, col: usize) -> Vec<u8> {
    let formula: String = formula.trim().chars().take(MAX_FORMULA_BYTES / 16).collect();
    let formula = join_names(&formula);
    let formula = formula.strip_prefix('=').unwrap_or(&formula).trim();
    encode_tokens(formula, row, col).unwrap_or_else(|| {
        let mut out = vec![0x1A];
        push_utf16(&mut out, formula);
        out
    })
}

/// WP's own names have spaces: `Table A.A1`, `Floating Cell B`. Write them with `_`, the form
/// formulas use here, so that the name stays one word.
pub fn join_names(formula: &str) -> String {
    let chars: Vec<char> = formula.chars().collect();
    let word_at = |i: usize, word: &str| {
        let end = i + word.len();
        end <= chars.len()
            && chars[i..end].iter().zip(word.chars()).all(|(a, b)| a.eq_ignore_ascii_case(&b))
            && (i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_'))
            && chars.get(end) == Some(&' ')
    };
    let mut out = String::with_capacity(chars.len());
    let (mut i, mut in_text) = (0, false);
    while i < chars.len() {
        in_text ^= chars[i] == '"';
        let prefix = ["floating cell", "table"].into_iter().find(|w| !in_text && word_at(i, w));
        // The letters of the name must follow: `TABLE A`, not `table + 1`.
        let named = prefix.filter(|w| chars.get(i + w.len() + 1).is_some_and(|c| c.is_alphabetic()));
        match named {
            Some(word) => {
                out.extend(chars[i..i + word.len()].iter().map(|c| if *c == ' ' { '_' } else { *c }));
                out.push('_');
                i += word.len() + 1;
            }
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

fn push_utf16(out: &mut Vec<u8>, text: &str) {
    let units: Vec<u16> = text.encode_utf16().take(30_000).collect();
    out.extend((units.len() as u16 * 2).to_le_bytes());
    out.extend(units.iter().flat_map(|u| u.to_le_bytes()));
}

fn encode_tokens(formula: &str, row: usize, col: usize) -> Option<Vec<u8>> {
    let chars: Vec<char> = formula.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut depth = 0usize;
    // `true` where a value may start, `false` after one.
    let mut expects_value = true;
    let relative = |r: &Reference| -> Option<[u8; 4]> {
        let at = |abs: bool, v: usize, base: usize| {
            i16::try_from(if abs { v as i64 } else { v as i64 - base as i64 }).ok()
        };
        let [a, b] = at(r.absolute & 2 != 0, r.row, row)?.to_le_bytes();
        let [c, d] = at(r.absolute & 1 != 0, r.col, col)?.to_le_bytes();
        Some([a, b, c, d])
    };
    while let Some(&c) = chars.get(i) {
        let next = chars.get(i + 1).copied();
        if c == ' ' {
            let n = chars[i..].iter().take(255).take_while(|&&c| c == ' ').count();
            out.extend([0x19, n as u8]);
            i += n;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && next.is_some_and(|n| n.is_ascii_digit())) {
            let mut end = i;
            while let Some(&d) = chars.get(end) {
                let more = d.is_ascii_digit()
                    || (d == '.' && chars.get(end + 1) != Some(&'.'))
                    || (matches!(d, 'e' | 'E') && end > i)
                    || (d == '-' && matches!(chars[end - 1], 'e' | 'E'));
                if !more {
                    break;
                }
                end += 1;
            }
            let digits: String = chars[i..end].iter().collect();
            push_number(&mut out, digits.parse().ok()?, &digits);
            i = end;
            expects_value = false;
            continue;
        }
        if c.is_ascii_alphabetic() || matches!(c, '$' | '[' | '_') {
            if let Some((from, len)) = parse_reference(&chars[i..]) {
                i += len;
                let sep = match (chars.get(i), chars.get(i + 1)) {
                    (Some(':'), _) => 1,
                    (Some('.'), Some('.')) => 2,
                    _ => 0,
                };
                match parse_reference(chars.get(i + sep..).unwrap_or_default()).filter(|_| sep > 0) {
                    Some((to, len)) => {
                        i += sep + len;
                        out.push(0x30 | from.absolute << 2 | to.absolute);
                        out.extend(relative(&from)?);
                        out.extend(relative(&to)?);
                    }
                    None if sep > 0 => return None,
                    None => {
                        out.push(0x40 | from.absolute);
                        out.extend(relative(&from)?);
                    }
                }
                expects_value = false;
                continue;
            }
            let len = chars[i..]
                .iter()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '$'))
                .count();
            let name: String = chars[i..i + len.max(1)].iter().collect();
            i += len.max(1);
            if chars.get(i) == Some(&'(') {
                out.extend(function_token(&name.to_ascii_uppercase())?);
                i += 1;
                depth += 1;
                expects_value = true;
            } else {
                // WP 8.1 stores a name as it is in the name packet: in capitals, with the
                // spaces that a formula here writes as `_` (`TABLE A.A1`, docs/re/25).
                out.push(0x0A);
                push_utf16(&mut out, &name.to_uppercase().replace('_', " "));
                expects_value = false;
            }
            continue;
        }
        let mut used = 1;
        match (c, next) {
            ('"', _) => {
                let len = chars[i + 1..].iter().position(|&c| c == '"')?;
                out.push(0x09);
                push_utf16(&mut out, &chars[i + 1..i + 1 + len].iter().collect::<String>());
                used = len + 2;
                expects_value = false;
            }
            ('(', _) => {
                out.push(0x17);
                depth += 1;
                expects_value = true;
            }
            (')', _) => {
                depth = depth.checked_sub(1)?;
                out.push(0x18);
                expects_value = false;
            }
            (',' | ';', _) => {
                out.push(0x16);
                expects_value = true;
            }
            // A sign in front of a value.
            ('+', _) if expects_value => {}
            ('-', _) if expects_value => out.push(0x05),
            ('!', Some('=')) => {
                out.extend([0x15, 0x02]);
                used = 2;
                expects_value = true;
            }
            ('!', _) => out.push(if expects_value { 0x10 } else { 0x26 }),
            ('%', _) => {
                let operand = chars[i + 1..].iter().find(|c| **c != ' ');
                let modulo = operand.is_some_and(|c| c.is_alphanumeric() || matches!(c, '(' | '$' | '[' | '.'));
                out.push(if modulo { 0x0F } else { 0x06 });
                expects_value = modulo;
            }
            ('^', Some('^')) => {
                out.push(0x13);
                used = 2;
                expects_value = true;
            }
            ('+' | '-' | '*' | '/' | '^' | '&' | '|', _) => {
                out.push(match c {
                    '+' => 0x01,
                    '-' => 0x02,
                    '*' => 0x03,
                    '/' => 0x04,
                    '^' => 0x0B,
                    '&' => 0x11,
                    _ => 0x12,
                });
                expects_value = true;
            }
            ('=' | '<' | '>', _) => {
                let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
                let one = c.to_string();
                let code = COMPARISONS.iter().position(|s| *s == two);
                used = if code.is_some() { 2 } else { 1 };
                let code = code.or_else(|| COMPARISONS.iter().position(|s| *s == one))?;
                out.extend([0x15, code as u8 + 1]);
                expects_value = true;
            }
            _ => return None,
        }
        i += used;
    }
    let ended = depth == 0 && !out.is_empty() && (!expects_value || matches!(out.last(), Some(0x18)));
    ended.then_some(out)
}

/// Rewrite `$` marks the way WP shows absolute references: `[B]2`, `B[2]`, `[B2]`.
pub fn wp_notation(formula: &str) -> String {
    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut in_text = false;
    while i < chars.len() {
        let word_start = i == 0 || !(chars[i - 1].is_alphanumeric() || matches!(chars[i - 1], '_' | '.'));
        if !in_text && word_start {
            if let Some((r, len)) = parse_reference(&chars[i..]).filter(|(r, _)| r.absolute != 0) {
                let (c, n) = (CalcTable::col_label(r.col), r.row + 1);
                out.push_str(&match r.absolute {
                    1 => format!("[{c}]{n}"),
                    2 => format!("{c}[{n}]"),
                    _ => format!("[{c}{n}]"),
                });
                i += len;
                continue;
            }
        }
        in_text ^= chars[i] == '"';
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Wordexact used to take the arguments of the loan functions in the order of other
/// spreadsheets. Return `formula` with WP's order: `PMT(Rate, PV, Periods, FV)`,
/// `PV(Rate, Payment, Periods, FV)`, `FV(Rate, PV, Payment, Periods)`, `NPV(List, Rate)`.
pub(crate) fn wp_argument_order(formula: &str) -> String {
    let upper = formula.to_ascii_uppercase();
    for name in ["PMT", "NPV", "PV", "FV"] {
        let Some(at) = upper.find(&format!("{name}(")) else { continue };
        if formula[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let open = at + name.len() + 1;
        let (mut depth, mut start) = (0usize, open);
        let mut args = Vec::new();
        let mut close = None;
        for (i, c) in formula[open..].char_indices() {
            let i = open + i;
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => {
                    args.push(formula[start..i].trim());
                    close = Some(i);
                    break;
                }
                ')' => depth -= 1,
                ',' if depth == 0 => {
                    args.push(formula[start..i].trim());
                    start = i + 1;
                }
                _ => {}
            }
        }
        let Some(close) = close else { continue };
        let zero = "0";
        let arg = |i: usize| args.get(i).copied().unwrap_or(zero);
        // Money received used to be positive. In WP the sign is like that with a type (0) only.
        let new = match name {
            "PMT" if args.len() == 3 => format!("PMT({},{},{},0,0)", arg(0), arg(2), arg(1)),
            "PV" if args.len() >= 3 => format!("PV({},{},{},{},0)", arg(0), arg(2), arg(1), arg(3)),
            "FV" if args.len() >= 3 => format!("FV({},{},{},{},0)", arg(0), arg(3), arg(2), arg(1)),
            "NPV" if args.len() >= 2 => format!("NPV({},{})", args[1..].join(","), arg(0)),
            _ => continue,
        };
        return format!("{}{new}{}", &formula[..at], &formula[close + 1..]);
    }
    formula.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    /// Streams as WP 8.1 stores them for cell B1 or B2.
    #[test]
    fn formulas_match_the_bytes_wp_writes() {
        for (formula, cell, bytes) in [
            ("SUM($A1:A2)", (0, 1), "07 34 00 00 00 00 01 00 ff ff 18"),
            ("SUM(A$1:A2)", (0, 2), "07 38 00 00 fe ff 01 00 fe ff 18"),
            ("SUM(A1:$A2)", (1, 0), "07 31 ff ff 00 00 00 00 00 00 18"),
            ("SUM(A1:A$2)", (1, 1), "07 32 ff ff ff ff 01 00 ff ff 18"),
            (
                "TABLE_A.A1*2",
                (0, 0),
                // The name with a space, as live WP 8.1 stored `Table A.A1` (docs/re/25).
                "0a 14 00 54 00 41 00 42 00 4c 00 45 00 20 00 41 00 2e 00 41 00 31 00 03 \
                 1e 00 00 00 00 00 00 00 40 01 00 32",
            ),
        ] {
            let bytes = hex(bytes);
            assert_eq!(encode_formula(formula, cell.0, cell.1), bytes, "{formula}");
            assert_eq!(decode_formula(&bytes, cell.0, cell.1).as_deref(), Some(formula));
        }
        assert_eq!(encode_literal(12.0), hex("1e 00 00 00 00 00 00 28 40 02 00 31 32"));
        assert_eq!(literal_number(&encode_literal(-3.5)), Some(-3.5));
    }

    #[test]
    fn formulas_survive_encoding() {
        for f in [
            "IF(A1>=3,B2*(1-5%),0)",
            "-A1+B2^2",
            "\"a b\"&\"c\"",
            "AVE(A1:B9)/COUNT(A1:B9)",
            "7%3",
            "MDY(1,2,1999)",
            "A1 <> 4!",
            "NA()",
        ] {
            let bytes = encode_formula(f, 3, 3);
            assert_ne!(bytes[0], 0x1A, "{f} was not understood");
            assert_eq!(decode_formula(&bytes, 3, 3).as_deref(), Some(f));
        }
        // Not a formula: stored as text.
        assert_eq!(encode_formula("SUM(A1", 0, 0)[0], 0x1A);
        assert_eq!(wp_notation("SUM($A1:B$2)+$C$3"), "SUM([A]1:B[2])+[C3]");
        assert_eq!(encode_formula("[A]1+B[2]", 4, 4), encode_formula("$A1+B$2", 4, 4));
        assert_eq!(wp_argument_order("PMT(0.05/12, 12, -1000)"), "PMT(0.05/12,-1000,12,0,0)");
    }

    #[test]
    fn damaged_formulas_are_rejected() {
        let good = encode_formula("SUM(A1:B2)+12.5&\"x\"", 5, 5);
        for n in 0..good.len() {
            let _ = decode_formula(&good[..n], 5, 5);
        }
        assert_eq!(decode_formula(&[0x40, 0xF0, 0xFF, 0, 0], 0, 0), None);
        assert_eq!(decode_formula(&[0xFF], 0, 0), None);
        assert_eq!(decode_formula(&vec![0x01; 1 << 20], 0, 0), None);
    }
}
