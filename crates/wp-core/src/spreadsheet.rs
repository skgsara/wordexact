//! Spreadsheets to import or link: CSV, Lotus 1-2-3 (WKS, WK1), Excel 2 to 2003 (XLS) and XLSX.
//!
//! Only what a table in a document needs is read: the cells as they are shown, where their text
//! stands, the widths of the columns and the named ranges. Formulas are not calculated; the value
//! that the program stored with them is used.

use std::collections::BTreeMap;

use crate::exchange::ole::Ole;
use crate::exchange::xml::{self, Element};
use crate::exchange::{codepage, zip::Archive};

/// Cells and bytes of text of one file. A larger one is refused: a part would look like the whole.
const MAX_CELLS: usize = 1_000_000;
const MAX_TEXT: usize = 64 << 20;
/// Rows a sheet of Excel can have.
const MAX_ROWS: u32 = 1 << 20;
/// Longest format of numbers; Excel takes 255 letters.
const MAX_FORMAT: usize = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CellAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SheetCell {
    pub text: String,
    pub align: CellAlign,
    /// The value, if it is a number.
    pub number: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    pub name: String,
    /// By row and column, both from 0.
    pub cells: BTreeMap<(u32, u16), SheetCell>,
    /// Widths of columns in letters, where the file gives them.
    pub widths: BTreeMap<u16, u16>,
    /// Cells and bytes of text that the file may still have.
    left: Option<(usize, usize)>,
}

/// Cells of one sheet, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub sheet: usize,
    pub top: u32,
    pub left: u16,
    pub bottom: u32,
    pub right: u16,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Book {
    pub sheets: Vec<Sheet>,
    pub names: Vec<(String, Range)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SheetError {
    Unknown,
    Encrypted,
    Damaged,
    TooLarge,
}

impl std::fmt::Display for SheetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unknown => "not a spreadsheet wordexact knows (CSV, WK1, XLS, XLSX)",
            Self::Encrypted => "the spreadsheet is protected with a password",
            Self::Damaged => "the spreadsheet is damaged",
            Self::TooLarge => "the spreadsheet is too large (more than a million cells or 64 MiB of text)",
        })
    }
}

/// `A`, `B`, ... `AA` for a column from 0.
pub fn column_name(mut c: u16) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// Row and column of a name such as `B12` or `$B$12`.
pub fn cell_name(s: &str) -> Option<(u32, u16)> {
    let s: String = s.trim().chars().filter(|c| *c != '$').collect();
    let n = s.bytes().take_while(u8::is_ascii_alphabetic).count();
    if n == 0 || n > 3 {
        return None;
    }
    let column = s[..n].bytes().fold(0u32, |a, b| a * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1) - 1;
    let row: u32 = s[n..].parse().ok().filter(|r| (1..=MAX_ROWS).contains(r))?;
    Some((row - 1, u16::try_from(column).ok()?))
}

impl Range {
    fn of(sheet: usize, a: (u32, u16), b: (u32, u16)) -> Self {
        Self { sheet, top: a.0.min(b.0), left: a.1.min(b.1), bottom: a.0.max(b.0), right: a.1.max(b.1) }
    }

    /// `A1:D4`, as WP writes it.
    pub fn name(&self) -> String {
        format!("{}{}:{}{}", column_name(self.left), self.top + 1, column_name(self.right), self.bottom + 1)
    }
}

impl Sheet {
    /// The cells in use, from A1.
    pub fn used(&self, sheet: usize) -> Range {
        let bottom = self.cells.keys().next_back().map_or(0, |k| k.0);
        Range { sheet, top: 0, left: 0, bottom, right: self.cells.keys().map(|k| k.1).max().unwrap_or(0) }
    }

    fn put(&mut self, row: u32, column: u16, cell: SheetCell) {
        if cell.text.is_empty() {
            return;
        }
        self.left = self.left.and_then(|(n, bytes)| Some((n.checked_sub(1)?, bytes.checked_sub(cell.text.len())?)));
        if self.left.is_some() {
            self.cells.insert((row, column), cell);
        }
    }

    fn new(name: String) -> Self {
        Self { name, left: Some((MAX_CELLS, MAX_TEXT)), ..Self::default() }
    }

    fn full(&self) -> bool {
        self.left.is_none()
    }
}

impl Book {
    pub fn read(bytes: &[u8]) -> Result<Self, SheetError> {
        let book = if bytes.starts_with(b"PK\x03\x04") {
            xlsx(bytes).ok_or(SheetError::Damaged)?
        } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            let ole = Ole::open(bytes).ok_or(SheetError::Damaged)?;
            if ole.has("EncryptedPackage") {
                return Err(SheetError::Encrypted);
            }
            let stream = ole.stream("Workbook").or_else(|| ole.stream("Book")).ok_or(SheetError::Unknown)?;
            xls(&stream)?
        } else if bytes.len() > 6 && bytes[0] == 0 && matches!(bytes[1], 0) && bytes[2] == 2 && bytes[3] == 0 {
            lotus(bytes)
        } else if bytes.len() > 8 && bytes[0] == 9 && matches!(bytes[1], 0 | 2 | 4 | 8) {
            xls(bytes)?
        } else if bytes.iter().take(4096).any(|b| *b == 0) && !matches!(bytes, [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..]) {
            return Err(SheetError::Unknown);
        } else {
            csv(bytes)
        };
        if book.sheets.iter().any(Sheet::full) {
            return Err(SheetError::TooLarge);
        }
        if book.sheets.is_empty() {
            return Err(SheetError::Damaged);
        }
        Ok(book)
    }

    /// A range typed by the user: a name of the file, `A1:D4`, `A1.D4`, `Sheet2!A1:B2`, the name of
    /// a sheet, or nothing for the first sheet with cells.
    pub fn range(&self, s: &str) -> Option<Range> {
        let s = s.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("<spreadsheet>") {
            let n = self.sheets.iter().position(|x| !x.cells.is_empty()).unwrap_or(0);
            return Some(self.sheets.get(n)?.used(n));
        }
        if let Some((_, r)) = self.names.iter().find(|(n, _)| n.eq_ignore_ascii_case(s)) {
            return Some(*r);
        }
        let sheet_of = |name: &str| {
            let name = name.trim_matches('\'');
            self.sheets.iter().position(|x| x.name.eq_ignore_ascii_case(name))
        };
        let (sheet, cells) = match s.rsplit_once('!') {
            Some((name, cells)) => (sheet_of(name)?, cells),
            None => match sheet_of(s) {
                Some(n) => return Some(self.sheets[n].used(n)),
                None => (self.sheets.iter().position(|x| !x.cells.is_empty()).unwrap_or(0), s),
            },
        };
        let (a, b) = cells.split_once(':').or_else(|| cells.split_once("..")).or_else(|| cells.split_once('.')).unwrap_or((cells, cells));
        Some(Range::of(sheet, cell_name(a)?, cell_name(b)?))
    }

    /// The name of a range with its sheet, if it is not on the first one in use.
    pub fn range_name(&self, r: &Range) -> String {
        let first = self.sheets.iter().position(|x| !x.cells.is_empty()).unwrap_or(0);
        match self.sheets.get(r.sheet) {
            Some(s) if r.sheet != first => format!("{}!{}", s.name, r.name()),
            _ => r.name(),
        }
    }

    pub fn cell(&self, r: &Range, row: u32, column: u16) -> Option<&SheetCell> {
        self.sheets.get(r.sheet)?.cells.get(&(row, column))
    }

    /// The list of the dialog: the whole spreadsheet, the other sheets, and the names.
    pub fn choices(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if let Some(r) = self.range("") {
            out.push(("<Spreadsheet>".to_string(), self.range_name(&r)));
        }
        for (i, s) in self.sheets.iter().enumerate().filter(|(_, s)| !s.cells.is_empty()).skip(1) {
            out.push((s.name.clone(), format!("{}!{}", s.name, s.used(i).name())));
        }
        out.extend(self.names.iter().map(|(n, r)| (n.clone(), self.range_name(r))));
        out
    }
}

// ------------------------------------------------------------------------ CSV

fn csv(bytes: &[u8]) -> Book {
    let text = crate::convert::decode_text_bytes(bytes).replace("\r\n", "\n").replace('\r', "\n");
    // The separator is the one that the first line has most of.
    let first = text.lines().next().unwrap_or("");
    let separator = [',', ';', '\t'].into_iter().max_by_key(|c| (first.matches(*c).count(), *c == ',')).unwrap_or(',');
    let mut sheet = Sheet::new("Sheet1".into());
    let (mut row, mut column, mut field, mut quoted) = (0u32, 0u16, String::new(), false);
    let mut put = |row, column, field: &mut String| {
        let text = std::mem::take(field);
        let number = plain_number(&text);
        let align = if number.is_some() { CellAlign::Right } else { CellAlign::Left };
        sheet.put(row, column, SheetCell { text, align, number });
    };
    let mut letters = text.chars().peekable();
    while let Some(c) = letters.next() {
        match c {
            '"' if quoted && letters.peek() == Some(&'"') => {
                letters.next();
                field.push('"');
            }
            '"' if quoted || field.is_empty() => quoted = !quoted,
            c if c == separator && !quoted => {
                put(row, column, &mut field);
                column = column.saturating_add(1);
            }
            '\n' if !quoted => {
                put(row, column, &mut field);
                row += 1;
                column = 0;
            }
            c => field.push(c),
        }
    }
    put(row, column, &mut field);
    Book { sheets: vec![sheet], names: Vec::new() }
}

/// A number as people write it: `1,234.50`, `-3`, `$12`, `15%`.
fn plain_number(s: &str) -> Option<f64> {
    let t = s.trim();
    let t = t.strip_suffix('%').unwrap_or(t);
    let digits: String = t.chars().filter(|c| !matches!(c, '$' | ',' | '€' | '£')).collect();
    let good = digits.bytes().any(|b| b.is_ascii_digit())
        && digits.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'e' | b'E'));
    good.then(|| digits.parse().ok())?
}

// --------------------------------------------------------------------- numbers

/// A number without a format: up to ten digits behind the point.
pub fn general(v: f64) -> String {
    if !v.is_finite() {
        return "ERR".into();
    }
    let a = v.abs();
    if a != 0.0 && !(1e-9..1e15).contains(&a) {
        let s = format!("{v:.5e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = m.trim_end_matches('0').trim_end_matches('.');
        let (sign, digits) = e.strip_prefix('-').map_or(("+", e), |d| ("-", d));
        return format!("{m}E{sign}{digits:0>2}");
    }
    let whole = format!("{a:.0}").len();
    let s = format!("{v:.*}", 11usize.saturating_sub(whole).min(10));
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.to_string() }
}

fn grouped(v: f64, decimals: usize, commas: bool) -> String {
    let s = format!("{:.*}", decimals.min(30), v.abs());
    let (whole, part) = s.split_once('.').unwrap_or((&s, ""));
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if commas && i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if !part.is_empty() {
        out.push('.');
        out.push_str(part);
    }
    out
}

/// A day number of 1-2-3 and Excel (1 is 1900-01-01, and 1900 had a February 29 in them) with
/// its time, in the letters of `pattern`.
fn date(v: f64, pattern: &str, from_1904: bool) -> String {
    let v = if from_1904 { v + 1462.0 } else { v };
    if !(0.0..3_000_000.0).contains(&v) {
        return general(v);
    }
    let seconds = ((v.fract() * 86_400.0).round() as i64).min(86_399);
    let day = v.trunc() as i64;
    let (year, month, d, weekday) = crate::wp5_import::civil_date(day - if day > 59 { 25_569 } else { 25_568 });
    let (h, mi, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let half = pattern.to_ascii_lowercase().contains("am/pm") || pattern.to_ascii_lowercase().contains("a/p");
    let letters: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let (mut i, mut after_hour) = (0, false);
    while i < letters.len() {
        let c = letters[i].to_ascii_lowercase();
        let n = letters[i..].iter().take_while(|x| x.to_ascii_lowercase() == c).count();
        let two = |v: i64| if n >= 2 { format!("{v:02}") } else { v.to_string() };
        match c {
            'y' => out.push_str(&if n > 2 { format!("{year:04}") } else { format!("{:02}", year.rem_euclid(100)) }),
            'm' => {
                let rest: String = letters[i + n..].iter().collect::<String>().to_ascii_lowercase();
                let before_seconds = rest.trim_start_matches([':', '.', ' ', '\\']).starts_with('s');
                let name = MONTHS[(month.clamp(1, 12)) - 1];
                match n {
                    1 | 2 if after_hour || before_seconds => out.push_str(&two(mi)),
                    1 | 2 => out.push_str(&two(month as i64)),
                    3 => out.push_str(&name[..3]),
                    _ => out.push_str(name),
                }
                after_hour = false;
            }
            'd' => match n {
                1 | 2 => out.push_str(&two(d)),
                3 => out.push_str(&DAYS[weekday % 7][..3]),
                _ => out.push_str(DAYS[weekday % 7]),
            },
            'h' => {
                out.push_str(&two(if half { (h + 11) % 12 + 1 } else { h }));
                after_hour = true;
            }
            's' => out.push_str(&two(s)),
            'a' if letters[i..].iter().take(5).collect::<String>().eq_ignore_ascii_case("am/pm") => {
                out.push_str(if h < 12 { "AM" } else { "PM" });
                i += 5;
                continue;
            }
            '"' => {
                let end = letters[i + 1..].iter().position(|x| *x == '"').map_or(letters.len(), |p| i + 1 + p);
                out.extend(&letters[i + 1..end]);
                i = end + 1;
                continue;
            }
            '\\' => {
                out.extend(letters.get(i + 1));
                i += 2;
                continue;
            }
            '[' => {
                i = letters[i..].iter().position(|x| *x == ']').map_or(letters.len(), |p| i + p + 1);
                continue;
            }
            '_' | '*' => {
                i += 2;
                continue;
            }
            '@' | ';' => {}
            _ => out.extend(&letters[i..i + n]),
        }
        i += n;
    }
    out.trim().to_string()
}

/// A number in a format of Excel (`#,##0.00`, `0%`, `m/d/yy`, `$#,##0_);($#,##0)`).
pub fn formatted(v: f64, format: &str, from_1904: bool) -> String {
    if format.is_empty() || format.eq_ignore_ascii_case("general") || !v.is_finite() {
        return general(v);
    }
    // Sections for numbers above, below and at zero.
    let mut sections = Vec::new();
    let (mut quoted, mut start) = (false, 0);
    for (i, c) in format.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                sections.push(&format[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    sections.push(&format[start..]);
    let (section, signed) = match sections.len() {
        0 | 1 => (format, v < 0.0),
        2 => if v < 0.0 { (sections[1], false) } else { (sections[0], false) },
        _ => if v < 0.0 { (sections[1], false) } else if v == 0.0 { (sections[2], false) } else { (sections[0], false) },
    };
    if section.trim().eq_ignore_ascii_case("general") {
        return general(v);
    }
    let bare: String = {
        let (mut out, mut quoted, mut skip, mut bracket) = (String::new(), false, false, false);
        for c in section.chars() {
            match c {
                _ if skip => skip = false,
                '"' => quoted = !quoted,
                '[' if !quoted => bracket = true,
                ']' if bracket => bracket = false,
                _ if quoted || bracket => {}
                '\\' | '_' | '*' => skip = true,
                c => out.push(c),
            }
        }
        out
    };
    let holds = |letters: &str| bare.to_ascii_lowercase().chars().any(|c| letters.contains(c));
    let digits = bare.chars().any(|c| matches!(c, '0' | '#' | '?'));
    if holds("ymdhs") && !(digits && bare.contains(['E', 'e'])) {
        return date(v, section, from_1904);
    }
    if !digits && !bare.contains('@') {
        // Only text, such as "-" for zero.
        return literal(section);
    }
    let percent = bare.matches('%').count();
    let mut value = v * 100f64.powi(percent as i32);
    let pattern: String = bare.chars().filter(|c| matches!(c, '0' | '#' | '?' | '.' | ',' | 'E' | 'e' | '+')).collect();
    if let Some(at) = pattern.find(['E', 'e']) {
        let decimals = pattern[..at].split_once('.').map_or(0, |p| p.1.len());
        let s = format!("{:.*e}", decimals, value);
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let (sign, e) = e.strip_prefix('-').map_or(("+", e), |d| ("-", d));
        return format!("{m}E{sign}{e:0>2}");
    }
    let (whole, part) = pattern.split_once('.').unwrap_or((&pattern, ""));
    // Commas behind the last digit divide by a thousand each.
    let scaled = pattern.len() - pattern.trim_end_matches(',').len() + if part.is_empty() { 0 } else { whole.len() - whole.trim_end_matches(',').len() };
    value /= 1000f64.powi(scaled as i32);
    let commas = whole.trim_end_matches(',').contains(',');
    let must = part.bytes().filter(|b| *b == b'0').count();
    let may = part.bytes().filter(|b| matches!(b, b'0' | b'#' | b'?')).count();
    let mut number = grouped(value, may, commas);
    while may > must && number.contains('.') && number.ends_with('0') && number.len() - number.find('.').unwrap_or(0) - 1 > must {
        number.pop();
    }
    if number.ends_with('.') {
        number.pop();
    }
    if !whole.contains('0') && number.starts_with("0.") {
        number.remove(0);
    }
    // The text in front of the digits and behind them.
    let mut out = String::new();
    let (mut quoted, mut done) = (false, false);
    let mut letters = section.chars();
    while let Some(c) = letters.next() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => out.push(c),
            '\\' => out.extend(letters.next()),
            '_' | '*' => {
                letters.next();
            }
            '[' => {
                // `[$EUR-407]` holds a currency sign, other brackets a colour or a condition.
                let inner: String = letters.by_ref().take_while(|x| *x != ']').collect();
                if let Some(sign) = inner.strip_prefix('$') {
                    out.push_str(sign.split('-').next().unwrap_or(""));
                }
            }
            '0' | '#' | '?' | '.' | ',' => {
                if !done {
                    if signed && value != 0.0 {
                        out.insert(0, '-');
                    }
                    out.push_str(&number);
                    done = true;
                }
            }
            _ => out.push(c),
        }
    }
    out.trim().to_string()
}

fn literal(section: &str) -> String {
    let mut out = String::new();
    let mut letters = section.chars();
    while let Some(c) = letters.next() {
        match c {
            '"' => {}
            '\\' => out.extend(letters.next()),
            '_' | '*' => {
                letters.next();
            }
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

fn number_cell(v: f64, format: &str, from_1904: bool, align: Option<CellAlign>) -> SheetCell {
    SheetCell { text: formatted(v, format, from_1904), align: align.unwrap_or(CellAlign::Right), number: Some(v) }
}

// --------------------------------------------------------- Lotus 1-2-3, WKS and WK1

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?))
}

fn f64_at(b: &[u8], o: usize) -> Option<f64> {
    Some(f64::from_le_bytes(b.get(o..o.checked_add(8)?)?.try_into().ok()?))
}

/// A format byte of 1-2-3 as a format of Excel: bits 4-6 the kind, bits 0-3 the decimals.
fn lotus_format(f: u8) -> String {
    let n = usize::from(f & 15);
    let digits = |base: &str| if n == 0 { base.to_string() } else { format!("{base}.{}", "0".repeat(n)) };
    match f >> 4 & 7 {
        0 => digits("0"),
        1 => digits("0") + "E+00",
        2 => format!("${0};(${0})", digits("#,##0")),
        3 => digits("0") + "%",
        4 => format!("{0};({0})", digits("#,##0")),
        7 => match n {
            2 => "dd-mmm-yy".into(),
            3 => "dd-mmm".into(),
            4 => "mmm-yy".into(),
            7 => "hh:mm:ss AM/PM".into(),
            8 => "hh:mm AM/PM".into(),
            9 => "mm/dd/yy".into(),
            10 => "mm/dd".into(),
            11 => "hh:mm:ss".into(),
            12 => "hh:mm".into(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

fn lotus(b: &[u8]) -> Book {
    let mut sheet = Sheet::new("A".into());
    let mut names = Vec::new();
    let mut i = 0;
    let text = |b: &[u8]| -> String {
        b.iter().take_while(|c| **c != 0).map(|c| if *c < 0x80 { char::from(*c) } else { codepage::letter(437, *c) }).collect()
    };
    while let (Some(kind), Some(size)) = (u16_at(b, i), u16_at(b, i + 2)) {
        let Some(r) = b.get(i + 4..i + 4 + usize::from(size)) else { break };
        i += 4 + usize::from(size);
        match kind {
            1 => break,
            8 => {
                if let (Some(c), Some(w)) = (u16_at(r, 0), r.get(2)) {
                    sheet.widths.insert(c, u16::from(*w));
                }
            }
            11 if r.len() >= 24 => {
                let at = |k: usize| u16_at(r, 16 + 2 * k).unwrap_or(0);
                names.push((text(&r[..16]), Range::of(0, (at(1).into(), at(0)), (at(3).into(), at(2)))));
            }
            13..=16 if r.len() > 5 => {
                let (format, column, row) = (r[0], u16_at(r, 1).unwrap_or(0), u16_at(r, 3).unwrap_or(0));
                let cell = match kind {
                    13 => u16_at(r, 5).map(|v| number_cell(f64::from(v as i16), &lotus_format(format), false, None)),
                    14 | 16 => f64_at(r, 5).map(|v| number_cell(v, &lotus_format(format), false, None)),
                    _ => {
                        let t = text(&r[5..]);
                        let (align, t) = match t.chars().next() {
                            Some('\'') => (CellAlign::Left, &t[1..]),
                            Some('"') => (CellAlign::Right, &t[1..]),
                            Some('^') => (CellAlign::Center, &t[1..]),
                            // A letter to fill the cell with.
                            Some('\\') => (CellAlign::Left, ""),
                            _ => (CellAlign::Left, t.as_str()),
                        };
                        Some(SheetCell { text: t.to_string(), align, number: None })
                    }
                };
                if let Some(c) = cell {
                    sheet.put(row.into(), column, c);
                }
            }
            _ => {}
        }
    }
    names.retain(|(n, _)| !n.is_empty());
    Book { sheets: vec![sheet], names }
}

// ---------------------------------------------------------------- Excel 2 to 2003

/// Formats that Excel has without writing them.
fn built_in(n: u16) -> &'static str {
    match n {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 | 6 => "$#,##0;($#,##0)",
        7 | 8 => "$#,##0.00;($#,##0.00)",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "0.00",
        13 => "0.00",
        14 => "m/d/yyyy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yyyy h:mm",
        37 | 38 => "#,##0;(#,##0)",
        39 | 40 => "#,##0.00;(#,##0.00)",
        41 => "#,##0;(#,##0);\"-\"",
        42 => "$#,##0;($#,##0);\"-\"",
        43 => "#,##0.00;(#,##0.00);\"-\"",
        44 => "$#,##0.00;($#,##0.00);\"-\"",
        45 => "mm:ss",
        46 => "h:mm:ss",
        47 => "mm:ss",
        48 => "0.0E+0",
        49 => "@",
        _ => "",
    }
}

/// Records of a BIFF stream from `at` on.
fn records(b: &[u8], mut at: usize) -> impl Iterator<Item = (u16, &[u8], usize)> {
    std::iter::from_fn(move || {
        let (kind, size) = (u16_at(b, at)?, usize::from(u16_at(b, at + 2)?));
        let body = b.get(at + 4..at + 4 + size)?;
        at += 4 + size;
        Some((kind, body, at))
    })
}

/// A text of Excel 97: `n` letters with flags, whose bytes go on in Continue records.
struct Parts<'a> {
    parts: Vec<&'a [u8]>,
    part: usize,
    at: usize,
}

impl Parts<'_> {
    fn byte(&mut self) -> Option<u8> {
        while self.at >= self.parts.get(self.part)?.len() {
            self.part += 1;
            self.at = 0;
        }
        self.at += 1;
        Some(self.parts[self.part][self.at - 1])
    }

    fn word(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes([self.byte()?, self.byte()?]))
    }

    fn text(&mut self) -> Option<String> {
        let n = self.word()?;
        let flags = self.byte()?;
        let runs = if flags & 8 != 0 { self.word()? } else { 0 };
        let more = if flags & 4 != 0 { u32::from(self.word()?) | u32::from(self.word()?) << 16 } else { 0 };
        let mut wide = flags & 1 != 0;
        let mut units = Vec::new();
        for _ in 0..n {
            // A new record begins with its own flag.
            if self.at >= self.parts.get(self.part)?.len() && self.part + 1 < self.parts.len() {
                self.part += 1;
                self.at = 0;
                wide = self.byte()? & 1 != 0;
            }
            units.push(if wide { self.word()? } else { self.byte()?.into() });
        }
        for _ in 0..u64::from(runs) * 4 + u64::from(more) {
            if self.byte().is_none() {
                break;
            }
        }
        Some(String::from_utf16_lossy(&units))
    }
}

/// A text in one record; `wide` texts (Excel 97) have a flag byte behind their length.
fn short_text(b: &[u8], n: usize, flagged: bool, page: u32) -> String {
    if flagged {
        match b.split_first() {
            Some((f, rest)) if f & 1 != 0 => {
                let units: Vec<u16> = rest.chunks_exact(2).take(n).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                String::from_utf16_lossy(&units)
            }
            Some((_, rest)) => rest.iter().take(n).map(|c| char::from(*c)).collect(),
            None => String::new(),
        }
    } else {
        b.iter().take(n).map(|c| if *c < 0x80 { char::from(*c) } else { codepage::letter(page, *c) }).collect()
    }
}

/// The short form of a number: 30 bits and whether it is whole and in hundredths.
fn packed_number(v: u32) -> f64 {
    let n = if v & 2 != 0 { f64::from((v as i32) >> 2) } else { f64::from_bits(u64::from(v & !3) << 32) };
    if v & 1 != 0 { n / 100.0 } else { n }
}

#[derive(Default)]
struct Styles {
    /// Format and alignment of each XF record.
    forms: Vec<(u16, Option<CellAlign>)>,
    formats: BTreeMap<u16, String>,
    from_1904: bool,
}

impl Styles {
    fn cell(&self, v: f64, form: u16) -> SheetCell {
        let (n, align) = self.forms.get(usize::from(form)).copied().unwrap_or_default();
        let format = self.formats.get(&n).map_or_else(|| built_in(n), String::as_str);
        number_cell(v, format, self.from_1904, align)
    }

    fn text(&self, text: String, form: u16) -> SheetCell {
        let align = self.forms.get(usize::from(form)).and_then(|f| f.1).unwrap_or_default();
        SheetCell { text, align, number: None }
    }
}

fn xls(b: &[u8]) -> Result<Book, SheetError> {
    let mut styles = Styles::default();
    let mut book = Book::default();
    let mut shared: Vec<String> = Vec::new();
    let mut page = 1252;
    // Where the sheets start; Excel 2 to 4 files are one sheet.
    let mut places: Vec<(usize, String, usize)> = Vec::new();
    let mut sheets = 0;
    let mut names: Vec<(String, Vec<u8>)> = Vec::new();
    let mut external: Vec<u16> = Vec::new();
    let version = match b.get(1) {
        Some(0) => 2,
        Some(2) => 3,
        Some(4) => 4,
        _ if u16_at(b, 4) == Some(0x0600) => 8,
        _ => 5,
    };
    let list: Vec<(u16, &[u8], usize)> = records(b, 0).take(2_000_000).collect();
    let mut depth = 0;
    for (i, &(kind, r, _)) in list.iter().enumerate() {
        match kind {
            0x0009 | 0x0209 | 0x0409 | 0x0809 => depth += 1,
            0x000A => {
                depth -= 1;
                if version >= 5 && depth == 0 {
                    break;
                }
            }
            0x002F => return Err(SheetError::Encrypted),
            0x0042 => page = match u16_at(r, 0) {
                Some(0x8000) => 10_000,
                Some(0x8001 | 1200) | None => 1252,
                Some(n) => n.into(),
            },
            0x0022 => styles.from_1904 = u16_at(r, 0) == Some(1),
            0x0085 if r.len() > 7 => {
                if r[5] == 0 {
                    let at = u32_at(r, 0).unwrap_or(0) as usize;
                    places.push((at, short_text(&r[7..], r[6].into(), version == 8, page), sheets));
                }
                sheets += 1;
            }
            0x041E if version >= 5 && r.len() > 3 => {
                let n = u16_at(r, 0).unwrap_or(0);
                let t = match version {
                    8 => short_text(&r[4..], u16_at(r, 2).unwrap_or(0).into(), true, page),
                    _ => short_text(&r[3..], r[2].into(), false, page),
                };
                styles.formats.insert(n, t);
            }
            0x001E | 0x041E if r.len() > 1 => {
                // Numbered by their order before version 5.
                let skip = if version == 4 { 2 } else { 0 };
                let t = short_text(r.get(skip + 1..).unwrap_or(&[]), r.get(skip).copied().unwrap_or(0).into(), false, page);
                let n = styles.formats.len() as u16;
                styles.formats.insert(n, t);
            }
            0x00E0 if r.len() > 7 => {
                let align = if version == 8 { r[6] & 7 } else { r[6] & 7 };
                styles.forms.push((u16_at(r, 2).unwrap_or(0), horizontal(align)));
            }
            0x0443 | 0x0243 if r.len() > 4 => {
                let align = if version == 4 { r[4] & 7 } else { r[4] & 7 };
                styles.forms.push((r[1].into(), horizontal(align)));
            }
            0x0043 if r.len() > 3 => styles.forms.push(((r[2] & 0x3F).into(), horizontal(r[3] & 7))),
            0x0017 if version == 8 => {
                let n = usize::from(u16_at(r, 0).unwrap_or(0));
                external = (0..n).map(|k| u16_at(r, 2 + 6 * k + 2).unwrap_or(0)).collect();
            }
            0x0018 | 0x0218 if r.len() > 14 && version >= 5 => {
                let (flags, n, size) = (u16_at(r, 0).unwrap_or(0), usize::from(r[3]), usize::from(u16_at(r, 4).unwrap_or(0)));
                let wide = version == 8 && r[14] & 1 != 0;
                let bytes = if version == 8 { 1 + n * if wide { 2 } else { 1 } } else { n };
                // Not the hidden ones and those of Excel itself.
                if flags & 0x21 == 0 {
                    let formula = r.get(14 + bytes..(14 + bytes + size).min(r.len())).unwrap_or(&[]).to_vec();
                    names.push((short_text(&r[14..], n, version == 8, page), formula));
                }
            }
            0x00FC if r.len() > 8 => {
                let mut parts = vec![&r[8..]];
                parts.extend(list[i + 1..].iter().take_while(|x| x.0 == 0x003C).map(|x| x.1));
                let mut p = Parts { parts, part: 0, at: 0 };
                while shared.len() < 2_000_000 {
                    let Some(t) = p.text() else { break };
                    shared.push(t);
                }
            }
            _ => {}
        }
    }
    if places.is_empty() {
        places.push((0, "Sheet1".into(), 0));
    }
    let mut left = Some((MAX_CELLS, MAX_TEXT));
    // Names count all sheets, charts among them.
    let mut order = BTreeMap::new();
    for (at, name, n) in places.into_iter().take(1000) {
        let mut sheet = Sheet { name, left, ..Sheet::default() };
        xls_sheet(b, at, &mut sheet, version, page, &styles, &shared);
        left = sheet.left;
        order.insert(n, book.sheets.len());
        book.sheets.push(sheet);
        if left.is_none() {
            return Ok(book);
        }
    }
    for (name, formula) in names {
        // One area: `3B sheet rows columns` in Excel 97, longer in 5.
        let range = match (version, formula.first()) {
            (8, Some(0x3B)) if formula.len() >= 11 => {
                let w = |o| u16_at(&formula, o).unwrap_or(0);
                let sheet = external.get(usize::from(w(1))).copied().unwrap_or(0);
                Some(Range::of(sheet.into(), (w(3).into(), w(7) & 0xFF), (w(5).into(), w(9) & 0xFF)))
            }
            (5, Some(0x3B)) if formula.len() >= 21 => {
                let w = |o| u16_at(&formula, o).unwrap_or(0);
                Some(Range::of(w(11).into(), ((w(15) & 0x3FFF).into(), formula[19].into()), ((w(17) & 0x3FFF).into(), formula[20].into())))
            }
            _ => None,
        };
        if let Some((r, &sheet)) = range.and_then(|r| Some((r, order.get(&r.sheet)?))) {
            book.names.push((name, Range { sheet, ..r }));
        }
    }
    Ok(book)
}

fn horizontal(n: u8) -> Option<CellAlign> {
    match n {
        1 => Some(CellAlign::Left),
        2 | 6 => Some(CellAlign::Center),
        3 => Some(CellAlign::Right),
        _ => None,
    }
}

fn xls_sheet(b: &[u8], at: usize, sheet: &mut Sheet, version: u8, page: u32, styles: &Styles, shared: &[String]) {
    let (mut depth, mut waiting) = (0, None);
    for (kind, r, _) in records(b, at) {
        let row = u32::from(u16_at(r, 0).unwrap_or(0));
        let column = u16_at(r, 2).unwrap_or(0);
        // Excel 2 has three bytes of its own where the others have the number of a style.
        let (form, head) = if version == 2 { ((r.get(4).copied().unwrap_or(0) & 0x3F).into(), 7) } else { (u16_at(r, 4).unwrap_or(0), 6) };
        let truth = |v: u8, error: u8| if error != 0 { "#ERR".to_string() } else if v != 0 { "TRUE".into() } else { "FALSE".into() };
        match kind {
            0x0009 | 0x0209 | 0x0409 | 0x0809 => depth += 1,
            0x000A => {
                depth -= 1;
                if depth <= 0 {
                    break;
                }
            }
            _ if depth > 1 => {}
            0x007D if r.len() >= 6 => {
                let w = u16_at(r, 4).unwrap_or(0) / 256;
                for c in u16_at(r, 0).unwrap_or(0)..=u16_at(r, 2).unwrap_or(0).min(255) {
                    sheet.widths.insert(c, w);
                }
            }
            0x0024 if r.len() >= 3 => {
                for c in r[0]..=r[1] {
                    sheet.widths.insert(c.into(), r[2].into());
                }
            }
            0x0002 if version == 2 => {
                if let Some(v) = u16_at(r, head) {
                    sheet.put(row, column, styles.cell(v.into(), form));
                }
            }
            0x0003 | 0x0203 => {
                if let Some(v) = f64_at(r, head) {
                    sheet.put(row, column, styles.cell(v, form));
                }
            }
            0x027E => {
                if let Some(v) = u32_at(r, 6) {
                    sheet.put(row, column, styles.cell(packed_number(v), form));
                }
            }
            0x00BD => {
                for (k, c) in r.get(4..).unwrap_or(&[]).chunks_exact(6).enumerate() {
                    if let (Some(form), Some(v)) = (u16_at(c, 0), u32_at(c, 2)) {
                        sheet.put(row, column.saturating_add(k as u16), styles.cell(packed_number(v), form));
                    }
                }
            }
            0x00FD => {
                if let Some(t) = u32_at(r, 6).and_then(|n| shared.get(n as usize)) {
                    sheet.put(row, column, styles.text(t.clone(), form));
                }
            }
            0x0004 | 0x0204 | 0x00D6 => {
                let t = match version {
                    2 => short_text(r.get(8..).unwrap_or(&[]), r.get(7).copied().unwrap_or(0).into(), false, page),
                    _ => short_text(r.get(8..).unwrap_or(&[]), u16_at(r, 6).unwrap_or(0).into(), version == 8, page),
                };
                sheet.put(row, column, styles.text(t, form));
            }
            0x0005 | 0x0205 if r.len() > head + 1 => {
                let cell = SheetCell { align: CellAlign::Center, ..styles.text(truth(r[head], r[head + 1]), form) };
                sheet.put(row, column, cell);
            }
            0x0006 | 0x0206 | 0x0406 => {
                let Some(v) = r.get(head..head + 8) else { continue };
                if v[6..] == [0xFF, 0xFF] {
                    match v[0] {
                        // The text of the result is the next record of texts.
                        0 => waiting = Some((row, column, form)),
                        1 => sheet.put(row, column, styles.text(truth(v[2], 0), form)),
                        2 => sheet.put(row, column, styles.text(truth(0, 1), form)),
                        _ => {}
                    }
                } else if let Some(v) = f64_at(r, head) {
                    sheet.put(row, column, styles.cell(v, form));
                }
            }
            0x0007 | 0x0207 => {
                if let Some((row, column, form)) = waiting.take() {
                    let t = match version {
                        2 => short_text(r.get(1..).unwrap_or(&[]), r.first().copied().unwrap_or(0).into(), false, page),
                        _ => short_text(r.get(2..).unwrap_or(&[]), u16_at(r, 0).unwrap_or(0).into(), version == 8, page),
                    };
                    sheet.put(row, column, styles.text(t, form));
                }
            }
            _ => {}
        }
        if sheet.full() {
            break;
        }
    }
}

// ------------------------------------------------------------------------ XLSX

fn xlsx(b: &[u8]) -> Option<Book> {
    let zip = Archive::open(b)?;
    let part = |name: &str| zip.file(name).and_then(|f| xml::parse(&f));
    let relations = |folder: &str, file: &str| -> Vec<(String, String)> {
        let Some(e) = part(&format!("{folder}_rels/{file}.rels")) else { return Vec::new() };
        let target = |t: &str| t.strip_prefix('/').map_or_else(|| format!("{folder}{t}"), str::to_string);
        e.elements().filter_map(|r| Some((r.attribute("Id")?.to_string(), target(r.attribute("Target")?)))).collect()
    };
    let root = relations("", ".");
    let main = root.iter().map(|r| r.1.clone()).find(|t| t.contains("workbook")).unwrap_or_else(|| "xl/workbook.xml".into());
    let (folder, file) = main.rsplit_once('/').map_or(("", main.as_str()), |(a, b)| (&main[..a.len() + 1], b));
    let workbook = part(&main)?;
    let targets = relations(folder, file);

    let mut styles = Styles { from_1904: false, ..Styles::default() };
    styles.from_1904 = workbook.child("workbookPr").and_then(|e| e.attribute("date1904")).is_some_and(|v| v == "1" || v == "true");
    if let Some(e) = part(&format!("{folder}styles.xml")) {
        for f in e.child("numFmts").into_iter().flat_map(Element::elements) {
            if let (Some(n), Some(t)) = (f.attribute("numFmtId").and_then(|n| n.parse().ok()), f.attribute("formatCode")) {
                styles.formats.insert(n, t.chars().take(MAX_FORMAT).collect());
            }
        }
        for f in e.child("cellXfs").into_iter().flat_map(Element::elements) {
            let align = f.child("alignment").and_then(|a| a.attribute("horizontal")).and_then(|a| match a {
                "left" => Some(CellAlign::Left),
                "center" | "centerContinuous" => Some(CellAlign::Center),
                "right" => Some(CellAlign::Right),
                _ => None,
            });
            styles.forms.push((f.attribute("numFmtId").and_then(|n| n.parse().ok()).unwrap_or(0), align));
        }
    }
    let rich = |e: &Element| -> String {
        // Runs of letters, but not the readings above Asian text.
        match e.child("t") {
            Some(t) => t.text(),
            None => e.elements().filter(|r| &*r.name == "r").filter_map(|r| r.child("t")).map(Element::text).collect(),
        }
    };
    let shared: Vec<String> = part(&format!("{folder}sharedStrings.xml")).map(|e| e.elements().map(rich).collect()).unwrap_or_default();

    let mut book = Book::default();
    let mut left = Some((MAX_CELLS, MAX_TEXT));
    for s in workbook.child("sheets")?.elements().take(1000) {
        let name = s.attribute("name").unwrap_or("").to_string();
        let mut sheet = Sheet { name, left, ..Sheet::default() };
        let id = s.attributes.iter().find(|(n, v)| &**n == "id" && !v.is_empty()).map(|a| a.1.clone());
        let data = targets.iter().find(|t| Some(&t.0) == id.as_ref()).and_then(|t| part(&t.1));
        let Some(data) = data else {
            book.sheets.push(sheet);
            continue;
        };
        for c in data.child("cols").into_iter().flat_map(Element::elements) {
            let n = |a: &str| c.attribute(a).and_then(|v| v.parse::<f64>().ok());
            if let (Some(a), Some(z), Some(w)) = (n("min"), n("max"), n("width")) {
                for k in (a.clamp(1.0, 16_384.0) as u16)..=(z.clamp(1.0, 256.0) as u16) {
                    sheet.widths.insert(k - 1, w.clamp(0.0, 255.0) as u16);
                }
            }
        }
        let mut row = 0u32;
        for r in data.child("sheetData").into_iter().flat_map(Element::elements) {
            row = r.attribute("r").and_then(|n| n.parse().ok()).filter(|n| (1..=MAX_ROWS).contains(n)).unwrap_or(row + 1);
            if row > MAX_ROWS {
                break;
            }
            let mut column = 0u16;
            for c in r.elements() {
                if sheet.full() {
                    break;
                }
                let at = c.attribute("r").and_then(cell_name).unwrap_or((row - 1, column));
                column = at.1.saturating_add(1);
                let form = c.attribute("s").and_then(|n| n.parse().ok()).unwrap_or(0);
                let value = c.child("v").map(Element::text).unwrap_or_default();
                let cell = match c.attribute("t").unwrap_or("n") {
                    "s" => value.trim().parse::<usize>().ok().and_then(|n| shared.get(n)).map(|t| styles.text(t.clone(), form)),
                    "inlineStr" => c.child("is").map(|e| styles.text(rich(e), form)),
                    "b" => {
                        let t = if value.trim() == "1" { "TRUE" } else { "FALSE" };
                        Some(SheetCell { align: CellAlign::Center, ..styles.text(t.into(), form) })
                    }
                    "str" | "e" | "d" => Some(styles.text(value, form)),
                    _ => value.trim().parse().ok().map(|v| styles.cell(v, form)),
                };
                if let Some(cell) = cell {
                    sheet.put(at.0, at.1, cell);
                }
            }
        }
        left = sheet.left;
        book.sheets.push(sheet);
        if left.is_none() {
            return Some(book);
        }
    }
    for n in workbook.child("definedNames").into_iter().flat_map(Element::elements) {
        let name = n.attribute("name").unwrap_or("").to_string();
        let text = n.text();
        if name.starts_with("_xlnm") || n.attribute("hidden").is_some_and(|h| h == "1" || h == "true") || !text.contains('!') || text.contains(',') {
            continue;
        }
        if let Some(r) = book.range(&text.replace('$', "")) {
            book.names.push((name, r));
        }
    }
    Some(book)
}
