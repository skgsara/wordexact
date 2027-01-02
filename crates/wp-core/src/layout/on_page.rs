//! Editing a header, a footer, a note, a text box or a caption in its place on the page.
//!
//! The lines of these parts know the packet they come from and the numbers of their tokens in it.
//! [`DocumentLayout::with_part`] gives a layout in which the lines of one part are the text: the cursor,
//! the selection and the mouse work in them as in any document, and everything else on the page is only
//! shown.

use super::*;

/// Where the text of a line of a part comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartLine {
    /// Packet of the part.
    pid: u16,
    start: usize,
    end: usize,
    /// The token of each letter; empty if the line has the numbers itself.
    tokens: Vec<usize>,
}

/// Write down which tokens of `sub_tokens` the lines show, and take the numbers out of the lines.
pub(super) fn number(lines: &mut [LayoutLine], sub_tokens: &[Token]) {
    let mut at = 0;
    for i in 0..lines.len() {
        let next = lines.get(i + 1).and_then(|l| l.glyphs.first()).map(|g| g.token_index);
        let line = &mut lines[i];
        let shown = line.glyphs.last().map_or(at, |g| g.token_index + 1).max(at);
        let end = match line.ended_by {
            LineBreakKind::EndOfDocument => sub_tokens.len(),
            LineBreakKind::SoftReturn | LineBreakKind::SoftPage => next.unwrap_or(shown).max(shown),
            LineBreakKind::HardReturn | LineBreakKind::HardPage => {
                let found = (shown..sub_tokens.len()).find(|&t| sub_tokens[t].is_line_break());
                found.unwrap_or(sub_tokens.len())
            }
        };
        // A change of the alignment ends a line too, without a code for it.
        let end = next.map_or(end, |n| end.min(n.max(shown)));
        let tokens = line.glyphs.iter().map(|g| g.token_index).collect();
        line.part = Some(Box::new(PartLine { pid: 0, start: at, end, tokens }));
        at = end + usize::from(sub_tokens.get(end).is_some_and(Token::is_line_break));
        line.glyphs.iter_mut().for_each(|g| g.token_index = 0);
    }
}

/// The lines show packet `pid`.
pub(super) fn belong_to(lines: &mut [LayoutLine], pid: u16) {
    for l in lines {
        match &mut l.part {
            Some(part) => part.pid = pid,
            None => l.part = Some(Box::new(PartLine { pid, start: l.start_token, end: l.end_token, tokens: Vec::new() })),
        }
    }
}

impl LayoutLine {
    /// The packet of the header, note, box or caption this line belongs to.
    pub fn part_pid(&self) -> Option<u16> {
        self.part.as_ref().map(|p| p.pid)
    }

    /// The same, if the part begins with this line.
    pub fn first_of_part(&self) -> Option<u16> {
        self.part.as_ref().filter(|p| p.start == 0).map(|p| p.pid)
    }

    fn with_own_numbers(mut self) -> Self {
        if let Some(part) = &self.part {
            (self.start_token, self.end_token) = (part.start, part.end);
            for (g, &t) in self.glyphs.iter_mut().zip(&part.tokens) {
                g.token_index = t;
            }
        }
        self
    }
}

impl PageLayout {
    fn part_lines(&self, pid: u16) -> Vec<LayoutLine> {
        let boxes = self.graphics_boxes.iter().flat_map(|b| {
            let text = match &b.content {
                LayoutBoxContent::TextBox { lines } if b.text_turns & 3 == 0 => lines.as_slice(),
                _ => &[],
            };
            text.iter().chain(&b.caption_lines)
        });
        let of = |l: &&LayoutLine| l.part_pid() == Some(pid);
        let all = self.header_lines.iter().chain(&self.footer_lines).chain(&self.footnote_lines);
        all.chain(&self.endnote_lines).chain(&self.lines).chain(boxes).filter(of).cloned().collect()
    }

    /// The part whose text is at a place of the page: the number of its packet.
    pub fn part_at_wpu(&self, x_wpu: i32, y_wpu: i32) -> Option<u16> {
        let holds = |l: &&LayoutLine| {
            (l.y_top_wpu..l.y_top_wpu + l.line_height_wpu).contains(&y_wpu)
                && (l.margin_left_wpu..self.page_width_wpu - l.margin_right_wpu).contains(&x_wpu)
        };
        let boxes = self.graphics_boxes.iter().rev().flat_map(|b| {
            let text = match &b.content {
                LayoutBoxContent::TextBox { lines } if b.text_turns & 3 == 0 => lines.as_slice(),
                _ => &[],
            };
            text.iter().chain(&b.caption_lines)
        });
        let rest = self.header_lines.iter().chain(&self.footer_lines).chain(&self.footnote_lines);
        boxes.chain(rest).chain(&self.endnote_lines).find(holds)?.part_pid()
    }
}

/// A part that is edited on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartOnPage {
    pub pid: u16,
    /// Token of the code in the document that shows the part.
    pub code: usize,
    pub caption: bool,
    /// It stands at the foot of the page.
    pub footer: bool,
    /// The page on which it is edited.
    pub page: usize,
}

impl DocumentLayout {
    /// The pages that show the part `pid`.
    pub fn pages_of_part(&self, pid: u16) -> Vec<usize> {
        self.pages.iter().filter(|p| !p.part_lines(pid).is_empty()).map(|p| p.page_index).collect()
    }

    /// This layout with the lines of `part` as the text of the document, and the cursor at token
    /// `cursor` of the part, whose tokens are `tokens`. Without a cursor if its page is not laid out.
    pub fn with_part(&self, part: PartOnPage, tokens: &TokenBuffer, cursor: usize) -> Self {
        let mut out = self.clone();
        for page in &mut out.pages {
            let page = Arc::make_mut(page);
            page.cursor = None;
            page.other_lines = std::mem::take(&mut page.lines);
            page.comments.clear();
            page.hyperlinks.clear();
        }
        out.cursor = None;
        let Some(whole) = self.pages.iter().find(|p| p.page_index == part.page) else { return out };
        let Some(page) = out.pages.iter_mut().find(|p| p.page_index == part.page) else { return out };
        // A page that was left without its contents shows nothing.
        if whole.outline_draft_bounds.is_some() {
            return out;
        }
        let page = Arc::make_mut(page);
        let mut lines = whole.part_lines(part.pid);
        if lines.is_empty() {
            lines.push(whole.empty_part_line(part));
        }
        let is = |l: &LayoutLine| l.part_pid() == Some(part.pid);
        for list in [
            &mut page.header_lines,
            &mut page.footer_lines,
            &mut page.footnote_lines,
            &mut page.endnote_lines,
            &mut page.other_lines,
        ] {
            list.retain(|l| !is(l));
        }
        for b in &mut page.graphics_boxes {
            // The lines stay without their letters: an empty box is another kind of box.
            let text = match &mut b.content {
                LayoutBoxContent::TextBox { lines } => lines.as_mut_slice(),
                _ => &mut [],
            };
            for l in text.iter_mut().chain(&mut b.caption_lines).filter(|l| is(l)) {
                l.glyphs.clear();
            }
        }
        page.lines = lines.into_iter().map(LayoutLine::with_own_numbers).collect();
        if let Some(last) = page.lines.last().filter(|l| l.end_token < tokens.len()) {
            // A return at the end: the line behind it has no text yet and is not laid out.
            let ends = tokens.get(last.end_token).is_some_and(Token::is_line_break) && last.end_token + 1 == tokens.len();
            if ends {
                let y = last.y_top_wpu + last.line_height_wpu;
                let next = LayoutLine {
                    start_token: tokens.len(),
                    end_token: tokens.len(),
                    x_start_wpu: last.margin_left_wpu,
                    end_x_wpu: last.margin_left_wpu,
                    baseline_y_wpu: y + last.baseline_y_wpu - last.y_top_wpu,
                    y_top_wpu: y,
                    width_wpu: 0,
                    ended_by: LineBreakKind::EndOfDocument,
                    glyphs: Vec::new(),
                    tab_ends: Vec::new(),
                    measured: Vec::new(),
                    boxes: Vec::new(),
                    cell: None,
                    spread: None,
                    ..last.clone()
                };
                page.lines.push(next);
            }
        }
        for (i, l) in page.lines.iter_mut().enumerate() {
            l.line_index = i;
        }
        if let Some(last) = page.lines.last_mut() {
            last.end_token = last.end_token.max(tokens.len().min(last.end_token.max(cursor)));
        }
        let caret = super::paged::caret_from_lines(page, tokens, cursor).or_else(|| {
            let i = page.line_index_for_cursor(cursor);
            let l = page.lines.get(i)?;
            Some(LayoutCursor {
                token_index: cursor,
                line_index: i,
                x_wpu: if l.glyphs.iter().any(|g| g.token_index >= cursor) {
                    page.token_x_wpu_on_line(i, cursor)
                } else {
                    l.end_x_wpu.max(l.x_start_wpu)
                },
                y_top_wpu: l.y_top_wpu,
                baseline_y_wpu: l.baseline_y_wpu,
                line_height_wpu: l.line_height_wpu - l.grown_wpu,
            })
        });
        page.cursor = caret;
        let (page_index, displayed_page_number) = (page.page_index, page.displayed_page_number);
        out.cursor = caret.map(|cursor| DocumentCursor { page_index, displayed_page_number, cursor });
        out
    }
}

impl PageLayout {
    /// The place for the first letter of a part without text.
    fn empty_part_line(&self, part: PartOnPage) -> LayoutLine {
        let height = (self.initial_size_50pt as i32 * 2 / 5).clamp(60, 4000);
        let foot = self.page_height_wpu - self.margin_bottom_wpu - height;
        let in_box = self.graphics_boxes.iter().find(|b| b.token_index == part.code);
        let (x, y, right) = match in_box {
            Some(b) if part.caption => (b.x_wpu, b.y_wpu + b.height_wpu, self.page_width_wpu - b.x_wpu - b.width_wpu),
            Some(b) => {
                let right = self.page_width_wpu - b.content_x_wpu - b.content_w_wpu.max(120);
                (b.content_x_wpu, b.content_y_wpu, right)
            }
            None if part.footer => (self.margin_left_wpu, foot, self.margin_right_wpu),
            None => (self.margin_left_wpu, self.margin_top_wpu, self.margin_right_wpu),
        };
        LayoutLine {
            line_index: 0,
            start_token: 0,
            end_token: 0,
            x_start_wpu: x,
            y_top_wpu: y,
            baseline_y_wpu: y + height * 4 / 5,
            line_height_wpu: height,
            width_wpu: 0,
            margin_left_wpu: x,
            margin_right_wpu: right,
            justification: Justification::Left,
            ended_by: LineBreakKind::EndOfDocument,
            glyphs: Vec::new(),
            tab_ends: Vec::new(),
            boxes: Vec::new(),
            end_x_wpu: x,
            grown_wpu: 0,
            measured: Vec::new(),
            cell: None,
            spread: None,
            part: None,
        }
    }
}
