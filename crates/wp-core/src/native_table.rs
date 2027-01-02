//! WP 8.1's native table attributes: lines, fills, alignment, row and column formats, number
//! types, formulas and floating cells.
//!
//! WP keeps them in the Table Define (`0xD4 0x2A`), Column (`0xD4 0x2C`) and Row/Cell
//! (`0xD0 0x0A..=0x10`) codes and in prefix packets for line styles (`0x42`), fills (`0x43`),
//! table borders (`0x44`) and names (`0x60`, `0x61`). The bytes were established from files that
//! WP 8.1 wrote; see `docs/re/25-native-tables.md`.

use crate::codes::{Token, 
    Attribute, BorderEdgeStyle, BorderLineStyle, FloatingCellDef, RawVariableFunction,
    TableCellSpan, TableCellStyle, TableVertAlign,
};
use crate::layout::{Justification, LayoutRule, RulePart};
use crate::native_formula::{decode_formula, encode_formula, encode_literal, literal_number};
use crate::portable_math;
use crate::table_formula::CellNumberFormat;
use crate::wpd::{WpdPrefix, PACKET_BORDER_STYLE, PACKET_FILL_STYLE};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Table Border packet: the four line styles around a table.
pub const PACKET_TABLE_BORDER: u8 = 0x44;
const PACKET_FLOATING_CELL_NAME: u8 = 0x60;
const PACKET_TABLE_NAME: u8 = 0x61;
const PACKET_TABLE_NUMBER: u8 = 0x66;
const PACKET_FLOATING_CELL_NUMBER: u8 = 0x67;

pub const DEFAULT_ROW_MARGIN_TOP: i32 = 100;
pub const DEFAULT_ROW_MARGIN_BOTTOM: i32 = 48;
/// Lowest row that is laid out; damaged files can ask for less.
pub const MIN_ROW_WPU: i32 = 12;

/// Row flags of gate `0x80`.
const ROW_SINGLE_LINE: u8 = 0x01;
const ROW_FIXED_HEIGHT: u8 = 0x02;
const ROW_HEADER: u8 = 0x04;
const ROW_DIVIDE: u8 = 0x08;

/// Cell flags of gate `0x84`.
const CELL_OWN_ATTRIBUTES: u8 = 0x01;
const CELL_OWN_JUSTIFICATION: u8 = 0x02;
const CELL_LOCKED: u8 = 0x80;
const CELL_NOT_CALCULATED: u8 = 0x40;

/// Index of a side in the prefix ID list of a cell code.
pub const TOP: usize = 0;
pub const LEFT: usize = 1;
pub const BOTTOM: usize = 2;
pub const RIGHT: usize = 3;
const FILL: usize = 4;

/// The bit of gate `0x8B` that turns off each side and the fill.
const NONE_BITS: [u8; 5] = [0x04, 0x01, 0x08, 0x02, 0x10];

fn word(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
}

/// Alignment of the text of a cell or column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellJustify {
    #[default]
    Left,
    Full,
    Center,
    Right,
    FullAll,
    Decimal,
}

impl CellJustify {
    fn from_code(code: u8) -> Self {
        [Self::Left, Self::Full, Self::Center, Self::Right, Self::FullAll, Self::Decimal]
            .get(usize::from(code))
            .copied()
            .unwrap_or_default()
    }

    fn code(self) -> u8 {
        self as u8
    }

    /// The paragraph justification to lay out with; decimal alignment is applied to each line.
    pub fn paragraph(self) -> Justification {
        Justification::from_wpd_code(self.code()).unwrap_or_default()
    }
}

/// Where a table stands between the margins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TablePosition {
    #[default]
    Left,
    Right,
    Center,
    /// Columns are widened to fill the space between the margins.
    Full,
    /// Distance of the left edge from the edge of the paper.
    Absolute(u16),
}

/// WP's three-byte number type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NumberType(pub [u8; 3]);

impl NumberType {
    pub fn decode(self) -> CellNumberFormat {
        let decimals = self.0[0] & 0x0F;
        match self.0[1] & 0x0F {
            1 => CellNumberFormat::Integer,
            2 => CellNumberFormat::Fixed(decimals),
            3 => CellNumberFormat::Percent(decimals),
            4 => CellNumberFormat::Currency(decimals),
            5 => CellNumberFormat::Accounting(decimals),
            6 => CellNumberFormat::Commas(decimals),
            7 => CellNumberFormat::Scientific(decimals),
            8 => CellNumberFormat::Date(decimals),
            9 => CellNumberFormat::Text,
            _ => CellNumberFormat::General,
        }
    }

    /// The bytes WP writes when the type is chosen, with the given number of decimals.
    pub fn encode(format: CellNumberFormat) -> Self {
        Self(match format {
            CellNumberFormat::General => [0, 0, 0],
            CellNumberFormat::Integer => [0, 0x81, 0],
            CellNumberFormat::Fixed(d) => [d & 0x0F, 0x82, 0],
            CellNumberFormat::Percent(d) => [d & 0x0F, 0x83, 0],
            CellNumberFormat::Currency(d) => [0x50 | d & 0x0F, 0xA4, 0],
            CellNumberFormat::Accounting(d) => [0x50 | d & 0x0F, 0xA5, 0x80],
            CellNumberFormat::Commas(d) => [0x50 | d & 0x0F, 0x86, 0],
            CellNumberFormat::Scientific(d) => [d & 0x0F, 0x47, 0],
            CellNumberFormat::Date(d) => [d & 0x0F, 0x08, 0],
            CellNumberFormat::Text => [0, 0x19, 0],
        })
    }

    /// `true` if `value`, rounded as this type does, reads as `shown`.
    fn shows(self, value: f64, shown: f64) -> bool {
        let half = 0.500_001;
        let tolerance = match self.decode() {
            CellNumberFormat::General if value.abs() >= 1.0 => value.abs() * 1e-11,
            // Fewer digits below 1, see `format_cell_number`.
            CellNumberFormat::General => (value - crate::table_formula::format_cell_number(value, CellNumberFormat::General).parse().unwrap_or(value)).abs() * 1.01 + 1e-15,
            CellNumberFormat::Percent(d) => half / portable_math::pow(10.0, f64::from(d) + 2.0),
            CellNumberFormat::Scientific(d) => value.abs() / portable_math::pow(10.0, d.into()),
            _ => half / portable_math::pow(10.0, (self.0[0] & 0x0F).into()),
        };
        (value - shown).abs() <= tolerance
    }

    /// Text WP shows for `value`, or `None` for types that are not computed here: dates, text
    /// and currencies other than the first one of WP's list.
    pub fn format(self, value: f64) -> Option<String> {
        let [flags, kind, currency] = self.0;
        let shows_currency = kind & 0x20 != 0;
        if !value.is_finite() || (shows_currency && currency & 0x7F != 0) {
            return None;
        }
        let format = self.decode();
        let mut text = match format {
            CellNumberFormat::Date(_) | CellNumberFormat::Text => return None,
            // Signs, commas and the currency symbol are added below.
            CellNumberFormat::Currency(d) | CellNumberFormat::Accounting(d) | CellNumberFormat::Commas(d) => {
                crate::table_formula::format_cell_number(value.abs(), CellNumberFormat::Fixed(d))
            }
            other => crate::table_formula::format_cell_number(value.abs(), other),
        };
        if flags & 0x10 != 0 {
            text = crate::table_formula::add_commas(&text);
        }
        if shows_currency {
            text.insert(0, '$');
        }
        let is_zero = !text.contains(|c: char| ('1'..='9').contains(&c));
        Some(match () {
            _ if flags & 0x80 != 0 => format!("{text} {}", if value >= 0.0 || is_zero { "CR" } else { "DR" }),
            _ if value >= 0.0 || is_zero => text,
            _ if flags & 0x40 != 0 => format!("({text})"),
            _ => format!("-{text}"),
        })
    }
}

/// The characters that numbers in tables are written with: `[Thousands Sep]` (`D4 01`) and
/// `[Dec/Align Char]` (`D4 00`) change them from their place in the text on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NumberMarks {
    pub thousands: char,
    pub decimal: char,
}

impl Default for NumberMarks {
    fn default() -> Self {
        Self { thousands: ',', decimal: '.' }
    }
}

impl NumberMarks {
    /// The marks in force from each code on, in the order of the text.
    pub(crate) fn all_of(tokens: &crate::TokenBuffer) -> Vec<(usize, Self)> {
        let mut now = Self::default();
        let mut out = Vec::new();
        for (i, tok) in tokens.non_chars() {
            let Token::RawVariable(v) = tok else { continue };
            match (v.thousands_separator(), v.decimal_align_char()) {
                (Some(c), _) => now.thousands = c,
                (None, Some(c)) => now.decimal = c,
                _ => continue,
            }
            out.push((i, now));
        }
        out
    }

    /// Those in force at token `at` of the text that gave `all`.
    pub(crate) fn at(all: &[(usize, Self)], at: usize) -> Self {
        let n = all.partition_point(|(i, _)| *i < at);
        n.checked_sub(1).map_or_else(Self::default, |k| all[k].1)
    }

    /// `text`, a number with `,` and `.`, with these marks.
    pub(crate) fn write(self, text: String) -> String {
        if self == Self::default() {
            return text;
        }
        let mark = |c| match c {
            ',' => self.thousands,
            '.' => self.decimal,
            c => c,
        };
        text.chars().map(mark).collect()
    }

    /// The number in `text`, which has these marks.
    pub(crate) fn read(self, text: &str) -> Option<f64> {
        if self == Self::default() {
            return crate::table_formula::parse_numeric_cell_text(text);
        }
        let plain: String = text
            .chars()
            .filter(|&c| c == self.decimal || c != self.thousands)
            .map(|c| if c == self.decimal { '.' } else { c })
            .collect();
        crate::table_formula::parse_numeric_cell_text(&plain)
    }
}

/// Narrowest column that is laid out; damaged files can ask for less.
pub(crate) const MIN_COLUMN_WPU: i32 = 12;

/// Follows the text WP keeps for Undo (`0xF1 0x00` .. `0xF1 0x01`). Old column definitions, rows
/// and cells in it are not part of the table.
#[derive(Debug, Default)]
pub(crate) struct UndoText(usize);

impl UndoText {
    /// Start inside `depth` nested hidden texts.
    pub(crate) fn at_depth(depth: usize) -> Self {
        Self(depth)
    }

    /// Whether `tok`, the next token of the stream, is kept for Undo.
    pub(crate) fn hides(&mut self, tok: &Token) -> bool {
        if let Token::RawFixed { code: 0xF1, payload } = tok {
            match payload.first() {
                Some(0) => self.0 += 1,
                Some(1) if self.0 > 0 => {
                    self.0 -= 1;
                    return true;
                }
                _ => {}
            }
        }
        self.0 > 0
    }
}

// ---- Row and cell codes ----

/// Editable form of a Row or Cell code. Everything not understood is written back unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CellCode {
    flags: u8,
    /// Top, left, bottom and right line and fill packets; `0` = not set.
    pids: Vec<u16>,
    /// The sized block before the attributes; it describes the cell that ends here.
    inner: Vec<u8>,
    gates: Vec<(u8, Vec<u8>)>,
    /// Bytes after the last attribute block that could be read.
    rest: Vec<u8>,
    deletable: Vec<u8>,
}

/// Length of the attribute block at the start of `nd`, including both gate bytes.
fn gate_len(nd: &[u8]) -> Option<usize> {
    let gate = *nd.first()?;
    let len = match gate {
        0x80 => 5,
        0x81 => usize::from(word(nd, 1)?),
        0x82 | 0x83 | 0x85 | 0x8C => 4,
        0x84 => 9,
        0x86 => 10,
        0x87 | 0x88 => 6,
        0x89 => 11,
        0x8B => 3,
        0x8A | 0x8D..=0x8F => 0,
        _ => return None,
    };
    if len >= 2 && nd.get(len - 1) == Some(&gate) {
        return Some(len);
    }
    // Blocks of another length, as in WP 6.0 files, end at the next gate byte.
    Some(nd[1..].iter().position(|&b| b == gate)? + 2)
}

/// Payload of one attribute block of a Row or Cell code, without decoding the rest.
fn find_gate(rv: &RawVariableFunction, gate: u8) -> Option<&[u8]> {
    if !(rv.is_table_row() || rv.is_table_cell()) {
        return None;
    }
    let (nd, _) = rv.non_deletable_and_deletable()?;
    let mut rest = nd.get(inner_len(nd)?..)?;
    while let Some(len) = gate_len(rest) {
        if rest[0] == gate {
            return Some(&rest[1..len - 1]);
        }
        rest = &rest[len..];
    }
    None
}

/// Length of the sized block at the start of a Row or Cell code, including its size.
fn inner_len(nd: &[u8]) -> Option<usize> {
    // WP 6 files have no inner block: its size is 0 and the attributes follow at once.
    let at = 2 + usize::from(word(nd, 0)?);
    if at > nd.len() || (at > 2 && nd[at - 1] != 0x20) {
        return nd.iter().position(|&b| b == 0x20).map(|i| i + 1);
    }
    Some(at)
}

pub(crate) fn cell_span(rv: &RawVariableFunction) -> TableCellSpan {
    match find_gate(rv, 0x85) {
        Some(&[cols, rows]) => TableCellSpan {
            covered_from_above: cols & 0x80 != 0,
            col_span: (cols & 0x7F).max(1),
            row_span: rows.max(1),
        },
        _ => TableCellSpan::default(),
    }
}

/// Format of the row that a Row code starts.
pub fn row_format(rv: &RawVariableFunction) -> RowFormat {
    let (flags, height) = match find_gate(rv, 0x80) {
        Some(&[flags, h0, h1]) => (flags, u16::from_le_bytes([h0, h1])),
        _ => (0, 0),
    };
    let margin = |gate| find_gate(rv, gate).and_then(|p| word(p, 0));
    RowFormat {
        fixed_height_wpu: (flags & ROW_FIXED_HEIGHT != 0).then_some(height),
        single_line: flags & ROW_SINGLE_LINE != 0,
        is_header: flags & ROW_HEADER != 0,
        divide_across_pages: flags & ROW_DIVIDE != 0,
        margin_top_wpu: margin(0x82),
        margin_bottom_wpu: margin(0x83),
    }
}

/// Attributes and alignment set on the cell itself; `None` = those of its column apply.
pub fn text_format(rv: &RawVariableFunction) -> CellText {
    decode_text_format(find_gate(rv, 0x84))
}

fn decode_text_format(gate: Option<&[u8]>) -> CellText {
    let [flags, just, valign, attrs @ ..]: [u8; 7] =
        gate.and_then(|p| p.try_into().ok()).unwrap_or_default();
    CellText {
        justify: (flags & CELL_OWN_JUSTIFICATION != 0).then(|| CellJustify::from_code(just & 0x0F)),
        attributes: (flags & CELL_OWN_ATTRIBUTES != 0).then(|| u32::from_le_bytes(attrs)),
        vert_align: match valign {
            1 => TableVertAlign::Bottom,
            2 => TableVertAlign::Center,
            _ => TableVertAlign::Top,
        },
        locked: flags & CELL_LOCKED != 0,
        ignore_calc: flags & CELL_NOT_CALCULATED != 0,
    }
}

/// Offset of the vertical position in the inner block: `01 <y u16> ..` after its size.
const PLACE: usize = 3;

/// Whether the first row of a table says where the table stands. WP always writes it; wordexact
/// did not until it also stopped writing the column count over the table position.
pub(crate) fn first_row_is_placed(code: &RawVariableFunction) -> bool {
    code.body.is_empty()
        || CellCode::parse(code).is_none_or(|c| c.inner.get(PLACE..PLACE + 6).is_none_or(|p| p.iter().any(|&b| b != 0)))
}

/// Give the first row of a table a position; WP replaces it when it formats the page.
pub(crate) fn place_first_row(code: &mut RawVariableFunction) {
    if !first_row_is_placed(code) {
        if let Some(mut c) = CellCode::parse(code) {
            c.inner[PLACE..PLACE + 2].copy_from_slice(&1200u16.to_le_bytes());
            *code = c.to_code(code);
        }
    }
}

/// Files wordexact wrote before it knew the format hold the column count where the position of
/// the table belongs. Their first row says nothing about its place on the page (`PLAIN_INNER`),
/// which WP's own files never leave out like that.
pub(crate) fn repair_table_positions(tokens: &mut [Token]) {
    let mut define = None;
    for i in 0..tokens.len() {
        let Token::RawVariable(rv) = &tokens[i] else { continue };
        if rv.is_table_def_on() {
            define = Some(i);
        } else if rv.is_table_row() || rv.is_table_cell() {
            let Some(at) = define.take() else { continue };
            if !CellCode::parse(rv).is_some_and(|c| c.is_from_wordexact(rv)) {
                continue;
            }
            if let Token::RawVariable(def) = &mut tokens[at] {
                let columns = def.table_column_count();
                let nd = def.non_deletable_and_deletable().map_or(&[][..], |(nd, _)| nd);
                let position = nd.get(1).copied().filter(|_| nd.len() == 18);
                if columns.is_some() && columns == position {
                    def.patch_non_deletable(1, &[0]);
                }
            }
            if let Token::RawVariable(row) = &mut tokens[i] {
                place_first_row(row);
            }
        }
    }
}

/// Inner block of a cell code that says nothing about the cell before it.
const PLAIN_INNER: [u8; 11] = [9, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0x20];

impl CellCode {
    /// WP's own full codes always say more about the cell before them.
    pub(crate) fn is_from_wordexact(&self, code: &RawVariableFunction) -> bool {
        !code.body.is_empty() && self.inner == PLAIN_INNER
    }

    pub fn parse(rv: &RawVariableFunction) -> Option<Self> {
        if !(rv.is_table_row() || rv.is_table_cell()) {
            return None;
        }
        if rv.body.is_empty() {
            // The one-byte form; attributes need the full one.
            return Some(Self { inner: PLAIN_INNER.to_vec(), ..Self::default() });
        }
        let (nd, deletable) = rv.non_deletable_and_deletable()?;
        let at = inner_len(nd)?;
        let mut gates = Vec::new();
        let mut rest = &nd[at..];
        while let Some(len) = gate_len(rest) {
            gates.push((rest[0], rest[1..len - 1].to_vec()));
            rest = &rest[len..];
        }
        Some(Self {
            flags: rv.flags()? & 0x7F,
            pids: rv.prefix_ids(),
            inner: nd[..at].to_vec(),
            gates,
            rest: rest.to_vec(),
            deletable: deletable.to_vec(),
        })
    }

    /// `rv` with the attributes of `self`.
    pub fn to_code(&self, rv: &RawVariableFunction) -> RawVariableFunction {
        if rv.body.is_empty() && Self::parse(rv).as_ref() == Some(self) {
            return rv.clone();
        }
        let used = self.pids.iter().rposition(|&p| p != 0).map_or(0, |i| i + 1);
        let mut body = vec![self.flags];
        if used > 0 {
            body[0] |= 0x80;
            body.push(used as u8);
            body.extend(self.pids[..used].iter().flat_map(|p| p.to_le_bytes()));
        }
        let mut nd = self.inner.clone();
        for (gate, payload) in &self.gates {
            nd.push(*gate);
            nd.extend(payload);
            nd.push(*gate);
        }
        nd.extend(&self.rest);
        body.extend((nd.len().min(usize::from(u16::MAX)) as u16).to_le_bytes());
        body.extend(nd.iter().take(usize::from(u16::MAX)));
        body.extend(&self.deletable);
        RawVariableFunction::new(rv.group, rv.subgroup, body)
    }

    pub fn gate(&self, gate: u8) -> Option<&[u8]> {
        self.gates.iter().find(|(g, _)| *g == gate).map(|(_, p)| p.as_slice())
    }

    /// Replace, add or remove one attribute block, keeping WP's ascending order.
    fn set_gate(&mut self, gate: u8, payload: Option<Vec<u8>>) {
        let at = self.gates.iter().position(|(g, _)| *g >= gate).unwrap_or(self.gates.len());
        let exists = self.gates.get(at).is_some_and(|(g, _)| *g == gate);
        match payload {
            Some(p) if exists => self.gates[at].1 = p,
            Some(p) => self.gates.insert(at, (gate, p)),
            None if exists => {
                self.gates.remove(at);
            }
            None => {}
        }
    }

    /// Forget what the code says about the cell before it, except its place on the page.
    pub(crate) fn drop_previous_cell(&mut self) {
        if self.inner.len() > 11 && self.inner[2] == 0x01 && self.inner[9..].contains(&0x01) {
            let place = 2 + 1 + 6;
            if self.inner.get(place) == Some(&0x01) {
                self.inner.truncate(place + 1);
                self.inner.push(0x20);
                let len = (self.inner.len() - 2) as u16;
                self.inner[..2].copy_from_slice(&len.to_le_bytes());
            }
        }
    }

    pub(crate) fn set_span(&mut self, span: TableCellSpan) {
        let above = if span.covered_from_above { 0x80 } else { 0 };
        self.set_gate(
            0x85,
            (span != TableCellSpan::default())
                .then(|| vec![span.col_span.clamp(1, 0x7F) | above, span.row_span.max(1)]),
        );
    }

    /// Remove the attributes that describe a row.
    pub(crate) fn drop_row_info(&mut self) {
        for gate in [0x80, 0x82, 0x83] {
            self.set_gate(gate, None);
        }
    }

    pub fn set_row_format(&mut self, f: &RowFormat) {
        let (old, height) = match self.gate(0x80) {
            Some([flags, h0, h1]) => (*flags, u16::from_le_bytes([*h0, *h1])),
            _ => (0, 0),
        };
        let mut flags = old & !(ROW_FIXED_HEIGHT | ROW_SINGLE_LINE | ROW_HEADER | ROW_DIVIDE);
        for (on, bit) in [
            (f.fixed_height_wpu.is_some(), ROW_FIXED_HEIGHT),
            (f.single_line, ROW_SINGLE_LINE),
            (f.is_header, ROW_HEADER),
            (f.divide_across_pages, ROW_DIVIDE),
        ] {
            flags |= if on { bit } else { 0 };
        }
        if flags != 0 || self.gate(0x80).is_some() {
            let [h0, h1] = f.fixed_height_wpu.unwrap_or(height).to_le_bytes();
            self.set_gate(0x80, Some(vec![flags, h0, h1]));
        }
        self.set_gate(0x82, f.margin_top_wpu.map(|m| m.to_le_bytes().to_vec()));
        self.set_gate(0x83, f.margin_bottom_wpu.map(|m| m.to_le_bytes().to_vec()));
    }

    fn alignment(&self) -> [u8; 7] {
        self.gate(0x84).and_then(|p| p.try_into().ok()).unwrap_or_default()
    }

    pub fn text_format(&self) -> CellText {
        decode_text_format(self.gate(0x84))
    }

    pub fn set_text_format(&mut self, t: &CellText) {
        let old = self.alignment();
        let mut new = old;
        new[0] &= !(CELL_OWN_ATTRIBUTES | CELL_OWN_JUSTIFICATION | CELL_LOCKED | CELL_NOT_CALCULATED);
        if let Some(j) = t.justify {
            new[0] |= CELL_OWN_JUSTIFICATION;
            new[1] = j.code();
        }
        if let Some(a) = t.attributes {
            new[0] |= CELL_OWN_ATTRIBUTES;
            new[3..].copy_from_slice(&a.to_le_bytes());
        }
        new[0] |= if t.locked { CELL_LOCKED } else { 0 };
        new[0] |= if t.ignore_calc { CELL_NOT_CALCULATED } else { 0 };
        new[2] = match t.vert_align {
            TableVertAlign::Top => 0,
            TableVertAlign::Bottom => 1,
            TableVertAlign::Center => 2,
        };
        if new != old {
            self.set_gate(0x84, (new != [0; 7]).then(|| new.to_vec()));
        }
    }

    pub fn number_type(&self) -> Option<NumberType> {
        self.gate(0x88)?.first_chunk::<3>().map(|b| NumberType(*b))
    }

    pub(crate) fn set_number_type(&mut self, number: NumberType) {
        let [a, b, c] = number.0;
        self.set_gate(0x88, Some(vec![a, b, c, 1]));
    }

    /// The formula or number of another cell; references move along.
    pub(crate) fn take_content_of(&mut self, other: &Self) {
        self.set_content(other.content().map(<[u8]>::to_vec));
        for gate in [0x89, 0x8C] {
            self.set_gate(gate, other.gate(gate).map(<[u8]>::to_vec));
        }
    }

    pub fn set_number_format(&mut self, format: CellNumberFormat) {
        if self.number_type().unwrap_or_default().decode() == format {
            return;
        }
        let [a, b, c] = NumberType::encode(format).0;
        self.set_gate(0x88, (format != CellNumberFormat::General).then(|| vec![a, b, c, 1]));
    }

    /// The stored formula, or the number typed into the cell, as WP tokens.
    fn content(&self) -> Option<&[u8]> {
        let p = self.gate(0x81)?;
        p.get(4..4 + usize::from(word(p, 2)?))
    }

    fn set_content(&mut self, tokens: Option<Vec<u8>>) {
        self.set_gate(
            0x81,
            tokens.map(|t| {
                let total = (t.len() as u16 + 8).to_le_bytes();
                let mut p = total.to_vec();
                p.extend((t.len() as u16).to_le_bytes());
                p.extend(t);
                p.extend(total);
                p
            }),
        );
    }

    /// The cell's formula, unless the cell only holds a number.
    pub fn formula(&self, row: usize, col: usize) -> Option<String> {
        let tokens = self.content()?;
        if literal_number(tokens).is_some() {
            return None;
        }
        decode_formula(tokens, row, col)
    }

    pub fn has_formula(&self) -> bool {
        self.content().is_some_and(|t| literal_number(t).is_none())
    }

    /// Store the same formula again for a cell that moved.
    pub(crate) fn rewrite_formula(&mut self, formula: &str, row: usize, col: usize) {
        if self.formula(row, col).as_deref() != Some(formula) {
            self.set_content(Some(encode_formula(formula, row, col)));
        }
    }

    pub fn set_formula(&mut self, formula: Option<&str>, row: usize, col: usize) {
        if self.formula(row, col).as_deref() == formula {
            return;
        }
        self.set_content(formula.map(|f| encode_formula(f, row, col)));
        self.set_gate(0x89, None);
        self.set_gate(0x8C, None);
    }

    pub fn value(&self) -> Option<f64> {
        self.gate(0x89)?.first_chunk().map(|b| f64::from_le_bytes(*b))
    }

    /// Store the result of a calculation: a value, `None` for a text or nothing, or one of WP's error
    /// numbers.
    pub fn set_result(&mut self, result: Result<Option<f64>, u16>) {
        let (value, error) = match result {
            Ok(None) => (None, None),
            Ok(Some(v)) => {
                let mut p = v.to_le_bytes().to_vec();
                p.push(0);
                (Some(p), None)
            }
            Err(e) => (None, Some(e.to_le_bytes().to_vec())),
        };
        self.set_gate(0x89, value);
        self.set_gate(0x8C, error);
    }

    /// Make the stored number match the text of a cell without a formula. WP calculates with the
    /// stored number, not with the text. Returns `true` if anything changed.
    pub(crate) fn sync_number(&mut self, text: &str, column: NumberType, marks: NumberMarks) -> bool {
        let kind = self.number_type().unwrap_or(column);
        if self.has_formula() || matches!(kind.decode(), CellNumberFormat::Text | CellNumberFormat::Date(_)) {
            return false;
        }
        let stored = self.value();
        let shown = marks.read(text);
        let same = match (stored, shown) {
            (None, None) => self.content().is_none(),
            (Some(v), Some(s)) => kind.shows(v, s),
            // A number in a form that is not read here, such as another currency.
            (Some(_), None) => text.contains(|c: char| c.is_ascii_digit()),
            (None, Some(_)) => false,
        };
        if same {
            return false;
        }
        self.set_content(shown.map(encode_literal));
        match shown {
            Some(v) => self.set_result(Ok(Some(v))),
            None => {
                self.set_gate(0x89, None);
                self.set_gate(0x8C, None);
            }
        }
        true
    }

    /// Set one side: `None` = the table's default line, a line of style `None` = no line.
    pub fn set_side(&mut self, side: usize, edge: Option<BorderEdgeStyle>, prefix: &mut WpdPrefix) {
        let hidden = edge.is_some_and(|e| e.style == BorderLineStyle::None);
        let pid = edge.filter(|_| !hidden).map_or(0, |e| prefix.add_line_style_packet(e));
        self.set_slot(side, pid, hidden);
    }

    fn set_slot(&mut self, slot: usize, pid: u16, hidden: bool) {
        if self.pids.len() <= slot && pid != 0 {
            self.pids.resize(slot + 1, 0);
        }
        if let Some(p) = self.pids.get_mut(slot) {
            *p = pid;
        }
        let mut none = self.gate(0x8B).and_then(|p| p.first().copied()).unwrap_or(0);
        none &= !NONE_BITS[slot];
        none |= if hidden { NONE_BITS[slot] } else { 0 };
        self.set_gate(0x8B, (none != 0).then(|| vec![none]));
    }

    /// Fill the cell with `rgb` at `shade` percent, or with nothing of its own.
    pub fn set_fill(&mut self, fill: Option<([u8; 3], u8)>, prefix: &mut WpdPrefix) {
        let pid = fill.map_or(0, |_| prefix.add_fill_style_packet());
        self.set_slot(FILL, pid, false);
        self.set_gate(
            0x86,
            fill.map(|([r, g, b], shade)| vec![r, g, b, shade.min(100), 0, 0, 0, 100]),
        );
    }

    /// Forget text, joins and what the code says about the cell before it.
    pub(crate) fn keep_only_look(&mut self) {
        self.inner = PLAIN_INNER.to_vec();
        self.deletable.clear();
        for gate in [0x81, 0x85, 0x89, 0x8C] {
            self.set_gate(gate, None);
        }
    }

    /// Take everything of the cell `from` but what belongs to its row and its place in the table.
    pub(crate) fn take_cell_from(&mut self, from: Option<&Self>) {
        const PLACE: [u8; 4] = [0x80, 0x82, 0x83, 0x85];
        self.gates.retain(|(gate, _)| PLACE.contains(gate));
        self.pids.clear();
        let Some(from) = from else { return };
        self.flags = from.flags;
        self.pids = from.pids.clone();
        for (gate, payload) in from.gates.iter().filter(|(gate, _)| !PLACE.contains(gate)) {
            self.set_gate(*gate, Some(payload.clone()));
        }
    }

    pub(crate) fn has_fill(&self) -> bool {
        self.pids.get(FILL).is_some_and(|&p| p != 0)
    }

    pub(crate) fn copy_fill(&mut self, from: &Self) {
        self.set_slot(FILL, from.pids.get(FILL).copied().unwrap_or(0), false);
        self.set_gate(0x86, from.gate(0x86).map(<[u8]>::to_vec));
    }

    /// The attributes of the cell as an editing dialog shows them.
    pub fn style(&self, prefix: Option<&WpdPrefix>, row: usize, col: usize) -> TableCellStyle {
        let look = self.look(prefix);
        let edge = |side: usize| match &look.sides[side] {
            Side::Default => None,
            Side::None => Some(BorderEdgeStyle::none()),
            Side::Line(l) => Some(l.edge()),
        };
        let text = self.text_format();
        TableCellStyle {
            border_top: edge(TOP),
            border_bottom: edge(BOTTOM),
            border_left: edge(LEFT),
            border_right: edge(RIGHT),
            fill_rgb: look.fill.flatten(),
            shading_pct: 0,
            vert_align: text.vert_align,
            formula: self.formula(row, col).map(|f| crate::native_formula::wp_notation(&f)),
            num_format: self.number_type().unwrap_or_default().decode(),
            locked: text.locked,
            ignore_calc: text.ignore_calc,
            justify: text.justify,
            attributes: attribute_list(text.attributes.unwrap_or(0)),
        }
    }

    /// Change what differs from the present style; details that a style cannot show stay.
    pub fn set_style(&mut self, s: &TableCellStyle, prefix: &mut WpdPrefix, row: usize, col: usize) {
        let old = self.style(Some(prefix), row, col);
        for (side, old, new) in [
            (TOP, old.border_top, s.border_top),
            (LEFT, old.border_left, s.border_left),
            (BOTTOM, old.border_bottom, s.border_bottom),
            (RIGHT, old.border_right, s.border_right),
        ] {
            if old != new {
                self.set_side(side, new, prefix);
            }
        }
        if (old.fill_rgb, old.shading_pct) != (s.fill_rgb, s.shading_pct) {
            let shade = if s.shading_pct == 0 { 100 } else { s.shading_pct };
            self.set_fill(s.fill_rgb.map(|rgb| (rgb, shade)), prefix);
        }
        let text = self.text_format();
        self.set_text_format(&CellText {
            justify: s.justify,
            attributes: match &s.attributes {
                same if *same == old.attributes => text.attributes,
                new => (!new.is_empty()).then(|| attribute_bits(new)),
            },
            vert_align: s.vert_align,
            locked: s.locked,
            ignore_calc: s.ignore_calc,
        });
        self.set_number_format(s.num_format);
        let formula = s.formula.as_deref().filter(|f| !f.trim().is_empty());
        if formula != old.formula.as_deref() {
            self.set_formula(formula, row, col);
        }
    }

    /// Colour all lines of the cell.
    pub fn set_line_color(&mut self, rgb: [u8; 3]) {
        self.set_gate(0x87, Some(vec![rgb[0], rgb[1], rgb[2], 100]));
    }

    pub fn look(&self, prefix: Option<&WpdPrefix>) -> CellLook {
        let none = self.gate(0x8B).and_then(|p| p.first().copied()).unwrap_or(0);
        let packet = |slot: usize| Some((*self.pids.get(slot)?, prefix?)).filter(|(pid, _)| *pid != 0);
        let line_rgb = self.gate(0x87).and_then(|p| p.first_chunk()).map(shaded);
        let side = |slot: usize| match packet(slot) {
            _ if none & NONE_BITS[slot] != 0 => Side::None,
            Some((pid, prefix)) => prefix
                .line_look(pid)
                .map_or(Side::Default, |l| Side::Line(l.recolored(line_rgb))),
            None => Side::Default,
        };
        let fill = if none & NONE_BITS[FILL] != 0 {
            Some(None)
        } else {
            packet(FILL).map(|(pid, prefix)| {
                // Colours of the cell replace those of the fill style.
                match self.gate(0x86).and_then(|p| p.first_chunk()) {
                    Some(own) => Some(shaded(own)),
                    None => prefix.fill_rgb(pid),
                }
            })
        };
        CellLook {
            sides: [side(TOP), side(LEFT), side(BOTTOM), side(RIGHT)],
            fill,
            line_rgb,
            text: self.text_format(),
        }
    }
}

/// Text attributes and alignment of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CellText {
    pub justify: Option<CellJustify>,
    /// Bit `n` is the attribute with WP's number `n`.
    pub attributes: Option<u32>,
    pub vert_align: TableVertAlign,
    pub locked: bool,
    pub ignore_calc: bool,
}

pub fn attribute_list(bits: u32) -> Vec<Attribute> {
    (0..18).filter(|n| bits >> n & 1 != 0).filter_map(Attribute::from_wpd_code).collect()
}

pub fn attribute_bits(attrs: &[Attribute]) -> u32 {
    attrs.iter().fold(0, |bits, a| bits | 1 << a.to_wpd_code())
}

/// Format of a table row (gates `0x80`, `0x82` and `0x83` of its Row code).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RowFormat {
    pub fixed_height_wpu: Option<u16>,
    pub single_line: bool,
    pub is_header: bool,
    pub divide_across_pages: bool,
    pub margin_top_wpu: Option<u16>,
    pub margin_bottom_wpu: Option<u16>,
}

/// Format of a table column (`0xD4 0x2C`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColumnFormat {
    pub width_wpu: u16,
    pub fixed_width: bool,
    pub margin_left_wpu: u16,
    pub margin_right_wpu: u16,
    pub attributes: Vec<Attribute>,
    pub justify: CellJustify,
    /// Room for this many digits after the decimal point, unless `decimal_distance_wpu` is set.
    pub decimal_digits: u8,
    /// Distance of the decimal point from the right margin of the column.
    pub decimal_distance_wpu: Option<u16>,
    pub num_format: CellNumberFormat,
}

impl Default for ColumnFormat {
    fn default() -> Self {
        Self {
            width_wpu: 1200,
            fixed_width: false,
            margin_left_wpu: 100,
            margin_right_wpu: 100,
            attributes: Vec::new(),
            justify: CellJustify::Left,
            decimal_digits: 2,
            decimal_distance_wpu: None,
            num_format: CellNumberFormat::General,
        }
    }
}

impl ColumnFormat {
    pub fn parse(rv: &RawVariableFunction) -> Option<Self> {
        if !rv.is_table_col_def() {
            return None;
        }
        let (nd, _) = rv.non_deletable_and_deletable()?;
        let byte = |i: usize| nd.get(i).copied().unwrap_or(0);
        let bits = u32::from_le_bytes([byte(7), byte(8), byte(9), byte(10)]);
        let just = nd.get(11).copied().unwrap_or(0x20);
        Some(Self {
            width_wpu: word(nd, 1)?,
            fixed_width: nd[0] & 1 != 0,
            margin_left_wpu: word(nd, 3).unwrap_or(100),
            margin_right_wpu: word(nd, 5).unwrap_or(100),
            attributes: attribute_list(bits),
            justify: CellJustify::from_code(just & 7),
            decimal_digits: just >> 4,
            decimal_distance_wpu: (just & 8 != 0).then(|| word(nd, 12)).flatten(),
            num_format: Self::number_type(rv).decode(),
        })
    }

    pub fn number_type(rv: &RawVariableFunction) -> NumberType {
        rv.non_deletable_and_deletable()
            .and_then(|(nd, _)| nd.get(14..17)?.try_into().ok())
            .map_or_else(NumberType::default, NumberType)
    }

    pub(crate) fn set_number_type(rv: &mut RawVariableFunction, number: NumberType) {
        if rv.non_deletable_and_deletable().is_some_and(|(nd, _)| nd.len() >= 17) {
            rv.patch_non_deletable(14, &number.0);
        }
    }

    /// Change `rv` to this format, keeping the details that have no field here.
    pub fn apply(&self, rv: &mut RawVariableFunction) {
        let number = match Self::number_type(rv) {
            old if old.decode() == self.num_format => old,
            _ => NumberType::encode(self.num_format),
        };
        let old_flags = rv.non_deletable_and_deletable().and_then(|(nd, _)| nd.first().copied());
        let mut nd = vec![old_flags.unwrap_or(0) & !1 | u8::from(self.fixed_width)];
        for v in [self.width_wpu, self.margin_left_wpu, self.margin_right_wpu] {
            nd.extend(v.to_le_bytes());
        }
        nd.extend(attribute_bits(&self.attributes).to_le_bytes());
        let by_distance = if self.decimal_distance_wpu.is_some() { 8 } else { 0 };
        nd.push(self.justify.code() | by_distance | self.decimal_digits.min(15) << 4);
        nd.extend(self.decimal_distance_wpu.unwrap_or(0).to_le_bytes());
        nd.extend(number.0);
        if rv.non_deletable_and_deletable().is_some_and(|(old, _)| old.len() == nd.len()) {
            rv.patch_non_deletable(0, &nd);
        } else {
            let mut body = vec![0];
            body.extend((nd.len() as u16).to_le_bytes());
            body.extend(nd);
            rv.body = body;
        }
    }
}

// ---- Lines and fills ----

/// One of the parallel strokes of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stroke {
    thickness: i32,
    /// Space to the next stroke outwards.
    gap: i32,
    rgb: [u8; 3],
    pattern: u8,
}

const PATTERN_DASHED: u8 = 4;
const PATTERN_DOTTED: u8 = 5;

/// A line style with its strokes from the inside of the cell to its edge.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineLook {
    strokes: Vec<Stroke>,
}

/// A color and its strength in percent, on white. WP 8.1 drops the fraction (200 of 200 in its window).
fn shaded(c: &[u8; 4]) -> [u8; 3] {
    let shade = u32::from(c[3].min(100));
    [c[0], c[1], c[2]].map(|v| ((u32::from(v) * shade + 255 * (100 - shade)) / 100) as u8)
}

/// The part of a style packet after its child list and its style number or name.
fn style_payload(data: &[u8]) -> Option<&[u8]> {
    let body = data.get(2 + 2 * usize::from(word(data, 0)?)..)?;
    let name_len = usize::from(word(body, 2)?);
    let at = 4 + name_len;
    let len = usize::from(word(body, at)?);
    body.get(at + 2..at + 2 + len)
}

impl LineLook {
    fn single() -> Self {
        Self { strokes: vec![Stroke { gap: 0, thickness: 16, pattern: 0, rgb: [0; 3] }] }
    }

    fn parse(data: &[u8]) -> Option<Self> {
        let p = style_payload(data)?;
        let count = usize::from(*p.get(3)?).min(32);
        let mut strokes = Vec::with_capacity(count);
        let mut at = 4;
        for _ in 0..count {
            let len = usize::from(word(p, at)?);
            let s = p.get(at + 2..at + 2 + len)?;
            strokes.push(Stroke {
                thickness: i32::from(word(s, 1)?).clamp(4, 1200),
                gap: i32::from(word(s, 3)?).min(1200),
                rgb: shaded(s.get(5..9)?.first_chunk()?),
                pattern: s.get(10).copied().unwrap_or(0),
            });
            at += 2 + len;
        }
        Some(Self { strokes })
    }

    fn recolored(mut self, rgb: Option<[u8; 3]>) -> Self {
        if let Some(rgb) = rgb {
            self.strokes.iter_mut().for_each(|s| s.rgb = rgb);
        }
        self
    }

    /// Distance of stroke `k` from the edge of the cell.
    fn offset(&self, k: usize) -> i32 {
        match self.strokes.get(k..) {
            Some([own, outer @ ..]) => {
                let mut gap = own.gap;
                outer.iter().fold(0, |sum, s| {
                    let sum = sum + gap + s.thickness;
                    gap = s.gap;
                    sum
                })
            }
            _ => 0,
        }
    }

    pub(crate) fn is_one_stroke(&self) -> bool {
        self.strokes.len() == 1
    }

    fn total(&self) -> i32 {
        self.strokes.first().map_or(0, |s| self.offset(0) + s.thickness)
    }

    /// The closest style of the editing dialogs.
    fn edge(&self) -> BorderEdgeStyle {
        let thin = self.strokes.iter().map(|s| s.thickness).min().unwrap_or(0);
        let style = match &self.strokes[..] {
            [] => BorderLineStyle::None,
            [s] if s.pattern == PATTERN_DASHED => BorderLineStyle::Dashed,
            [s] if s.pattern == PATTERN_DOTTED => BorderLineStyle::Dotted,
            [s] if s.thickness >= 80 => BorderLineStyle::Thick,
            [_] => BorderLineStyle::Single,
            [a, b, ..] if a.thickness > b.thickness => BorderLineStyle::ThinThick,
            [a, b, ..] if a.thickness < b.thickness => BorderLineStyle::ThickThin,
            _ => BorderLineStyle::Double,
        };
        let is_plain = matches!(self.strokes[..], [_]) && thin != 16 && thin != 80;
        BorderEdgeStyle {
            style,
            thickness_wpu: if is_plain { thin as u16 } else { 12 },
            rgb: self.strokes.first().map_or([0; 3], |s| s.rgb),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Default,
    None,
    Line(LineLook),
}

/// What a cell looks like, with its packets resolved.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CellLook {
    /// Top, left, bottom, right.
    pub sides: [Side; 4],
    /// `None` = the fill of the table, `Some(None)` = no fill.
    pub fill: Option<Option<[u8; 3]>>,
    line_rgb: Option<[u8; 3]>,
    pub text: CellText,
}

/// What applies to a whole table, with its packets resolved.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TableLook {
    pub position: TablePosition,
    default_line: Option<LineLook>,
    /// Lines around the table that replace the outer lines of its cells.
    border: Option<[Option<LineLook>; 4]>,
    pub fill: Option<[u8; 3]>,
}

impl TableLook {
    pub fn parse(rv: &RawVariableFunction, prefix: Option<&WpdPrefix>) -> Self {
        let pids = rv.prefix_ids();
        let packet = |slot: usize| Some((*pids.get(slot)?, prefix?)).filter(|(pid, _)| *pid != 0);
        let nd = rv.non_deletable_and_deletable().map_or(&[][..], |(nd, _)| nd);
        let position = match nd.get(1) {
            Some(1) => TablePosition::Right,
            Some(2) => TablePosition::Center,
            Some(3) => TablePosition::Full,
            Some(4) => TablePosition::Absolute(word(nd, 2).unwrap_or(0)),
            _ => TablePosition::Left,
        };
        let own_rgb = nd
            .get(4..8)
            .filter(|_| nd[0] & 1 != 0)
            .and_then(|c| c.first_chunk())
            .map(shaded);
        Self {
            position,
            // A table whose line packet is missing still gets single lines.
            default_line: (pids.get(2).is_some_and(|&pid| pid != 0))
                .then(|| packet(2).and_then(|(pid, p)| p.line_look(pid)).unwrap_or_else(LineLook::single))
                .map(|l| l.recolored(own_rgb)),
            border: packet(1).and_then(|(pid, p)| p.table_border(pid)),
            fill: packet(4).and_then(|(pid, p)| p.fill_rgb(pid)),
        }
    }

    pub(crate) fn has_default_line(&self) -> bool {
        self.default_line.is_some()
    }

    /// The lines drawn inside the cell for side `side`, given the matching side of its neighbour
    /// (`None` at the edge of the table or page).
    fn resolve<'a>(&'a self, cell: &'a CellLook, side: usize, neighbor: Option<&Side>) -> Option<&'a LineLook> {
        match (&cell.sides[side], neighbor) {
            (Side::None, _) => None,
            (Side::Line(l), _) => Some(l),
            (Side::Default, None) if self.border.is_some() => None,
            (Side::Default, None) => self.default_line.as_ref(),
            // Cells share a default line: the lower or right one draws it.
            (Side::Default, Some(Side::Default)) if side == TOP || side == LEFT || cell.line_rgb.is_some() => {
                self.default_line.as_ref()
            }
            (Side::Default, Some(_)) => None,
        }
    }
}

/// One cell to draw: its box and, along each side, the neighbours it touches.
pub struct CellFrame<'a> {
    /// Left, top, right, bottom.
    pub rect: [i32; 4],
    pub look: &'a CellLook,
    /// Pieces of the top, left, bottom and right side, in order: where each piece starts and
    /// ends, and the opposite side of the cell next to it (`None` = edge of the table or page).
    pub neighbors: [Vec<(i32, i32, Option<&'a Side>)>; 4],
    /// For the beginning and the end of each side: the line across it goes on behind this side, into
    /// the next cell.
    pub crossed: [[bool; 2]; 4],
}

impl TableLook {
    /// What a cell fills: its box up to the innermost strokes of its lines.
    pub fn inside(&self, frame: &CellFrame) -> [i32; 4] {
        let depth = |side: usize| {
            let pieces = &frame.neighbors[side];
            let lines = pieces.iter().map(|p| self.resolve(frame.look, side, p.2).map_or(0, |l| l.offset(0)));
            // At the edge of the table the lines of the cells stand inside its border.
            let around = self.border.as_ref().filter(|_| pieces.iter().any(|p| p.2.is_none()));
            around.and_then(|b| b[side].as_ref()).map_or(0, LineLook::total) + lines.min().unwrap_or(0)
        };
        let [x0, y0, x1, y1] = frame.rect;
        [x0 + depth(LEFT), y0 + depth(TOP), x1 - depth(RIGHT), y1 - depth(BOTTOM)]
    }

    /// Draw the lines of a cell. All lines lie inside the box of their cell.
    pub fn draw_lines(&self, frame: &CellFrame, out: &mut BTreeSet<LayoutRule>) {
        let [x0, y0, x1, y1] = frame.rect;
        let is_outer = |side: usize| frame.neighbors[side].iter().any(|p| p.2.is_none());
        let border = |side: usize| {
            self.border.as_ref().filter(|_| is_outer(side)).and_then(|b| b[side].as_ref())
        };
        let mut inset = [0; 4];
        if self.border.is_some() {
            let around = [0, 1, 2, 3].map(border);
            for side in 0..4 {
                if let Some(line) = around[side] {
                    let (from, to) = if side % 2 == 0 { (x0, x1) } else { (y0, y1) };
                    draw_side(line, side, [x0, y0, x1, y1], (from, to), corner_lines(side, &around), [false; 2], false, out);
                    inset[side] = line.total();
                }
            }
        }
        let rect = [x0 + inset[LEFT], y0 + inset[TOP], x1 - inset[RIGHT], y1 - inset[BOTTOM]];
        let recolor = frame.look.line_rgb;
        // The line at each end of a side, for the corners.
        let at_end = |side: usize, last: bool| {
            let piece = if last { frame.neighbors[side].last() } else { frame.neighbors[side].first() };
            piece.and_then(|p| self.resolve(frame.look, side, p.2))
        };
        for side in 0..4 {
            let pieces = &frame.neighbors[side];
            let (lo, hi) = if side % 2 == 0 { (rect[0], rect[2]) } else { (rect[1], rect[3]) };
            let ends = {
                let last = side == BOTTOM || side == RIGHT;
                let (a, b) = if side % 2 == 0 { (LEFT, RIGHT) } else { (TOP, BOTTOM) };
                [at_end(a, last), at_end(b, last)]
            };
            let mut i = 0;
            while i < pieces.len() {
                let line = self.resolve(frame.look, side, pieces[i].2);
                let mut j = i + 1;
                while j < pieces.len() && self.resolve(frame.look, side, pieces[j].2) == line {
                    j += 1;
                }
                if let Some(line) = line {
                    let corners = [
                        ends[0].filter(|_| i == 0),
                        ends[1].filter(|_| j == pieces.len()),
                    ];
                    let range = (pieces[i].0.max(lo), pieces[j - 1].1.min(hi));
                    let crossed = frame.crossed[side];
                    match recolor {
                        Some(_) => draw_side(&line.clone().recolored(recolor), side, rect, range, corners, crossed, frame.crossed[LEFT][0], out),
                        None => draw_side(line, side, rect, range, corners, crossed, frame.crossed[LEFT][0], out),
                    }
                }
                i = j;
            }
        }
    }
}

fn corner_lines<'a>(side: usize, around: &[Option<&'a LineLook>; 4]) -> [Option<&'a LineLook>; 2] {
    if side % 2 == 0 { [around[LEFT], around[RIGHT]] } else { [around[TOP], around[BOTTOM]] }
}

/// Draw the strokes of `line` along one side of `rect`. `joined`: the top line goes on to the left. At a corner, stroke `k` ends at stroke
/// `k` of the crossing line, both counted from the inside. Where the crossing line goes on into the next
/// cell the outermost stroke ends at its innermost one, so that the room between the strokes stays open.
fn draw_side(
    line: &LineLook,
    side: usize,
    rect: [i32; 4],
    (from, to): (i32, i32),
    corners: [Option<&LineLook>; 2],
    crossed: [bool; 2],
    joined: bool,
    out: &mut BTreeSet<LayoutRule>,
) {
    for (k, s) in line.strokes.iter().enumerate() {
        let is_outermost = k > 0 && k + 1 == line.strokes.len();
        let insets = [0, 1].map(|i| {
            let at = if is_outermost && crossed[i] { 0 } else { k };
            corners[i].map_or(0, |l| l.offset(at))
        });
        let (from, to) = (from + insets[0], to - insets[1]);
        let across = match side {
            TOP => rect[1] + line.offset(k),
            LEFT => rect[0] + line.offset(k),
            BOTTOM => rect[3] - line.offset(k) - s.thickness,
            _ => rect[2] - line.offset(k) - s.thickness,
        };
        let (x, y) = if side % 2 == 0 { (from, across) } else { (across, from) };
        let rule = LayoutRule::new(side % 2 == 1, x, y, to - from, s.thickness, s.rgb);
        let (offset_wpu, far) = (line.offset(k), side == BOTTOM || side == RIGHT);
        let part = Some(RulePart { offset_wpu, total_wpu: line.total(), far, in_table: true, insets });
        if to > from {
            out.insert(LayoutRule { dash: s.pattern, part, ..rule });
        }
        if side == TOP && is_outermost && crossed[0] && joined {
            // The corner between the lines of the cells above and beside this one.
            let part = part.map(|p| RulePart { insets: [0; 2], ..p });
            out.insert(LayoutRule { part, ..LayoutRule::new(false, rect[0], across, s.thickness, s.thickness, s.rgb) });
        }
    }
}

// ---- Packets ----

fn style_packet(style: i16, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0, 0];
    p.extend((payload.len() as u16 + 8).to_le_bytes());
    p.extend([4, 0, 0, 1]);
    p.extend(style.to_le_bytes());
    p.extend((payload.len() as u16).to_le_bytes());
    p.extend(payload);
    p
}

fn line_packet(edge: BorderEdgeStyle) -> Vec<u8> {
    const SOLID: u8 = 0;
    // Style number and the strokes (thickness, gap, pattern) of WP's own line styles.
    let (style, mut strokes): (i16, Vec<(u16, u16, u8)>) = match edge.style {
        BorderLineStyle::Double => (-1, vec![(16, 16, SOLID), (16, 16, SOLID)]),
        BorderLineStyle::Dashed => (-2, vec![(16, 16, PATTERN_DASHED)]),
        BorderLineStyle::Dotted => (-3, vec![(16, 16, PATTERN_DOTTED)]),
        BorderLineStyle::Thick => (-4, vec![(80, 16, SOLID)]),
        BorderLineStyle::ThinThick => (-6, vec![(80, 16, SOLID), (16, 16, SOLID)]),
        BorderLineStyle::ThickThin => (-7, vec![(16, 16, SOLID), (80, 16, SOLID)]),
        BorderLineStyle::Single | BorderLineStyle::None => (0, vec![(16, 16, SOLID)]),
    };
    // 12 is the thickness of a style nobody changed.
    if let ([only], true) = (&mut strokes[..], edge.thickness_wpu != 12 && edge.thickness_wpu != 0) {
        only.0 = edge.thickness_wpu.min(1200);
    }
    let gaps: u16 = strokes.iter().skip(1).map(|s| s.1).sum();
    let total: u16 = strokes.iter().map(|s| s.0).sum::<u16>() + gaps;
    let mut p = vec![0];
    p.extend(total.to_le_bytes());
    p.push(strokes.len() as u8);
    for (thickness, gap, pattern) in strokes {
        p.extend([0x0B, 0, 0]);
        p.extend(thickness.to_le_bytes());
        p.extend(gap.to_le_bytes());
        p.extend(edge.rgb);
        p.extend([100, 0, pattern]);
    }
    style_packet(style, &p)
}

/// WP keeps names in capitals and does not find others.
fn name_packet(name: &str) -> Vec<u8> {
    let units: Vec<u16> = name.to_uppercase().encode_utf16().take(200).chain([0]).collect();
    let mut p = (units.len() as u16 * 2 + 4).to_le_bytes().to_vec();
    p.extend([0, 0]);
    p.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    p
}

fn packet_name(data: &[u8]) -> Option<String> {
    let units: Vec<u16> = data
        .get(4..)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    (!units.is_empty()).then(|| String::from_utf16_lossy(&units))
}

impl WpdPrefix {
    fn typed_data(&self, pid: u16, packet_type: u8) -> Option<&[u8]> {
        let pkt = self.packet_by_id(pid)?;
        (pkt.packet_type == packet_type).then_some(&pkt.data)
    }

    fn line_look(&self, pid: u16) -> Option<LineLook> {
        LineLook::parse(self.typed_data(pid, PACKET_BORDER_STYLE)?)
    }

    fn fill_rgb(&self, pid: u16) -> Option<[u8; 3]> {
        let p = style_payload(self.typed_data(pid, PACKET_FILL_STYLE)?)?;
        let fore: &[u8; 4] = p.get(1..5)?.first_chunk()?;
        let back = shaded(p.get(5..9)?.first_chunk()?);
        let shade = u32::from(fore[3].min(100));
        Some([0, 1, 2].map(|i| {
            ((u32::from(fore[i]) * shade + u32::from(back[i]) * (100 - shade)) / 100) as u8
        }))
    }

    /// Lines of a Table Border packet: top, left, bottom, right.
    fn table_border(&self, pid: u16) -> Option<[Option<LineLook>; 4]> {
        let data = self.typed_data(pid, PACKET_TABLE_BORDER)?;
        let count = usize::from(word(data, 0)?);
        let sides = *style_payload(data)?.first()?;
        let mut lines = (0..count).map(|i| word(data, 2 + 2 * i));
        let mut out = [None, None, None, None];
        // The packet lists its lines in the order left, right, top, bottom.
        for (side, bit) in [(LEFT, 1), (RIGHT, 2), (TOP, 4), (BOTTOM, 8)] {
            if sides & bit != 0 {
                out[side] = lines.next().flatten().and_then(|pid| self.line_look(pid));
            }
        }
        Some(out)
    }

    /// PID of a line style, reusing an identical packet.
    pub fn add_line_style_packet(&mut self, edge: BorderEdgeStyle) -> u16 {
        self.ensure_packet(0x09, PACKET_BORDER_STYLE, line_packet(edge))
    }

    /// PID of WP's 100 % fill style; the colour stands in the cell code.
    fn add_fill_style_packet(&mut self) -> u16 {
        let p = [0, 0, 0, 0, 100, 255, 255, 255, 100, 0, 2, 0, 0, 0];
        self.ensure_packet(0x09, PACKET_FILL_STYLE, style_packet(-9, &p))
    }

    fn add_colored_fill_packet(&mut self, rgb: [u8; 3]) -> u16 {
        let p = [0, rgb[0], rgb[1], rgb[2], 100, 255, 255, 255, 100, 0, 2, 0, 0, 0];
        self.ensure_packet(0x09, PACKET_FILL_STYLE, style_packet(-9, &p))
    }

    /// PID of a border with the same line on all four sides (no line for style `None`).
    fn add_table_border_packet(&mut self, edge: BorderEdgeStyle) -> u16 {
        let has_line = edge.style != BorderLineStyle::None;
        let line = if has_line { self.add_line_style_packet(edge) } else { 0 };
        let style: i16 = match edge.style {
            BorderLineStyle::None => 0,
            BorderLineStyle::Double => -2,
            BorderLineStyle::Thick => -5,
            _ => -1,
        };
        let mut p = vec![if has_line { 0x0F } else { 0 }];
        let spacing: u16 = if has_line { 0 } else { 200 };
        p.extend([0; 11]);
        p.extend([spacing; 4].iter().flat_map(|v| v.to_le_bytes()));
        p.extend([0, 0, 0, 100, 0, 120, 0, 0, 0, 0, 100]);
        let mut data = style_packet(style, &p);
        if has_line {
            data[..2].copy_from_slice(&4u16.to_le_bytes());
            data.splice(2..2, [line; 4].iter().flat_map(|v| v.to_le_bytes()));
        }
        self.ensure_packet(0x09, PACKET_TABLE_BORDER, data)
    }

    /// Name of the table a Table Define code starts.
    pub fn table_name(&self, table_define: &RawVariableFunction) -> Option<String> {
        packet_name(self.typed_data(*table_define.prefix_ids().get(3)?, PACKET_TABLE_NAME)?)
    }

    /// Names of cells in the packet with the name of the table, each with its row and column.
    pub(crate) fn table_cell_names(&self, table_define: &RawVariableFunction) -> Vec<(String, usize, usize)> {
        let pid = table_define.prefix_ids().get(3).copied();
        let Some(data) = pid.and_then(|pid| self.typed_data(pid, PACKET_TABLE_NAME)) else { return Vec::new() };
        let word = |at: usize| data.get(at..at + 2).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])));
        // `03 01`, the number of names, the name of the table; then for each name its size, the
        // name, one byte, row and column.
        let (Some(0x0103), Some(count)) = (word(0), word(2)) else { return Vec::new() };
        let Some(own) = packet_name(data) else { return Vec::new() };
        let mut at = 4 + 2 * (own.encode_utf16().count() + 1);
        let mut out = Vec::new();
        for _ in 0..count {
            let Some(size) = word(at).filter(|s| (7..1024).contains(s)) else { break };
            let units = data.get(at + 2..at + size - 5).unwrap_or_default().as_chunks::<2>().0.iter();
            let units: Vec<u16> = units.map(|c| u16::from_le_bytes(*c)).take_while(|u| *u != 0).collect();
            let (Some(row), Some(column)) = (word(at + size - 4), word(at + size - 2)) else { break };
            out.push((String::from_utf16_lossy(&units), row, column));
            at += size;
        }
        out
    }

    /// Add the packets for a new table: its number and its name (`TABLE A`, `TABLE B`, ...).
    pub(crate) fn add_table_identity_packets(&mut self) -> (u16, u16) {
        let taken: BTreeSet<String> = self
            .packets
            .iter()
            .filter(|p| p.packet_type == PACKET_TABLE_NAME)
            .filter_map(|p| packet_name(&p.data))
            .collect();
        let name = (0..).map(|i| format!("TABLE {}", crate::table_formula::CalcTable::col_label(i)));
        let name = name.into_iter().find(|n| !taken.contains(n)).unwrap_or_default();
        let number = self.append_packet(0, PACKET_TABLE_NUMBER, 1, vec![0x10, 0]);
        (number, self.append_packet(0, PACKET_TABLE_NAME, 1, name_packet(&name)))
    }
}

/// Changes to a whole table; fields that are `None` stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableFormat {
    pub name: Option<String>,
    pub position: Option<TablePosition>,
    pub default_line: Option<BorderEdgeStyle>,
    /// Border around the table; a line of style `none` leaves only the space for it.
    pub border: Option<BorderEdgeStyle>,
    pub fill_rgb: Option<[u8; 3]>,
}

impl TableFormat {
    /// Apply the changes to a Table Define code.
    pub(crate) fn apply(&self, rv: &mut RawVariableFunction, prefix: &mut WpdPrefix) {
        let Some((nd, deletable)) = rv.non_deletable_and_deletable() else { return };
        let (mut nd, deletable) = (nd.to_vec(), deletable.to_vec());
        let mut pids = rv.prefix_ids();
        pids.resize(pids.len().max(4), 0);
        nd.resize(nd.len().max(18), 0);
        if let Some(name) = self.name.as_deref().filter(|n| !n.trim().is_empty()) {
            // The packet also holds the names of cells; those follow the table name.
            if pids[0] == 0 {
                pids[0] = prefix.append_packet(0, PACKET_TABLE_NUMBER, 1, vec![0x10, 0]);
            }
            pids[3] = prefix.append_packet(0, PACKET_TABLE_NAME, 1, name_packet(name.trim()));
        }
        if let Some(position) = self.position {
            let (code, at) = match position {
                TablePosition::Left => (0, 0),
                TablePosition::Right => (1, 0),
                TablePosition::Center => (2, 0),
                TablePosition::Full => (3, 0),
                TablePosition::Absolute(at) => (4, at),
            };
            nd[1] = code;
            nd[2..4].copy_from_slice(&at.to_le_bytes());
        }
        if let Some(edge) = self.default_line {
            pids[2] = match edge.style {
                BorderLineStyle::None => 0,
                _ => prefix.add_line_style_packet(edge),
            };
            nd[17] |= 8;
        }
        if let Some(edge) = self.border {
            pids[1] = prefix.add_table_border_packet(edge);
            nd[17] |= 1;
        }
        if let Some(rgb) = self.fill_rgb {
            pids.resize(pids.len().max(5), 0);
            pids[4] = prefix.add_colored_fill_packet(rgb);
            nd[17] |= 2;
        }
        let mut body = vec![rv.flags().unwrap_or(0x03) | 0x80, pids.len() as u8];
        body.extend(pids.iter().flat_map(|p| p.to_le_bytes()));
        body.extend((nd.len() as u16).to_le_bytes());
        body.extend(nd);
        body.extend(deletable);
        rv.body = body;
    }
}

// ---- Floating cells ----

/// A decoded Floating Cell Begin code (`0xD4 0x44`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FloatingCell {
    name_pid: u16,
    number: NumberType,
    tokens: Vec<u8>,
}

impl FloatingCell {
    pub fn parse(rv: &RawVariableFunction) -> Option<Self> {
        if rv.group != 0xD4 || rv.subgroup != 0x44 {
            return None;
        }
        let (nd, _) = rv.non_deletable_and_deletable()?;
        let mut out = Self {
            name_pid: rv.prefix_ids().get(1).copied().unwrap_or(0),
            number: nd.get(..3).and_then(|b| b.try_into().ok()).map(NumberType)?,
            tokens: Vec::new(),
        };
        let flags = nd.get(5).copied().unwrap_or(0);
        if flags & 2 != 0 {
            let at = if flags & 1 != 0 { 14 } else { 6 };
            let len = usize::from(word(nd, at)?);
            out.tokens = nd.get(at + 2..at + 2 + len)?.to_vec();
        }
        Some(out)
    }

    pub fn name(&self, prefix: Option<&WpdPrefix>) -> Option<String> {
        packet_name(prefix?.typed_data(self.name_pid, PACKET_FLOATING_CELL_NAME)?)
    }

    pub fn formula(&self) -> Option<String> {
        match literal_number(&self.tokens) {
            Some(_) => None,
            None => decode_formula(&self.tokens, 0, 0),
        }
    }

    pub fn number(&self) -> NumberType {
        self.number
    }
}

/// The attributes of a floating cell as an editing dialog shows them.
pub fn floating_cell_def(rv: &RawVariableFunction, prefix: Option<&WpdPrefix>) -> Option<FloatingCellDef> {
    let cell = FloatingCell::parse(rv)?;
    Some(FloatingCellDef {
        name: cell.name(prefix).unwrap_or_default(),
        formula: cell.formula().unwrap_or_default(),
        num_format: cell.number.decode(),
    })
}

/// Build a native Floating Cell Begin code with its packets.
pub fn floating_cell_begin(def: &FloatingCellDef, prefix: &mut WpdPrefix) -> RawVariableFunction {
    let name = if def.name.trim().is_empty() {
        let taken: BTreeSet<String> = prefix
            .packets
            .iter()
            .filter(|p| p.packet_type == PACKET_FLOATING_CELL_NAME)
            .filter_map(|p| packet_name(&p.data))
            .collect();
        let names = (0..).map(|i| format!("FLOATING CELL {}", crate::table_formula::CalcTable::col_label(i)));
        names.into_iter().find(|n| !taken.contains(n)).unwrap_or_default()
    } else {
        def.name.trim().to_string()
    };
    let number = prefix.append_packet(0, PACKET_FLOATING_CELL_NUMBER, 1, vec![0x10, 0]);
    let name = prefix.append_packet(0, PACKET_FLOATING_CELL_NAME, 1, name_packet(&name));
    let mut body = vec![0x81, 2];
    body.extend([number, name].iter().flat_map(|p| p.to_le_bytes()));
    body.extend([0, 0]);
    body.extend([0; 10]);
    let mut rv = RawVariableFunction::new(0xD4, 0x44, body);
    let formula = def.formula.trim();
    let tokens = if formula.is_empty() { Vec::new() } else { encode_formula(formula, 0, 0) };
    write_floating_cell(&mut rv, NumberType::encode(def.num_format), &tokens, None);
    rv
}

/// Change name, formula and number type of a Floating Cell Begin code.
pub(crate) fn change_floating_cell(
    rv: &mut RawVariableFunction,
    old: &FloatingCellDef,
    new: &FloatingCellDef,
    prefix: &mut WpdPrefix,
) {
    let Some(mut cell) = FloatingCell::parse(rv) else { return };
    if old.name != new.name {
        let name = prefix.append_packet(0, PACKET_FLOATING_CELL_NAME, 1, name_packet(new.name.trim()));
        let mut pids = rv.prefix_ids();
        pids.resize(2, 0);
        pids[1] = name;
        rv.set_prefix_ids(&pids);
    }
    if old.num_format != new.num_format {
        cell.number = NumberType::encode(new.num_format);
    }
    if old.formula != new.formula {
        let formula = new.formula.trim();
        cell.tokens = if formula.is_empty() { Vec::new() } else { encode_formula(formula, 0, 0) };
    }
    write_floating_cell(rv, cell.number, &cell.tokens, None);
}

/// Store the result of a calculation in a Floating Cell Begin code.
pub fn set_floating_result(rv: &mut RawVariableFunction, result: Result<Option<f64>, u16>) {
    if let Some(cell) = FloatingCell::parse(rv) {
        write_floating_cell(rv, cell.number, &cell.tokens, result.transpose());
    }
}

fn write_floating_cell(
    rv: &mut RawVariableFunction,
    number: NumberType,
    tokens: &[u8],
    result: Option<Result<f64, u16>>,
) {
    let Some((old, deletable)) = rv.non_deletable_and_deletable() else { return };
    let head = rv.body.len() - deletable.len() - old.len() - 2;
    let deletable = deletable.to_vec();
    let mut nd = number.0.to_vec();
    nd.extend(result.and_then(Result::err).unwrap_or(0).to_le_bytes());
    let value = result.and_then(Result::ok);
    nd.push(u8::from(value.is_some()) | if tokens.is_empty() { 0 } else { 2 });
    nd.extend(value.map(f64::to_le_bytes).into_iter().flatten());
    if !tokens.is_empty() {
        nd.extend((tokens.len() as u16).to_le_bytes());
        nd.extend(tokens);
    }
    rv.body.truncate(head);
    rv.body.extend((nd.len() as u16).to_le_bytes());
    rv.body.extend(nd);
    rv.body.extend(deletable);
}

/// Build a native Floating Cell End code. WP fills in the distance to the begin code.
pub fn floating_cell_end() -> RawVariableFunction {
    RawVariableFunction::new(0xD4, 0x45, vec![1, 0, 0, 0, 0, 0, 0])
}

impl RawVariableFunction {
    fn set_prefix_ids(&mut self, pids: &[u16]) {
        let old = self.prefix_ids().len();
        let at = if self.flags().unwrap_or(0) & 0x80 != 0 { 2 + 2 * old } else { 1 };
        let at = at.min(self.body.len());
        let rest = self.body.split_off(at);
        let flags = self.flags().unwrap_or(0) | 0x80;
        self.body = vec![flags, pids.len() as u8];
        self.body.extend(pids.iter().flat_map(|p| p.to_le_bytes()));
        self.body.extend(rest);
    }
}

pub fn is_floating_cell_end(rv: &RawVariableFunction) -> bool {
    rv.group == 0xD4 && rv.subgroup == 0x45
}
