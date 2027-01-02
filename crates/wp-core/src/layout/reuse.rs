//! Work kept between steps of one layout pass, so that long lines, tables that span many pages
//! and watermarks shown on every page take time and memory in proportion to the document.

use super::*;
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

/// Where a line of pending items ends, kept up to date item by item.
///
/// Same result as adding up all widths with `compute_tab_widths_override` applied.
#[derive(Debug, Clone, Copy, Default)]
struct LineEnd {
    avail_sub: i64,
    /// A tab whose width depends on `avail_sub` or on the text around it was seen.
    aligned: bool,
    /// End of everything before the aligned tab that is still open.
    before_sub: i64,
    /// Target, alignment and decimal character of the open tab.
    tab: Option<(TabTarget, crate::codes::TabAlign, char, i64)>,
    /// A Flush Right was seen: what follows is flush right whatever tabs come.
    flush: bool,
    /// How much text after the open tab stays on the line, if that is known (`center_tab.rs`).
    room_sub: Option<i64>,
    /// Width of the text after the open tab, and of its part before the decimal character.
    text_sub: i64,
    decimal_sub: Option<i64>,
}

impl LineEnd {
    fn add(&mut self, it: &PendingItem) {
        use crate::codes::TabAlign;
        if it.kind != PendingKind::Tab {
            if let (None, Some((_, _, dec, _)), Some((ch, _, _))) =
                (self.decimal_sub, self.tab, it.glyph.as_ref())
            {
                if *ch == dec {
                    self.decimal_sub = Some(self.text_sub);
                }
            }
            self.text_sub += it.sub_wpu_width;
            return;
        }
        let end = self.end();
        self.before_sub = end;
        self.tab = None;
        self.room_sub = None;
        self.text_sub = 0;
        self.decimal_sub = None;
        self.flush = it.tab_meta.as_ref().is_some_and(|tm| tm.target == TabTarget::MarginRight);
        let Some(tm) = &it.tab_meta else {
            self.before_sub += it.sub_wpu_width;
            return;
        };
        let target = resolve_tab_target_sub(tm.target, self.avail_sub);
        if tm.align != TabAlign::Left {
            self.aligned = true;
            self.tab = Some((tm.target, tm.align, tm.decimal_align_char, tm.floor_sub()));
            self.room_sub = tm.room_sub;
        } else if matches!(tm.target, TabTarget::FixedWpu(_)) && self.aligned {
            self.before_sub += (target - end).max(0);
        } else {
            self.before_sub += it.sub_wpu_width;
        }
    }

    fn end(&self) -> i64 {
        use crate::codes::TabAlign;
        let start = self.tab.map_or(self.before_sub, |(target, align, _, floor)| {
            let left_of_target = match align {
                TabAlign::Left => 0,
                TabAlign::Center => self.text_sub / 2,
                TabAlign::Right => self.text_sub,
                TabAlign::Decimal => self.decimal_sub.unwrap_or(self.text_sub),
            };
            let start = resolve_tab_target_sub(target, self.avail_sub) - left_of_target;
            target.aligned_start_sub(start, self.before_sub, floor)
        });
        let end = start + self.text_sub;
        match self.room_sub {
            Some(room) if self.text_sub <= room => end.min(self.avail_sub),
            Some(_) => end.max(self.avail_sub + 1),
            None => end,
        }
    }
}

/// Items a new line has room for: a line of 12-point text between one-inch margins has about 90.
const LINE_ITEMS: usize = 96;

/// The items of the line being filled.
#[derive(Debug, Clone, Default)]
pub(super) struct PendingLine {
    items: Vec<PendingItem>,
    end: LineEnd,
}

impl std::ops::Deref for PendingLine {
    type Target = [PendingItem];

    fn deref(&self) -> &[PendingItem] {
        &self.items
    }
}

impl From<Vec<PendingItem>> for PendingLine {
    fn from(items: Vec<PendingItem>) -> Self {
        let mut line = Self { items, end: LineEnd::default() };
        line.measure(0);
        line
    }
}

impl PendingLine {
    fn measure(&mut self, avail_sub: i64) {
        self.end = LineEnd { avail_sub, ..LineEnd::default() };
        for it in &self.items {
            self.end.add(it);
        }
    }

    /// The items of a line that is complete: changes are not taken into its measures.
    pub(super) fn items_mut(&mut self) -> &mut [PendingItem] {
        &mut self.items
    }

    pub(super) fn push(&mut self, item: PendingItem) {
        self.end.add(&item);
        // Room for a line of text at once: every line starts as an empty list, and growing it
        // step by step copies the items six or seven times.
        if self.items.capacity() == 0 {
            self.items.reserve(LINE_ITEMS);
        }
        self.items.push(item);
    }

    #[cfg(test)]
    fn pop(&mut self) -> Option<PendingItem> {
        let item = self.items.pop();
        self.measure(self.end.avail_sub);
        item
    }

    /// Whether `item` is a tab, an indent or an alignment code behind flush-right text, which
    /// WP 8.1 passes over. Only `0x89`, a tab without width, ends such text.
    pub(super) fn ignores(&self, item: &PendingItem) -> bool {
        self.end.flush && item.kind == PendingKind::Tab && (item.tab_meta.is_some() || item.sub_wpu_width != 0)
    }

    pub(super) fn insert(&mut self, at: usize, item: PendingItem) {
        self.items.insert(at, item);
        self.measure(self.end.avail_sub);
    }

    pub(super) fn split_off(&mut self, at: usize) -> Self {
        // The tail is the start of the next line, so it gets the room of a line too.
        let mut tail = Vec::with_capacity(LINE_ITEMS.max(self.items.len().saturating_sub(at)));
        tail.extend(self.items.drain(at..));
        self.measure(self.end.avail_sub);
        tail.into()
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// End of the line, with `extra` added to it, when `avail_sub` lies between the margins.
    pub(super) fn end_sub(&mut self, extra: Option<&PendingItem>, avail_sub: i64) -> i64 {
        if self.end.avail_sub != avail_sub {
            if self.end.aligned {
                self.measure(avail_sub);
            }
            self.end.avail_sub = avail_sub;
        }
        let mut end = self.end;
        if let Some(it) = extra {
            end.add(it);
        }
        end.end()
    }
}

/// Finds the lines at a height without looking at all of them. Lines are nearly in order from top
/// to bottom; only the cells of a nested table stand side by side.
#[derive(Default)]
pub(super) struct LineTops {
    /// For each line the lowest top up to it and the highest top from it on, in that order.
    tops: OnceCell<Vec<(i32, i32)>>,
}

impl LineTops {
    fn get(&self, lines: &[LayoutLine]) -> &[(i32, i32)] {
        self.tops.get_or_init(|| {
            let mut max = i32::MIN;
            let mut tops: Vec<(i32, i32)> = lines
                .iter()
                .map(|l| {
                    max = max.max(l.y_top_wpu);
                    (max, l.y_top_wpu)
                })
                .collect();
            let mut min = i32::MAX;
            for t in tops.iter_mut().rev() {
                min = min.min(t.1);
                t.1 = min;
            }
            tops
        })
    }

    /// Every line before the returned index starts above `y`.
    pub(super) fn first_from(&self, lines: &[LayoutLine], y: i32) -> usize {
        self.get(lines).partition_point(|t| t.0 < y)
    }

    /// Every line from the returned index on starts at `y` or below.
    pub(super) fn end_before(&self, lines: &[LayoutLine], y: i32) -> usize {
        self.get(lines).partition_point(|t| t.1 < y)
    }

    pub(super) fn any_from(&self, lines: &[LayoutLine], y: i32) -> bool {
        self.get(lines).last().is_some_and(|t| t.0 >= y)
    }

    /// Top of the highest line that starts at `y` or below, looking from line `first` on.
    pub(super) fn next_top(&self, lines: &[LayoutLine], first: usize, y: i32) -> Option<i32> {
        let mut best: Option<i32> = None;
        for (l, t) in lines[first..].iter().zip(&self.get(lines)[first..]) {
            if best.is_some_and(|b| t.1 >= b) {
                break;
            }
            if l.y_top_wpu >= y {
                best = Some(best.map_or(l.y_top_wpu, |b| b.min(l.y_top_wpu)));
            }
        }
        best
    }
}

/// `(start token, end token, left, right, top, cursor)` of a region laid out without a page limit.
type RegionKey = (usize, usize, i32, i32, i32, Option<usize>);

/// A region with everything else it depends on.
struct Region {
    /// The state it was laid out with, without what cannot affect a region.
    state: LayoutState,
    note_labels: Vec<String>,
    out: Rc<RegionLayoutOutput>,
}

/// The state in force before a cell of a table that continues on the next page.
struct TableFlow {
    rows_tok: usize,
    /// The state before the table, without what cannot affect a region.
    base: LayoutState,
    cell_tok: usize,
    state: LayoutState,
}

/// Watermark lines with everything they depend on.
struct Watermark {
    pids: Vec<u16>,
    /// Page size and margins.
    page: [i32; 6],
    /// Page number, page count and number format, when the text shows any number.
    numbers: Option<(u32, usize, PageNumberMethod, PartNumbers)>,
    uses_total_pages: bool,
    text: WatermarkText,
}

/// Lines of the watermarks of a page, shared by the pages that show the same ones, and the boxes
/// among them, whose pictures are shared too.
#[derive(Clone, Default)]
pub(super) struct WatermarkText {
    pub lines: Arc<Vec<LayoutLine>>,
    pub boxes: Vec<LayoutGraphicsBox>,
}

/// Results that later pages of the same pass can use again. Belongs to one state of the document.
#[derive(Default)]
pub(super) struct LayoutScratch {
    table: RefCell<Option<((usize, i32), Rc<ParsedTable>)>>,
    table_flow: RefCell<Option<TableFlow>>,
    regions: RefCell<BTreeMap<RegionKey, Region>>,
    watermarks: RefCell<Vec<Watermark>>,
    /// Line ends of plain paragraphs from earlier layouts, lent by `PagedLayout` for one page.
    pub(super) kept: RefCell<Option<kept_lines::KeptLines>>,
    /// The page is wanted for its size and its end only, so kept lines may be placed without glyphs.
    pub(super) sparse: std::cell::Cell<bool>,
}

impl LayoutScratch {
    /// `parse_table_at` for a table that may continue on the next page.
    pub(super) fn table(
        &self,
        doc: &Document,
        tokens: &TokenBuffer,
        start: usize,
        content_w: i32,
    ) -> Rc<ParsedTable> {
        let key = (start, content_w);
        if let Some((_, tbl)) = self.table.borrow().as_ref().filter(|(k, _)| *k == key) {
            return tbl.clone();
        }
        let tbl = Rc::new(parse_table_at(doc, tokens, start, content_w));
        *self.table.borrow_mut() = Some((key, tbl.clone()));
        tbl
    }

    /// Remember the `state` in force before the cell at `cell_tok`, for the next page of the table
    /// whose rows start at `rows_tok` and which `base` applies to.
    pub(super) fn keep_table_flow(
        &self,
        rows_tok: usize,
        base: &LayoutState,
        cell_tok: usize,
        state: LayoutState,
    ) {
        let base = region_state(base);
        *self.table_flow.borrow_mut() = Some(TableFlow { rows_tok, base, cell_tok, state });
    }

    /// The cell and state remembered by `keep_table_flow`, with what [`region_state`] leaves out
    /// as it is on this page.
    pub(super) fn table_flow(&self, rows_tok: usize, base: &LayoutState) -> Option<(usize, LayoutState)> {
        let kept = self.table_flow.borrow();
        let f = kept.as_ref().filter(|f| f.rows_tok == rows_tok && f.base == region_state(base))?;
        let page = base.clone();
        let state = LayoutState {
            box_frame: page.box_frame,
            margin_left_wpu: page.margin_left_wpu,
            margin_right_wpu: page.margin_right_wpu,
            displayed_page_number: page.displayed_page_number,
            part_numbers: page.part_numbers,
            text_numbers: page.text_numbers,
            table_resume: page.table_resume,
            parallel_resume: page.parallel_resume,
            footnote_seq: page.footnote_seq,
            endnote_seq: page.endnote_seq,
            pending_endnotes: page.pending_endnotes,
            footnote_carry: page.footnote_carry,
            sheet: page.sheet,
            sheet_index: page.sheet_index,
            column_border: page.column_border,
            ..f.state.clone()
        };
        Some((f.cell_tok, state))
    }

    /// Region for `key`, laid out by `lay` unless an earlier page did so already.
    pub(super) fn region(
        &self,
        mut key: RegionKey,
        state: &LayoutState,
        notes: &BlockNotes,
        lay: impl FnOnce() -> RegionLayoutOutput,
    ) -> Rc<RegionLayoutOutput> {
        // A cursor behind the region cannot be placed in it.
        key.5 = key.5.filter(|&c| c <= key.1);
        let note_labels = notes.labels_in(key.0..key.1);
        // Cells of one table differ in fonts, alignment and attributes.
        let state = region_state(state);
        if let Some(r) = self.regions.borrow().get(&key) {
            if r.state == state && r.note_labels == note_labels {
                return r.out.clone();
            }
        }
        let out = Rc::new(lay());
        self.regions.borrow_mut().insert(key, Region { state, note_labels, out: out.clone() });
        out
    }

    /// Forget the regions whose start token no later page can ask for.
    pub(super) fn retain_regions(&self, keep: impl Fn(usize) -> bool) {
        self.regions.borrow_mut().retain(|k, _| keep(k.0));
    }

    /// Lines and boxes of the watermarks `pids`, shared by all pages that show the same ones.
    pub(super) fn watermark(
        &self,
        doc: &Document,
        state: &LayoutState,
        pids: &[u16],
        total_pages: usize,
        uses_total_pages: &mut bool,
        lay: impl FnOnce(&mut bool) -> Vec<LayoutLine>,
    ) -> WatermarkText {
        if pids.is_empty() {
            return WatermarkText::default();
        }
        let page = [
            state.page_width_wpu,
            state.page_height_wpu,
            state.margin_left_wpu,
            state.margin_right_wpu,
            state.margin_top_wpu,
            state.margin_bottom_wpu,
        ];
        let numbers = (state.displayed_page_number, total_pages, state.page_number_method, state.part_numbers);
        let mut kept = self.watermarks.borrow_mut();
        if let Some(w) = kept.iter().find(|w| {
            w.pids == pids && w.page == page && w.numbers.is_none_or(|n| n == numbers)
        }) {
            *uses_total_pages |= w.uses_total_pages;
            return w.text.clone();
        }
        let mut uses_total = false;
        let mut lines = lay(&mut uses_total);
        let mut boxes = Vec::new();
        boxes::collect_boxes(&mut lines, &mut boxes);
        for b in &mut boxes {
            b.wrap = crate::codes::BoxWrapType::NoWrapBehind;
            // The token belongs to the watermark, not to the text of the document.
            b.token_index = 0;
        }
        // Text below the edge of the paper can never be seen.
        lines.retain(|l| l.y_top_wpu < state.page_height_wpu);
        let text = WatermarkText { lines: Arc::new(lines), boxes };
        *uses_total_pages |= uses_total;
        let has_numbers = pids.iter().filter_map(|&pid| doc.subdocument_tokens(pid)).flatten().any(
            |t| matches!(&*t.typed(), Token::RawVariable(rv) if rv.inline_number_on().is_some()),
        );
        // Odd and even pages can alternate; more variants than that are rare.
        if kept.len() >= 8 {
            kept.remove(0);
        }
        kept.push(Watermark {
            pids: pids.to_vec(),
            page,
            numbers: has_numbers.then_some(numbers),
            uses_total_pages: uses_total,
            text: text.clone(),
        });
        text
    }
}

/// `state` without the parts that differ from page to page but do not change how a region of
/// fixed width is laid out: note numbers come from `BlockNotes`. `LayoutScratch::table_flow` puts the
/// same parts back.
fn region_state(state: &LayoutState) -> LayoutState {
    LayoutState {
        // Boxes and lines in a region can be placed by the margins of the page.
        box_frame: state.box_frame.or(Some((
            state.margin_left_wpu,
            state.page_width_wpu - state.margin_right_wpu,
        ))),
        margin_left_wpu: 0,
        margin_right_wpu: 0,
        displayed_page_number: 0,
        part_numbers: Default::default(),
        text_numbers: Default::default(),
        table_resume: None,
        parallel_resume: Vec::new(),
        footnote_seq: 0,
        endnote_seq: 0,
        pending_endnotes: Vec::new(),
        footnote_carry: Vec::new(),
        sheet: None,
        sheet_index: 0,
        column_border: None,
        ..state.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::{
        BoxAnchor, ColumnType, GraphicsBoxDef, GraphicsBoxKind, HeaderFooterOccurrence, TabAlign,
        TableCellSpan, WatermarkKind,
    };
    use std::cell::Cell;

    /// Counts how many characters are measured.
    #[derive(Default)]
    struct Counting(Cell<usize>);

    impl FontMetricsProvider for Counting {
        fn char_width_em(&self, style: &FontStyle, ch: char) -> i32 {
            self.0.set(self.0.get() + 1);
            FallbackMetrics.char_width_em(style, ch)
        }
        fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32 {
            FallbackMetrics.char_advance_wpu(style, ch)
        }
        fn kern_wpu(&self, style: &FontStyle, left: char, right: char) -> i32 {
            FallbackMetrics.kern_wpu(style, left, right)
        }
        fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics {
            FallbackMetrics.line_metrics_wpu(style)
        }
    }

    fn chars(s: &str) -> Vec<Token> {
        s.chars().map(|c| if c == '\n' { Token::HardReturn } else { Token::Char(c) }).collect()
    }

    /// Codes that change how the cells after cell `i` look.
    fn cell_codes(i: usize) -> Vec<Token> {
        let mut doc = Document::new();
        let start = doc.tokens().len();
        match i % 7 {
            2 => doc.insert_font_size(400 + 50 * (i as u32 % 5)),
            4 => doc.insert_line_spacing(1.0 + (i % 9) as f64 / 8.0),
            _ => {}
        }
        doc.tokens().iter_range(start..doc.tokens().len()).cloned().collect()
    }

    /// Lay out `doc`, whose layout must measure about `n` characters, and return its page count.
    fn assert_linear(doc: &Document, n: usize) -> usize {
        let metrics = Counting::default();
        let layout = layout_document_pages(doc, &metrics, &LayoutOptions::default());
        let measured = metrics.0.get();
        assert!(measured < 4 * n, "{measured} measured for {n} on {} pages", layout.pages.len());
        layout.pages.len()
    }

    #[test]
    fn long_tables_and_columns_are_laid_out_once() {
        let words = "the quick brown fox ".repeat(600);
        let mut doc = Document::new();
        doc.insert_font_size(5000);
        doc.insert_table(2, 1, None, &[chars(&words), chars("side")], None);
        assert!(assert_linear(&doc, words.len()) > 100);

        let cells: Vec<Vec<Token>> = (0..6000).map(|i| chars(&format!("cell {i:04}"))).collect();
        let mut doc = Document::new();
        doc.insert_table(3, 2000, None, &cells, None);
        assert!(assert_linear(&doc, 6000 * 9) > 30);

        // A different state in nearly every cell, below header rows.
        let cells: Vec<Vec<Token>> =
            (0..6000).map(|i| [cell_codes(i), chars(&format!("cell {i:04}"))].concat()).collect();
        let mut doc = Document::new();
        doc.insert_table(3, 2000, None, &cells, None);
        assert!(doc.table_move_prev_cell());
        for r in 0..2 {
            let format = RowFormat { is_header: true, ..RowFormat::default() };
            assert!(doc.set_table_row_format(Some(r), &format));
        }
        assert!(assert_linear(&doc, 6000 * 9) > 30);

        let mut doc = Document::new();
        doc.insert_font_size(2000);
        doc.insert_columns_define(ColumnType::Parallel, 2, 300, None, 65_536);
        doc.insert_str(&words);
        doc.insert_column_break();
        doc.insert_str("side");
        assert!(assert_linear(&doc, words.len()) > 30);
    }

    #[test]
    fn a_watermark_is_laid_out_and_kept_once() {
        let text = "the quick brown fox ".repeat(300);
        let mut doc = Document::new();
        doc.insert_paper_size(Wpu(3600), Wpu(3600));
        doc.insert_watermark(
            WatermarkKind::WatermarkA,
            HeaderFooterOccurrence::Every,
            &chars(&text),
            None,
        );
        for _ in 0..100 {
            doc.insert_token(Token::HardPage);
        }
        assert_eq!(assert_linear(&doc, text.len()), 101);
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        let first = &layout.pages[0].watermark_lines;
        assert!(!first.is_empty());
        assert!(first.iter().all(|l| l.y_top_wpu < 3600), "text below the paper is kept");
        assert!(layout.pages.iter().all(|p| Arc::ptr_eq(&p.watermark_lines, first)));
    }

    #[test]
    fn a_very_long_run_of_spaces_does_not_hang() {
        for sep in ["", "\t"] {
            let mut doc = Document::new();
            doc.insert_str(&format!("a{sep}{}b", " ".repeat(100_000)));
            let start = std::time::Instant::now();
            let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
            // Takes well under a second; adding up the line for every space takes minutes.
            assert!(start.elapsed().as_secs() < 30);
            // As in WP 8.1, spaces that do not fit fill the next lines.
            let line = layout.pages.last().and_then(|p| p.lines.last()).expect("a line");
            assert_eq!(line.text().trim_start(), "b");
            assert!(layout.pages.len() > 1);
        }
    }

    /// Reusing work from earlier pages must not change any page.
    #[test]
    fn pages_are_the_same_as_when_laid_out_alone() {
        let text = |n: usize| chars(&"some words in a cell ".repeat(n));
        let mut docs = Vec::new();

        // Rows joined by spans, cells longer than a page, notes and a watermark with odd pages.
        let mut doc = Document::new();
        doc.insert_watermark(WatermarkKind::WatermarkA, HeaderFooterOccurrence::Odd, &text(3), None);
        doc.insert_str("Before");
        doc.insert_footnote(&text(2));
        doc.insert_token(Token::HardReturn);
        let plain = TableCellSpan { col_span: 1, row_span: 1, covered_from_above: false };
        let mut spans = vec![plain; 90];
        let mut cells: Vec<Vec<Token>> = (0..90).map(|i| text(1 + (i * 7) % 23)).collect();
        for r in [2usize, 9, 14] {
            spans[r * 3].row_span = 3;
            spans[(r + 1) * 3].covered_from_above = true;
            spans[(r + 2) * 3].covered_from_above = true;
            cells[r * 3] = text(150);
        }
        cells[20 * 3 + 1] = text(900);
        doc.insert_table(3, 30, None, &cells, Some(&spans));
        doc.insert_str("After");
        docs.push(doc);

        // Header rows, rows of fixed height, and formats that hold for the cells after them.
        let mut doc = Document::new();
        let cells: Vec<Vec<Token>> = (0..240)
            .map(|i| match i {
                61 => text(700),
                _ => [cell_codes(i), text(1 + (i * 5) % 17)].concat(),
            })
            .collect();
        let mut spans = vec![plain; 240];
        spans[20 * 3 + 2].row_span = 2;
        spans[21 * 3 + 2].covered_from_above = true;
        doc.insert_table(3, 80, None, &cells, Some(&spans));
        assert!(doc.table_move_prev_cell());
        for (r, format) in [
            (0, RowFormat { is_header: true, ..RowFormat::default() }),
            (1, RowFormat { is_header: true, margin_top_wpu: Some(200), ..RowFormat::default() }),
            (7, RowFormat { single_line: true, ..RowFormat::default() }),
            (21, RowFormat { fixed_height_wpu: Some(300), ..RowFormat::default() }),
            (40, RowFormat { fixed_height_wpu: Some(900), ..RowFormat::default() }),
        ] {
            assert!(doc.set_table_row_format(Some(r), &format));
        }
        let format = doc.table_column_format(Some(1)).unwrap();
        let justify = CellJustify::Decimal;
        assert!(doc.set_table_column_format(Some(1), &ColumnFormat { justify, ..format }));
        doc.set_cursor(doc.tokens().len());
        doc.insert_str("After");
        docs.push(doc);

        for kind in [ColumnType::Newspaper, ColumnType::Parallel, ColumnType::ParallelBlockProtect] {
            let mut doc = Document::new();
            doc.insert_columns_define(kind, 2, 300, None, 65_536);
            if kind == ColumnType::Newspaper {
                doc.insert_table(2, 2, None, &[text(500), text(3), text(4), text(300)], None);
            }
            for i in 0..5 {
                doc.insert_tokens(&text(20 + 170 * i));
                doc.insert_column_break();
            }
            doc.insert_columns_off();
            docs.push(doc);
        }

        // Boxes in header rows, in cells across pages, beside tables, in columns and a watermark.
        let mut doc = Document::new();
        let text_box = |doc: &mut Document, width, height, anchor| {
            let def = GraphicsBoxDef {
                kind: GraphicsBoxKind::TextBox,
                width_wpu: width,
                height_wpu: height,
                anchor,
                ..GraphicsBoxDef::default()
            };
            doc.insert_text_box(&text(2), def, None);
            doc.set_cursor(doc.tokens().len());
            let last = doc.tokens().iter().rposition(|t| matches!(t, Token::RawVariable(r) if r.group == 0xDF));
            doc.tokens()[last.expect("box")].clone()
        };
        let small = text_box(&mut doc, 900, 500, BoxAnchor::Paragraph);
        let inline = text_box(&mut doc, 700, 400, BoxAnchor::Character);
        let page = text_box(&mut doc, 2000, 3000, BoxAnchor::Page);
        let mark = [text(3), vec![inline.clone()]].concat();
        doc.insert_watermark(WatermarkKind::WatermarkA, HeaderFooterOccurrence::Every, &mark, None);
        let cells: Vec<Vec<Token>> = (0..180)
            .map(|i| match i {
                1 => [vec![inline.clone()], text(1)].concat(),
                61 => [text(200), vec![small.clone()], text(500), vec![inline.clone()], text(300)].concat(),
                _ if i % 7 == 0 => [vec![small.clone()], text(1 + i % 11)].concat(),
                _ => text(1 + (i * 5) % 17),
            })
            .collect();
        doc.insert_table(3, 60, None, &cells, None);
        doc.set_cursor(doc.tokens().len());
        doc.insert_token(page.clone());
        doc.insert_tokens(&text(300));
        doc.insert_columns_define(ColumnType::Newspaper, 2, 300, None, 65_536);
        for i in 0..4 {
            doc.insert_tokens(&[vec![small.clone()], text(20 + 150 * i)].concat());
            doc.insert_column_break();
        }
        doc.insert_columns_off();
        docs.push(doc);

        for doc in &mut docs {
            for cursor in [doc.min_cursor(), doc.tokens().len() / 2, doc.tokens().len()] {
                doc.set_cursor(cursor);
                let options = LayoutOptions::default();
                let (layout, _) = layout_all_pages_pass(doc, &FallbackMetrics, &options, 1);
                assert!(layout.pages.len() > 2);
                let mut placed = false;
                let (mut start, mut depth) = (0, 0);
                let mut state = LayoutState::from_document(doc, &options);
                for page in &layout.pages {
                    let mut alone = layout_single_page(
                        doc,
                        doc.tokens(),
                        page.page_index,
                        start,
                        &state,
                        depth,
                        &layout.pages[0].initial_font_family,
                        layout.pages[0].initial_size_50pt,
                        1,
                        &FallbackMetrics,
                        &options,
                        (!placed).then_some(cursor),
                        &LayoutScratch::default(),
                    );
                    drop_foreign_cursor(&mut alone, start, doc.tokens().len());
                    state = next_page_entry(doc, &alone).0;
                    (start, depth) = (alone.next_page_start_tok, alone.next_f1);
                    placed |= alone.page_layout.cursor.is_some();
                    if !placed {
                        // Set afterwards when no page holds the cursor.
                        alone.page_layout.cursor = page.cursor;
                    }
                    assert!(
                        alone.page_layout == **page,
                        "page {} differs",
                        page.page_index
                    );
                }
            }
        }
    }

    #[test]
    fn line_end_matches_adding_up_the_line() {
        let state = LayoutState::from_document(&Document::new(), &LayoutOptions::default());
        let mut seed = 7u32;
        let mut rnd = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        let mut line = PendingLine::default();
        for _ in 0..5000 {
            let ch = [' ', '.', 'x', 'M'][rnd(4) as usize];
            let options = LayoutOptions::default();
            let mut item = make_char_pending_item(0, ch, &state, &FallbackMetrics, &options, None);
            if rnd(4) == 0 {
                let align = [TabAlign::Left, TabAlign::Center, TabAlign::Right, TabAlign::Decimal]
                    [rnd(4) as usize];
                let pos = i64::from(rnd(9000));
                item.kind = PendingKind::Tab;
                item.glyph = None;
                item.tab_meta = (rnd(3) > 0).then(|| {
                    let target = match rnd(5) {
                        0 => TabTarget::MarginCenter { behind_margin: 0 },
                        1 => TabTarget::MarginRight,
                        2 => TabTarget::CellDecimal(pos as i32),
                        _ => TabTarget::FixedWpu(pos as i32),
                    };
                    Box::new(build_tab_meta(
                        align,
                        false,
                        target,
                        60,
                        &state,
                        &FallbackMetrics,
                    ))
                });
            }
            let avail = [18_000_000i64, 24_000_000][usize::from(rnd(20) == 0)];
            for extra in [None, Some(&item)] {
                let total = line.len() + usize::from(extra.is_some());
                let widths = compute_tab_widths_override(&line, extra, total, avail);
                let sum: i64 = line
                    .iter()
                    .chain(extra)
                    .zip(widths)
                    .map(|(it, w)| w.unwrap_or(it.sub_wpu_width))
                    .sum();
                assert_eq!(line.end_sub(extra, avail), sum);
            }
            match rnd(24) {
                0 => drop(line.pop()),
                1 => line = line.split_off(line.len() / 2),
                2 => line.insert(line.len() / 2, item),
                3 => line.clear(),
                _ => line.push(item),
            }
        }
    }
}
