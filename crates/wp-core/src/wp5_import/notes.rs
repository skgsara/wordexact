//! Numbers and options of WP 5.x notes, and the system styles that WP's converter makes for them.
//!
//! The options code (`0xD2 0x03` footnotes, `0x04` endnotes) holds 78 bytes for the old options and 78 for
//! the new ones: line spacing, space between notes, least height, numbering, the characters of a
//! numbering by characters, and how the number looks in the text and in the note, as two strings of
//! 20 bytes with codes. See `docs/re/22-real-file-comparison.md`.

use super::{put_nd, put_token, put_var, read_code, word, Code, Translator, SPACE};
use crate::codes::{NoteKind, RawVariableFunction};
use crate::wpd::prefix::{StyleKind, PACKET_STYLE_DATA};

const OPTIONS: usize = 78;
/// Number of WP's initial style, which the styles of headers and notes call.
const INITIAL: u8 = 0x21;
const BOX_TEXT: u8 = 0x22;
const CAPTION: u8 = 0x23;
const HEADER_A: u8 = 0x27;
const FOOTNOTE: u8 = 0x24;

/// The options of one kind of note.
#[derive(Clone)]
pub(super) struct NoteOptions {
    pub(super) spacing: u16,
    /// Space between notes in WPU.
    pub(super) between: u16,
    /// Codes around the number (`0x8D`) in the text and in the note.
    in_text: Vec<u8>,
    in_note: Vec<u8>,
    /// Numbers are this character, repeated, if it is not 0.
    character: u8,
    /// How much of a note stays together in WPU, and whether a divided one says that it goes on.
    together: u16,
    continued: bool,
    /// As last written to the document: space, character, amount, message.
    written: (u16, u8, u16, bool),
    /// A number set for the next note.
    next: Option<u16>,
}

impl NoteOptions {
    pub(super) fn of(kind: NoteKind) -> Self {
        let sup = [0xC3, 5, 0xC3, 0x8D, 0xC4, 5, 0xC4];
        let in_note = match kind {
            NoteKind::Footnote => [&[b' '; 5][..], &sup].concat(),
            NoteKind::Endnote => vec![0x8D, b'.'],
        };
        Self { spacing: 0x0100, between: 200, in_text: sup.to_vec(), in_note, character: 0, together: 600, continued: false, written: (200, 0, 600, false), next: None }
    }

    /// The current half of an options code.
    pub(super) fn read(&mut self, body: &[u8]) {
        let Some(new) = body.get(OPTIONS..).filter(|n| n.len() >= 58) else { return };
        let text = |at: usize| new[at..at + 20].split(|&b| b == 0).next().unwrap_or(&[]).to_vec();
        if let Some(spacing) = word(new, 0).filter(|&s| s != 0) {
            self.spacing = spacing;
        }
        if let Some(between) = word(new, 2) {
            self.between = between;
        }
        if let Some(together) = word(new, 4).filter(|&t| t != 0) {
            self.together = together;
        }
        self.character = if new[6] & 0x07 == 1 { new[8] } else { 0 };
        self.continued = new[6] & 0x08 != 0;
        for (to, from) in [(&mut self.in_text, text(18)), (&mut self.in_note, text(38))] {
            if from.contains(&0x8D) {
                *to = from;
            }
        }
    }

    /// Take the options as they are for written.
    pub(super) fn leave_out_changes(&mut self) {
        self.written = (self.between, self.character, self.together, self.continued);
    }

    /// The note number is set to the one after `last`.
    pub(super) fn number_after(&mut self, last: u16) {
        self.next = Some(last.saturating_add(1));
    }
}

impl Translator<'_> {
    /// The string around a note number as WP 6-8 codes.
    fn number_codes(&self, kind: NoteKind, in_note: bool) -> Vec<u8> {
        let options = &self.notes[kind as usize];
        let mut rest = if in_note { &options.in_note[..] } else { &options.in_text[..] };
        let mut out = Vec::new();
        while let Some((code, len)) = read_code(rest) {
            rest = &rest[len..];
            match code {
                Code::Byte(0x8D) => {
                    put_token(&mut out, RawVariableFunction::inline_number_on_code(kind.inline_number()));
                    put_token(&mut out, RawVariableFunction::inline_number_off_code(kind.inline_number()));
                }
                Code::Byte(b' ') => out.push(SPACE),
                Code::Byte(b @ 0x21..=0x7E) => out.push(b),
                Code::Fixed(0xC3, &[attr]) if attr < 16 => out.extend_from_slice(&[0xF2, attr, 0xF2]),
                Code::Fixed(0xC4, &[attr]) if attr < 16 => out.extend_from_slice(&[0xF3, attr, 0xF3]),
                Code::Fixed(0xC0, &[ch, set]) => {
                    let (set, ch) = super::wp6_character(set, ch);
                    out.extend_from_slice(&[0xF0, ch, set, 0xF0]);
                }
                _ => {}
            }
        }
        out
    }

    /// The number inside a note.
    pub(super) fn number_in_note(&self, kind: NoteKind) -> Vec<u8> {
        self.number_codes(kind, true)
    }

    /// A system style whose codes are `codes`. Opening the file WP 8.1 puts them in
    /// (`wpd/first_open.rs`).
    pub(super) fn system_style(&mut self, number: u8, flags: u8, codes: &[u8]) -> u16 {
        let key = (number, codes.to_vec());
        if let Some(&pid) = self.system_styles.get(&key) {
            return pid;
        }
        let mut data = vec![1, 0, 0, 0, 4, 0];
        for v in [40, 0, codes.len() as u32, 0, 0] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        // The hash that says that WP has still to make one.
        data.extend_from_slice(&[StyleKind::Open as u8, flags, 0xFF, 0xFF, 0x24, 0]);
        for _ in 0..2 {
            data.extend_from_slice(&(0x80 + u32::from(number)).to_le_bytes());
        }
        data.extend_from_slice(codes);
        let pid = self.packet(0x0B, PACKET_STYLE_DATA, data).unwrap_or(0);
        self.system_styles.insert(key, pid);
        pid
    }

    /// The call of the initial style, or of a system style that begins with it.
    pub(super) fn open_style(&self, pid: u16, number: u8, out: &mut Vec<u8>) {
        let [p0, p1] = pid.to_le_bytes();
        put_var(out, 0xDD, 0x0A, &[0x83, 1, p0, p1, 3, 0, 0, 0, number]);
        put_var(out, 0xDD, 0x0B, &[3, 0, 0]);
    }

    pub(super) fn open_initial_style(&self, out: &mut Vec<u8>) {
        self.open_style(self.initial_style, INITIAL, out);
    }

    /// Start of the text or the caption of a graphics box.
    pub(super) fn open_box_style(&mut self, caption: bool, out: &mut Vec<u8>) {
        let mut codes = Vec::new();
        self.open_initial_style(&mut codes);
        let number = if caption { CAPTION } else { BOX_TEXT };
        let pid = self.system_style(number, 0x22, &codes);
        self.open_style(pid, number, out);
    }

    /// Start of a header or footer (`sub` as in `0xD6`).
    pub(super) fn open_header_style(&mut self, sub: u8, out: &mut Vec<u8>) {
        let mut codes = Vec::new();
        self.open_initial_style(&mut codes);
        let number = HEADER_A + sub;
        let pid = self.system_style(number, 0x22, &codes);
        self.open_style(pid, number, out);
    }

    /// Start of a note that begins with its bare number: `format` and the number are in the style.
    pub(super) fn open_note_style(&mut self, kind: NoteKind, format: &[u8], out: &mut Vec<u8>) {
        let mut codes = Vec::new();
        self.open_initial_style(&mut codes);
        codes.extend_from_slice(format);
        codes.extend(self.number_in_note(kind));
        let number = FOOTNOTE + kind as u8;
        let pid = self.system_style(number, 0x22, &codes);
        self.open_style(pid, number, out);
    }

    /// What changed in the options of notes since the last one, in front of a new one.
    pub(super) fn note_options(&mut self, kind: NoteKind, out: &mut Vec<u8>) {
        let sub = kind as u8;
        let options = &mut self.notes[kind as usize];
        if let Some(next) = options.next.take() {
            let [lo, hi] = next.to_le_bytes();
            put_nd(out, 0xD8, 0x07 + sub, &[1, 0, lo, hi]);
        }
        if options.continued != options.written.3 && sub == 0 {
            options.written.3 = options.continued;
            put_nd(out, 0xD1, 0x0C, &[u8::from(options.continued)]);
        }
        if options.together != options.written.2 {
            options.written.2 = options.together;
            put_nd(out, 0xD1, 0x09 + sub, &options.together.to_le_bytes());
        }
        if options.between != options.written.0 {
            options.written.0 = options.between;
            put_nd(out, 0xD1, 0x07 + sub, &options.between.to_le_bytes());
        }
        if options.character != options.written.1 {
            options.written.1 = options.character;
            match options.character {
                0 => put_nd(out, 0xD9, 0x07 + sub, &[0, 0]),
                c => put_nd(out, 0xD9, 0x07 + sub, &[0, 5, c, 0, 0, 0]),
            }
        }
    }

    /// The reference in the text to the note with packet `pid`.
    pub(super) fn note_reference(&mut self, kind: NoteKind, pid: u16, out: &mut Vec<u8>) {
        let codes = self.number_codes(kind, false);
        let number = kind.ref_style_number();
        let style = self.system_style(number, 0x22, &codes);
        put_token(out, RawVariableFunction::note_on_code(kind, pid));
        self.open_style(style, number, out);
        put_token(out, RawVariableFunction::note_off_code(kind));
    }
}
