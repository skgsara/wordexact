//! The contents of a style as a document of its own, for WP's Styles Editor: File > Document >
//! Current Document Style, the styles of Format > Styles, and the number of notes in the text and
//! in the note (Footnote Options > Edit Numbering Style). See `docs/re/40-tools-menu.md`.

use crate::codes::{Attribute, NoteKind, RawVariableFunction, StyleMarkerKind, Token};
use crate::document::{closing, is_style_setting, Document};
use crate::wpd::{StyleKind, PACKET_STYLE_DATA};

/// A style whose contents can be edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditedStyle {
    /// WP's InitialStyle: what the whole document starts with.
    Document,
    /// A style of the document by its packet.
    Style(u16),
    /// The codes that end a style, WP's Show 'Off Codes'.
    End(u16),
    /// The number of a note in the text, or at the start of the note itself.
    NoteNumber { kind: NoteKind, in_note: bool },
}

/// System number of WP's styles `Footnote` and `Endnote` for the start of a note.
fn note_style_id(kind: NoteKind) -> u32 {
    match kind {
        NoteKind::Footnote => 0xA4,
        NoteKind::Endnote => 0xA5,
    }
}

fn number(kind: NoteKind) -> Vec<Token> {
    let code = |on: bool| {
        Token::RawVariable(match on {
            true => RawVariableFunction::inline_number_on_code(kind.inline_number()),
            false => RawVariableFunction::inline_number_off_code(kind.inline_number()),
        })
    };
    vec![code(true), Token::Char('1'), code(false)]
}

fn is_number_code(t: &Token, kind: NoteKind, on: bool) -> bool {
    matches!(t, Token::RawVariable(v)
        if (if on { v.inline_number_on() } else { v.inline_number_off() }) == Some(kind.inline_number()))
}

/// The number of a style that WP or a person has changed is new: WP finds the style by it.
fn hash_of(codes: &[Token]) -> u16 {
    let bytes = crate::wpd::encode_document_area(codes);
    bytes.iter().fold(0x1505u16, |h, b| h.rotate_left(3).wrapping_add(u16::from(*b))).max(1)
}

impl Document {
    /// Name of `style` as WP's Styles Editor shows it.
    pub fn edited_style_name(&self, style: EditedStyle) -> String {
        match style {
            EditedStyle::Document => "InitialStyle".into(),
            EditedStyle::Style(pid) => self.style_name_by_pid(pid).unwrap_or_default(),
            EditedStyle::End(pid) => format!("{} (off codes)", self.style_name_by_pid(pid).unwrap_or_default()),
            EditedStyle::NoteNumber { kind: NoteKind::Footnote, in_note: false } => "Ftn#inDoc".into(),
            EditedStyle::NoteNumber { kind: NoteKind::Endnote, in_note: false } => "End#inDoc".into(),
            EditedStyle::NoteNumber { kind: NoteKind::Footnote, .. } => "Footnote".into(),
            EditedStyle::NoteNumber { kind: NoteKind::Endnote, .. } => "Endnote".into(),
        }
    }

    fn system_style(&self, id: u32) -> Option<crate::wpd::StyleDefinition> {
        self.styles().into_iter().find(|s| s.system_id == Some(id))
    }

    /// The codes `style` switches on.
    pub fn style_contents(&self, style: EditedStyle) -> Option<Vec<Token>> {
        let of = |s: crate::wpd::StyleDefinition| [s.on_part1, s.on_part2].concat();
        Some(match style {
            EditedStyle::Document => self.initial_codes(),
            EditedStyle::Style(pid) => of(self.styles().into_iter().find(|s| s.pid == pid)?),
            EditedStyle::End(pid) => {
                let s = self.styles().into_iter().find(|s| s.pid == pid && s.kind != StyleKind::Open)?;
                [s.off_part1, s.off_part2].concat()
            }
            EditedStyle::NoteNumber { kind, in_note: false } => {
                let known = self.system_style(0x80 + u32::from(kind.ref_style_number()));
                known.map(of).unwrap_or_else(|| {
                    let sup = Attribute::Superscript;
                    [vec![Token::AttrOn(sup)], number(kind), vec![Token::AttrOff(sup)]].concat()
                })
            }
            EditedStyle::NoteNumber { kind, in_note: true } => match self.system_style(note_style_id(kind)) {
                // The first part opens the style of the document inside the note.
                Some(s) => s.on_part2,
                None => self.standard_note_start(kind),
            },
        })
    }

    /// The start of a note as [`Self::insert_footnote`] writes it.
    fn standard_note_start(&self, kind: NoteKind) -> Vec<Token> {
        let sup = Attribute::Superscript;
        [vec![Token::AttrOn(sup)], number(kind), vec![Token::AttrOff(sup), Token::Char(' ')]].concat()
    }

    /// The contents of `style` as a document for an editing window.
    pub fn style_document(&self, style: EditedStyle) -> Option<Document> {
        let tokens = self.style_contents(style)?;
        Some(Document::of_part(self.wpd_prefix().cloned(), tokens, *self.page()))
    }

    /// Put back what [`Self::style_document`] gave out. Packets that `edited` has gained come along.
    pub fn set_style_document(&mut self, style: EditedStyle, edited: &Document) -> bool {
        let mut tokens: Vec<Token> = edited.tokens().iter().cloned().collect();
        // The codes around the document's own style, which every new document begins with, are no
        // part of a style.
        let is = |t: &Token, f: fn(&crate::codes::RawVariableFunction) -> bool| matches!(t, Token::RawVariable(v) if f(v));
        if tokens.first().is_some_and(|t| is(t, |v| v.is_open_style_on() && v.open_style_system_number() == Some(0x21))) {
            if let Some(end) = tokens.iter().position(|t| is(t, |v| v.is_open_style_off())) {
                tokens.remove(end);
                tokens.remove(0);
            }
        }
        // An attribute that was switched on in front of other codes holds for the text that gets the style.
        let mut i = 0;
        while i < tokens.len() {
            let Token::AttrOff(a) = tokens[i] else {
                i += 1;
                continue;
            };
            let on = tokens[..i].iter().rposition(|t| *t == Token::AttrOn(a) || t.to_plain_text().is_some());
            if !matches!(style, EditedStyle::End(_)) && on.is_some_and(|k| tokens[k] == Token::AttrOn(a)) {
                tokens.remove(i);
            } else {
                i += 1;
            }
        }
        // What is still on at the end goes on with the text that gets the style.
        while !matches!(style, EditedStyle::End(_)) && matches!(tokens.last(), Some(Token::AttrOff(_))) {
            tokens.pop();
        }
        let held = |p: &crate::wpd::prefix::WpdPrefix| edited.wpd_prefix().is_none_or(|e| p.holds_packets_of(e, &tokens));
        if !self.wpd_prefix().is_some_and(held) {
            if let Some(source) = edited.wpd_prefix() {
                self.wpd_prefix_for_edit().adopt_packets(source, &mut tokens);
            }
        }
        self.set_style_contents(style, &tokens)
    }

    /// Switch an attribute in the codes of a style, as WP's Styles Editor does: one code that stays on up to the
    /// end of the style's text. A second time takes it out again, wherever the cursor stands.
    pub fn switch_in_style(&mut self, attr: Attribute) {
        if self.is_attribute_active(attr) {
            let on = self.tokens().iter_range(0..self.cursor()).rposition(|t| *t == Token::AttrOn(attr));
            if let Some(on) = on {
                let at = self.cursor() - 1;
                self.splice_tokens_raw(on, on + 1, Vec::new());
                self.set_cursor(at);
            }
        } else {
            self.insert_token(Token::AttrOn(attr));
        }
    }

    /// Change what `style` switches on, in its packet and everywhere the document uses it.
    pub fn set_style_contents(&mut self, style: EditedStyle, codes: &[Token]) -> bool {
        match style {
            EditedStyle::Document => self.set_initial_codes(codes),
            EditedStyle::Style(pid) => {
                let Some(old) = self.styles().into_iter().find(|s| s.pid == pid) else { return false };
                if old.kind == StyleKind::Open {
                    return self.update_style(pid, codes, &[]);
                }
                if old.kind == StyleKind::Character {
                    // Text and codes that were put at the end of the style stay there.
                    let own = [old.off_part1, old.off_part2].concat().into_iter().filter(|t| !matches!(t, Token::AttrOff(_)) && !is_style_setting(t));
                    let off: Vec<Token> = own.chain(closing(codes)).collect();
                    return self.update_style_parts(pid, codes, &[], &off);
                }
                // WP keeps tabs, indents and text behind the first pair of start codes.
                let behind = |t: &Token| match t {
                    Token::RawVariable(v) => v.group == 0xE0 || v.expansion_pair().is_some(),
                    t => t.to_plain_text().is_some(),
                };
                let split = codes.iter().position(behind).unwrap_or(codes.len());
                let mut off: Vec<Token> = old.off_part1.iter().filter(|t| matches!(t, Token::RawVariable(_)) && !is_style_setting(t)).cloned().collect();
                off.extend(closing(codes));
                self.update_style_parts(pid, &codes[..split], &codes[split..], &off)
            }
            EditedStyle::End(pid) => {
                let Some(old) = self.styles().into_iter().find(|s| s.pid == pid && s.kind != StyleKind::Open) else { return false };
                self.update_style_parts(pid, &old.on_part1, &old.on_part2, codes)
            }
            EditedStyle::NoteNumber { kind, in_note } => {
                if !codes.iter().any(|t| is_number_code(t, kind, true)) {
                    return false; // a note without its number cannot be told from text
                }
                match in_note {
                    false => self.set_note_reference(kind, codes),
                    true => self.set_note_start(kind, codes),
                }
                self.count_notes_again();
                true
            }
        }
    }

    fn set_note_reference(&mut self, kind: NoteKind, codes: &[Token]) {
        let prefix = self.wpd_prefix_for_edit();
        let pid = prefix.ensure_note_ref_style(kind);
        prefix.update_style_data_packet(pid, &[], codes, &[], &[]);
        self.mark_style_changed(pid, hash_of(codes));
        // The number in every reference of this kind.
        let on = |t: &Token| matches!(t, Token::RawVariable(v) if matches!(v.style_marker(), Some((StyleMarkerKind::OpenOn, Some(p))) if p == pid));
        let off = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_open_style_off());
        let places: Vec<usize> = (0..self.tokens().len()).filter(|&i| on(&self.tokens()[i])).collect();
        for start in places.into_iter().rev() {
            let Some(end) = (start + 1..self.tokens().len()).find(|&i| off(&self.tokens()[i])) else { continue };
            let code = self.note_reference_code(kind, pid);
            self.replace_tokens(start, end, [vec![code], codes.to_vec()].concat());
        }
    }

    fn note_reference_code(&self, kind: NoteKind, pid: u16) -> Token {
        let hash = self.wpd_prefix().and_then(|p| p.packet_by_id(pid)?.parse_style_data()).map_or(0, |s| s.hash);
        Token::RawVariable(RawVariableFunction::style_open_on(pid, hash, kind.ref_style_number()))
    }

    /// Hash and "changed" flag of a style packet.
    fn mark_style_changed(&mut self, pid: u16, hash: u16) {
        let found = |p: &&mut crate::wpd::PrefixPacket| p.id == pid && p.packet_type == PACKET_STYLE_DATA;
        if let Some(p) = self.wpd_prefix_for_edit().packets.iter_mut().find(found) {
            p.data[27] &= !1;
            p.data[28..30].copy_from_slice(&hash.to_le_bytes());
        }
        self.note_prefix_mutated();
    }

    fn set_note_start(&mut self, kind: NoteKind, codes: &[Token]) {
        let id = note_style_id(kind);
        let pid = match self.system_style(id) {
            Some(s) => s.pid,
            None => {
                let mut data = vec![1, 0, 0, 0, 4, 0];
                [40u32, 0, 0, 0, 0].iter().for_each(|v| data.extend_from_slice(&v.to_le_bytes()));
                data.extend_from_slice(&[StyleKind::Open as u8, 0x32, 0, 0, 0x24, 0]);
                [id, id].iter().for_each(|v| data.extend_from_slice(&v.to_le_bytes()));
                self.wpd_prefix_for_edit().append_packet(0x0B, PACKET_STYLE_DATA, 1, data)
            }
        };
        let first = self.system_style(id).map(|s| s.on_part1).unwrap_or_default();
        self.wpd_prefix_for_edit().update_style_data_packet(pid, &first, codes, &[], &[]);
        self.mark_style_changed(pid, hash_of(codes));
        let notes: Vec<u16> = self.list_notes(Some(kind)).into_iter().map(|n| n.2).collect();
        for note in notes {
            let Some(old) = self.subdocument_tokens(note) else { continue };
            let rest = old[self.note_start_len(&old, kind)..].to_vec();
            let new = [self.note_start_codes(kind), rest].concat();
            self.wpd_prefix_for_edit().update_subdocument_packet(note, &new);
        }
        self.note_prefix_mutated();
    }

    /// Length of the number and what belongs to it at the start of a note.
    fn note_start_len(&self, note: &[Token], kind: NoteKind) -> usize {
        let Some(off) = note.iter().position(|t| is_number_code(t, kind, false)) else { return 0 };
        let style_end = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_open_style_off());
        let styled = matches!(note.first(), Some(Token::RawVariable(v)) if matches!(v.style_marker(), Some((StyleMarkerKind::OpenOn, _))));
        if let Some(end) = note[off..].iter().position(style_end).filter(|_| styled) {
            return off + end + 1;
        }
        let standard = self.standard_note_start(kind);
        let tail = &standard[standard.iter().position(|t| is_number_code(t, kind, false)).map_or(0, |n| n + 1)..];
        off + 1 + note[off + 1..].iter().zip(tail).take_while(|(a, b)| a == b).count()
    }

    /// What a new note starts with.
    pub(crate) fn note_start_codes(&self, kind: NoteKind) -> Vec<Token> {
        let changed = |s: &crate::wpd::StyleDefinition| {
            self.wpd_prefix().and_then(|p| p.packet_by_id(s.pid)).is_some_and(|p| p.data.get(27).is_some_and(|f| f & 1 == 0))
        };
        let Some(style) = self.system_style(note_style_id(kind)).filter(changed) else { return self.standard_note_start(kind) };
        let code = RawVariableFunction::style_open_on(style.pid, style.hash, (note_style_id(kind) - 0x80) as u8);
        let mut out = vec![Token::RawVariable(code)];
        out.extend(style.on_part2);
        // WP ends this style and its InitialStyle with 4.
        out.push(Token::RawVariable(RawVariableFunction::new(0xDD, 0x0B, vec![0x03, 0x00, 0x00, 0x04])));
        out
    }

    /// The codes of a reference to a new note, between the note codes.
    pub(crate) fn note_reference_codes(&mut self, kind: NoteKind) -> Vec<Token> {
        let pid = self.ensure_wpd_prefix_mut().ensure_note_ref_style(kind);
        let mut out = vec![self.note_reference_code(kind, pid)];
        out.extend(self.style_contents(EditedStyle::NoteNumber { kind, in_note: false }).unwrap_or_default());
        out.push(Token::RawVariable(RawVariableFunction::note_ref_style_off()));
        out
    }
}
