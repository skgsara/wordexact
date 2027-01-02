//! Searching for codes, as in WP 8.1's Find with Match > Codes and in its macros, where a search
//! string holds them between `D4 3E` and `D4 3F` with a number for each kind of code. The names
//! are those of the Find Codes dialog; the numbers were read from a macro that WP recorded
//! (docs/re/10-macros-and-preferences.md).
//!
//! In text a code is one character of a range that no font and no file uses for anything else
//! ([`code_char`]), so that a search string can mix codes and letters.

use crate::codes::{RawVariableFunction, Token};
use crate::document::{Document, FindOptions};
use crate::macro_variables::code_number;

const FIRST_CHAR: u32 = 0x10_0000;
/// Ends the name that is written behind the character of a code in the source of a macro.
const NAME_END: char = '\u{F8FF}';

/// What tokens a kind of code stands for: first byte, first and last subgroup.
type Kind = (u8, u8, u8);

/// Number of the first of a row of codes, their names, and the code of each.
const ROWS: &[(u16, &[(&str, Kind)])] = &[
    (0xFB02, &[
        ("HSpace", (0x81, 0, 0)), ("- Soft Hyphen", (0x82, 0, 0)), ("- Soft Hyphen EOL", (0x83, 0, 0)),
        ("- Hyphen", (0x84, 0, 0)), ("Auto Hyphen EOL", (0x85, 0, 0)), ("Hyph SRt", (0x86, 0, 0)),
        ("Dorm HRt", (0x87, 0, 0)), ("End Cntr/Align", (0x89, 0, 0)), ("", (0, 0, 0)), ("Cancel Hyph", (0x90, 0, 0)),
    ]),
    (0xFB13, &[
        ("SRt", (0xD0, 1, 1)), ("SRt-SCol", (0xD0, 2, 2)), ("SRt-SPg", (0xD0, 3, 3)), ("HRt", (0xD0, 4, 4)),
        ("HRt-SCol", (0xD0, 5, 5)), ("HRt-SPg", (0xD0, 6, 6)), ("HCol", (0xD0, 7, 7)), ("HCol-SPg", (0xD0, 8, 8)),
        ("HPg", (0xD0, 9, 9)), ("Cell", (0xD0, 0x0A, 0x0A)), ("Row", (0xD0, 0x0B, 0x0B)),
        ("Row-SCol", (0xD0, 0x0C, 0x0C)), ("Row-SPg", (0xD0, 0x0D, 0x0D)), ("HRow-HCol", (0xD0, 0x0E, 0x0E)),
        ("HRow-HCol-SPg", (0xD0, 0x0F, 0x0F)), ("HRow-HPg", (0xD0, 0x10, 0x10)), ("Tbl Off", (0xD0, 0x11, 0x11)),
        ("Tbl Off-SCol", (0xD0, 0x12, 0x12)), ("Tbl Off-SPg", (0xD0, 0x13, 0x13)), ("Ln Brk", (0xD0, 0x14, 0x14)),
        ("Ln Brk-SCol", (0xD0, 0x15, 0x15)), ("Ln Brk-SPg", (0xD0, 0x16, 0x16)), ("THRt", (0xD0, 0x17, 0x17)),
        ("THRt-SCol", (0xD0, 0x18, 0x18)), ("THrt-SPg", (0xD0, 0x19, 0x19)), ("THCol", (0xD0, 0x1A, 0x1A)),
        ("THCol-SPg", (0xD0, 0x1B, 0x1B)), ("THPg", (0xD0, 0x1C, 0x1C)),
    ]),
    (0xFB2F, &[
        ("Top Mar", (0xD1, 0, 0)), ("Bot Mar", (0xD1, 1, 1)), ("Suppress", (0xD1, 2, 2)), ("Pg Num Pos", (0xD1, 3, 3)),
        ("Cntr Cur Pg", (0xD1, 4, 4)), ("Cntr Pgs", (0xD1, 5, 5)), ("Wid/Orph", (0xD1, 6, 6)),
        ("Footnote Space", (0xD1, 7, 7)), ("Endnote Space", (0xD1, 8, 8)), ("Footnote Min", (0xD1, 9, 9)),
        ("Endnote Min", (0xD1, 0x0A, 0x0A)), ("Footnote Num Each Pg", (0xD1, 0x0B, 0x0B)),
        ("Footnote Cont Msg", (0xD1, 0x0C, 0x0C)), ("Footnote Txt Pos", (0xD1, 0x0D, 0x0D)),
        ("Footnote Sep Ln", (0xD1, 0x0E, 0x0E)), ("Binding Width", (0xD1, 0x0F, 0x0F)), ("Pg Border", (0xD1, 0x10, 0x10)),
        ("Paper Sz/Typ", (0xD1, 0x11, 0x11)), ("Labels Form", (0xD1, 0x12, 0x12)), ("Two-Sided Print", (0xD1, 0x13, 0x13)),
        ("Subdivided Pg", (0xD1, 0x14, 0x14)), ("Delay", (0xD1, 0x15, 0x15)), ("Delay Codes", (0xD1, 0x16, 0x16)),
        ("", (0, 0, 0)), ("Pg Num Fmt", (0xD1, 0x18, 0x18)), ("Txt Dir", (0xD1, 0x19, 0x19)),
        ("Header Sep", (0xD1, 0x1A, 0x1A)), ("Footer Sep", (0xD1, 0x1B, 0x1B)), ("Lft Mar", (0xD2, 0, 0)),
        ("Rgt Mar", (0xD2, 1, 1)), ("Col Def", (0xD2, 2, 2)), ("Col Border", (0xD2, 3, 3)), ("Ln Height", (0xD3, 0, 0)),
        ("Ln Spacing", (0xD3, 1, 1)), ("Lft HZone", (0xD3, 2, 2)), ("Rgt HZone", (0xD3, 3, 3)), ("Tab Set", (0xD3, 4, 4)),
        ("Just", (0xD3, 5, 5)), ("Hyph", (0xD3, 6, 6)), ("Leading Adj", (0xD3, 7, 7)), ("Gen Txt Begin", (0xD3, 8, 8)),
        ("Gen Txt End", (0xD3, 9, 9)), ("Para Spacing", (0xD3, 0x0A, 0x0A)), ("First Ln Ind", (0xD3, 0x0B, 0x0B)),
        ("Lft Mar Adj", (0xD3, 0x0C, 0x0C)), ("Rgt Mar Adj", (0xD3, 0x0D, 0x0D)), ("Outline", (0xD3, 0x0E, 0x0E)),
        ("Para Border", (0xD3, 0x0F, 0x0F)), ("Math Def", (0xD3, 0x10, 0x10)), ("Math", (0xD3, 0x11, 0x11)),
        ("Ln Num", (0xD3, 0x12, 0x12)), ("Force", (0xD3, 0x13, 0x13)), ("Endnote Placement", (0xD3, 0x14, 0x14)),
        ("Def Mark", (0xD3, 0x16, 0x16)), ("Dec/Align Char", (0xD4, 0, 0)), ("Thousands Sep", (0xD4, 1, 1)),
        ("Undrln Spc", (0xD4, 2, 2)), ("Undrln Tab", (0xD4, 3, 3)), ("HAdv", (0xD4, 4, 4)), ("VAdv", (0xD4, 5, 5)),
        ("Index", (0xD4, 6, 6)), ("ToA", (0xD4, 7, 7)), ("Target", (0xD4, 8, 8)), ("Subdoc", (0xD4, 9, 9)),
        ("Mrk Txt ToC Begin", (0xD4, 0x0A, 0x0A)), ("Mrk Txt ToC End", (0xD4, 0x0B, 0x0B)),
        ("Mrk Txt List Begin", (0xD4, 0x0C, 0x0C)), ("Mrk Txt List End", (0xD4, 0x0D, 0x0D)),
        ("Subdoc Begin", (0xD4, 0x0E, 0x0E)), ("Subdoc End", (0xD4, 0x0F, 0x0F)), ("Hidden Txt", (0xD4, 0x10, 0x10)),
        ("Ptr Cmnd", (0xD4, 0x15, 0x15)), ("Kern", (0xD4, 0x16, 0x16)), ("Color", (0xD4, 0x18, 0x18)),
        ("Char Shade Change", (0xD4, 0x19, 0x19)), ("Font", (0xD4, 0x1A, 0x1A)), ("Font Size", (0xD4, 0x1B, 0x1B)),
        ("Lang", (0xD4, 0x1C, 0x1C)), ("Comment", (0xD4, 0x1D, 0x1D)), ("Dot Lead Char", (0xD4, 0x1E, 0x1E)),
        ("Condl EOP", (0xD4, 0x1F, 0x1F)), ("Date", (0xD4, 0x20, 0x20)), ("Date Fmt", (0xD4, 0x22, 0x22)),
        ("Wrd/Ltr Spacing", (0xD4, 0x23, 0x23)), ("Just Lim", (0xD4, 0x24, 0x24)), ("Bookmark", (0xD4, 0x25, 0x25)),
        ("Block Pro On", (0xD4, 0x26, 0x26)), ("Block Pro Off", (0xD4, 0x27, 0x27)), ("Pause Ptr", (0xD4, 0x28, 0x28)),
        ("Ovrstk", (0xD4, 0x29, 0x29)), ("Tbl Def", (0xD4, 0x2A, 0x2A)), ("Writing Tools", (0xD4, 0x2D, 0x2D)),
        ("Filename", (0xD4, 0x2E, 0x2E)), ("Bar Code", (0xD4, 0x30, 0x30)), ("Sound", (0xD4, 0x31, 0x31)),
        ("Para Num", (0xD4, 0x32, 0x32)), ("Hypertext Begin", (0xD4, 0x34, 0x34)), ("Hypertext End", (0xD4, 0x36, 0x36)),
    ]),
    (0xFB98, &[("Hidden On", (0xF2, 0x10, 0x10)), ("Hidden Off", (0xF3, 0x10, 0x10))]),
    (0xFB9C, &[
        ("Ref Count", (0xD5, 0, 0)), ("Ref Box", (0xD5, 2, 2)), ("Ref Pg", (0xD5, 4, 4)), ("Ref Sec Pg", (0xD5, 6, 6)),
        ("Ref Chap", (0xD5, 8, 8)), ("Ref Vol", (0xD5, 0x0A, 0x0A)), ("Ref Para", (0xD5, 0x0C, 0x0C)),
        ("Ref Footnote", (0xD5, 0x0E, 0x0E)), ("Ref Endnote", (0xD5, 0x10, 0x10)), ("Header A", (0xD6, 0, 0)),
        ("Header B", (0xD6, 1, 1)), ("Footer A", (0xD6, 2, 2)), ("Footer B", (0xD6, 3, 3)), ("Watermark A", (0xD6, 4, 4)),
        ("Watermark B", (0xD6, 5, 5)), ("Footnote", (0xD7, 0, 0)), ("Endnote", (0xD7, 2, 2)), ("Count Set", (0xD8, 0, 0)),
        ("Box Num Set", (0xD8, 1, 1)), ("Pg Num Set", (0xD8, 2, 2)), ("Sec Pg Num Set", (0xD8, 3, 3)),
        ("Chap Num Set", (0xD8, 4, 4)), ("Vol Num Set", (0xD8, 5, 5)), ("Para Num Set", (0xD8, 6, 6)),
        ("Footnote Num Set", (0xD8, 7, 7)), ("Endnote Num Set", (0xD8, 8, 8)), ("Ln Num Set", (0xD8, 9, 9)),
        ("Count Meth", (0xD9, 0, 0)), ("Box Num Meth", (0xD9, 1, 1)), ("Pg Num Meth", (0xD9, 2, 2)),
        ("Sec Pg Num Meth", (0xD9, 3, 3)), ("Chap Num Meth", (0xD9, 4, 4)), ("Vol Num Meth", (0xD9, 5, 5)),
        ("Para Num Meth", (0xD9, 6, 6)), ("Footnote Num Meth", (0xD9, 7, 7)), ("Endnote Num Meth", (0xD9, 8, 8)),
        ("Ln Num Meth", (0xD9, 9, 9)), ("Count Disp", (0xDA, 0, 0)), ("Box Num Disp", (0xDA, 2, 2)),
        ("Pg Num Disp", (0xDA, 4, 4)), ("Sec Pg Num Disp", (0xDA, 6, 6)), ("Chap Num Disp", (0xDA, 8, 8)),
        ("Vol Num Disp", (0xDA, 0x0A, 0x0A)), ("Para Num Disp", (0xDA, 0x0C, 0x0C)),
        ("Footnote Num Disp", (0xDA, 0x0E, 0x0E)), ("Endnote Num Disp", (0xDA, 0x10, 0x10)), ("Count Inc", (0xDB, 0, 0)),
        ("Box Num Inc", (0xDB, 1, 1)), ("Pg Num Inc", (0xDB, 2, 2)), ("Sec Pg Num Inc", (0xDB, 3, 3)),
        ("Chap Num Inc", (0xDB, 4, 4)), ("Vol Num Inc", (0xDB, 5, 5)), ("Para Num Inc", (0xDB, 6, 6)),
        ("Footnote Num Inc", (0xDB, 7, 7)), ("Endnote Num Inc", (0xDB, 8, 8)), ("Count Dec", (0xDC, 0, 0)),
        ("Box Num Dec", (0xDC, 1, 1)), ("Pg Num Dec", (0xDC, 2, 2)), ("Sec Pg Num Dec", (0xDC, 3, 3)),
        ("Chap Num Dec", (0xDC, 4, 4)), ("Vol Num Dec", (0xDC, 5, 5)), ("Para Num Dec", (0xDC, 6, 6)),
        ("Footnote Num Dec", (0xDC, 7, 7)), ("Endnote Num Dec", (0xDC, 8, 8)), ("Char Style On", (0xDD, 0, 0)),
        ("Char Style Off", (0xDD, 2, 2)), ("Para Style", (0xDD, 4, 4)), ("Para Style Txt", (0xDD, 6, 6)),
        ("Para Style End", (0xDD, 8, 8)), ("Open Style", (0xDD, 0x0A, 0x0A)),
    ]),
    (0xFC35, &[
        ("Box: Char Anc.", (0xDF, 0, 0)), ("Box: Para Anc.", (0xDF, 1, 1)), ("Box: Pg Anc.", (0xDF, 2, 2)),
        ("Graph Line", (0xDF, 3, 3)), ("Hd Back Tab", (0xE0, 0, 0)), ("Hd Tbl Tab", (0xE0, 0x18, 0x18)),
        ("Hd Left Tab", (0xE0, 0x10, 0x10)), ("Hd Left Ind", (0xE0, 0x30, 0x30)), ("Hd Left/Right Ind", (0xE0, 0x38, 0x38)),
        ("Hd Center on Marg", (0xE0, 0x40, 0x40)), ("Hd Center on Pos", (0xE0, 0x48, 0x48)),
        ("Hd Center Tab", (0xE0, 0x50, 0x50)), ("Hd Flush Right", (0xE0, 0x80, 0x80)), ("Hd Right Tab", (0xE0, 0x90, 0x90)),
        ("Tbl Dec Tab", (0xE0, 0xC0, 0xC0)), ("Hd Dec Tab", (0xE0, 0xD0, 0xD0)), ("Left Tab", (0xE0, 0x11, 0x11)),
        ("Center Tab", (0xE0, 0x51, 0x51)), ("Right Tab", (0xE0, 0x91, 0x91)), ("Dec Tab", (0xE0, 0xD1, 0xD1)),
        ("...Hd Left Tab", (0xE0, 0x12, 0x12)), ("...Hd Center on Marg", (0xE0, 0x42, 0x42)),
        ("...Hd Center Tab", (0xE0, 0x52, 0x52)), ("...Hd Flush Right", (0xE0, 0x82, 0x82)),
        ("...Hd Right Tab", (0xE0, 0x92, 0x92)), ("...Hd Dec Tab", (0xE0, 0xD2, 0xD2)), ("...Left Tab", (0xE0, 0x13, 0x13)),
        ("...Center Tab", (0xE0, 0x53, 0x53)), ("...Right Tab", (0xE0, 0x93, 0x93)), ("...Dec Tab", (0xE0, 0xD3, 0xD3)),
        ("Left Tab (all)", (0xE0, 0x10, 0x13)), ("Center on Marg (all)", (0xE0, 0x40, 0x43)),
        ("Center Tab (all)", (0xE0, 0x50, 0x53)), ("Hd Flush Right (all)", (0xE0, 0x80, 0x83)),
        ("Right Tab (all)", (0xE0, 0x90, 0x93)), ("Dec Tab (all)", (0xE0, 0xD0, 0xD3)), ("Tab (all)", (0xE0, 0, 0xFF)),
    ]),
    (0xFC60, &[("Dropcap Definition", (0xD3, 0x17, 0x17))]),
    (0xFC66, &[
        ("Ext Large On", (0xF2, 0, 0)), ("Very Large On", (0xF2, 1, 1)), ("Large On", (0xF2, 2, 2)), ("Small On", (0xF2, 3, 3)),
        ("Fine On", (0xF2, 4, 4)), ("Suprscpt On", (0xF2, 5, 5)), ("Subscpt On", (0xF2, 6, 6)), ("Outln On", (0xF2, 7, 7)),
        ("Italc On", (0xF2, 8, 8)), ("Shadw On", (0xF2, 9, 9)), ("Redln On", (0xF2, 10, 10)), ("Dbl Und On", (0xF2, 11, 11)),
        ("Bold On", (0xF2, 12, 12)), ("StkOut On", (0xF2, 13, 13)), ("Und On", (0xF2, 14, 14)), ("Sm Cap On", (0xF2, 15, 15)),
        ("Ext Large Off", (0xF3, 0, 0)), ("Very Large Off", (0xF3, 1, 1)), ("Large Off", (0xF3, 2, 2)),
        ("Small Off", (0xF3, 3, 3)), ("Fine Off", (0xF3, 4, 4)), ("Suprscpt Off", (0xF3, 5, 5)), ("Subscpt Off", (0xF3, 6, 6)),
        ("Outln Off", (0xF3, 7, 7)), ("Italc Off", (0xF3, 8, 8)), ("Shadw Off", (0xF3, 9, 9)), ("Redln Off", (0xF3, 10, 10)),
        ("Dbl Und Off", (0xF3, 11, 11)), ("Bold Off", (0xF3, 12, 12)), ("StkOut Off", (0xF3, 13, 13)), ("Und Off", (0xF3, 14, 14)),
        ("Sm Cap Off", (0xF3, 15, 15)), ("Para End (all)", (0xD0, 4, 9)), ("Style", (0xDD, 0, 0x0A)),
        ("ALL Merge Codes", (0xDE, 0, 0xFF)), ("Box (all)", (0xDF, 0, 2)),
    ]),
    (0xFC93, &[
        ("Tot Pgs Meth", (0xD9, 0x0A, 0x0A)), ("Tot Pgs Disp", (0xDA, 0x14, 0x14)), ("Highlight On", (0xFB, 0, 0xFF)),
        ("Highlight Off", (0xFC, 0, 0xFF)),
    ]),
];
/// The page number in a page number format. It is no code of the text.
pub const PAGE_NUMBER: u16 = 0xF920;

fn kind(number: u16) -> Option<(&'static str, Kind)> {
    let (first, row) = ROWS.iter().rfind(|r| r.0 <= number)?;
    row.get(usize::from(number - first)).copied().filter(|c| !c.0.is_empty())
}

/// The codes that can be searched for: number and name, in the order of the name.
pub fn names() -> Vec<(u16, &'static str)> {
    let mut all: Vec<(u16, &str)> = ROWS
        .iter()
        .flat_map(|(first, row)| row.iter().enumerate().map(|(i, c)| (*first + i as u16, c.0)))
        .filter(|c| !c.1.is_empty())
        .collect();
    all.sort_by_key(|c| c.1.to_lowercase());
    all
}

pub fn name(number: u16) -> Option<&'static str> {
    kind(number).map(|k| k.0)
}

/// The character that stands for a code in a search string.
pub fn code_char(number: u16) -> char {
    char::from_u32(FIRST_CHAR + u32::from(number)).unwrap_or(NAME_END)
}

fn number_of(c: char) -> Option<u16> {
    u32::from(c).checked_sub(FIRST_CHAR).and_then(|n| u16::try_from(n).ok())
}

pub fn has_codes(text: &str) -> bool {
    text.chars().any(|c| number_of(c).is_some())
}

/// A search string as a person reads it: `[HRt]` for a code.
pub fn shown(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match number_of(c) {
            Some(n) => out.push_str(&format!("[{}]", name(n).unwrap_or("?"))),
            None => out.push(c),
        }
    }
    out
}

/// Whether the token `t` is a code of this number.
fn is(t: &Token, number: u16) -> bool {
    let Some((_, (group, low, high))) = kind(number) else { return false };
    let code = code_number(t);
    // Line, page and cell ends come as the one-byte codes they stand for.
    let (first, sub) = match code {
        0xB4..=0xCF => (0xD0, 0xD0 - code),
        _ => (code & 0xFF, code >> 8),
    };
    first == i64::from(group) && (i64::from(low)..=i64::from(high)).contains(&sub)
}

impl Document {
    /// As [`Document::find_text`], for a search string with codes in it. Between its parts codes that it does not
    /// name are passed over, letters are not.
    pub fn find_source_codes(&self, wanted: &str, start_pos: usize, opts: FindOptions) -> Option<(usize, usize)> {
        if !has_codes(wanted) {
            return self.find_text(wanted, start_pos, opts);
        }
        let wanted: Vec<char> = wanted.chars().collect();
        let fold = |c: char| if opts.case_sensitive { c } else { c.to_lowercase().next().unwrap_or(c) };
        let (min, len) = (self.min_cursor(), self.tokens().len());
        let matches_at = |from: usize| -> Option<usize> {
            let mut at = from;
            for (i, &want) in wanted.iter().enumerate() {
                loop {
                    let t = self.tokens().get(at)?;
                    at += 1;
                    match number_of(want) {
                        Some(n) if is(&t, n) => break,
                        None if t.to_plain_text().is_some_and(|c| fold(c) == fold(want)) => break,
                        _ if i == 0 || t.to_plain_text().is_some() => return None,
                        _ => {}
                    }
                }
            }
            // A note, a date and the like are one code with what they show.
            let whole = self.tokens().get(at - 1).is_some_and(|t| matches!(&*t, Token::RawVariable(v) if v.note_on().is_some()));
            Some(if whole { self.note_end(at - 1).unwrap_or(at) } else { at })
        };
        let found = |mut range: std::ops::Range<usize>| range.find_map(|i| matches_at(i).map(|end| (i, end)));
        let back = |range: std::ops::Range<usize>| range.rev().find_map(|i| matches_at(i).map(|end| (i, end)));
        let start = start_pos.clamp(min, len);
        match (opts.backward, opts.wrap) {
            (false, wrap) => found(start..len).or_else(|| if wrap { found(min..start) } else { None }),
            (true, wrap) => back(min..start).or_else(|| if wrap { back(start..len) } else { None }),
        }
    }

    fn note_end(&self, at: usize) -> Option<usize> {
        let off = |t: &Token| matches!(t, Token::RawVariable(v) if v.note_off().is_some());
        (at..self.tokens().len()).find(|&i| self.tokens().get(i).is_some_and(|t| off(&t))).map(|i| i + 1)
    }
}

/// The source of a macro as text: its codes become characters, each with its name behind it.
pub(crate) fn source_text(doc: &Document) -> String {
    let mut plain = String::new();
    let mut piece: Vec<Token> = Vec::new();
    for t in doc.tokens().iter() {
        match &*t {
            Token::RawVariable(v) if v.group == 0xD4 && v.subgroup == 0x3E => {
                let number = v.non_deletable_and_deletable().and_then(|(nd, _)| Some(u16::from_le_bytes([*nd.first()?, *nd.get(1)?])));
                piece.extend(number.map(|n| Token::Char(code_char(n))));
            }
            Token::RawVariable(v) if v.group == 0xD4 && v.subgroup == 0x3F => piece.push(Token::Char(NAME_END)),
            t => piece.push(t.clone()),
        }
    }
    plain.push_str(&crate::document::visible_text(piece.iter()));
    plain
}

/// The tokens of a macro's source, with its codes as WP has them.
pub(crate) fn source_tokens(text: &str) -> Vec<Token> {
    text.chars()
        .map(|c| match (number_of(c), c) {
            (Some(n), _) => {
                let [low, high] = n.to_le_bytes();
                Token::RawVariable(RawVariableFunction::new(0xD4, 0x3E, vec![0x03, 0x02, 0x00, low, high]))
            }
            (None, NAME_END) => Token::RawVariable(RawVariableFunction::new(0xD4, 0x3F, vec![0x03, 0x00, 0x00])),
            (None, '\n') => Token::HardReturn,
            (None, '\t') => Token::Tab,
            (None, c) => Token::Char(c),
        })
        .collect()
}

/// A text of a macro without the names of its codes.
pub(crate) fn without_names(text: &str) -> String {
    let (mut out, mut in_name) = (String::with_capacity(text.len()), false);
    // A name ends at its mark; text without one is kept.
    let marked = text.contains(NAME_END);
    for c in text.chars() {
        match (number_of(c), c) {
            (Some(_), c) => {
                out.push(c);
                in_name = marked;
            }
            (None, NAME_END) => in_name = false,
            _ if in_name => {}
            _ => out.push(c),
        }
    }
    out
}

/// A code with its name, as it stands in the source of a macro.
pub fn in_source(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        out.push(c);
        if let Some(n) = number_of(c) {
            out.push_str(&format!("[{}]{NAME_END}", name(n).unwrap_or("?")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_those_of_wp() {
        for (number, text) in [(0xFB16, "HRt"), (0xFBAB, "Footnote"), (0xFBAC, "Endnote"), (0xFC72, "Bold On"), (0xFC49, "...Hd Left Tab"), (0xFB80, "Date"), (0xFC89, "Box (all)")] {
            assert_eq!(name(number), Some(text));
        }
    }

    #[test]
    fn codes_and_letters_are_found_together() {
        let mut doc = Document::new();
        doc.insert_str("one\ntwo");
        doc.toggle_attribute(crate::Attribute::Bold);
        doc.insert_str("bold");
        doc.toggle_attribute(crate::Attribute::Bold);
        doc.insert_footnote(&[Token::Char('n')]);
        doc.insert_str("end");
        let find = |text: &str, from: usize, backward| doc.find_source_codes(text, from, FindOptions { backward, ..Default::default() });
        let start = doc.min_cursor();
        let [hrt, bold, note] = [0xFB16, 0xFC72, 0xFBAB].map(code_char);
        assert_eq!(find(&hrt.to_string(), start, false), Some((start + 3, start + 4)));
        assert_eq!(find(&format!("e{hrt}T"), start, false), Some((start + 2, start + 5)));
        assert!(find(&format!("o{bold}b"), start, false).is_some());
        assert_eq!(find(&format!("w{bold}b"), start, false), None, "a letter stands between");
        let (_, end) = find(&note.to_string(), doc.tokens().len(), true).unwrap();
        assert_eq!(doc.plain_text_range(end, doc.tokens().len()), "end");
    }

    #[test]
    fn codes_survive_in_the_source_of_a_macro() {
        let text = format!("SearchString (\"a{}\")\n", in_source(&code_char(0xFBAC).to_string()));
        let bytes = crate::encode_wcm_bytes(&text);
        assert_eq!(crate::decode_wcm_source(&bytes).unwrap(), text);
        assert_eq!(without_names(&text), format!("SearchString (\"a{}\")\n", code_char(0xFBAC)));
    }
}
