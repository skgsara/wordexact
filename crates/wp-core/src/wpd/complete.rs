//! Fills in the values that WP 8.1 stores next to its codes when it writes a document.
//!
//! While editing, wordexact keeps codes in a short form: a tab without its position, a hard page
//! without its line, a margin or font change without the value it replaced. WP itself never writes
//! those forms, so a document is completed when it is saved.

use crate::codes::{RawVariableFunction, Token};
use crate::layout::{DocumentLayout, LineBreakKind};
use crate::units::Wpu;
use std::collections::BTreeMap;

const DEFAULT_MARGIN: u16 = crate::units::DEFAULT_MARGIN_WPU as u16;

/// `true` for a code that only wordexact writes in this form.
pub(crate) fn is_short_code(tok: &Token) -> bool {
    match tok {
        Token::Tab
        | Token::HardPage
        | Token::MarginLeft(_)
        | Token::MarginRight(_)
        | Token::MarginTop(_)
        | Token::MarginBottom(_) => true,
        Token::RawVariable(v) => is_short_font_code(v),
        _ => false,
    }
}

fn is_short_font_code(v: &RawVariableFunction) -> bool {
    if v.group != 0xD4 || !matches!(v.subgroup, 0x1A | 0x1B) {
        return false;
    }
    let Some(size) = v.font_size_50pt() else {
        return false;
    };
    match v.font_face_pid() {
        Some(pid) => *v == RawVariableFunction::font_face(pid, size),
        None => *v == RawVariableFunction::font_size(size),
    }
}

/// The font in force: position in the list of fonts used, size, prefix ID and WP's own checksum.
#[derive(Clone, Copy)]
struct FontState {
    number: u16,
    size: u16,
    pid: u16,
    checksum: u16,
}

/// The fonts of a document in the order WP numbers them; number 0 is the initial font.
struct Fonts {
    current: FontState,
    numbers: BTreeMap<(u16, u16), u16>,
    next: u16,
}

impl Fonts {
    fn new<'a>(tokens: impl Iterator<Item = &'a Token>, initial: (u16, u16)) -> Self {
        let mut fonts = Self {
            current: FontState { number: 0, size: initial.1, pid: initial.0, checksum: 0 },
            numbers: BTreeMap::from([(initial, 0)]),
            next: 1,
        };
        for tok in tokens {
            if let Some(f) = stored_font(tok) {
                fonts.numbers.entry((f.pid, f.size)).or_insert(f.number);
                fonts.next = fonts.next.max(f.number.saturating_add(1));
            }
        }
        fonts
    }

    /// Complete a short font code and make its font the current one.
    fn complete(&mut self, v: &RawVariableFunction) -> Option<Token> {
        let short = v.non_deletable_and_deletable()?.0;
        let size = u16::from_le_bytes([short[0], short[1]]);
        let checksum = u16::from_le_bytes([short[2], short[3]]);
        let pid = v.font_face_pid().unwrap_or(self.current.pid);
        let next = &mut self.next;
        let number = *self.numbers.entry((pid, size)).or_insert_with(|| {
            let n = *next;
            *next = next.saturating_add(1);
            n
        });
        let old = std::mem::replace(&mut self.current, FontState { number, size, pid, checksum });
        let mut body = vec![0x80, 0x01];
        for value in [
            pid, 8, size, checksum, number, size, // new font
            old.number, old.size, old.pid, old.size, old.checksum, // replaced font
        ] {
            body.extend_from_slice(&value.to_le_bytes());
        }
        Some(Token::RawVariable(RawVariableFunction { group: v.group, subgroup: v.subgroup, body }))
    }
}

/// Read the font from a font code as WP stores it.
fn stored_font(tok: &Token) -> Option<FontState> {
    let Token::RawVariable(v) = tok else { return None };
    if v.group != 0xD4 || !matches!(v.subgroup, 0x1A | 0x1B) || is_short_font_code(v) {
        return None;
    }
    let pid = *v.prefix_ids().first()?;
    let (nd, _) = v.non_deletable_and_deletable()?;
    let word = |i: usize| Some(u16::from_le_bytes([*nd.get(i)?, *nd.get(i + 1)?]));
    Some(FontState { size: word(0)?, checksum: word(2)?, number: word(4)?, pid })
}

fn margin(group: u8, subgroup: u8, value: Wpu, previous: &mut u16) -> Token {
    let value = value.0.clamp(0, i32::from(u16::MAX)) as u16;
    let old = std::mem::replace(previous, value);
    let mut body = vec![0x00, 0x02, 0x00];
    body.extend_from_slice(&value.to_le_bytes());
    body.extend_from_slice(&old.to_le_bytes());
    Token::RawVariable(RawVariableFunction { group, subgroup, body })
}

/// Return `(index, code)` for every short code of `tokens` that can be completed.
///
/// `initial_font` is the prefix ID and size of the document's initial font.
pub(crate) fn complete_codes<'a>(
    tokens: impl Iterator<Item = &'a Token> + Clone,
    initial_font: (u16, u16),
    layout: &DocumentLayout,
) -> Vec<(usize, Token)> {
    // Positions by token index: where a tab ends, and the line that a hard page ends.
    let mut tabs = BTreeMap::new();
    let mut hard_pages = BTreeMap::new();
    for page in &layout.pages {
        for line in &page.lines {
            tabs.extend(line.tab_ends.iter().copied());
            if line.ended_by == LineBreakKind::HardPage {
                hard_pages.insert(line.end_token, (line, page.margin_top_wpu));
            }
        }
    }

    let mut fonts = Fonts::new(tokens.clone(), initial_font);
    let mut margins = [DEFAULT_MARGIN; 4];
    let mut out = Vec::new();
    for (i, tok) in tokens.enumerate() {
        let completed = match tok {
            Token::Tab => tabs.get(&i).and_then(|x| u16::try_from(*x).ok()).map(|x| {
                let [lo, hi] = x.to_le_bytes();
                Token::RawVariable(RawVariableFunction {
                    group: 0xE0,
                    subgroup: 0x11,
                    body: vec![0x00, 0x00, 0x00, lo, hi],
                })
            }),
            Token::HardPage => hard_pages.get(&i).and_then(|(line, margin_top)| {
                let y = u16::try_from(line.y_top_wpu).ok()?.to_le_bytes();
                let below = u16::try_from(line.y_top_wpu - margin_top).ok()?.to_le_bytes();
                let number = u16::try_from(line.line_index).ok()?.to_le_bytes();
                Some(Token::RawVariable(RawVariableFunction {
                    group: 0xD0,
                    subgroup: 0x09,
                    body: vec![
                        0x00, 0x0B, 0x00, 0x09, 0x00, 0x01, y[0], y[1], below[0], below[1],
                        number[0], number[1], 0x01, 0x20,
                    ],
                }))
            }),
            Token::MarginLeft(w) => Some(margin(0xD2, 0x00, *w, &mut margins[0])),
            Token::MarginRight(w) => Some(margin(0xD2, 0x01, *w, &mut margins[1])),
            Token::MarginTop(w) => Some(margin(0xD1, 0x00, *w, &mut margins[2])),
            Token::MarginBottom(w) => Some(margin(0xD1, 0x01, *w, &mut margins[3])),
            Token::RawVariable(v) if is_short_font_code(v) => fonts.complete(v),
            Token::RawVariable(_) => {
                if let Some(f) = stored_font(tok) {
                    fonts.current = f;
                }
                let slot = match &*tok.typed() {
                    Token::MarginLeft(w) => Some((0, w.0)),
                    Token::MarginRight(w) => Some((1, w.0)),
                    Token::MarginTop(w) => Some((2, w.0)),
                    Token::MarginBottom(w) => Some((3, w.0)),
                    _ => None,
                };
                if let Some((side, value)) = slot {
                    margins[side] = value as u16;
                }
                None
            }
            _ => None,
        };
        out.extend(completed.map(|t| (i, t)));
    }
    out
}
