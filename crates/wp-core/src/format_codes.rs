//! Writers for formatting codes of the Format menu whose readers and layout already exist:
//! Line Height (`0xD3 0x00`), Force Page (`0xD3 0x13`), Word and Letter Spacing (`0xD4 0x23`) and
//! Paragraph Format (`0xD3 0x0A..=0x0D`).
//!
//! Every layout below was read from files made in live WP 8.1 (docs/re/32-format-menu-codes.md).
//! Each code holds the new value, then the value that was in force before it.

use crate::border_styles::BorderFill;
use crate::codes::{ForcedPage, RawVariableFunction, Token};
use crate::document::Document;

/// What Format > Paragraph > Format sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParagraphFormatSpec {
    /// Further indent of the first line, in WPU.
    pub first_line_wpu: i16,
    /// Spacing between paragraphs in 1/65536 lines (`0x1_0000` is 1).
    pub spacing_fp16: u32,
    pub left_adjust_wpu: i16,
    pub right_adjust_wpu: i16,
}

impl Default for ParagraphFormatSpec {
    fn default() -> Self {
        Self {
            first_line_wpu: 0,
            spacing_fp16: 0x1_0000,
            left_adjust_wpu: 0,
            right_adjust_wpu: 0,
        }
    }
}

impl ParagraphFormatSpec {
    /// Take over the value of a paragraph format code; others change nothing.
    pub fn apply(&mut self, rv: &RawVariableFunction) {
        let Some(data) = new_value(rv, 0xD3, rv.subgroup) else { return };
        let short = || data.get(..2).map_or(0, |b| i16::from_le_bytes([b[0], b[1]]));
        match rv.subgroup {
            0x0A => {
                if let Some(b) = data.first_chunk() {
                    self.spacing_fp16 = u32::from_le_bytes(*b);
                }
            }
            0x0B => self.first_line_wpu = short(),
            0x0C => self.left_adjust_wpu = short(),
            0x0D => self.right_adjust_wpu = short(),
            _ => {}
        }
    }
}

fn code(group: u8, subgroup: u8, new: &[u8], old: &[u8]) -> RawVariableFunction {
    let mut body = vec![0x00];
    body.extend((new.len() as u16).to_le_bytes());
    body.extend_from_slice(new);
    body.extend_from_slice(old);
    RawVariableFunction::new(group, subgroup, body)
}

/// Line Height: `0` is automatic, anything else the fixed height in WPU.
pub fn line_height_code(new_wpu: u16, old_wpu: u16) -> RawVariableFunction {
    code(0xD3, 0x00, &new_wpu.to_le_bytes(), &old_wpu.to_le_bytes())
}

/// Force Page: 0 even, 1 odd, 2 a new page.
pub fn force_page_code(force: ForcedPage) -> RawVariableFunction {
    let value = match force {
        ForcedPage::Even => 0,
        ForcedPage::Odd => 1,
        ForcedPage::New => 2,
    };
    code(0xD3, 0x13, &[value], &[])
}

/// Word and Letter Spacing as (letter, word): `0` is Normal, `100` WordPerfect Optimal, any
/// other value that percent of the optimal width.
pub fn letter_word_spacing_code(new: (u16, u16), old: (u16, u16)) -> RawVariableFunction {
    let pair = |(letter, word): (u16, u16)| [letter.to_le_bytes(), word.to_le_bytes()].concat();
    code(0xD4, 0x23, &pair(new), &pair(old))
}

/// The paragraph format codes for what differs between `old` and `new`, in WP's order.
pub fn paragraph_format_codes(
    new: &ParagraphFormatSpec,
    old: &ParagraphFormatSpec,
) -> Vec<RawVariableFunction> {
    let mut out = Vec::new();
    if new.spacing_fp16 != old.spacing_fp16 {
        out.push(code(0xD3, 0x0A, &new.spacing_fp16.to_le_bytes(), &old.spacing_fp16.to_le_bytes()));
    }
    let lengths = [
        (0x0B, new.first_line_wpu, old.first_line_wpu),
        (0x0C, new.left_adjust_wpu, old.left_adjust_wpu),
        (0x0D, new.right_adjust_wpu, old.right_adjust_wpu),
    ];
    for (subgroup, new, old) in lengths {
        if new != old {
            out.push(code(0xD3, subgroup, &new.to_le_bytes(), &old.to_le_bytes()));
        }
    }
    out
}

/// The forms of the Paragraph Border code (`0xD3 0x0F`) that WP 8.1 writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParagraphBorderCode {
    /// From this paragraph on.
    On,
    /// "Apply border to current paragraph only": WP follows it with `EndOfOne` at the start of
    /// the next paragraph.
    OnForOne,
    /// The end of a border of one paragraph.
    EndOfOne,
    /// The Off button of the dialog.
    Off,
}

/// A Paragraph Border code for the packets of a border and a fill, 0 for none; see
/// `border_styles::border_code`.
pub fn paragraph_border_code(border_pid: u16, fill_pid: u16, form: ParagraphBorderCode) -> RawVariableFunction {
    crate::border_styles::border_code(0xD3, [border_pid, fill_pid], &[2, 0, 0, 0], form)
}

fn new_value(rv: &RawVariableFunction, group: u8, subgroup: u8) -> Option<&[u8]> {
    if (rv.group, rv.subgroup) != (group, subgroup) {
        return None;
    }
    Some(rv.non_deletable_and_deletable()?.0)
}

impl Document {
    /// Codes in front of the cursor, the nearest first.
    fn codes_before_cursor(&self) -> impl Iterator<Item = &RawVariableFunction> {
        let end = self.cursor().min(self.tokens().len());
        (0..end).rev().filter_map(|i| match &self.tokens()[i] {
            Token::RawVariable(rv) => Some(rv),
            _ => None,
        })
    }

    /// The line height in force at the cursor: `0` automatic, else fixed in WPU.
    pub fn line_height_at_cursor(&self) -> u16 {
        self.codes_before_cursor()
            .find_map(|rv| rv.fixed_line_height())
            .map_or(0, |h| h.clamp(0, 0xFFFF) as u16)
    }

    /// Word and letter spacing at the cursor, as (letter, word).
    pub fn letter_word_spacing_at_cursor(&self) -> (u16, u16) {
        self.codes_before_cursor()
            .find_map(|rv| rv.letter_word_spacing())
            .unwrap_or((100, 100))
    }

    /// The paragraph format in force at the cursor.
    pub fn paragraph_format_at_cursor(&self) -> ParagraphFormatSpec {
        let mut spec = ParagraphFormatSpec::default();
        let mut seen = [false; 4];
        for rv in self.codes_before_cursor() {
            for sub in 0x0A..=0x0Du8 {
                let at = usize::from(sub - 0x0A);
                let Some(data) = new_value(rv, 0xD3, sub).filter(|_| !seen[at]) else { continue };
                seen[at] = true;
                let short = |d: &[u8]| d.get(..2).map(|b| i16::from_le_bytes([b[0], b[1]]));
                match sub {
                    0x0A => {
                        if let Some(b) = data.get(..4) {
                            spec.spacing_fp16 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                        }
                    }
                    0x0B => spec.first_line_wpu = short(data).unwrap_or(0),
                    0x0C => spec.left_adjust_wpu = short(data).unwrap_or(0),
                    _ => spec.right_adjust_wpu = short(data).unwrap_or(0),
                }
            }
            if seen == [true; 4] {
                break;
            }
        }
        spec
    }

    /// Insert `codes` at the start of the paragraph of the cursor, where WP puts paragraph and
    /// line codes whatever the cursor's place in the paragraph. The cursor stays on its text.
    pub(crate) fn insert_at_paragraph_start(&mut self, codes: Vec<RawVariableFunction>) {
        if codes.is_empty() {
            return;
        }
        let cursor = self.cursor();
        let mut start = cursor.min(self.tokens().len());
        while start > self.min_cursor() && !self.tokens()[start - 1].is_paragraph_end() {
            start -= 1;
        }
        // After the paragraph codes that are there already, so that the codes stay in the
        // order they were given.
        let is_paragraph_code = |t: &Token| {
            matches!(t, Token::RawVariable(rv) if rv.group == 0xD3
                || (rv.subgroup == 0x09 && matches!(rv.group, 0xD8 | 0xD9)))
        };
        while start < cursor && is_paragraph_code(&self.tokens()[start]) {
            start += 1;
        }
        let count = codes.len();
        self.set_cursor(start);
        let tokens: Vec<Token> = codes.into_iter().map(Token::RawVariable).collect();
        self.insert_tokens(&tokens);
        self.set_cursor(cursor + count);
    }

    /// Format > Line > Height: automatic (`0`) or fixed, from this paragraph on.
    pub fn set_line_height(&mut self, wpu: u16) {
        let old = self.line_height_at_cursor();
        if wpu != old {
            self.insert_at_paragraph_start(vec![line_height_code(wpu, old)]);
        }
    }

    /// The first place of the paragraph that `at` is in.
    pub(crate) fn paragraph_start_at(&self, at: usize) -> usize {
        let mut start = at.min(self.tokens().len());
        while start > self.min_cursor() && !self.tokens()[start - 1].is_paragraph_end() {
            start -= 1;
        }
        start
    }

    /// Put a code at the start of the paragraph, where WP puts those of a paragraph.
    pub(crate) fn insert_paragraph_code(&mut self, code: RawVariableFunction) {
        self.insert_at_paragraph_start(vec![code]);
    }

    /// Format > Page > Force Page: this paragraph starts an odd, an even or a new page.
    pub fn insert_force_page(&mut self, force: ForcedPage) {
        self.insert_at_paragraph_start(vec![force_page_code(force)]);
    }

    /// Format > Typesetting > Word/Letter Spacing, from the cursor on.
    pub fn set_letter_word_spacing(&mut self, letter: u16, word: u16) {
        let old = self.letter_word_spacing_at_cursor();
        if (letter, word) != old {
            self.insert_token(Token::RawVariable(letter_word_spacing_code((letter, word), old)));
        }
    }

    /// Format > Paragraph > Border/Fill, for the paragraph of the cursor alone or from it on.
    /// Neither border nor fill switches the border off, as the Off button does.
    pub fn set_paragraph_border(&mut self, choice: &BorderFill, this_paragraph_only: bool) {
        if choice.border.is_none() && choice.fill.is_none() {
            return self.insert_at_paragraph_start(vec![paragraph_border_code(0, 0, ParagraphBorderCode::Off)]);
        }
        if !this_paragraph_only {
            let code = choice.code(self, 0xD3, ParagraphBorderCode::On);
            return self.insert_at_paragraph_start(vec![code]);
        }
        let cursor = self.cursor();
        let len = self.tokens().len();
        let next = (cursor.min(len)..len).find(|&i| self.tokens()[i].is_paragraph_end()).map(|i| i + 1);
        self.border_from_cursor(choice, next);
    }

    /// The same for the paragraphs of the block `[lo, hi)`. The cursor goes behind it. Returns where
    /// the block begins now.
    pub(crate) fn set_border_of_block(&mut self, choice: &BorderFill, lo: usize, hi: usize) -> usize {
        // The first border of a document puts codes in front of the text.
        let len = self.tokens().len();
        choice.code(self, 0xD3, ParagraphBorderCode::OnForOne);
        let new = self.tokens().len() - len;
        let (lo, hi, len) = (lo + new, hi + new, len + new);
        let shown = (lo..hi).rev().find(|&i| self.tokens()[i].is_paragraph_end() || self.tokens()[i].to_plain_text().is_some());
        let next = match shown {
            // A block of whole paragraphs ends behind the last one and its codes.
            Some(i) if self.tokens()[i].is_paragraph_end() => Some(hi),
            _ => (hi..len).find(|&i| self.tokens()[i].is_paragraph_end()).map(|i| i + 1),
        };
        let behind = len - hi;
        self.set_cursor(lo);
        self.border_from_cursor(choice, next);
        // The end code stands at `hi`, or behind it.
        let end = self.tokens().len() - behind;
        self.set_cursor(end);
        lo
    }

    /// Frame from the paragraph of the cursor to `next`, or to a new line at the end.
    fn border_from_cursor(&mut self, choice: &BorderFill, next: Option<usize>) {
        // Counted from the end: the first border of a document puts codes in front of the text.
        let behind = next.map(|n| self.tokens().len() - n);
        let on = choice.code(self, 0xD3, ParagraphBorderCode::OnForOne);
        // The end goes to the start of the next paragraph. WP ends the last paragraph of a
        // document with a hard return for it; without the end code the border would go on
        // over everything typed behind it later.
        let cursor = self.cursor();
        let len = self.tokens().len();
        let next = behind.map(|n| len - n);
        let end = Token::RawVariable(paragraph_border_code(0, 0, ParagraphBorderCode::EndOfOne));
        match next {
            Some(next) => {
                self.set_cursor(next);
                self.insert_tokens(&[end]);
            }
            None => {
                self.set_cursor(len);
                self.insert_tokens(&[Token::HardReturn, end]);
            }
        }
        self.set_cursor(cursor);
        self.insert_at_paragraph_start(vec![on]);
    }

    /// Format > Paragraph > Format, from this paragraph on.
    pub fn set_paragraph_format(&mut self, new: &ParagraphFormatSpec) {
        let old = self.paragraph_format_at_cursor();
        self.insert_at_paragraph_start(paragraph_format_codes(new, &old));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(border: &str, fill: &str) -> BorderFill {
        use crate::border_styles::{BorderStyle, FillStyle};
        let (border, fill) = (BorderStyle::by_name(border), FillStyle::by_name(fill));
        BorderFill { border, fill, ..BorderFill::default() }
    }

    fn bytes(rv: &RawVariableFunction) -> Vec<u8> {
        // The whole code as it stands in a file: group, subgroup, size, body, size, group.
        let size = (rv.body.len() + 7) as u16;
        let mut out = vec![rv.group, rv.subgroup];
        out.extend(size.to_le_bytes());
        out.extend(&rv.body);
        out.extend(size.to_le_bytes());
        out.push(rv.group);
        out
    }

    /// The codes WP 8.1 wrote for the same settings, byte for byte.
    #[test]
    fn the_codes_are_written_as_wp_writes_them() {
        // Line Height fixed at 0.5", then back to automatic.
        assert_eq!(
            bytes(&line_height_code(600, 0)),
            [0xD3, 0x00, 0x0E, 0x00, 0x00, 0x02, 0x00, 0x58, 0x02, 0x00, 0x00, 0x0E, 0x00, 0xD3]
        );
        assert_eq!(
            bytes(&line_height_code(0, 600)),
            [0xD3, 0x00, 0x0E, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x58, 0x02, 0x0E, 0x00, 0xD3]
        );
        // Force Page: Current Page Odd, Current Page Even, New Page.
        for (force, value) in [(ForcedPage::Odd, 1), (ForcedPage::Even, 0), (ForcedPage::New, 2)] {
            let wp = [0xD3, 0x13, 0x0B, 0x00, 0x00, 0x01, 0x00, value, 0x0B, 0x00, 0xD3];
            assert_eq!(bytes(&force_page_code(force)), wp);
            assert_eq!(force_page_code(force).force_page(), Some(force));
        }
        // Letterspacing 120% and word spacing 150% of optimal, after the default (optimal).
        assert_eq!(
            bytes(&letter_word_spacing_code((120, 150), (100, 100))),
            [
                0xD4, 0x23, 0x12, 0x00, 0x00, 0x04, 0x00, 0x78, 0x00, 0x96, 0x00, 0x64, 0x00, 0x64,
                0x00, 0x12, 0x00, 0xD4
            ]
        );
        // Both Normal, and Normal word spacing alone.
        assert_eq!(letter_word_spacing_code((0, 0), (100, 100)).body[3..], [0, 0, 0, 0, 0x64, 0, 0x64, 0]);
        assert_eq!(letter_word_spacing_code((100, 0), (100, 100)).body[3..7], [0x64, 0, 0, 0]);
        // Paragraph Format: first line 0.5", spacing 2, left 0.75", right 0.25".
        let new = ParagraphFormatSpec {
            first_line_wpu: 600,
            spacing_fp16: 0x2_0000,
            left_adjust_wpu: 900,
            right_adjust_wpu: 300,
        };
        let codes = paragraph_format_codes(&new, &ParagraphFormatSpec::default());
        let wp: [&[u8]; 4] = [
            &[0xD3, 0x0A, 0x12, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x12, 0x00, 0xD3],
            &[0xD3, 0x0B, 0x0E, 0x00, 0x00, 0x02, 0x00, 0x58, 0x02, 0x00, 0x00, 0x0E, 0x00, 0xD3],
            &[0xD3, 0x0C, 0x0E, 0x00, 0x00, 0x02, 0x00, 0x84, 0x03, 0x00, 0x00, 0x0E, 0x00, 0xD3],
            &[0xD3, 0x0D, 0x0E, 0x00, 0x00, 0x02, 0x00, 0x2C, 0x01, 0x00, 0x00, 0x0E, 0x00, 0xD3],
        ];
        assert_eq!(codes.iter().map(bytes).collect::<Vec<_>>(), wp);
    }

    /// The Paragraph Border codes of files saved by WP 8.1, with zeros where WP's formatter
    /// had noted positions: a border from here on, one for this paragraph with its end, and Off.
    #[test]
    fn paragraph_border_codes_are_written_as_wp_writes_them() {
        use ParagraphBorderCode::*;
        let head = |flags: u8, a: u8, b: u8, own: u8| {
            let mut v = vec![0xD3, 0x0F, 0, 0, flags, 2, a, 0, b, 0, own, 0];
            v.extend([0; 14]);
            v.extend([2, 0, 0, 0]);
            v
        };
        let whole = |mut v: Vec<u8>, rest: usize| {
            v.extend(vec![0; rest]);
            let size = (v.len() + 3) as u8;
            v[2] = size;
            v.extend([size, 0, 0xD3]);
            v
        };
        // WP: D3 0F 35 00 80 02 05 00 00 00 12 00 <14 zeros> 02 00 00 00 <20 noted> 35 00 D3
        assert_eq!(bytes(&paragraph_border_code(5, 0, On)), whole(head(0x80, 5, 0, 0x12), 20));
        assert_eq!(bytes(&paragraph_border_code(5, 0, On)).len(), 0x35);
        // WP: D3 0F 35 00 87 02 05 00 07 00 12 00 ...
        assert_eq!(bytes(&paragraph_border_code(5, 7, OnForOne)), whole(head(0x87, 5, 7, 0x12), 20));
        // WP: D3 0F 40 00 86 02 00 00 00 00 19 00 <14 zeros> 02 00 00 00 <7 and 24 noted> 40 00 D3
        assert_eq!(bytes(&paragraph_border_code(9, 9, EndOfOne)), whole(head(0x86, 0, 0, 0x19), 31));
        assert_eq!(bytes(&paragraph_border_code(0, 0, EndOfOne)).len(), 0x40);
        assert_eq!(bytes(&paragraph_border_code(0, 0, Off)), whole(head(0x80, 0, 0, 0x12), 20));
    }

    #[test]
    fn a_border_for_one_paragraph_ends_at_the_next_and_off_ends_one_that_goes_on() {
        let mut doc = Document::new();
        doc.insert_str("first\nsecond para\nthird");
        let second = doc.tokens().iter().position(|t| t.is_paragraph_end()).unwrap() + 1;
        doc.set_cursor(second + 3);
        doc.set_paragraph_border(&choice("Single", "10% Fill"), true);
        let second = doc.tokens().iter().position(|t| t.is_paragraph_end()).unwrap() + 1;
        let codes: Vec<(usize, u8, Vec<u16>)> = doc
            .tokens()
            .iter()
            .enumerate()
            .filter_map(|(i, t)| match t {
                Token::RawVariable(rv) if (rv.group, rv.subgroup) == (0xD3, 0x0F) => Some((i, rv.body[0], rv.prefix_ids())),
                _ => None,
            })
            .collect();
        assert_eq!(codes.len(), 2, "{}", doc.reveal_codes_string());
        assert_eq!((codes[0].0, codes[0].1), (second, 0x87), "{}", doc.reveal_codes_string());
        assert!(codes[0].2.iter().all(|p| *p != 0) && codes[0].2.len() == 2);
        assert_eq!((codes[1].1, codes[1].2.clone()), (0x86, vec![0, 0]));
        assert!(doc.tokens()[codes[1].0 - 1].is_paragraph_end());
        assert_eq!(doc.tokens()[codes[1].0 + 1], Token::Char('t'));
        // The layout frames the second paragraph alone.
        let layout = crate::layout::layout_document_pages(
            &doc,
            &crate::layout::FallbackMetrics,
            &crate::layout::LayoutOptions::default(),
        );
        let page = &layout.pages[0];
        assert_eq!(page.table_fills.len(), 1);
        let (top, bottom) = (page.table_fills[0].y_wpu, page.table_fills[0].y_wpu + page.table_fills[0].height_wpu);
        assert!(top <= page.lines[1].y_top_wpu && page.lines[1].y_top_wpu < bottom);
        assert!(page.lines[0].y_top_wpu < top && bottom <= page.lines[2].y_top_wpu + page.lines[2].line_height_wpu);
        assert!(!page.table_rules.is_empty());
        // Saved and read again, the codes and their packets are the same.
        let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        assert_eq!(again.reveal_codes_string().matches("[Para Border]").count(), 2);

        // The last paragraph: WP 8.1 ends it with a hard return and puts the end code behind
        // it (`87 ... CC 86` in a file saved by WP), so that text typed later is not framed.
        let mut doc = Document::new();
        doc.insert_str("only");
        doc.set_paragraph_border(&choice("Single", ""), true);
        assert_eq!(doc.reveal_codes_string().matches("[Para Border]").count(), 2, "{}", doc.reveal_codes_string());
        assert!(doc.reveal_codes_string().ends_with("only[HRt][Para Border]"), "{}", doc.reveal_codes_string());
        assert_eq!(doc.tokens()[doc.cursor() - 1], Token::Char('y'));
        let n = doc.tokens().len();
        doc.set_cursor(n);
        doc.insert_str("next\nthird");
        let layout = crate::layout::layout_document_pages(
            &doc,
            &crate::layout::FallbackMetrics,
            &crate::layout::LayoutOptions::default(),
        );
        let page = &layout.pages[0];
        let bottom = page.table_rules.iter().map(|r| r.y1_wpu).max().unwrap();
        assert!(bottom <= page.lines[1].y_top_wpu + page.lines[1].line_height_wpu / 2, "the frame ends above the second line");

        // From a paragraph on, and Off in a later one.
        let mut doc = Document::new();
        doc.insert_str("first\nsecond");
        doc.set_paragraph_border(&choice("Heavy", ""), false);
        doc.set_paragraph_border(&BorderFill::default(), false);
        let flags: Vec<u8> = doc
            .tokens()
            .iter()
            .filter_map(|t| match t {
                Token::RawVariable(rv) if (rv.group, rv.subgroup) == (0xD3, 0x0F) => Some(rv.body[0]),
                _ => None,
            })
            .collect();
        assert_eq!(flags, [0x80, 0x80]);
    }

    #[test]
    fn paragraph_and_line_codes_go_to_the_start_of_the_paragraph() {
        let mut doc = Document::new();
        doc.insert_str("first\nsecond para");
        let cursor = doc.cursor() - 4;
        doc.set_cursor(cursor);
        doc.set_paragraph_format(&ParagraphFormatSpec {
            first_line_wpu: 600,
            ..ParagraphFormatSpec::default()
        });
        doc.set_line_height(600);
        doc.insert_force_page(ForcedPage::Odd);
        let codes = doc.reveal_codes_string();
        assert!(codes.ends_with("first[HRt][First Ln Ind][Ln Height][Force]second para"), "{codes}");
        // The cursor is still in front of "para".
        doc.insert_str("|");
        assert!(doc.plain_text().ends_with("second |para"));
        // What is in force is read back, and each code carries the value before it.
        assert_eq!(doc.line_height_at_cursor(), 600);
        assert_eq!(doc.paragraph_format_at_cursor().first_line_wpu, 600);
        doc.set_line_height(600);
        doc.set_paragraph_format(&ParagraphFormatSpec { first_line_wpu: 600, ..Default::default() });
        assert_eq!(doc.reveal_codes_string(), codes.replace("second para", "second |para"), "no change, no code");
        doc.set_line_height(0);
        let last = doc.tokens().iter().filter_map(|t| match t {
            Token::RawVariable(rv) if rv.fixed_line_height().is_some() => Some(rv.body.clone()),
            _ => None,
        });
        assert_eq!(last.last(), Some(vec![0x00, 0x02, 0x00, 0x00, 0x00, 0x58, 0x02]));
    }

    #[test]
    fn letter_spacing_goes_to_the_cursor_and_layout_reads_it() {
        let mut doc = Document::new();
        doc.insert_str("ggg ");
        doc.set_letter_word_spacing(120, 150);
        doc.insert_str("hhh");
        assert_eq!(doc.reveal_codes_string(), "ggg [Wrd/Ltr Spacing]hhh");
        assert_eq!(doc.letter_word_spacing_at_cursor(), (120, 150));
        doc.set_letter_word_spacing(120, 150);
        assert_eq!(doc.reveal_codes_string(), "ggg [Wrd/Ltr Spacing]hhh");
    }
}
