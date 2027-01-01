//! Options of footnotes and endnotes: the codes `0xD1 0x07` to `0x0E` behind WP's Footnote Options
//! and Endnote Options dialogs, and `0xDB`/`0xDC` `0x07`/`0x08`, which raise and lower the number
//! of the next note. Read from files of live WP 8.1 (docs/re/37-format-commands.md).

use crate::codes::{FootnoteOptions, NoteKind, NoteNumbering, RawVariableFunction, Token};
use crate::document::Document;
use crate::line_styles;
use crate::native_graphics::LineStyle;
use serde::{Deserialize, Serialize};

pub(crate) fn default_keep_together() -> i32 {
    600
}

pub(crate) fn default_endnote_space() -> i32 {
    200
}

/// Where the line above footnotes stands between the margins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SeparatorPlace {
    #[default]
    Left,
    /// From margin to margin.
    Full,
    Center,
    Right,
    /// At a distance from the left edge of the paper.
    At(u16),
}

impl SeparatorPlace {
    pub fn code(self) -> u8 {
        match self {
            Self::Left => 0,
            Self::Full => 1,
            Self::Center => 2,
            Self::Right => 3,
            Self::At(_) => 4,
        }
    }

    pub fn from_code(code: u8, position: u16) -> Self {
        match code {
            1 => Self::Full,
            2 => Self::Center,
            3 => Self::Right,
            4 => Self::At(position),
            _ => Self::Left,
        }
    }

    /// Left end and length of a line `width` long between the margins `left` and `right`.
    pub(crate) fn span(self, width: i32, left: i32, right: i32) -> (i32, i32) {
        let room = (right - left).max(0);
        let short = width.min(room);
        match self {
            Self::Left => (left, short),
            Self::Full => (left, room),
            Self::Center => (left + (room - short) / 2, short),
            Self::Right => (right - short, short),
            Self::At(x) => (x.into(), width),
        }
    }
}

/// One code for an option of notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootnoteOption {
    /// `style` is the packet of its line style, 0 for no line.
    Separator { style: u16, place: SeparatorPlace, width: i32, above: i32, below: i32 },
    SpaceBetween(NoteKind, i32),
    KeepTogether(NoteKind, i32),
    RestartEachPage(bool),
    ContinuedMessage(bool),
    BelowText(bool),
}

impl FootnoteOptions {
    pub fn apply(&mut self, option: FootnoteOption) {
        match option {
            FootnoteOption::Separator { style, place, width, above, below } => {
                self.separator_style = Some(style);
                self.separator_place = place;
                self.separator_width_wpu = width;
                self.space_above_separator_wpu = above;
                self.space_below_separator_wpu = below;
            }
            FootnoteOption::SpaceBetween(NoteKind::Footnote, w) => self.space_between_notes_wpu = w,
            FootnoteOption::SpaceBetween(NoteKind::Endnote, w) => self.endnote_space_wpu = w,
            FootnoteOption::KeepTogether(NoteKind::Footnote, w) => self.keep_together_wpu = w,
            FootnoteOption::KeepTogether(NoteKind::Endnote, w) => self.endnote_keep_wpu = w,
            FootnoteOption::RestartEachPage(on) => self.restart_each_page = on,
            FootnoteOption::ContinuedMessage(on) => self.continued_message = on,
            FootnoteOption::BelowText(on) => self.below_text = on,
        }
    }

    /// The line style of the separator, `None` for no line.
    pub(crate) fn separator_line(&self, doc: &Document) -> Option<LineStyle> {
        match self.separator_style {
            None => Some(LineStyle::system(0)),
            Some(0) => None,
            Some(pid) => {
                let style = doc.wpd_prefix().and_then(|p| crate::native_graphics::read_line_style(p, pid));
                Some(style.unwrap_or_else(|| LineStyle::system(0)))
            }
        }
    }
}

impl RawVariableFunction {
    /// Decode the codes for options of notes.
    pub fn footnote_option(&self) -> Option<FootnoteOption> {
        if self.group != 0xD1 || !matches!(self.subgroup, 0x07..=0x0E) {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        let word = |i: usize| Some(i32::from(u16::from_le_bytes([*nd.get(i)?, *nd.get(i + 1)?])));
        let on = *nd.first()? != 0;
        Some(match self.subgroup {
            0x07 => FootnoteOption::SpaceBetween(NoteKind::Footnote, word(0)?),
            0x08 => FootnoteOption::SpaceBetween(NoteKind::Endnote, word(0)?),
            0x09 => FootnoteOption::KeepTogether(NoteKind::Footnote, word(0)?),
            0x0A => FootnoteOption::KeepTogether(NoteKind::Endnote, word(0)?),
            0x0B => FootnoteOption::RestartEachPage(on),
            0x0C => FootnoteOption::ContinuedMessage(on),
            0x0D => FootnoteOption::BelowText(on),
            _ => FootnoteOption::Separator {
                style: self.prefix_ids().first().copied().unwrap_or(0),
                place: SeparatorPlace::from_code(*nd.get(4)?, word(7).unwrap_or(0) as u16),
                width: word(5)?,
                above: word(0)?,
                below: word(2)?,
            },
        })
    }

    fn note_option_code(option: FootnoteOption) -> Self {
        let word = |v: i32| v.clamp(0, 0xFFFF) as u16;
        let sized = |sub: u8, new: i32, old: i32| {
            let (new, old) = (word(new).to_le_bytes(), word(old).to_le_bytes());
            Self::new(0xD1, sub, vec![0, 2, 0, new[0], new[1], old[0], old[1]])
        };
        let switch = |sub: u8, on: bool| Self::new(0xD1, sub, vec![0, 1, 0, on.into(), (!on).into()]);
        let of = |kind: NoteKind, sub: u8| sub + u8::from(kind == NoteKind::Endnote);
        match option {
            FootnoteOption::SpaceBetween(kind, w) => sized(of(kind, 0x07), w, default_endnote_space()),
            FootnoteOption::KeepTogether(kind, w) => sized(of(kind, 0x09), w, default_keep_together()),
            FootnoteOption::RestartEachPage(on) => switch(0x0B, on),
            FootnoteOption::ContinuedMessage(on) => switch(0x0C, on),
            FootnoteOption::BelowText(on) => switch(0x0D, on),
            FootnoteOption::Separator { style, place, width, above, below } => {
                let at = if let SeparatorPlace::At(x) = place { x } else { 0 };
                let mut body = vec![0x80, 1];
                body.extend(style.to_le_bytes());
                body.extend([9, 0]);
                body.extend(word(above).to_le_bytes());
                body.extend(word(below).to_le_bytes());
                body.push(place.code());
                body.extend(word(width).to_le_bytes());
                body.extend(at.to_le_bytes());
                Self::new(0xD1, 0x0E, body)
            }
        }
    }

    /// `1` for a code that raises the number of the next note, `-1` for one that lowers it.
    pub fn note_number_step(&self) -> Option<(NoteKind, i32)> {
        let kind = match self.subgroup {
            0x07 => NoteKind::Footnote,
            0x08 => NoteKind::Endnote,
            _ => return None,
        };
        match self.group {
            0xDB => Some((kind, 1)),
            0xDC => Some((kind, -1)),
            _ => None,
        }
    }
}

/// The number of a note after a step; `seq` is the number of the next note or of the last.
pub(crate) fn stepped(seq: u32, step: i32, least: u32) -> u32 {
    seq.saturating_add_signed(step).max(least)
}

/// WP's line above footnotes when nothing is set.
const SINGLE: &str = "Single";

/// What the Footnote Options and Endnote Options dialogs are set to. For endnotes only the
/// numbering, the space and the amount to keep together count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteOptions {
    pub numbering: NoteNumbering,
    pub space_wpu: i32,
    pub keep_together_wpu: i32,
    pub restart_each_page: bool,
    pub continued_message: bool,
    pub below_text: bool,
    pub separator: Separator,
}

/// The Footnote Separator Line dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Separator {
    /// A name of [`line_styles::names`]; `None` for no line.
    pub style: Option<&'static str>,
    pub place: SeparatorPlace,
    pub width_wpu: i32,
    pub above_wpu: i32,
    pub below_wpu: i32,
}

impl Document {
    /// Options in force at the cursor.
    pub fn note_options_at_cursor(&self, kind: NoteKind) -> NoteOptions {
        let mut options = FootnoteOptions::default();
        let mut numbering = NoteNumbering::default();
        for i in 0..self.cursor().min(self.tokens().len()) {
            let Token::RawVariable(rv) = &self.tokens()[i] else { continue };
            if let Some(option) = rv.footnote_option() {
                options.apply(option);
            } else if let Some((_, n)) = rv.note_numbering().filter(|n| n.0 == kind) {
                numbering = n;
            }
        }
        let end = kind == NoteKind::Endnote;
        NoteOptions {
            numbering,
            space_wpu: if end { options.endnote_space_wpu } else { options.space_between_notes_wpu },
            keep_together_wpu: if end { options.endnote_keep_wpu } else { options.keep_together_wpu },
            restart_each_page: options.restart_each_page,
            continued_message: options.continued_message,
            below_text: options.below_text,
            separator: Separator {
                style: match options.separator_style {
                    None => Some(SINGLE),
                    Some(0) => None,
                    Some(pid) => self.wpd_prefix().and_then(|p| line_styles::name_of(p, pid)).or(Some(SINGLE)),
                },
                place: options.separator_place,
                width_wpu: options.separator_width_wpu,
                above_wpu: options.space_above_separator_wpu,
                below_wpu: options.space_below_separator_wpu,
            },
        }
    }

    /// Line style packet of the separator code in force at the cursor.
    fn separator_style_at_cursor(&self) -> Option<u16> {
        (0..self.cursor().min(self.tokens().len())).rev().find_map(|i| match &self.tokens()[i] {
            Token::RawVariable(rv) => match rv.footnote_option()? {
                FootnoteOption::Separator { style, .. } => Some(style),
                _ => None,
            },
            _ => None,
        })
    }

    /// Write what differs from the options in force: the numbering method at the cursor, the rest
    /// at the start of the page, where WP puts it. In the middle of a line these codes end it.
    pub fn set_note_options(&mut self, kind: NoteKind, new: &NoteOptions, page_start: usize) {
        use FootnoteOption::{BelowText, ContinuedMessage, KeepTogether, RestartEachPage, SpaceBetween};
        let old = self.note_options_at_cursor(kind);
        if *new == old {
            return;
        }
        // The first packet of a new document brings its initial style with it.
        let first = self.min_cursor();
        self.wpd_prefix_for_edit();
        let page_start = page_start + self.min_cursor() - first;
        let mut codes = Vec::new();
        let mut add = |changed: bool, option: FootnoteOption| {
            if changed {
                codes.push(RawVariableFunction::note_option_code(option));
            }
        };
        add(new.space_wpu != old.space_wpu, SpaceBetween(kind, new.space_wpu));
        add(new.keep_together_wpu != old.keep_together_wpu, KeepTogether(kind, new.keep_together_wpu));
        if kind == NoteKind::Footnote {
            add(new.restart_each_page != old.restart_each_page, RestartEachPage(new.restart_each_page));
            add(new.continued_message != old.continued_message, ContinuedMessage(new.continued_message));
            add(new.below_text != old.below_text, BelowText(new.below_text));
            if new.separator != old.separator {
                let Separator { style, place, width_wpu: width, above_wpu: above, below_wpu: below } = new.separator;
                // A style that is not in WP's list goes by the name of its single line; it stays.
                let kept = self.separator_style_at_cursor().filter(|_| style == old.separator.style);
                let style = kept.unwrap_or_else(|| {
                    style.and_then(|name| line_styles::packet(self.wpd_prefix_for_edit(), name)).unwrap_or(0)
                });
                codes.push(RawVariableFunction::note_option_code(FootnoteOption::Separator {
                    style,
                    place,
                    width,
                    above,
                    below,
                }));
            }
        }
        self.put_page_codes(codes, page_start);
        if new.numbering != old.numbering {
            self.insert_token(Token::RawVariable(RawVariableFunction::note_numbering_code(kind, new.numbering)));
        }
    }

    /// Increase or Decrease of the Footnote Number and Endnote Number dialogs. A number cannot go
    /// below 1; WP writes no code then.
    pub fn step_note_number(&mut self, kind: NoteKind, up: bool) {
        let mut last = 0u32;
        for i in 0..self.cursor().min(self.tokens().len()) {
            let Token::RawVariable(rv) = &self.tokens()[i] else { continue };
            if let Some((_, n)) = rv.note_set_number().filter(|n| n.0 == kind) {
                last = n.saturating_sub(1);
            } else if let Some((_, step)) = rv.note_number_step().filter(|n| n.0 == kind) {
                last = stepped(last, step, 0);
            } else if rv.note_on().is_some_and(|n| n.0 == kind) {
                last += 1;
            }
        }
        if !up && last == 0 {
            return;
        }
        let [lo, hi] = (last.min(0xFFFF) as u16).to_le_bytes();
        let sub = if kind == NoteKind::Footnote { 0x07 } else { 0x08 };
        let code = RawVariableFunction::new(if up { 0xDB } else { 0xDC }, sub, vec![0, 1, 0, 0, 1, lo, hi]);
        self.insert_token(Token::RawVariable(code));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::PageNumberMethod;
    use crate::layout::{layout_document_pages, FallbackMetrics, LayoutOptions};

    fn bytes(doc: &Document, at: usize) -> String {
        let Token::RawVariable(rv) = &doc.tokens()[at] else { panic!("no code at {at}") };
        let body: Vec<String> = rv.body.iter().map(|b| format!("{b:02X}")).collect();
        format!("{:02X} {:02X} {}", rv.group, rv.subgroup, body.join(" "))
    }

    /// Codes of a file WP 8.1 saved after `FootnoteOptions` and `FootnoteSeparatorLine`.
    #[test]
    fn options_are_written_as_wp_writes_them() {
        let mut doc = Document::new();
        doc.insert_str("x");
        let old = doc.note_options_at_cursor(NoteKind::Footnote);
        doc.set_note_options(NoteKind::Footnote, &old, 0);
        assert_eq!(doc.tokens().len(), 1);
        let new = NoteOptions {
            numbering: PageNumberMethod::LowerAlpha.into(),
            space_wpu: 360,
            keep_together_wpu: 840,
            restart_each_page: true,
            continued_message: true,
            below_text: true,
            separator: Separator { style: None, place: SeparatorPlace::At(3600), above_wpu: 120, ..old.separator },
        };
        doc.set_note_options(NoteKind::Footnote, &new, 0);
        let start = doc.min_cursor();
        assert_eq!(doc.cursor(), start + 8);
        let codes: Vec<String> = (start..start + 6).chain([start + 7]).map(|i| bytes(&doc, i)).collect();
        assert_eq!(
            codes,
            [
                "D1 07 00 02 00 68 01 C8 00",
                "D1 09 00 02 00 48 03 58 02",
                "D1 0B 00 01 00 01 00",
                "D1 0C 00 01 00 01 00",
                "D1 0D 00 01 00 01 00",
                "D1 0E 80 01 00 00 09 00 78 00 C0 00 04 60 09 10 0E",
                "D9 07 00 02 00 00 01",
            ]
        );
        assert_eq!(doc.note_options_at_cursor(NoteKind::Footnote), new);
        for name in line_styles::names() {
            let separator = Separator { style: Some(name), ..new.separator };
            doc.set_note_options(NoteKind::Footnote, &NoteOptions { separator, ..new.clone() }, 0);
            assert_eq!(doc.reveal_codes_string().matches("[Footnote Sep Ln]").count(), 1);
            assert_eq!(doc.note_options_at_cursor(NoteKind::Footnote).separator, separator);
        }
    }

    #[test]
    fn numbers_go_up_and_down() {
        let mut doc = Document::new();
        doc.step_note_number(NoteKind::Footnote, false);
        assert!(doc.tokens().is_empty());
        for steps in [[0, 0], [1, 0], [0, 3], [2, 0]] {
            (0..steps[0]).for_each(|_| doc.step_note_number(NoteKind::Footnote, true));
            (0..steps[1]).for_each(|_| doc.step_note_number(NoteKind::Footnote, false));
            doc.insert_footnote(&[Token::Char('n')]);
        }
        // 1; raised to 2, so the next is 3; down by three to 0 at most; raised to 3.
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        let text = |l: &crate::layout::LayoutLine| l.glyphs.iter().map(|g| g.ch).collect::<String>();
        assert_eq!(layout.pages[0].lines.iter().map(text).collect::<String>(), "1314");
        let notes: String = layout.pages[0].footnote_lines.iter().map(text).collect();
        assert_eq!(notes.replace(' ', ""), "1n3n1n4n");
        assert!(doc.reveal_codes_string().contains("[Footnote Num Inc]"));
    }

    #[test]
    fn notes_below_the_text_and_split_notes() {
        let mut doc = Document::new();
        doc.insert_str("text");
        let old = doc.note_options_at_cursor(NoteKind::Footnote);
        let separator = Separator { style: None, above_wpu: 120, below_wpu: 120, ..old.separator };
        let new = NoteOptions { below_text: true, continued_message: true, separator, ..old };
        doc.set_note_options(NoteKind::Footnote, &new, 0);
        let words: Vec<Token> = "word ".repeat(1600).chars().map(Token::Char).collect();
        doc.insert_footnote(&words);
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        let page = &layout.pages[0];
        let bottom = page.lines[0].y_top_wpu + page.lines[0].line_height_wpu;
        // No line: only the space above and below it.
        assert_eq!(page.footnote_lines[0].y_top_wpu, bottom + 240);
        assert!(page.footnote_rules.is_empty());
        let text = |l: &crate::layout::LayoutLine| l.glyphs.iter().map(|g| g.ch).collect::<String>();
        let last = page.footnote_lines.last().unwrap();
        assert!(text(last).ends_with("(continued...)"), "{}", text(last));
        let end = last.glyphs.last().map(|g| g.x_wpu + g.advance_wpu).unwrap();
        assert!((end - (page.page_width_wpu - page.margin_right_wpu)).abs() <= 1, "{end}");
        assert_eq!(text(&layout.pages[1].footnote_lines[0]), "1(...continued)");
    }
}
