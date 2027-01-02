//! Several pages on one sheet: labels (`0xD1 0x12`) and subdivided pages (`0xD1 0x14`).
//!
//! WP treats every label and every cell of a subdivided page as a page of its own. They fill the
//! sheet from left to right, then down. See `docs/re/24-native-merge.md`.

use crate::codes::RawVariableFunction;
use crate::wpd::WPD_MAGIC;
use crate::layout::{LayoutLine, LayoutRule, PageLayout};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::sync::Arc;

const LABELS: u8 = 0x12;
const SUBDIVIDE: u8 = 0x14;
/// Length of a label form in the code. The name in UTF-16 starts at byte 26.
const FORM_LEN: usize = 100;
const NAME_AT: usize = 26;
/// WP 8.1 keeps this much of a label free at the left when its form has no left margin.
const LEAST_LEFT_MARGIN: i32 = 120;

/// A sheet of labels. All lengths are in WPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelForm {
    pub name: String,
    pub sheet: (i32, i32),
    pub cols: u8,
    pub rows: u8,
    pub label: (i32, i32),
    /// Left and top edge of the first label.
    pub offset: (i32, i32),
    /// Space between columns and rows.
    pub between: (i32, i32),
    /// Left, right, top and bottom margins in a label.
    pub margins: [i32; 4],
}

/// What a code says about the pages after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SheetCode {
    Labels(LabelForm),
    LabelsOff,
    /// Columns and rows of a subdivided page; 1 by 1 ends it.
    Subdivide(u8, u8),
}

/// Pages per sheet, as the layout keeps it from page to page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetGrid {
    pub labels: bool,
    pub cols: u8,
    pub rows: u8,
    pub sheet: (i32, i32),
    pub offset: (i32, i32),
    /// From one page to the next, across and down.
    pub step: (i32, i32),
    /// Margins in force before labels, which bring their own.
    pub outer_margins: [i32; 4],
}

/// Place of a page on its sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetSlot {
    pub x_wpu: i32,
    pub y_wpu: i32,
    pub sheet_width_wpu: i32,
    pub sheet_height_wpu: i32,
    /// 0 for the first page of a sheet.
    pub index: u16,
    pub labels: bool,
}

impl SheetGrid {
    pub fn pages(&self) -> u16 {
        u16::from(self.cols) * u16::from(self.rows)
    }

    pub fn slot(&self, index: u16) -> SheetSlot {
        let cols = u16::from(self.cols.max(1));
        let (col, row) = (i32::from(index % cols), i32::from(index / cols));
        SheetSlot {
            x_wpu: self.offset.0 + col * self.step.0,
            y_wpu: self.offset.1 + row * self.step.1,
            sheet_width_wpu: self.sheet.0,
            sheet_height_wpu: self.sheet.1,
            index,
            labels: self.labels,
        }
    }
}

impl LabelForm {
    /// Read a form as it stands in a code or a label file.
    fn from_bytes(nd: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(i32::from(u16::from_le_bytes([*nd.get(at)?, *nd.get(at + 1)?])));
        let (sheet, cols, rows) = ((word(0)?, word(2)?), *nd.get(4)?, *nd.get(5)?);
        let label = (word(6)?, word(8)?);
        // Not a form that could be laid out.
        if sheet.0 == 0 || sheet.1 == 0 || cols == 0 || rows == 0 || label.0 < 100 || label.1 < 100 {
            return None;
        }
        let name = nd.get(NAME_AT..).unwrap_or_default().as_chunks::<2>().0.iter();
        let name: Vec<u16> = name.map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
        Some(Self {
            name: String::from_utf16_lossy(&name),
            sheet,
            cols,
            rows,
            label,
            offset: (word(10)?, word(12)?),
            between: (word(14)?, word(16)?),
            margins: [word(18)?, word(20)?, word(22)?, word(24)?],
        })
    }

    pub fn grid(&self, outer_margins: [i32; 4]) -> SheetGrid {
        SheetGrid {
            labels: true,
            cols: self.cols,
            rows: self.rows,
            sheet: self.sheet,
            offset: self.offset,
            step: (self.label.0 + self.between.0, self.label.1 + self.between.1),
            outer_margins,
        }
    }

    /// Margins as WP applies them.
    pub fn page_margins(&self) -> [i32; 4] {
        let mut margins = self.margins;
        if margins[0] == 0 {
            margins[0] = LEAST_LEFT_MARGIN;
        }
        margins
    }
}

/// The label forms in one of WP 8.1's label files (`.lab`), in the order of the file.
/// `None` if it is no label file.
pub fn read_label_file(bytes: &[u8]) -> Option<Vec<LabelForm>> {
    const INDEX: usize = 0x200;
    const ENTRY: usize = 14;
    if bytes.get(..4)? != WPD_MAGIC || bytes.get(8..10)? != [0x01, 0x44] {
        return None;
    }
    let index = bytes.get(INDEX..)?;
    let count = usize::from(u16::from_le_bytes([*index.get(2)?, *index.get(3)?]));
    let forms = index.chunks_exact(ENTRY).take(count).skip(1).filter_map(|entry| {
        let long = |at: usize| u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]]);
        if entry[1] != 0x02 {
            return None;
        }
        let (size, at) = (long(6) as usize, long(10) as usize);
        // The kind of printer the labels are for comes before the form.
        LabelForm::from_bytes(bytes.get(at..at.checked_add(size)?)?.get(2..)?)
    });
    Some(forms.collect())
}

impl RawVariableFunction {
    /// Decode a Labels Form or Subdivided Page code.
    pub fn sheet_code(&self) -> Option<SheetCode> {
        if self.group != 0xD1 || !matches!(self.subgroup, LABELS | SUBDIVIDE) {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        if self.subgroup == SUBDIVIDE {
            return Some(SheetCode::Subdivide(*nd.first()?, *nd.get(1)?));
        }
        // No columns, rows or sheet: the end of the labels.
        if nd.len() >= 6 && (nd[..2] == [0, 0] || nd[4] == 0 || nd[5] == 0) {
            return Some(SheetCode::LabelsOff);
        }
        LabelForm::from_bytes(nd).map(SheetCode::Labels)
    }

    /// Start labels, or end them with `None`. `previous` is the form that was in force, and
    /// `outer_margins` those of the pages without labels.
    pub fn labels_code(
        form: Option<&LabelForm>,
        previous: Option<&LabelForm>,
        outer_margins: [i32; 4],
    ) -> Self {
        // Without labels WP keeps only the margins of the page.
        let none = LabelForm {
            name: String::new(),
            sheet: (0, 0),
            cols: 0,
            rows: 0,
            label: (0, 0),
            offset: (0, 0),
            between: (0, 0),
            margins: outer_margins,
        };
        let mut body = vec![0x00, FORM_LEN as u8, 0x00];
        body.extend(form_bytes(form.unwrap_or(&none)));
        body.extend(form_bytes(previous.unwrap_or(&none)));
        let was_on = u8::from(previous.is_some());
        body.extend_from_slice(&[was_on, 0, was_on, 0]);
        Self::new(0xD1, LABELS, body)
    }

    /// Divide the pages into `cols` by `rows` pages; 1 by 1 ends it.
    pub fn subdivide_code(cols: u8, rows: u8, previous: (u8, u8)) -> Self {
        let old = (previous.0.max(1), previous.1.max(1));
        let was_on = u8::from(old != (1, 1));
        let body = vec![0x00, 0x02, 0x00, cols.max(1), rows.max(1), old.0, old.1, was_on, 0];
        Self::new(0xD1, SUBDIVIDE, body)
    }
}

fn form_bytes(form: &LabelForm) -> Vec<u8> {
    let mut out = Vec::with_capacity(FORM_LEN);
    let word = |out: &mut Vec<u8>, n: i32| {
        out.extend_from_slice(&(n.clamp(0, 0xFFFF) as u16).to_le_bytes());
    };
    word(&mut out, form.sheet.0);
    word(&mut out, form.sheet.1);
    out.extend_from_slice(&[form.cols, form.rows]);
    for n in [form.label.0, form.label.1, form.offset.0, form.offset.1, form.between.0, form.between.1] {
        word(&mut out, n);
    }
    for n in form.margins {
        word(&mut out, n);
    }
    let room = (FORM_LEN - NAME_AT) / 2 - 1;
    out.extend(form.name.encode_utf16().take(room).flat_map(u16::to_le_bytes));
    out.resize(FORM_LEN, 0);
    out
}

/// Pages on the sheet for `code`, given the size and margins of a page before it.
pub(crate) fn grid_after(
    code: &SheetCode,
    current: Option<&SheetGrid>,
    page: (i32, i32),
    margins: [i32; 4],
) -> Option<SheetGrid> {
    let sheet = current.map_or(page, |g| g.sheet);
    let outer = current.filter(|g| g.labels).map_or(margins, |g| g.outer_margins);
    match code {
        SheetCode::Labels(form) => Some(form.grid(outer)),
        SheetCode::LabelsOff | SheetCode::Subdivide(0 | 1, 0 | 1) => None,
        SheetCode::Subdivide(cols, rows) => {
            let (cols, rows) = ((*cols).max(1), (*rows).max(1));
            let step = (sheet.0 / i32::from(cols), sheet.1 / i32::from(rows));
            Some(SheetGrid { labels: false, cols, rows, sheet, offset: (0, 0), step, outer_margins: outer })
        }
    }
}

/// Combine the pages that share a sheet, for printing. Other pages stay as they are.
pub fn compose_sheets<'a>(pages: &[&'a PageLayout]) -> Vec<Cow<'a, PageLayout>> {
    let sheet_of = |p: &PageLayout| p.sheet.map(|s| p.page_index as i64 - i64::from(s.index));
    let mut out: Vec<Cow<'a, PageLayout>> = Vec::with_capacity(pages.len());
    let mut open: Option<i64> = None;
    for page in pages {
        let Some(slot) = page.sheet else {
            out.push(Cow::Borrowed(page));
            open = None;
            continue;
        };
        if open != sheet_of(page) {
            open = sheet_of(page);
            out.push(Cow::Owned(empty_sheet(page, &slot)));
        }
        if let Some(sheet) = out.last_mut() {
            add_page(sheet.to_mut(), page, &slot);
        }
    }
    // Marks in the margin stand for the color of redlined text.
    for page in out.iter_mut().filter(|p| p.redline_in_margin) {
        let page = page.to_mut();
        let own = [&mut page.header_lines, &mut page.lines, &mut page.footnote_lines, &mut page.endnote_lines];
        for line in own.into_iter().chain([&mut page.footer_lines]).flatten() {
            line.glyphs.iter_mut().for_each(|g| g.redline = false);
        }
    }
    out
}

/// The sides of a booklet made of `pages`, each of which has to be one of two on its sheet. `None` if they are
/// not. The order is that of live WP 8.1: of eight places the first sheet has 8 and 1 in front, 2 and 7 behind.
pub fn booklet_sheets<'a>(pages: &[&'a PageLayout], two_sided: bool) -> Option<Vec<Cow<'a, PageLayout>>> {
    let first = pages.first()?.sheet?;
    let halves = |s: &SheetSlot| s.index <= 1 && (s.sheet_width_wpu, s.sheet_height_wpu) == (first.sheet_width_wpu, first.sheet_height_wpu);
    if !pages.iter().all(|p| p.sheet.as_ref().is_some_and(halves)) {
        return None;
    }
    // The places of the two halves: from a page that has each, or from the size of the sheet.
    let place = |n: u16| {
        let own = pages.iter().filter_map(|p| p.sheet).find(|s| s.index == n);
        own.unwrap_or_else(|| {
            let wide = pages[0].page_width_wpu < first.sheet_width_wpu;
            let (x, y) = if wide { (first.sheet_width_wpu / 2, 0) } else { (0, first.sheet_height_wpu / 2) };
            SheetSlot { x_wpu: i32::from(n) * x, y_wpu: i32::from(n) * y, index: n, ..first }
        })
    };
    let halves = [place(0), place(1)];
    let all = pages.len().div_ceil(4) * 4;
    let fronts = (0..all / 4).map(|i| [all - 1 - 2 * i, 2 * i]);
    let backs = (0..all / 4).map(|i| [2 * i + 1, all - 2 - 2 * i]);
    let order: Vec<[usize; 2]> = if two_sided { fronts.zip(backs).flat_map(|(a, b)| [a, b]).collect() } else { fronts.chain(backs).collect() };
    let side = |two: [usize; 2]| {
        let mut sheet = empty_sheet(pages[0], &first);
        for (slot, page) in halves.iter().zip(two).filter_map(|(s, i)| Some((s, pages.get(i)?))) {
            add_page(&mut sheet, page, slot);
        }
        Cow::Owned(sheet)
    };
    Some(order.into_iter().map(side).collect())
}

fn empty_sheet(page: &PageLayout, slot: &SheetSlot) -> PageLayout {
    PageLayout {
        outline_draft_bounds: None,
        page_index: page.page_index,
        displayed_page_number: page.displayed_page_number,
        page_number_method: page.page_number_method,
        page_width_wpu: slot.sheet_width_wpu,
        page_height_wpu: slot.sheet_height_wpu,
        margin_left_wpu: page.margin_left_wpu,
        margin_right_wpu: page.margin_right_wpu,
        margin_top_wpu: page.margin_top_wpu,
        margin_bottom_wpu: page.margin_bottom_wpu,
        initial_size_50pt: page.initial_size_50pt,
        ended_by_hard_page: page.ended_by_hard_page,
        body_top_wpu: 0,
        body_bottom_wpu: slot.sheet_height_wpu,
        header_separator_y_wpu: None,
        footer_separator_y_wpu: None,
        other_lines: Vec::new(),
        column_frames: Vec::new(),
        margin_steps: Vec::new(),
        header_lines: Vec::new(),
        footer_lines: Vec::new(),
        page_number_line: None,
        line_numbers: Vec::new(),
        printer_commands: Vec::new(),
        redline_in_margin: page.redline_in_margin,
        binding_wpu: page.binding_wpu,
        lines: Vec::new(),
        watermark_lines: Default::default(),
        footnote_lines: Vec::new(),
        footnote_rules: Vec::new(),
        endnote_lines: Vec::new(),
        comments: Vec::new(),
        hyperlinks: Vec::new(),
        bookmark_targets: Default::default(),
        table_fills: Vec::new(),
        table_rules: Vec::new(),
        graphics_boxes: Vec::new(),
        cursor: None,
        sheet: None,
        initial_font_family: page.initial_font_family.clone(),
    }
}

fn add_page(sheet: &mut PageLayout, page: &PageLayout, slot: &SheetSlot) {
    let (dx, dy) = (slot.x_wpu, slot.y_wpu);
    let lines = |from: &[LayoutLine]| {
        let mut lines = from.to_vec();
        for (i, line) in lines.iter_mut().enumerate() {
            crate::layout::shift_line_xy(line, dx, dy, i);
        }
        lines
    };
    let rules = |from: &[LayoutRule]| {
        let mut rules = from.to_vec();
        crate::layout::shift_rects_rules(&mut [], &mut rules, dx, dy);
        rules
    };
    sheet.hyperlinks.extend(page.hyperlinks.iter().cloned().map(|mut link| {
        link.x0_wpu += dx;
        link.x1_wpu += dx;
        link.y0_wpu += dy;
        link.y1_wpu += dy;
        link
    }));
    sheet.lines.extend(lines(&page.lines));
    sheet.printer_commands.extend(page.printer_commands.iter().cloned());
    sheet.line_numbers.extend(lines(&page.line_numbers));
    sheet.header_lines.extend(lines(&page.header_lines));
    sheet.footer_lines.extend(lines(&page.footer_lines));
    sheet.footer_lines.extend(lines(page.page_number_line.as_slice()));
    if !page.watermark_lines.is_empty() {
        Arc::make_mut(&mut sheet.watermark_lines).extend(lines(&page.watermark_lines));
    }
    sheet.footnote_lines.extend(lines(&page.footnote_lines));
    sheet.endnote_lines.extend(lines(&page.endnote_lines));
    sheet.footnote_rules.extend(rules(&page.footnote_rules));
    sheet.table_rules.extend(rules(&page.table_rules));
    let mut fills = page.table_fills.clone();
    crate::layout::shift_rects_rules(&mut fills, &mut [], dx, dy);
    sheet.table_fills.extend(fills);
    for (name, y) in &page.bookmark_targets {
        sheet.bookmark_targets.entry(name.clone()).or_insert(y + dy);
    }
    sheet.comments.extend(page.comments.iter().cloned().map(|mut c| {
        c.y_top_wpu += dy;
        c
    }));
    sheet.graphics_boxes.extend(page.graphics_boxes.iter().cloned().map(|mut b| {
        b.shift(dx, dy);
        b
    }));
}
