//! Changing the text of the parts of a document that are kept in packets of their own: headers,
//! footers, watermarks, notes, comments, text boxes, equations and captions.
//!
//! A part is shown as plain text, with [`NUMBER_NAMES`] for the numbers in it. When it comes back
//! changed, only the characters that differ are replaced, so all other codes of the part stay.

use std::ops::Range;

use crate::codes::{text_with_numbers, Token, NUMBER_NAMES};
use crate::document::Document;
use crate::native_graphics::BoxSpec;

/// A token whose text can be edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    Header,
    Footer,
    Watermark,
    Footnote,
    Endnote,
    Comment,
    /// The text of a text box or the source of an equation.
    BoxText,
    Caption,
    /// The full form of a table of authorities.
    FullForm,
    /// The codes that a Delay code brings into force some pages later.
    DelayCodes,
}

/// Something shown in the text, and the tokens it comes from.
struct Unit {
    text: String,
    tokens: Range<usize>,
}

fn number_code(t: &Token, odd: u8) -> bool {
    matches!(t, Token::RawVariable(v) if v.group == 0xDA && v.subgroup % 2 == odd)
}

/// Where the text behind the number of a note or caption begins.
fn text_start(tokens: &[Token], numbered: bool) -> usize {
    let mut from = 0;
    if numbered {
        if let Some(end) = tokens.iter().position(|t| number_code(t, 1)) {
            from = end + 1;
            let style_end = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_open_style_off());
            if let Some(n) = tokens[from..].iter().position(style_end) {
                from += n + 1;
            }
            // The space after the number.
            let text = tokens[from..].iter().position(|t| t.to_plain_text().is_some() || number_code(t, 0));
            if let Some(n) = text.filter(|n| tokens[from + n] == Token::Char(' ')) {
                from += n + 1;
            }
        }
    }
    from
}

/// What `tokens` show, without the number that notes and captions start with.
fn units(tokens: &[Token], numbered: bool) -> Vec<Unit> {
    let from = text_start(tokens, numbered);
    let mut out = Vec::new();
    let mut i = from;
    while let Some(t) = tokens.get(i) {
        let start = i;
        i += 1;
        if number_code(t, 0) {
            let len = tokens[i..].iter().position(|t| number_code(t, 1)).map_or(0, |n| n + 1);
            i += len;
            let kind = match t {
                Token::RawVariable(v) => v.inline_number_on(),
                _ => None,
            };
            if let Some((name, _)) = NUMBER_NAMES.iter().find(|(_, k)| Some(*k) == kind) {
                out.push(Unit { text: name.to_string(), tokens: start..i });
            }
        } else if let Some(c) = t.to_plain_text() {
            out.push(Unit { text: c.to_string(), tokens: start..i });
        }
    }
    out
}

fn shown(units: &[Unit]) -> String {
    units.iter().map(|u| u.text.as_str()).collect()
}

/// `tokens` with its text changed to `text`, or `None` if it already shows that.
fn with_text(tokens: &[Token], numbered: bool, text: &str) -> Option<Vec<Token>> {
    let old = units(tokens, numbered);
    let new_tokens = text_with_numbers(text);
    let new = units(&new_tokens, false);
    let equal = |(a, b): &(&Unit, &Unit)| a.text == b.text;
    let head = old.iter().zip(&new).take_while(equal).count();
    let rest = old.len().min(new.len()) - head;
    let tail = old.iter().rev().zip(new.iter().rev()).take(rest).take_while(equal).count();
    let removed = &old[head..old.len() - tail];
    let added = &new[head..new.len() - tail];
    if removed.is_empty() && added.is_empty() {
        return None;
    }
    // New text takes the formatting of what it replaces, or of what is before it.
    let at = match (removed.first(), head.checked_sub(1).map(|i| &old[i]), old.first()) {
        (Some(u), ..) => u.tokens.start,
        (_, Some(before), _) => before.tokens.end,
        (.., Some(first)) => first.tokens.start,
        _ => tokens.len(),
    };
    let mut out = tokens[..at].to_vec();
    if let (Some(a), Some(b)) = (added.first(), added.last()) {
        out.extend_from_slice(&new_tokens[a.tokens.start..b.tokens.end]);
    }
    let gone = |i: &usize| removed.iter().any(|u| u.tokens.contains(i));
    out.extend((at..tokens.len()).filter(|i| !gone(i)).map(|i| tokens[i].clone()));
    Some(out)
}

impl Document {
    /// To the first letter of a note, a header and the like: behind the styles and the number they begin with.
    pub(crate) fn move_cursor_text_start(&mut self, numbered: bool) {
        let tokens: Vec<Token> = self.tokens().iter().cloned().collect();
        self.set_cursor(text_start(&tokens, numbered).max(self.min_cursor()));
    }

    /// Kind and text packet of the part that the code at `at` shows.
    fn part_packet(&self, at: usize, caption: bool) -> Option<(PartKind, u16)> {
        let token = self.tokens().get(at)?;
        let Token::RawVariable(rv) = &*token else { return None };
        if let Some((kind, pid)) = rv.note_on() {
            use crate::codes::NoteKind::*;
            return Some((match kind { Footnote => PartKind::Footnote, Endnote => PartKind::Endnote }, pid));
        }
        let prefix = self.wpd_prefix()?;
        if let Some(pid) = rv.comment_pid() {
            return Some((PartKind::Comment, prefix.resolve_comment_subdoc_pid(pid)?));
        }
        let (kind, pid) = match (rv.group, rv.subgroup) {
            (0xD6, 0..=1) => (PartKind::Header, *rv.prefix_ids().first()?),
            (0xD6, 2..=3) => (PartKind::Footer, *rv.prefix_ids().first()?),
            (0xD6, 4..=5) => (PartKind::Watermark, *rv.prefix_ids().first()?),
            (0xD1, 0x15) => (PartKind::DelayCodes, rv.delay_codes_spec()?.subdoc_pid),
            (0xD4, 0x07) => match self.ref_code(rv)? {
                crate::refs::RefCode::ToaFull { text_pid, .. } => (PartKind::FullForm, text_pid),
                _ => return None,
            },
            (0xDF, 0..=2) => {
                let spec = BoxSpec::read(rv, prefix)?;
                match caption {
                    true => (PartKind::Caption, spec.caption_pid),
                    false => (PartKind::BoxText, spec.text_pid),
                }
            }
            _ => return None,
        };
        (pid != 0).then_some((kind, pid))
    }

    /// Kind and packet number of the part that the code at `at` shows, if it shows one.
    pub fn part_at(&self, at: usize, caption: bool) -> Option<(PartKind, u16)> {
        self.part_packet(at, caption)
    }

    /// The text of the header, footer, watermark, note, comment or box whose code is at `at`.
    pub fn part_text(&self, at: usize) -> Option<(PartKind, String)> {
        self.read_part(at, false)
    }

    /// The caption of the box at `at`, without its number.
    pub fn caption_text(&self, at: usize) -> Option<String> {
        self.box_at(at)?;
        self.read_part(at, true).map(|p| p.1)
    }

    fn read_part(&self, at: usize, caption: bool) -> Option<(PartKind, String)> {
        let (kind, pid) = self.part_packet(at, caption)?;
        let tokens = self.subdocument_tokens(pid)?;
        Some((kind, shown(&units(&tokens, kind.is_numbered()))))
    }

    /// Change the text of the part whose code is at `at`. Returns `false` if there is none.
    pub fn set_part_text(&mut self, at: usize, text: &str) -> bool {
        self.write_part(at, false, text)
    }

    /// Change the caption that the box at `at` already has.
    pub fn set_caption_text(&mut self, at: usize, text: &str) -> bool {
        self.write_part(at, true, text)
    }

    fn write_part(&mut self, at: usize, caption: bool, text: &str) -> bool {
        let Some((kind, pid)) = self.part_packet(at, caption) else { return false };
        let Some(tokens) = self.subdocument_tokens(pid) else { return false };
        let Some(new) = with_text(&tokens, kind.is_numbered(), text) else { return true };
        self.store_part(at, kind, pid, &new)
    }

    /// Make `new` the tokens of the part `pid` that the code at `at` shows.
    fn store_part(&mut self, at: usize, kind: PartKind, pid: u16, new: &[Token]) -> bool {
        // WP sets the formula of a changed equation again.
        if kind == PartKind::BoxText {
            self.forget_formula(at);
        }
        // A copied code shares its packet with the original.
        let shared = (0..self.tokens().len())
            .any(|i| i != at && [false, true].iter().any(|&c| self.part_packet(i, c).is_some_and(|p| p.1 == pid)));
        if shared && kind != PartKind::Comment {
            let new_pid = self.wpd_prefix_for_edit().add_subdocument_packet(new);
            let Some(Token::RawVariable(mut rv)) = self.tokens().get(at).map(|t| t.clone()) else { return false };
            rv.remap_prefix_ids(&[(pid, new_pid)].into());
            self.replace_code(at, Token::RawVariable(rv));
            return true;
        }
        self.wpd_prefix_for_edit().update_subdocument_packet(pid, new)
    }

    /// The part whose code is at `at` as a document of its own, for an editing window: its
    /// tokens with this document's packets, fonts and styles. `caption` asks for the caption of
    /// a box instead of its text. Also returns the number of the part's packet, by which
    /// [`Self::part_code_of`] finds the code again.
    pub fn part_document(&self, at: usize, caption: bool) -> Option<(PartKind, u16, Document)> {
        let (kind, pid) = self.part_packet(at, caption)?;
        let tokens = self.subdocument_tokens(pid)?;
        let mut page = *self.page();
        if kind == PartKind::Comment {
            // WP's window for a comment has margins of a quarter of an inch.
            (page.margin_left, page.margin_right, page.margin_top, page.margin_bottom) = (crate::Wpu(300), crate::Wpu(300), crate::Wpu(300), crate::Wpu(300));
        }
        Some((kind, pid, Document::of_part(self.wpd_prefix().cloned(), tokens, page)))
    }

    /// Where the code stands that shows the part kept in packet `pid`: `near` if it is still
    /// there, or else the first such code.
    pub fn part_code_of(&self, pid: u16, near: usize) -> Option<usize> {
        let shows = |i: usize| [false, true].iter().any(|&c| self.part_packet(i, c).is_some_and(|p| p.1 == pid));
        if shows(near) {
            return Some(near);
        }
        (0..self.tokens().len()).find(|&i| shows(i))
    }

    /// Put back the part that [`Self::part_document`] gave out for the code at `at`, as `edited`
    /// holds it now. Packets that `edited` has gained (fonts, styles, boxes) come along.
    pub fn set_part_document(&mut self, at: usize, caption: bool, edited: &Document) -> bool {
        let Some((kind, pid)) = self.part_packet(at, caption) else { return false };
        let mut tokens: Vec<Token> = edited.tokens().iter().cloned().collect();
        let held = |p: &crate::wpd::prefix::WpdPrefix| edited.wpd_prefix().is_none_or(|e| p.holds_packets_of(e, &tokens));
        if self.wpd_prefix().is_some_and(held) {
            if self.subdocument_tokens(pid).as_deref() == Some(&tokens[..]) {
                return true;
            }
        } else if let Some(source) = edited.wpd_prefix() {
            self.wpd_prefix_for_edit().adopt_packets(source, &mut tokens);
        }
        self.store_part(at, kind, pid, &tokens)
    }

    /// Make endnotes of the footnotes between two tokens, or of all of them, or the other way round
    /// (`from` is the kind they have now). Returns how many there were.
    pub fn convert_notes(&mut self, from: crate::codes::NoteKind, range: Option<(usize, usize)>) -> usize {
        use crate::codes::NoteKind::*;
        let (lo, hi) = range.unwrap_or((0, self.tokens().len()));
        let is = |t: &Token| matches!(t, Token::RawVariable(v) if v.note_on().is_some_and(|n| n.0 == from));
        let notes: Vec<usize> = (lo..hi.min(self.tokens().len())).filter(|&i| is(&self.tokens()[i])).collect();
        let cursor_from_end = self.tokens().len() - self.cursor().min(self.tokens().len());
        for &at in notes.iter().rev() {
            let Some((_, pid)) = self.part_packet(at, false) else { continue };
            let Some(tokens) = self.subdocument_tokens(pid) else { continue };
            let text = tokens[text_start(&tokens, true)..].to_vec();
            self.delete_range_quietly(at, at + 1);
            match from {
                Footnote => self.insert_endnote(&text),
                Endnote => self.insert_footnote(&text),
            };
        }
        self.set_cursor(self.tokens().len().saturating_sub(cursor_from_end));
        notes.len()
    }

    /// The code of header, footer or watermark `subgroup` (`0xD6 0x00..=0x05`) that holds at
    /// `cursor`, or else the first one after it.
    pub fn header_code_near(&self, cursor: usize, subgroup: u8) -> Option<usize> {
        let mut found = None;
        for (i, t) in self.tokens().iter().enumerate() {
            if i >= cursor && found.is_some() {
                break;
            }
            if matches!(t, Token::RawVariable(v) if v.group == 0xD6 && v.subgroup == subgroup)
                && self.part_packet(i, false).is_some()
            {
                found = Some(i);
            }
        }
        found
    }
}

impl PartKind {
    fn is_numbered(self) -> bool {
        matches!(self, Self::Footnote | Self::Endnote | Self::Caption)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::Attribute::Bold;

    #[test]
    fn codes_between_unchanged_characters_stay() {
        let mut tokens = text_with_numbers("Page ");
        tokens.push(Token::AttrOn(Bold));
        tokens.extend(text_with_numbers("[Pg #]"));
        tokens.push(Token::AttrOff(Bold));
        tokens.extend(text_with_numbers(" end"));
        assert_eq!(shown(&units(&tokens, false)), "Page [Pg #] end");
        assert_eq!(with_text(&tokens, false, "Page [Pg #] end"), None);
        for text in ["Page [Pg #]x end", "[Pg #] end", "P. [Pg #] of [Tot Pages #]\nend", "", "x"] {
            let new = with_text(&tokens, false, text).unwrap();
            assert_eq!(shown(&units(&new, false)), text);
            assert_eq!(new.iter().filter(|t| matches!(t, Token::AttrOn(_) | Token::AttrOff(_))).count(), 2);
        }
        let new = with_text(&tokens, false, "Page [Pg #]x end").unwrap();
        assert_eq!(new[new.len() - 6], Token::Char('x'));
    }

    /// A header opened as a document, changed there with the commands of a document, and put
    /// back: the header shows the new text and keeps its codes, also in the saved file.
    #[test]
    fn a_part_is_edited_as_a_document_and_put_back() {
        use crate::codes::{HeaderFooterKind, HeaderFooterOccurrence};
        let mut doc = Document::new();
        let head: Vec<Token> = "Head".chars().map(Token::Char).collect();
        doc.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &head);
        doc.insert_str("Body");
        let at = doc.header_code_near(0, 0).unwrap();
        let (kind, pid, mut part) = doc.part_document(at, false).unwrap();
        assert_eq!(kind, PartKind::Header);
        assert_eq!(part.plain_text(), "Head");
        // Unchanged: nothing is written.
        let before = doc.revision();
        assert!(doc.set_part_document(at, false, &part));
        assert_eq!(doc.revision(), before);

        part.insert_str(" ");
        part.toggle_attribute(Bold);
        part.insert_str("two");
        part.toggle_attribute(Bold);
        assert_eq!(doc.part_code_of(pid, at), Some(at));
        assert_eq!(doc.part_code_of(pid, at + 3), Some(at));
        assert!(doc.set_part_document(at, false, &part));
        assert_eq!(doc.part_text(at), Some((PartKind::Header, "Head two".to_string())));
        assert_eq!(doc.plain_text(), "Body");

        let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        let at = again.header_code_near(0, 0).unwrap();
        let (_, _, part) = again.part_document(at, false).unwrap();
        assert_eq!(part.plain_text(), "Head two");
        assert!(part.tokens().iter().any(|t| *t == Token::AttrOn(Bold)));
    }
}
