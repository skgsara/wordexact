//! Codes of Format > Typesetting: Leading Adjustment (`0xD3 0x07`), Kerning (`0xD4 0x16`), the
//! justification limits (`0xD4 0x24`) and Printer Command (`0xD4 0x15`).
//!
//! Read from files of live WP 8.1 (docs/re/35-format-commands.md). WP 8.1 for Linux writes the
//! codes for Automatic Kerning and for the limits, but neither changed a line end, a space or a
//! letter, on the screen or in its PostScript, in any text tried; here they do nothing either.

use crate::codes::{RawVariableFunction, Token};
use crate::document::Document;
use crate::wpd::prefix::WpdPrefix;
use serde::{Deserialize, Serialize};
use std::io::Read;

/// Prefix packet with the text of a printer command, or the name of a file that holds one.
const PACKET_PRINTER_COMMAND: u8 = 0x24;

const MOST_FILE_BYTES: u64 = 1 << 20;

/// Spaces of justified lines may shrink and grow to these percentages.
pub const DEFAULT_LIMITS: (u16, u16) = (60, 400);

/// A Printer Command: text that goes to the printer as it is, `<27>` standing for character 27,
/// or the name of a file with such text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrinterCommand {
    Text(String),
    File(String),
    /// Pause Printer (`0xD4 0x28`), a code without data: the printer waits here.
    Pause,
}

impl PrinterCommand {
    /// The bytes sent to the printer. `None` if the file cannot be read. The name comes from the
    /// document, so only an ordinary file is opened, and no more of it read than a command can be.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        match self {
            Self::Pause => None,
            Self::Text(text) => Some(command_bytes(text)),
            Self::File(name) => {
                let mut out = Vec::new();
                let file = std::fs::metadata(name).ok().filter(|m| m.is_file()).and_then(|_| std::fs::File::open(name).ok())?;
                file.take(MOST_FILE_BYTES).read_to_end(&mut out).ok()?;
                Some(out)
            }
        }
    }
}

/// Put characters in place of their numbers in angle brackets.
fn command_bytes(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let number = rest.strip_prefix('<').and_then(|r| r.split_once('>'));
        if let Some((byte, after)) = number.and_then(|(n, after)| Some((n.parse::<u8>().ok()?, after))) {
            out.push(byte);
            rest = after;
            continue;
        }
        match u8::try_from(u32::from(c)) {
            Ok(byte) => out.push(byte),
            Err(_) => out.push(b'?'),
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

fn words(a: u16, b: u16) -> [u8; 4] {
    let ([a0, a1], [b0, b1]) = (a.to_le_bytes(), b.to_le_bytes());
    [a0, a1, b0, b1]
}

impl RawVariableFunction {
    /// What a Leading Adjustment code adds to the height of a line.
    pub fn leading_adjustment(&self) -> Option<i16> {
        let (data, _) = self.non_deletable_and_deletable().filter(|_| (self.group, self.subgroup) == (0xD3, 0x07))?;
        Some(i16::from_le_bytes([*data.first()?, *data.get(1)?]))
    }

    pub fn leading_adjustment_code(new: i16, old: i16) -> Self {
        let mut body = vec![0, 2, 0];
        body.extend(new.to_le_bytes());
        body.extend(old.to_le_bytes());
        Self::new(0xD3, 0x07, body)
    }

    pub fn automatic_kerning(&self) -> Option<bool> {
        let (data, _) = self.non_deletable_and_deletable().filter(|_| (self.group, self.subgroup) == (0xD4, 0x16))?;
        Some(*data.first()? != 0)
    }

    pub fn automatic_kerning_code(on: bool) -> Self {
        Self::new(0xD4, 0x16, vec![0, 1, 0, on.into(), (!on).into()])
    }

    /// The least and the largest space of justified lines, in percent.
    pub fn justification_limits(&self) -> Option<(u16, u16)> {
        let (data, _) = self.non_deletable_and_deletable().filter(|_| (self.group, self.subgroup) == (0xD4, 0x24))?;
        let word = |i: usize| Some(u16::from_le_bytes([*data.get(i)?, *data.get(i + 1)?]));
        Some((word(0)?, word(2)?))
    }

    pub fn justification_limits_code(new: (u16, u16), old: (u16, u16)) -> Self {
        let mut body = vec![0, 4, 0];
        body.extend(words(new.0, new.1));
        body.extend(words(old.0, old.1));
        Self::new(0xD4, 0x24, body)
    }

    pub fn is_printer_command(&self) -> bool {
        (self.group, self.subgroup) == (0xD4, 0x15)
    }

    pub fn printer_command(&self, prefix: &WpdPrefix) -> Option<PrinterCommand> {
        let (kind, _) = self.non_deletable_and_deletable().filter(|_| self.is_printer_command())?;
        let packet = prefix.packet_by_id(*self.prefix_ids().first()?)?;
        if packet.packet_type != PACKET_PRINTER_COMMAND {
            return None;
        }
        if kind.first() == Some(&0) {
            let units = packet.data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0);
            return Some(PrinterCommand::File(char::decode_utf16(units).map(|c| c.unwrap_or('?')).collect()));
        }
        Some(PrinterCommand::Text(packet.data.iter().map(|b| char::from(*b)).collect()))
    }
}

impl Document {
    fn last_value<T>(&self, read: impl Fn(&RawVariableFunction) -> Option<T>) -> Option<T> {
        let end = self.cursor().min(self.tokens().len());
        (0..end).rev().find_map(|i| match &self.tokens()[i] {
            Token::RawVariable(rv) => read(rv),
            _ => None,
        })
    }

    pub fn leading_at_cursor(&self) -> i16 {
        self.last_value(RawVariableFunction::leading_adjustment).unwrap_or(0)
    }

    pub fn kerning_at_cursor(&self) -> bool {
        self.last_value(RawVariableFunction::automatic_kerning).unwrap_or(false)
    }

    pub fn justification_limits_at_cursor(&self) -> (u16, u16) {
        self.last_value(RawVariableFunction::justification_limits).unwrap_or(DEFAULT_LIMITS)
    }

    /// Line Height [Leading] Adjustment, from the paragraph of the cursor on.
    pub fn set_leading(&mut self, wpu: i16) {
        let old = self.leading_at_cursor();
        if wpu != old {
            self.insert_at_paragraph_start(vec![RawVariableFunction::leading_adjustment_code(wpu, old)]);
        }
    }

    pub fn set_kerning(&mut self, on: bool) {
        if on != self.kerning_at_cursor() {
            self.insert_token(Token::RawVariable(RawVariableFunction::automatic_kerning_code(on)));
        }
    }

    pub fn set_justification_limits(&mut self, least: u16, most: u16) {
        let (old, new) = (self.justification_limits_at_cursor(), (least.min(100), most.clamp(100, 9999)));
        if new != old {
            self.insert_token(Token::RawVariable(RawVariableFunction::justification_limits_code(new, old)));
        }
    }

    /// The Overstrike code nearest to `at`: at or behind it with `forward`, else before it.
    pub fn overstrike_from(&self, at: usize, forward: bool) -> Option<usize> {
        let tokens = self.tokens();
        let is = |i: &usize| matches!(&tokens[*i], Token::RawVariable(rv) if rv.overstrike_chars().is_some());
        let at = at.min(tokens.len());
        if forward { (at..tokens.len()).find(is) } else { (0..at).rev().find(is) }
    }

    /// Other characters for the Overstrike code at `at`.
    pub fn replace_overstrike(&mut self, at: usize, chars: &str) {
        let chars: Vec<char> = chars.chars().filter(|c| !c.is_control()).take(32).collect();
        if !chars.is_empty() && at < self.tokens().len() {
            self.replace_code(at, Token::RawVariable(RawVariableFunction::overstrike(&chars)));
        }
    }

    /// Format > Typesetting > Printer Command.
    pub fn insert_printer_command(&mut self, command: &PrinterCommand) {
        let (data, kind) = match command {
            PrinterCommand::Pause => {
                return self.insert_token(Token::RawVariable(RawVariableFunction::new(0xD4, 0x28, vec![0; 3])));
            }
            PrinterCommand::Text(text) => (text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect(), 1),
            PrinterCommand::File(name) => {
                (name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>(), 0)
            }
        };
        let pid = self.wpd_prefix_for_edit().append_packet(0, PACKET_PRINTER_COMMAND, 1, data);
        let [lo, hi] = pid.to_le_bytes();
        let code = RawVariableFunction::new(0xD4, 0x15, vec![0x80, 1, lo, hi, 1, 0, kind]);
        self.insert_token(Token::RawVariable(code));
    }
}

/// The printer commands between two tokens of the document. `undone` is how deep the first one
/// stands in text kept for Undo.
pub(crate) fn commands_in(
    doc: &Document,
    range: std::ops::Range<usize>,
    mut undone: usize,
) -> Vec<(usize, PrinterCommand)> {
    let Some(prefix) = doc.wpd_prefix() else { return Vec::new() };
    if !prefix.packets.iter().any(|p| p.packet_type == PACKET_PRINTER_COMMAND) {
        return Vec::new();
    }
    let tokens = doc.tokens();
    let mut out = Vec::new();
    for at in range.start..range.end.min(tokens.len()) {
        match &tokens[at] {
            Token::RawFixed { code: 0xF1, payload } => match payload.first() {
                Some(0) => undone += 1,
                Some(1) => undone = undone.saturating_sub(1),
                _ => {}
            },
            Token::RawVariable(rv) if undone == 0 && rv.is_printer_command() => {
                out.extend(rv.printer_command(prefix).map(|command| (at, command)));
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(rv: &RawVariableFunction) -> String {
        rv.body.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_codes_are_written_as_wp_writes_them() {
        assert_eq!(body(&RawVariableFunction::leading_adjustment_code(120, 0)), "00 02 00 78 00 00 00");
        assert_eq!(body(&RawVariableFunction::automatic_kerning_code(true)), "00 01 00 01 00");
        let limits = RawVariableFunction::justification_limits_code((50, 300), DEFAULT_LIMITS);
        assert_eq!(body(&limits), "00 04 00 32 00 2C 01 3C 00 90 01");
        assert_eq!(limits.justification_limits(), Some((50, 300)));
    }

    #[test]
    fn printer_commands_keep_their_text() {
        let mut doc = Document::new();
        for command in [PrinterCommand::Text("<27>E".into()), PrinterCommand::File("/tmp/x.ps".into())] {
            doc.insert_printer_command(&command);
            let prefix = doc.wpd_prefix().unwrap();
            let Token::RawVariable(code) = &doc.tokens()[doc.cursor() - 1] else { panic!() };
            assert_eq!(code.printer_command(prefix), Some(command));
        }
        let Token::RawVariable(code) = &doc.tokens()[doc.cursor() - 2] else { panic!() };
        let pid = code.prefix_ids()[0];
        // WP: D4 15 0E 00 80 01 04 00 01 00 01 0E 00 D4 and a packet with the five characters.
        assert_eq!(body(code), format!("80 01 {pid:02X} 00 01 00 01"));
        assert_eq!(doc.wpd_prefix().unwrap().packet_by_id(pid).unwrap().data, b"<27>E");
        assert_eq!(command_bytes("<27>E<x><300>A"), b"\x1bE<x><300>A");
        assert!(doc.reveal_codes_string().ends_with("[Ptr Cmnd][Ptr Cmnd]"));
    }

    #[test]
    fn leading_adds_to_every_line_of_its_paragraphs() {
        use crate::layout::{layout_document_pages, FallbackMetrics, LayoutOptions};
        let tops = |doc: &Document| -> Vec<(i32, i32)> {
            let layout = layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default());
            layout.pages[0].lines.iter().map(|l| (l.y_top_wpu, l.baseline_y_wpu - l.y_top_wpu)).collect()
        };
        let mut doc = Document::new();
        doc.insert_str("one\ntwo\nthree");
        let before = tops(&doc);
        doc.set_cursor(6);
        doc.set_leading(120);
        let after = tops(&doc);
        // WP 8.1 moves the next line 344 down in place of 224 and leaves the baseline.
        assert_eq!((after[1], after[2].0), (before[1], before[2].0 + 120));
    }
}
