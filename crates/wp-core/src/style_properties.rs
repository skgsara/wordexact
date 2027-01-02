//! Name, description, type and Enter key of a style, as WP's Styles Editor and its macro commands `StyleRename`,
//! `StyleDescription`, `StyleType`, `StyleEnterKeySetting` and `StyleLinkTo` set them. The bytes were read from
//! files of live WP 8.1 (docs/re/40-tools-menu.md, "Styles Editor").

use crate::codes::{StyleMarkerKind, Token};
use crate::document::Document;
use crate::wpd::PACKET_STYLE_DATA;
use crate::{StyleDefinition, StyleKind};

/// A style that was deleted.
const PACKET_DELETED_STYLE: u8 = 0x2E;

/// Longest name and description that are written: the places in the packet have 16 bits.
const MOST_LETTERS: usize = 1000;

/// What the Enter key does inside of a style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StyleEnter {
    /// A paragraph style ends with the paragraph; inside a character style the line ends and the style goes on.
    HardReturn,
    /// The style is switched off. In a character style that is all the key does.
    Off,
    /// Off and on again: each paragraph has the style.
    #[default]
    Again,
    /// Off, and the style with this packet on.
    Other(u16),
}

#[derive(Debug, Clone, PartialEq)]
pub struct StyleProperties {
    pub name: String,
    pub description: String,
    pub kind: StyleKind,
    pub enter: StyleEnter,
}

/// Text in the form of style packets: two bytes a character and a zero.
fn words(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for c in text.chars() {
        match crate::wp_charsets::unicode_to_wp_extended_char(c).filter(|_| !c.is_ascii()) {
            Some((set, n)) => out.extend([n, set]),
            None => c.encode_utf16(&mut [0; 2]).iter().for_each(|u| out.extend(u.to_le_bytes())),
        }
    }
    out.extend([0, 0]);
    out
}

fn text_of(bytes: &[u8]) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0);
    units
        .map(|u| {
            let [n, set] = u.to_le_bytes();
            let wp = (1..=15).contains(&set).then(|| crate::wp_charsets::wp_extended_char_to_unicode(set, n)).flatten();
            wp.or(char::from_u32(u.into())).unwrap_or('?')
        })
        .collect()
}

fn word(data: &[u8], at: usize) -> usize {
    data.get(at..at + 2).map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])))
}

/// WP gives a style without codes this number.
fn empty_hash(kind: StyleKind) -> u16 {
    u16::from(kind as u8) * 2
}

impl Document {
    pub fn style_properties(&self, pid: u16) -> Option<StyleProperties> {
        let packet = self.wpd_prefix()?.packet_by_id(pid)?;
        let style = packet.parse_style_data()?;
        let data = &packet.data;
        // The description stands between the name and the codes.
        let (from, to) = (word(data, 30), word(data, 6));
        let description = if style.system_id.is_some() { String::new() } else { text_of(data.get(from..to).unwrap_or_default()) };
        let linked = word(data, 2) as u16;
        let enter = match data[27] & 0x0C {
            0x0C if linked != 0 && linked != pid => StyleEnter::Other(linked),
            0x0C => StyleEnter::Again,
            0x04 => StyleEnter::Off,
            _ => StyleEnter::HardReturn,
        };
        Some(StyleProperties { name: style.name, description, kind: style.kind, enter })
    }

    /// Write `new` into the packet of the style. The names of WP's own styles stay. `false` if the name is taken or
    /// empty.
    pub fn set_style_properties(&mut self, pid: u16, new: &StyleProperties) -> bool {
        let Some(old) = self.style_properties(pid) else { return false };
        let own = self.styles().iter().any(|s| s.pid == pid && s.system_id.is_none());
        let name = new.name.trim();
        if name.is_empty() || self.styles().iter().any(|s| s.pid != pid && s.name.eq_ignore_ascii_case(name)) {
            return false;
        }
        if old == *new {
            return true;
        }
        let kinds = [old.kind, new.kind];
        let prefix = self.wpd_prefix_for_edit();
        let Some(packet) = prefix.packets.iter_mut().find(|p| p.id == pid && p.packet_type == PACKET_STYLE_DATA) else { return false };
        let data = &mut packet.data;
        let (linked, action) = match new.enter {
            StyleEnter::HardReturn => (0, 0),
            StyleEnter::Off => (0, 0x04),
            StyleEnter::Again => (0, 0x0C),
            StyleEnter::Other(other) => (other, 0x0C),
        };
        data[2..4].copy_from_slice(&linked.to_le_bytes());
        data[27] = data[27] & !0x0C | action;
        data[26] = new.kind as u8;
        let hash = u16::from_le_bytes([data[28], data[29]]);
        if kinds[0] != kinds[1] && hash == empty_hash(kinds[0]) {
            data[28..30].copy_from_slice(&empty_hash(kinds[1]).to_le_bytes());
        }
        if own && (old.name != name || old.description != new.description) {
            let codes = word(data, 6);
            let cut = |text: &str| words(&text.trim().chars().take(MOST_LETTERS).collect::<String>());
            let (first, second) = (cut(name), cut(&new.description));
            let ends = [32 + first.len(), 32 + first.len() + second.len()];
            data.splice(32..codes, [first, second].concat());
            data[30..32].copy_from_slice(&(ends[0] as u16).to_le_bytes());
            data[6..10].copy_from_slice(&(ends[1] as u32).to_le_bytes());
        }
        self.note_prefix_mutated();
        if kinds[0] != kinds[1] {
            self.change_kind_of_uses(pid, new.kind);
        }
        true
    }

    /// The text that has the style follows a change of its type.
    fn change_kind_of_uses(&mut self, pid: u16, kind: StyleKind) {
        let begins = |t: &Token| matches!(t, Token::RawVariable(v) if matches!(
            v.style_marker(),
            Some((StyleMarkerKind::CharBeginOn | StyleMarkerKind::ParaBeginOn1 | StyleMarkerKind::OpenOn, Some(p))) if p == pid));
        let places: Vec<usize> = (0..self.tokens().len()).filter(|&i| begins(&self.tokens()[i])).collect();
        for at in places.into_iter().rev() {
            let Some((lo, hi)) = self.remove_style_around(at) else { continue };
            if kind == StyleKind::Open && lo == hi {
                self.set_cursor(lo);
            }
            self.apply_style_to_range(pid, lo, hi);
        }
    }

    /// The codes that end the style whose codes begin at `at`, with the values they bring back.
    fn values_at_end_of_style(&self, at: usize) -> Vec<Token> {
        let ends = |t: &Token| match t {
            Token::RawVariable(v) => v.style_marker().map(|m| matches!(m.0, StyleMarkerKind::CharEndOn | StyleMarkerKind::ParaEndOn)),
            _ => None,
        };
        let close = (at..self.tokens().len()).find(|&i| self.tokens().get(i).is_some_and(|t| ends(&t) == Some(true)));
        let Some(close) = close else { return Vec::new() };
        let codes = self.tokens().iter_range(close + 1..self.tokens().len()).take_while(|t| ends(t).is_none());
        codes.filter(|t| !t.is_paragraph_end() && !t.is_unseen_mark()).cloned().collect()
    }

    /// Take away the style whose codes begin at `at`, with the codes it has put in. Returns the text it was around.
    pub(crate) fn remove_style_around(&mut self, at: usize) -> Option<(usize, usize)> {
        let kind = |i: usize| match self.tokens().get(i).as_deref() {
            Some(Token::RawVariable(v)) => v.style_marker().map(|m| m.0),
            _ => None,
        };
        use StyleMarkerKind as K;
        let len = self.tokens().len();
        let find = |from: usize, wanted: K| (from..len).find(|&i| kind(i) == Some(wanted));
        let (begin_end, end_on, end_off) = match kind(at)? {
            K::CharBeginOn => (find(at, K::CharBeginOff)?, K::CharEndOn, K::CharEndOff),
            K::ParaBeginOn1 => (find(at, K::ParaBeginOff2)?, K::ParaEndOn, K::ParaEndOff),
            K::OpenOn => {
                let end = find(at, K::OpenOff)?;
                self.replace_tokens(at, end + 1, Vec::new());
                return Some((at, at));
            }
            _ => return None,
        };
        let close = find(begin_end, end_on)?;
        let closed = find(close, end_off)?;
        // The line end inside of the end codes of a paragraph style stays.
        let keep: Vec<Token> = self.tokens().iter_range(close..closed + 1).filter(|t| t.is_paragraph_end()).cloned().collect();
        self.replace_tokens(close, closed + 1, keep);
        self.replace_tokens(at, begin_end + 1, Vec::new());
        Some((at, close - (begin_end + 1 - at)))
    }

    /// The character style the cursor is in: its packet and the place of its end codes.
    fn character_style_here(&self) -> Option<(u16, usize, usize)> {
        use StyleMarkerKind as K;
        let marker = |i: usize| match self.tokens().get(i).as_deref() {
            Some(Token::RawVariable(v)) => v.style_marker(),
            _ => None,
        };
        let cursor = self.cursor();
        let open = (self.min_cursor()..cursor).rev().find_map(|i| match marker(i)?.0 {
            K::CharBeginOff => Some(Some(i)),
            K::CharEndOff => Some(None),
            _ => None,
        })??;
        let pid = (0..open).rev().find_map(|i| marker(i).filter(|m| m.0 == K::CharBeginOn))?.1?;
        let end = (cursor..self.tokens().len()).find(|&i| marker(i).is_some_and(|m| m.0 == K::CharEndOn))?;
        let last = (end..self.tokens().len()).find(|&i| marker(i).is_some_and(|m| m.0 == K::CharEndOff))?;
        Some((pid, end, last))
    }

    /// The place behind the character style the cursor is in.
    pub(crate) fn end_of_style_here(&self) -> Option<usize> {
        self.character_style_here().map(|(_, _, last)| last + 1)
    }

    /// The Enter key inside of a style that does not simply go on with the next paragraph. `false`: it does.
    pub(crate) fn enter_key_of_style(&mut self) -> bool {
        if let Some((pid, end, last)) = self.character_style_here() {
            let enter = self.style_properties(pid).map_or(StyleEnter::HardReturn, |p| p.enter);
            if enter == StyleEnter::HardReturn {
                return false;
            }
            // Inside of its text the style ends at the cursor; what stands behind is without it, as in live WP.
            let at = self.cursor();
            if at != end {
                let closing: Vec<Token> = self.tokens().iter_range(end..last + 1).cloned().collect();
                let len = closing.len();
                self.replace_tokens(end, last + 1, Vec::new());
                self.replace_tokens(at, at, closing);
                self.set_cursor(at + len);
            } else {
                self.set_cursor(last + 1);
            }
            match enter {
                StyleEnter::Again => self.turn_style_on(pid, None),
                StyleEnter::Other(next) => self.turn_style_on(next, None),
                _ => true,
            };
            return true;
        }
        let Some(pid) = self.paragraph_style_here() else { return false };
        let enter = self.style_properties(pid).map_or(StyleEnter::Again, |p| p.enter);
        if enter == StyleEnter::Again {
            let text = |s: &StyleDefinition| s.on_part1.iter().chain(&s.on_part2).any(|t| t.to_plain_text().is_some());
            if !self.own_styles().iter().any(|s| s.pid == pid && text(s)) {
                return false;
            }
            // A style that puts text in front of each paragraph, such as a word or a sign.
            self.insert_token(Token::HardReturn);
            if self.paragraph_style_here() != Some(pid) {
                self.turn_style_on(pid, None);
            }
            return true;
        }
        self.insert_token(Token::HardReturn);
        let at = self.cursor();
        let begins = |i: &usize| matches!(self.tokens().get(*i).as_deref(), Some(Token::RawVariable(v)) if matches!(v.style_marker(), Some((StyleMarkerKind::ParaBeginOn1, _))));
        let line_end = (self.min_cursor()..at).rev().find(|&i| self.tokens()[i].is_paragraph_end()).unwrap_or(at);
        if let Some(start) = (line_end..self.tokens().len()).take(64).find(begins) {
            if let Some((lo, _)) = self.remove_style_around(start) {
                self.set_cursor(lo);
            }
        }
        if let StyleEnter::Other(next) = enter {
            self.turn_style_on(next, None);
        }
        true
    }

    /// Style `<None>`: the paragraph of the cursor loses its paragraph style.
    pub fn clear_paragraph_style(&mut self) -> bool {
        let (start, end) = self.line_token_bounds(self.cursor());
        let begins = |i: &usize| matches!(self.tokens().get(*i).as_deref(), Some(Token::RawVariable(v)) if matches!(v.style_marker(), Some((StyleMarkerKind::ParaBeginOn1, _))));
        let Some(at) = (start.saturating_sub(4).max(self.min_cursor())..end).find(begins) else { return false };
        let behind = self.tokens().len() - self.cursor();
        let Some((lo, hi)) = self.remove_style_around(at) else { return false };
        // The cursor stays in the text of the paragraph.
        let cursor = self.tokens().len().saturating_sub(behind).clamp(lo, hi.max(lo));
        self.set_cursor(cursor);
        true
    }

    /// The paragraph style the cursor is in.
    fn paragraph_style_here(&self) -> Option<u16> {
        use StyleMarkerKind as K;
        let marks = self.tokens().iter_range(self.min_cursor()..self.cursor()).rev().take_while(|t| !t.is_paragraph_end());
        let (mut inside, mut text) = (false, false);
        for t in marks {
            let Token::RawVariable(v) = t else {
                text |= t.to_plain_text().is_some();
                continue;
            };
            match v.style_marker() {
                // Right behind the end codes the cursor still belongs to the paragraph.
                Some((K::ParaEndOff, _)) if text => return None,
                Some((K::ParaBeginOff2, _)) => inside = true,
                Some((K::ParaBeginOn1, pid)) if inside => return pid,
                _ => {}
            }
        }
        None
    }

    /// Take the style `pid` of another document over, with its packets. One of the same name is replaced.
    pub fn copy_style_from(&mut self, from: &Document, pid: u16) -> Option<u16> {
        use crate::style_contents::EditedStyle;
        let old = from.styles().into_iter().find(|s| s.pid == pid)?;
        let mut properties = from.style_properties(pid)?;
        if let StyleEnter::Other(_) = properties.enter {
            properties.enter = StyleEnter::Again; // the other style may not be here
        }
        let known = self.styles().into_iter().find(|s| s.name.eq_ignore_ascii_case(&old.name)).map(|s| s.pid);
        let new = known.unwrap_or_else(|| self.create_style(&old.name, old.kind, &[], &[]));
        self.set_style_properties(new, &properties);
        self.set_style_document(EditedStyle::Style(new), &from.style_document(EditedStyle::Style(pid))?);
        if let Some(end) = from.style_document(EditedStyle::End(pid)) {
            self.set_style_document(EditedStyle::End(new), &end);
        }
        self.note_prefix_mutated();
        Some(new)
    }

    /// A second style like `pid` with another name.
    pub fn duplicate_style(&mut self, pid: u16, name: &str) -> Option<u16> {
        let name = name.trim();
        if name.is_empty() || self.styles().iter().any(|s| s.name.eq_ignore_ascii_case(name)) {
            return None;
        }
        let style = self.styles().into_iter().find(|s| s.pid == pid)?;
        let properties = self.style_properties(pid)?;
        let on = [style.on_part1.clone(), style.on_part2.clone()].concat();
        let new = self.create_style(name, style.kind, &on, &[]);
        self.update_style_parts(new, &style.on_part1, &style.on_part2, &[style.off_part1, style.off_part2].concat());
        self.set_style_properties(new, &StyleProperties { name: name.to_string(), ..properties });
        Some(new)
    }

    /// Styles a person has made, without WP's own.
    pub fn own_styles(&self) -> Vec<StyleDefinition> {
        self.styles().into_iter().filter(|s| s.system_id.is_none()).collect()
    }

    /// A document that holds only `styles` of this one, as WP writes a style file.
    pub fn style_file(&self, styles: &[u16]) -> Document {
        let mut out = Document::new();
        for pid in styles {
            out.copy_style_from(self, *pid);
        }
        out
    }

    /// `StyleDelete`: take the definition out of the document. `with_codes`: its codes in the text go as well,
    /// otherwise they stay behind as plain codes.
    pub fn delete_style(&mut self, pid: u16, with_codes: bool) -> bool {
        let Some(style) = self.styles().into_iter().find(|s| s.pid == pid && s.system_id.is_none()) else { return false };
        let begins = |t: &Token| matches!(t, Token::RawVariable(v) if matches!(
            v.style_marker(),
            Some((StyleMarkerKind::CharBeginOn | StyleMarkerKind::ParaBeginOn1 | StyleMarkerKind::OpenOn, Some(p))) if p == pid));
        let places: Vec<usize> = (0..self.tokens().len()).filter(|&i| begins(&self.tokens()[i])).collect();
        let (cursor, used) = (self.cursor(), !places.is_empty());
        // Where the codes of the style that was taken away last begin: counted from the end of the text.
        let mut next = usize::MAX;
        for at in places.into_iter().rev() {
            let ends = self.values_at_end_of_style(at);
            let Some((lo, hi)) = self.remove_style_around(at) else { continue };
            if !with_codes {
                let StyleDefinition { on_part1, on_part2, .. } = style.clone();
                let begin = [on_part1, on_part2].concat();
                // Codes that end the style and begin it again at once go both, as in live WP.
                let line_end = self.tokens().get(hi).is_some_and(|t| t.is_paragraph_end());
                let behind = hi + usize::from(line_end);
                if self.tokens().len() - behind == next {
                    self.replace_tokens(behind, behind + begin.len(), Vec::new());
                } else {
                    self.replace_tokens(behind, behind, ends);
                }
                self.replace_tokens(lo, lo, begin);
                next = self.tokens().len() - lo;
            }
        }
        self.set_cursor(cursor.min(self.tokens().len()).max(self.min_cursor()));
        // WP keeps the packet of a style that was used, with another type and how it was deleted.
        let prefix = self.wpd_prefix_for_edit();
        if used {
            if let Some(p) = prefix.packets.iter_mut().find(|p| p.id == pid) {
                p.packet_type = PACKET_DELETED_STYLE;
                p.data[26] = if with_codes { 4 } else { 5 };
            }
        } else {
            prefix.clear_packet(pid);
        }
        self.note_prefix_mutated();
        true
    }
}
