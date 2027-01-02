//! Layout one page at a time, for the window.
//!
//! `layout_single_page` is used as a black box: a start token and the state in force there give
//! one page and the start and state of the next. `head` holds pages known to equal those of
//! `layout_document_pages`. `tail` holds pages from before the last edits, moved to today's token
//! numbers, that wait to be confirmed or replaced. Lines and glyphs are kept only for the pages in
//! the window and next to the caret; the others keep their size, number and entry state.
//!
//! What must stay true:
//! - A page depends only on its entry, the token before it (`page_end::token_before`), the tokens up
//!   to `max_inspected_tok`, the document's packets and, if `page_uses_total_pages`, the page count.
//! - `LayoutState::shift_tokens` knows every token number in a `LayoutState`.
//! - Lines of moved pages are thrown away, never renumbered.

use super::*;
use crate::wpd::complete::{needs_place, SaveLayout};
use std::collections::VecDeque;
use std::ops::Range;

/// Pages kept with their lines while the layout runs through a document.
const DETAILED_WHILE_RUNNING: usize = 4;

/// What a page needs to be laid out: where it starts and the state it starts in.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    tok: usize,
    state: LayoutState,
    f1_depth: usize,
    /// The page exists even if no text is left for it.
    force: bool,
}

/// What follows a page.
#[derive(Debug, Clone)]
enum After {
    /// The next page in the list starts where this one ends. Always so in `head`, where the last
    /// page is followed by `frontier`.
    Next,
    /// The next page in the list comes from an older layout; this is where the page really ended.
    Exit(Box<Entry>),
    EndOfDocument,
}

#[derive(Debug, Clone)]
struct Slot {
    entry: Entry,
    /// The token before the page that decides whether an empty line at its top is hidden.
    before: Option<usize>,
    max_inspected: usize,
    uses_total: bool,
    /// The tokens that this page read have not changed since it was laid out.
    clean: bool,
    /// Without lines unless `detailed`.
    page: Arc<PageLayout>,
    detailed: bool,
    /// The caret on `page` stands in for one that no page showed.
    lost_cursor: bool,
    /// First and last token of the lines of the page.
    text: Option<(usize, usize)>,
    after: After,
}

impl Slot {
    fn drop_detail(&mut self) {
        if self.detailed {
            self.page = Arc::new(outline_of(&self.page));
            self.detailed = false;
        }
    }
}

/// The pages of a document, laid out as far as needed.
#[derive(Debug, Clone)]
pub struct PagedLayout {
    head: Vec<Slot>,
    /// Entry of the page after `head`; `None` once the document is laid out to its end.
    frontier: Option<Entry>,
    tail: VecDeque<Slot>,
    options: LayoutOptions,
    initial_font_family: FontName,
    initial_size_50pt: u32,
    revision: u64,
    doc_id: u64,
    /// The page count that pages laid out from now on print.
    est_total: usize,
    /// How often the page count turned out different since the last edit.
    total_passes: u8,
    laid_out: usize,
    /// The pages of the last window. They keep the lines they have until the window has moved
    /// on, so that scrolling does not lay them out for every frame.
    window: Range<usize>,
    /// The pages that the view being made will show; pages laid out on the way to them are
    /// wanted for their size and their end only.
    wanted: Range<usize>,
    /// Line ends of plain paragraphs, so that pages whose breaks have moved are not measured
    /// again character by character.
    kept: kept_lines::KeptLines,
    /// Do not use `kept`; for tests that compare with it.
    plain: bool,
    /// Pages that got lines from `kept`: work saved.
    placed: usize,
}

/// Formatting in force at the caret, for the property bar and the status line.
#[derive(Debug, Clone)]
pub struct CaretFormat {
    state: Box<LayoutState>,
}

impl CaretFormat {
    pub fn has(&self, attr: Attribute) -> bool {
        self.state.has(attr)
    }
    pub fn family(&self) -> FontName {
        self.state.base_family
    }
    pub fn size_50pt(&self) -> u32 {
        self.state.base_size_50pt
    }
    pub fn justification(&self) -> Justification {
        self.state.justification
    }
    pub fn line_spacing_fp16(&self) -> u32 {
        self.state.line_spacing_fp16
    }

    /// Formatting at the token `tok`, read from the start of the document.
    pub(crate) fn at(doc: &Document, tok: usize) -> Self {
        let mut state = Box::new(LayoutState::from_document(doc, &LayoutOptions::default()));
        for t in doc.tokens().iter_range(0..tok.min(doc.tokens().len())).filter(|t| !matches!(t, Token::Char(_))) {
            state.apply_page_token(t, &mut 0, doc);
            state.apply_inline_formatting_token(t, doc);
        }
        Self { state }
    }
    /// Left, right, top, bottom.
    pub(crate) fn margins(&self) -> [i32; 4] {
        let s = &self.state;
        [s.margin_left_wpu, s.margin_right_wpu, s.margin_top_wpu, s.margin_bottom_wpu]
    }
    /// Width and height.
    pub(crate) fn page_size(&self) -> (i32, i32) {
        (self.state.page_width_wpu, self.state.page_height_wpu)
    }
    pub(crate) fn text_color(&self) -> [u8; 3] {
        self.state.text_color_rgb
    }
    /// Columns of the text, 0 outside of columns.
    pub(crate) fn column_count(&self) -> u8 {
        self.state.active_columns.as_ref().map_or(0, |c| c.num_cols)
    }
    /// Center Page for the current page, and for it and those after it.
    pub(crate) fn centers_page(&self) -> (bool, bool) {
        (self.state.center_current_page, self.state.center_pages)
    }
    pub(crate) fn keeps_widows(&self) -> bool {
        self.state.widow_orphan
    }
    pub(crate) fn hyphenates(&self) -> bool {
        self.state.hyphenation_enabled
    }
    /// Header A, header B, footer A, footer B.
    pub(crate) fn header_occurrence(&self, which: usize) -> Option<crate::codes::HeaderFooterOccurrence> {
        self.state.headers_footers[which].map(|h| h.0)
    }
    pub(crate) fn page_numbers(&self) -> (crate::codes::PageNumberPosition, crate::codes::PageNumberMethod) {
        (self.state.page_number_pos, self.state.page_number_method)
    }
}

impl Default for PagedLayout {
    fn default() -> Self {
        Self {
            head: Vec::new(),
            frontier: None,
            tail: VecDeque::new(),
            options: LayoutOptions::default(),
            initial_font_family: DEFAULT_FONT_FAMILY.into(),
            initial_size_50pt: DEFAULT_FONT_SIZE_50PT,
            revision: 0,
            doc_id: 0,
            est_total: 1,
            total_passes: 0,
            laid_out: 0,
            window: 0..0,
            wanted: 0..0,
            kept: kept_lines::KeptLines::default(),
            plain: false,
            placed: 0,
        }
    }
}

/// A page without its contents.
fn outline_of(p: &PageLayout) -> PageLayout {
    PageLayout {
        header_lines: Vec::new(),
        footer_lines: Vec::new(),
        page_number_line: None,
        line_numbers: Vec::new(),
        printer_commands: Vec::new(),
        redline_in_margin: false,
        binding_wpu: [0; 4],
        lines: Vec::new(),
        other_lines: Vec::new(),
        column_frames: Vec::new(),
        margin_steps: Vec::new(),
        watermark_lines: Arc::default(),
        footnote_lines: Vec::new(),
        footnote_rules: Vec::new(),
        endnote_lines: Vec::new(),
        comments: Vec::new(),
        hyperlinks: Vec::new(),
        bookmark_targets: BTreeMap::new(),
        table_fills: Vec::new(),
        table_rules: Vec::new(),
        graphics_boxes: Vec::new(),
        cursor: None,
        outline_draft_bounds: Some(p.draft_bounds_wpu()),
        initial_font_family: String::new(),
        ..*p
    }
}

impl PagedLayout {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget everything, for a document that was replaced.
    pub fn invalidate(&mut self) {
        *self = Self { plain: self.plain, ..Self::default() };
    }

    /// A layout that measures every line of every page it lays out, to compare with one that
    /// places the lines it knows.
    #[doc(hidden)]
    pub fn without_kept_lines() -> Self {
        Self { plain: true, ..Self::default() }
    }

    /// Pages laid out so far whose lines were known from an earlier layout.
    #[doc(hidden)]
    pub fn pages_from_kept_lines(&self) -> usize {
        self.placed
    }

    /// Where the exact pages of `other` are not those of `self`: start, state, what they read,
    /// their text and their size. Lines are compared only where both have them.
    #[doc(hidden)]
    pub fn same_pages_as(&self, other: &Self) -> Result<(), String> {
        if self.head.len() != other.head.len() {
            return Err(format!("{} pages, not {}", self.head.len(), other.head.len()));
        }
        for (i, (a, b)) in self.head.iter().zip(&other.head).enumerate() {
            let what = if a.entry != b.entry {
                "entry"
            } else if a.before != b.before {
                "token before"
            } else if a.max_inspected != b.max_inspected {
                "tokens read"
            } else if a.uses_total != b.uses_total {
                "page count used"
            } else if a.text != b.text {
                "text"
            } else if outline_of(&a.page) != outline_of(&b.page) {
                "size"
            } else if a.detailed && b.detailed && a.page.lines != b.page.lines {
                "lines"
            } else {
                continue;
            };
            let read = (a.max_inspected, b.max_inspected);
            return Err(format!("page {i}: {what} ({:?} / {:?}, read {read:?})", a.text, b.text));
        }
        if self.frontier != other.frontier {
            return Err("the page after the last".into());
        }
        Ok(())
    }

    /// The layout has reached the end of the document.
    pub fn is_complete(&self) -> bool {
        self.frontier.is_none() && !self.head.is_empty()
    }

    /// Pages known exactly, counted from the first.
    pub fn exact_pages(&self) -> usize {
        self.head.len()
    }

    /// Pages laid out so far, repeated ones included: the work done.
    pub fn laid_out(&self) -> usize {
        self.laid_out
    }

    /// Token of the first text that `page` shows and the page before it does not, or the token
    /// where the page starts. `None` if there is no such page.
    pub fn page_start(
        &mut self,
        page: usize,
        doc: &Document,
        metrics: &dyn FontMetricsProvider,
    ) -> Option<usize> {
        self.ensure_page(page, doc, metrics);
        let start = self.head.get(page)?.entry.tok;
        let shown = match page {
            0 => 0,
            _ => self.head[page - 1].text.map_or(0, |(_, last)| last),
        };
        self.detail(page, doc, metrics, None);
        // A page that goes on with a table starts at the table's first token, and repeats its
        // header rows.
        let lines = self.head[page].page.lines.iter().map(|l| l.start_token);
        Some(lines.filter(|&t| t >= shown).min().unwrap_or(start))
    }

    /// Formatting at `tok`, read from the start of its page instead of the start of the document.
    pub fn format_at(&self, tok: usize, doc: &Document) -> Option<CaretFormat> {
        if self.revision != doc.revision() || self.doc_id != doc.doc_id() {
            return None;
        }
        let page = self
            .head
            .partition_point(|s| s.entry.tok <= tok)
            .checked_sub(1)?;
        let entry = &self.head[page].entry;
        let mut state = Box::new(entry.state.clone());
        for t in doc
            .tokens()
            .iter_range(entry.tok..tok.min(doc.tokens().len()))
        {
            if !matches!(t, Token::Char(_)) {
                state.apply_inline_formatting_token(t, doc);
            }
        }
        Some(CaretFormat { state })
    }

    /// Page count: exact when complete, else judged by the pages before the last edits or by the
    /// text that is left.
    pub fn page_count(&self, doc: &Document) -> usize {
        let Some(f) = &self.frontier else {
            return self.head.len();
        };
        let more = if self.tail.is_empty() {
            let left = doc.tokens().len().saturating_sub(f.tok);
            (left * self.head.len()).div_ceil(f.tok.max(1))
        } else {
            self.tail.iter().filter(|s| s.entry.tok >= f.tok).count()
        };
        self.head.len() + more.max(1)
    }

    /// Bring token numbers up to date and put aside what an edit made uncertain. Cheap; to be
    /// called after each edit, because a document remembers only its last few edits.
    pub fn sync(&mut self, doc: &Document, options: &LayoutOptions) {
        let rev = doc.revision();
        // An edit on the first page leaves no exact page, only the frontier and the tail.
        let known = !self.head.is_empty() || self.frontier.is_some();
        let same = known && self.doc_id == doc.doc_id() && self.options == *options;
        if same && rev == self.revision {
            return;
        }
        let span = if same {
            doc.dirty_since(self.revision)
        } else {
            None
        };
        let Some((lo, (old_end, delta))) =
            span.and_then(|d| d.exact_span.map(|s| (d.min_dirty_tok, s)))
        else {
            let state = LayoutState::from_document(doc, options);
            *self = Self {
                initial_font_family: state.base_family,
                initial_size_50pt: state.base_size_50pt,
                frontier: Some(Entry {
                    tok: 0,
                    state,
                    f1_depth: 0,
                    force: false,
                }),
                options: options.clone(),
                revision: rev,
                doc_id: doc.doc_id(),
                est_total: if same { self.est_total } else { 1 },
                laid_out: self.laid_out,
                plain: self.plain,
                placed: self.placed,
                ..Self::default()
            };
            return;
        };
        self.revision = rev;
        self.total_passes = 0;
        self.kept.edit(lo, old_end, delta);
        // The first page that read up to the edit must be laid out again; those after it wait.
        let keep = self
            .head
            .iter()
            .position(|s| s.max_inspected >= lo)
            .unwrap_or(self.head.len());
        if keep < self.head.len() {
            let mut moved = self.head.split_off(keep);
            // Nothing before this page has changed, so its entry is still exact.
            let first = moved[0].entry.clone();
            if let Some(last) = moved.last_mut() {
                last.after = match self.frontier.take() {
                    Some(f) => After::Exit(Box::new(f)),
                    None => After::EndOfDocument,
                };
            }
            self.frontier = Some(first);
            moved.extend(self.tail.drain(..));
            self.tail = moved.into();
        } else if let Some(f) = &mut self.frontier {
            if f.tok > old_end {
                f.tok = f.tok.wrapping_add_signed(delta);
                f.state.shift_tokens(lo, old_end, delta);
            }
        }
        for s in self.tail.iter_mut() {
            if s.max_inspected < lo {
                continue;
            }
            if s.entry.tok > old_end {
                shift_slot(s, lo, old_end, delta);
            } else {
                s.clean = false;
            }
            s.drop_detail();
        }
    }

    /// The text of a header, a note or a box that page `page` shows has changed, and nothing in front
    /// of that page: lay out from there. Pages before it that show the same header are left as they
    /// are until the document is laid out anew.
    pub fn part_changed(&mut self, doc: &Document, options: &LayoutOptions, page: usize) {
        let same = self.doc_id == doc.doc_id() && self.options == *options;
        if !same || page >= self.head.len() {
            return self.sync(doc, options);
        }
        self.revision = doc.revision();
        self.total_passes = 0;
        let mut moved = self.head.split_off(page);
        let first = moved[0].entry.clone();
        if let Some(last) = moved.last_mut() {
            last.after = match self.frontier.take() {
                Some(f) => After::Exit(Box::new(f)),
                None => After::EndOfDocument,
            };
        }
        self.frontier = Some(first);
        moved.extend(self.tail.drain(..));
        self.tail = moved.into();
        for s in self.tail.iter_mut() {
            s.clean = false;
            s.drop_detail();
        }
    }

    /// Take over old pages that are exact again at the frontier: the same start, the same state,
    /// and nothing they read has changed. Clean pages that follow such a page are exact too.
    fn confirm(&mut self) -> bool {
        let Some(f) = &self.frontier else {
            return false;
        };
        let behind = self
            .tail
            .iter()
            .position(|s| s.entry.tok >= f.tok)
            .unwrap_or(self.tail.len());
        self.tail.drain(..behind);
        let found = self
            .tail
            .iter()
            .take_while(|s| s.entry.tok == f.tok)
            .position(|s| s.clean && s.entry == *f);
        let Some(found) = found else { return false };
        self.tail.drain(..found);
        while self.tail.front().is_some_and(|s| s.clean) {
            let Some(mut s) = self.tail.pop_front() else {
                break;
            };
            let index = self.head.len();
            if s.page.page_index != index {
                Arc::make_mut(&mut s.page).page_index = index;
            }
            let after = std::mem::replace(&mut s.after, After::Next);
            self.head.push(s);
            match after {
                After::Next => self.frontier = self.tail.front().map(|n| n.entry.clone()),
                After::Exit(e) => {
                    self.frontier = Some(*e);
                    break;
                }
                After::EndOfDocument => {
                    self.frontier = None;
                    break;
                }
            }
        }
        if self.frontier.is_none() {
            self.tail.clear();
            self.check_total();
        }
        true
    }

    /// Lay out page `page`. With `sparse` the page is wanted for its size and its end only: lines
    /// known from `kept` are then placed without glyphs, and the page must get its lines from
    /// another layout before it is shown (`SinglePageOutcome::sparse`).
    fn lay_out(
        &mut self,
        page: usize,
        entry: &Entry,
        doc: &Document,
        metrics: &dyn FontMetricsProvider,
        cursor: Option<usize>,
        scratch: &LayoutScratch,
        sparse: bool,
    ) -> SinglePageOutcome {
        self.laid_out += 1;
        // The kept lines belong to the tokens that `sync` has seen.
        let current = self.revision == doc.revision() && self.doc_id == doc.doc_id();
        if current && !self.plain {
            *scratch.kept.borrow_mut() = Some(std::mem::take(&mut self.kept));
        }
        scratch.sparse.set(sparse);
        let mut out = layout_single_page(
            doc,
            doc.tokens(),
            page,
            entry.tok,
            &entry.state,
            entry.f1_depth,
            &self.initial_font_family,
            self.initial_size_50pt,
            self.est_total,
            metrics,
            &self.options,
            cursor,
            scratch,
        );
        scratch.sparse.set(false);
        if let Some(kept) = scratch.kept.borrow_mut().take() {
            self.kept = kept;
        }
        drop_foreign_cursor(&mut out, entry.tok, doc.tokens().len());
        out
    }

    /// Lay out or confirm at least one more page.
    fn step(
        &mut self,
        doc: &Document,
        metrics: &dyn FontMetricsProvider,
        cursor: Option<usize>,
        scratch: &LayoutScratch,
    ) {
        if self.confirm() {
            return;
        }
        let Some(entry) = self.frontier.take() else {
            return;
        };
        // A page that is likely to be shown is laid out with everything, once: those of the
        // view being made or of the last window, and the one that should hold the caret. A
        // wrong guess costs a second layout of the page and changes nothing else.
        let index = self.head.len();
        let within = |r: &Range<usize>| !r.is_empty() && index + 1 >= r.start && index <= r.end;
        let a_page = entry.tok / index.max(1);
        let holds_caret = cursor.is_some_and(|c| index == 0 || c - entry.tok.min(c) <= a_page + a_page / 2);
        let sparse = !within(&self.wanted) && !within(&self.window) && !holds_caret;
        let cursor = cursor.filter(|_| !sparse);
        let mut out = self.lay_out(index, &entry, doc, metrics, cursor, scratch, sparse);
        // Cells kept from the page before know nothing of a caret that came to this page: with them
        // another line can claim it. `place_cursor` asks for the caret again.
        if entry.state.table_resume.is_some() || !entry.state.parallel_resume.is_empty() {
            out.page_layout.cursor = None;
        }
        let (next, more) = next_page_entry(doc, &out);
        let text = text_span(&out.page_layout);
        let page = if out.sparse { outline_of(&out.page_layout) } else { out.page_layout };
        self.placed += usize::from(out.sparse);
        self.head.push(Slot {
            before: page_end::token_before(doc.tokens(), entry.tok),
            entry,
            max_inspected: out.max_inspected_tok,
            uses_total: out.page_uses_total_pages,
            clean: true,
            page: Arc::new(page),
            detailed: !out.sparse,
            lost_cursor: false,
            text,
            after: After::Next,
        });
        if more.is_some() {
            self.frontier = Some(Entry {
                tok: out.next_page_start_tok,
                state: next,
                f1_depth: out.next_f1,
                force: more == Some(true),
            });
        } else {
            self.tail.clear();
            self.check_total();
        }
    }

    /// Lay the pages out again that printed another page count.
    fn check_total(&mut self) {
        let total = self.head.last().map_or(1, |s| s.page.displayed_page_number as usize);
        let Some(first) = self.head.iter().position(|s| s.uses_total) else {
            return;
        };
        if total == self.est_total || self.total_passes >= MAX_TOTAL_PAGE_PASSES {
            return;
        }
        self.est_total = total;
        self.total_passes += 1;
        let mut moved = self.head.split_off(first);
        for s in moved.iter_mut().filter(|s| s.uses_total) {
            s.clean = false;
        }
        if let Some(last) = moved.last_mut() {
            last.after = After::EndOfDocument;
        }
        self.frontier = Some(moved[0].entry.clone());
        self.tail = moved.into();
    }

    /// Make the pages up to `page` exact.
    pub fn ensure_page(&mut self, page: usize, doc: &Document, metrics: &dyn FontMetricsProvider) {
        let scratch = LayoutScratch::default();
        while self.head.len() <= page && self.frontier.is_some() {
            self.step(doc, metrics, None, &scratch);
            self.trim();
        }
    }

    /// Make the pages up to the one that holds `tok` exact.
    fn ensure_token(&mut self, tok: usize, doc: &Document, metrics: &dyn FontMetricsProvider) {
        let scratch = LayoutScratch::default();
        while self.frontier.as_ref().is_some_and(|f| f.tok <= tok) {
            self.step(doc, metrics, Some(tok), &scratch);
            self.trim();
        }
    }

    /// Lay out at most `pages` more pages. `true` if there is more to do.
    pub fn advance(
        &mut self,
        pages: usize,
        doc: &Document,
        metrics: &dyn FontMetricsProvider,
    ) -> bool {
        if self.revision != doc.revision() || self.doc_id != doc.doc_id() {
            return false;
        }
        let scratch = LayoutScratch::default();
        let done = self.laid_out + pages;
        while self.laid_out < done && self.frontier.is_some() {
            self.step(doc, metrics, None, &scratch);
            self.trim();
        }
        self.frontier.is_some()
    }

    /// Forget the lines of the page that is no longer among the last ones.
    fn trim(&mut self) {
        if let Some(i) = self.head.len().checked_sub(DETAILED_WHILE_RUNNING + 1) {
            self.head[i].drop_detail();
        }
    }

    /// Give an exact page its lines. `cursor` places the caret; without it the page has none.
    fn detail(
        &mut self,
        page: usize,
        doc: &Document,
        metrics: &dyn FontMetricsProvider,
        cursor: Option<usize>,
    ) {
        let s = &mut self.head[page];
        if s.detailed && cursor.is_none() {
            if s.page.cursor.is_some() {
                Arc::make_mut(&mut s.page).cursor = None;
                s.lost_cursor = false;
            }
            return;
        }
        let entry = s.entry.clone();
        let out = self.lay_out(
            page,
            &entry,
            doc,
            metrics,
            cursor,
            &LayoutScratch::default(),
            false,
        );
        self.head[page].page = Arc::new(out.page_layout);
        self.head[page].detailed = true;
        self.head[page].lost_cursor = false;
    }

    /// The caret at `cur` on page `p`, if the lines that the page has tell it for certain.
    fn read_caret(&self, p: usize, doc: &Document, cur: usize) -> Option<LayoutCursor> {
        let s = &self.head[p];
        // The page must be the one that owns the token (`drop_foreign_cursor`), and a page that
        // goes on with a table shows rows again that hold no caret.
        let next = self.head.get(p + 1).map(|n| n.entry.tok);
        let next = next.or(self.frontier.as_ref().map(|f| f.tok));
        let own = s.entry.tok <= cur && cur < next.unwrap_or(doc.tokens().len());
        let state = &s.entry.state;
        let goes_on = state.table_resume.is_some() || !state.parallel_resume.is_empty();
        if !s.detailed || !own || goes_on {
            return None;
        }
        caret_from_lines(&s.page, doc.tokens(), cur)
    }

    /// Place the caret on the page where the full layout places it.
    fn place_cursor(
        &mut self,
        doc: &Document,
        metrics: &dyn FontMetricsProvider,
    ) -> Option<DocumentCursor> {
        let cur = doc.cursor();
        self.ensure_token(cur, doc, metrics);
        let last = self
            .head
            .partition_point(|s| s.entry.tok <= cur)
            .saturating_sub(1);
        // The pages of a divided table all start at the table, so the text can be on an earlier
        // page than the last one that starts before it. The first page that shows it has the caret.
        for p in 0..=last {
            let s = &self.head[p];
            let shows = s.text.is_some_and(|(a, b)| a <= cur && cur <= b);
            // The end of the document is also on the page before those with only notes.
            let ends = p < last && self.head[p + 1].entry.tok == cur && cur == doc.tokens().len();
            if p < last && !shows && !ends {
                continue;
            }
            let placed =
                s.detailed && !s.lost_cursor && s.page.cursor.is_some_and(|c| c.token_index == cur);
            if !placed {
                let read = self.read_caret(p, doc, cur);
                match read {
                    Some(caret) => {
                        let s = &mut self.head[p];
                        Arc::make_mut(&mut s.page).cursor = Some(caret);
                        s.lost_cursor = false;
                    }
                    None => self.detail(p, doc, metrics, Some(cur)),
                }
            }
            if let Some(cursor) = self.head[p].page.cursor {
                return Some(self.head[p].page.document_cursor(cursor));
            }
        }
        for p in (0..=last).rev() {
            self.detail(p, doc, metrics, None);
            if let Some(cursor) = place_lost_cursor(&mut self.head[p].page, cur) {
                self.head[p].lost_cursor = true;
                return Some(cursor);
            }
        }
        None
    }

    /// Tell which pages the window shows now. `view` leaves their lines alone the next time,
    /// whatever it is asked for, and forgets the lines of the window before.
    pub fn keep_window(&mut self, pages: Range<usize>) {
        self.window = pages;
    }

    /// The layout as a window needs it: exact up to the pages `want`, with lines only for those
    /// and for the caret's page, each with a page to either side, and the caret where the full
    /// layout has it. Pages not laid out yet are stand-ins.
    pub fn view(
        &mut self,
        doc: &Document,
        metrics: &dyn FontMetricsProvider,
        options: &LayoutOptions,
        want: Range<usize>,
    ) -> DocumentLayout {
        self.sync(doc, options);
        self.wanted = want.clone();
        let cursor = loop {
            let cursor = self.place_cursor(doc, metrics);
            let at = cursor.map_or(0, |c| c.page_index);
            // No window: only the caret's pages, and not the first page for the empty range.
            let shown = |i: usize| !want.is_empty() && i + 1 >= want.start && i <= want.end;
            let near = |i: usize| i + 1 >= at && i <= at + 1 || shown(i);
            let mut need = want.end.max(at + 1);
            // A page count on a page shown must be the real one: lay the document out to its end.
            if self
                .head
                .iter()
                .enumerate()
                .any(|(i, s)| s.uses_total && near(i))
            {
                need = usize::MAX;
            }
            if self.frontier.is_some() && self.head.len() <= need {
                // This can drop the lines of the caret's page or lay it out again.
                self.ensure_page(need, doc, metrics);
                continue;
            }
            let kept = self.window.start.saturating_sub(1)..self.window.end + 1;
            for i in 0..self.head.len() {
                let held = !self.window.is_empty() && kept.contains(&i) && self.head[i].detailed;
                if !near(i) && !held {
                    self.head[i].drop_detail();
                } else if cursor.is_none_or(|c| c.page_index != i) {
                    self.detail(i, doc, metrics, None);
                }
            }
            break cursor;
        };
        self.wanted = 0..0;
        let mut pages: Vec<_> = self.head.iter().map(|s| Arc::clone(&s.page)).collect();
        let total_pages = self.page_count(doc);
        if let (true, Some(last)) = (pages.len() < total_pages, pages.last()) {
            let stand_in = Arc::new(outline_of(last));
            pages.resize(total_pages, stand_in);
        }
        DocumentLayout {
            pages,
            cursor,
            total_pages,
        }
    }

    /// What saving needs to know, a page at a time: only pages with a code that is completed with
    /// its place are given their lines.
    pub fn save_layout(
        &mut self,
        doc: &Document,
        metrics: &dyn FontMetricsProvider,
        options: &LayoutOptions,
    ) -> SaveLayout {
        self.sync(doc, options);
        self.ensure_page(usize::MAX, doc, metrics);
        let mut out = SaveLayout::default();
        out.pages = self.head.len();
        // Codes, not characters.
        let mut codes: Vec<usize> = Vec::new();
        doc.tokens().non_chars().for_each(|(i, t)| {
            if needs_place(t) {
                codes.push(i);
            }
        });
        for p in 0..self.head.len() {
            let Some((first, last)) = self.head[p].text else {
                continue;
            };
            let next = codes.partition_point(|&i| i < first);
            if codes.get(next).is_none_or(|&i| i > last) {
                continue;
            }
            let kept = self.head[p].detailed;
            if !kept {
                self.detail(p, doc, metrics, None);
            }
            out.add_page(&self.head[p].page);
            if !kept {
                self.head[p].drop_detail();
            }
        }
        out
    }

    /// Move the caret by `delta_lines` as `DocumentLayout::move_cursor_vertical` does, with as many
    /// pages as that takes.
    pub fn move_cursor_vertical(
        &mut self,
        doc: &Document,
        metrics: &dyn FontMetricsProvider,
        options: &LayoutOptions,
        delta_lines: isize,
        preferred_x_wpu: Option<i32>,
    ) -> Option<(usize, i32)> {
        self.sync(doc, options);
        let caret = self.place_cursor(doc, metrics);
        if caret.is_none() {
            self.ensure_page(usize::MAX, doc, metrics);
        }
        let at = caret.map_or(0, |c| c.page_index);
        let mut want = if caret.is_some() {
            at..at + 1
        } else {
            0..self.head.len()
        };
        loop {
            let layout = self.view(doc, metrics, options, want.clone());
            let ahead = if delta_lines < 0 {
                0..at
            } else {
                at + 1..layout.pages.len()
            };
            let lines: usize = layout.pages[ahead].iter().map(|p| p.lines.len()).sum();
            let at_edge = if delta_lines < 0 {
                want.start == 0
            } else {
                want.end >= layout.pages.len()
            };
            if at_edge || lines >= delta_lines.unsigned_abs() {
                return layout.move_cursor_vertical(
                    doc.cursor(),
                    delta_lines,
                    preferred_x_wpu,
                    doc.min_cursor(),
                );
            }
            if delta_lines < 0 {
                want.start = want.start.saturating_sub(4);
            } else {
                want.end += 4;
            }
        }
    }

    /// Everything, with lines. Equals `layout_document_pages`.
    pub fn full(
        &mut self,
        doc: &Document,
        metrics: &dyn FontMetricsProvider,
        options: &LayoutOptions,
    ) -> DocumentLayout {
        self.sync(doc, options);
        self.ensure_page(usize::MAX, doc, metrics);
        self.view(doc, metrics, options, 0..self.head.len())
    }
}

/// The caret at `cur` as a layout of the page would place it, read from the lines the page has.
/// `None` wherever that is not certain: then the page is laid out again.
///
/// A layout gives the caret to the first item of a line at or behind `cur`, else to the end of
/// the line that holds the token (`finalize_line_core`). Lines keep their glyphs but not the
/// items without one, so only two cases are read here: a character that has a glyph, and the
/// place behind everything a line shows, with nothing but spaces in between.
pub(crate) fn caret_from_lines(
    page: &PageLayout,
    tokens: &TokenBuffer,
    cur: usize,
) -> Option<LayoutCursor> {
    let soft = |l: &LayoutLine| {
        matches!(
            l.ended_by,
            LineBreakKind::SoftReturn | LineBreakKind::SoftPage
        )
    };
    let owns = |l: &LayoutLine| {
        l.start_token <= cur && (cur < l.end_token || cur == l.end_token && !soft(l))
    };
    let index = page.lines.iter().position(owns)?;
    let line = &page.lines[index];
    // The lines before must end before the token and those behind start after it, as in running
    // text. Cells, columns and repeated rows that break this order are left to the layout.
    let (before, after) = (&page.lines[..index], &page.lines[index + 1..]);
    if before.iter().any(|l| l.end_token > cur) || after.iter().any(|l| l.start_token <= cur) {
        return None;
    }
    if line.line_index != index {
        return None;
    }
    let ordered = line
        .glyphs
        .windows(2)
        .all(|w| w[0].token_index <= w[1].token_index);
    let at = line.glyphs.partition_point(|g| g.token_index < cur);
    let x_wpu = match line.glyphs.get(at) {
        _ if !ordered => return None,
        Some(g) => {
            let one = line.glyphs.get(at + 1).is_none_or(|n| n.token_index > cur);
            let plain = matches!(tokens.get(cur), Some(Token::Char(c)) if *c == g.ch);
            if g.token_index != cur || !one || !plain {
                return None;
            }
            g.x_wpu
        }
        None => {
            let shown = at.checked_sub(1).map(|i| line.glyphs[i].token_index + 1);
            let from = shown.unwrap_or(line.start_token);
            let spaces = tokens
                .iter_range(from..cur)
                .all(|t| matches!(t, Token::Char(' ')));
            let ends = match tokens.get(cur)? {
                Token::Char(' ') => true,
                // A page can begin with a return that ends no line of it.
                t => t.is_line_break() && cur == line.end_token,
            };
            if !spaces || !ends {
                return None;
            }
            line.end_x_wpu
        }
    };
    Some(LayoutCursor {
        token_index: cur,
        line_index: index,
        x_wpu,
        y_top_wpu: line.y_top_wpu,
        baseline_y_wpu: line.baseline_y_wpu,
        // The last line of text beside a box grows down to the foot of the box after the caret
        // was placed (`boxes::Boxes::finish`); the caret keeps the height of the text.
        line_height_wpu: line.line_height_wpu - line.grown_wpu,
    })
}

/// First and last token of the lines of a page.
fn text_span(page: &PageLayout) -> Option<(usize, usize)> {
    let first = page.lines.iter().map(|l| l.start_token).min()?;
    let last = page.lines.iter().map(|l| l.end_token).max()?;
    Some((first, last))
}

/// Move a page that starts after an edit of the tokens from `lo` to `old_end` by `delta` tokens.
fn shift_slot(s: &mut Slot, lo: usize, old_end: usize, delta: isize) {
    match &mut s.before {
        Some(tok) if *tok > old_end => *tok = tok.wrapping_add_signed(delta),
        _ => s.clean = false,
    }
    s.entry.tok = s.entry.tok.wrapping_add_signed(delta);
    s.max_inspected = s.max_inspected.wrapping_add_signed(delta);
    if let Some((first, last)) = &mut s.text {
        *first = first.wrapping_add_signed(delta);
        *last = last.wrapping_add_signed(delta);
    }
    if let After::Exit(e) = &mut s.after {
        e.tok = e.tok.wrapping_add_signed(delta);
        s.clean &= e.state.table_resume.is_none() && e.state.active_columns.is_none();
        s.clean &= e.state.shift_tokens(lo, old_end, delta);
    }
    s.clean &= s.entry.state.shift_tokens(lo, old_end, delta);
    if s.entry.state.active_columns.is_some() {
        s.clean = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Carets read from the lines of a page against carets from a layout of that page, for the
    /// tokens of every page. `PAGED_DOCS` names other folders, `PAGED_CARETS` the tokens tried
    /// per page. Returns how many were read and how many were tried.
    fn carets_of(
        path: &std::path::Path,
        per_page: usize,
        bad: &mut Vec<String>,
    ) -> Option<(usize, usize)> {
        let bytes = std::fs::read(path).ok()?;
        let doc = Document::from_wpd_bytes(&bytes)
            .ok()
            .or_else(|| crate::convert::import_wp5(&bytes, None).ok())?;
        let opts = LayoutOptions::default();
        let mut paged = PagedLayout::new();
        paged.sync(&doc, &opts);
        paged.ensure_page(usize::MAX, &doc, &FallbackMetrics);
        let len = doc.tokens().len();
        let (mut read, mut tried) = (0, 0);
        for p in 0..paged.head.len() {
            paged.detail(p, &doc, &FallbackMetrics, None);
            let entry = paged.head[p].entry.clone();
            let next = paged.head.get(p + 1).map_or(len, |n| n.entry.tok);
            let stride = ((next - entry.tok) / per_page.max(1)).max(1);
            let ends: Vec<usize> = paged.head[p].page.lines.iter()
                .flat_map(|l| [l.start_token, l.end_token])
                .collect();
            let all = (entry.tok..next).step_by(stride).chain(ends);
            for tok in all.filter(|t| (entry.tok..next).contains(t)) {
                tried += 1;
                let Some(fast) = paged.read_caret(p, &doc, tok) else {
                    continue;
                };
                read += 1;
                let scratch = LayoutScratch::default();
                let slow = paged.lay_out(p, &entry, &doc, &FallbackMetrics, Some(tok), &scratch, false);
                if Some(fast) != slow.page_layout.cursor {
                    let (name, slow) = (path.display(), slow.page_layout.cursor);
                    bad.push(format!("{name} page {p} token {tok}: {fast:?}, not {slow:?}"));
                }
            }
            paged.head[p].drop_detail();
        }
        Some((read, tried))
    }

    #[test]
    fn a_caret_read_from_the_lines_is_the_caret_of_a_layout() {
        let fixtures = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures"));
        let dirs = std::env::var("PAGED_DOCS").map_or_else(
            |_| vec![fixtures],
            |d| d.split(':').map(PathBuf::from).collect(),
        );
        let per_page = std::env::var("PAGED_CARETS").ok().and_then(|v| v.parse().ok());
        let mut paths: Vec<PathBuf> = dirs
            .iter()
            .flat_map(|d| std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()))
            .filter(|p| p.is_file())
            .collect();
        paths.sort();
        let (mut read, mut tried, mut bad) = (0, 0, Vec::new());
        for path in paths {
            if let Some((r, t)) = carets_of(&path, per_page.unwrap_or(40), &mut bad) {
                read += r;
                tried += t;
            }
        }
        println!("{read} of {tried} carets read from the lines");
        assert!(bad.is_empty(), "{} carets differ:\n{}", bad.len(), bad.join("\n"));
        assert!(read * 2 > tried, "{read} of {tried}");
    }

    /// The last line beside a box is made as high as the box after the caret got its height.
    #[test]
    fn a_caret_beside_a_box_has_the_height_of_its_text() {
        let mut doc = Document::new();
        doc.insert_str("Some text before the columns.\n");
        doc.insert_columns_define(crate::codes::ColumnType::Newspaper, 2, 300, None, 65_536);
        doc.insert_str("Some text before the box.\n");
        let def = crate::codes::GraphicsBoxDef {
            width_wpu: 2400,
            height_wpu: 3000,
            ..Default::default()
        };
        let text: Vec<Token> = "Text in a box".chars().map(Token::Char).collect();
        doc.insert_text_box(&text, def, None);
        doc.insert_str("The last line of the text stands beside the box.");
        let opts = LayoutOptions::default();
        let mut tried = 0;
        for tok in doc.min_cursor()..=doc.tokens().len() {
            doc.set_cursor(tok);
            let mut paged = PagedLayout::new();
            // A view without the caret's token gives the page its lines; the next places it.
            paged.view(&doc, &FallbackMetrics, &opts, 0..1);
            let before = paged.view(&doc, &FallbackMetrics, &opts, 0..1).cursor;
            let full = layout_document_pages(&doc, &FallbackMetrics, &opts);
            assert_eq!(before, full.cursor, "token {tok}");
            // And a caret moved onto a page that has its lines already.
            for other in [doc.min_cursor(), doc.tokens().len()] {
                doc.set_cursor(other);
                paged.view(&doc, &FallbackMetrics, &opts, 0..1);
                doc.set_cursor(tok);
                let moved = paged.view(&doc, &FallbackMetrics, &opts, 0..1).cursor;
                assert_eq!(moved, full.cursor, "token {tok} from {other}");
                tried += 1;
            }
        }
        let last = layout_document_pages(&doc, &FallbackMetrics, &opts);
        let grown = last.pages[0].lines.iter().any(|l| l.line_height_wpu > 1000);
        assert!(tried > 100 && grown, "{tried} carets, no line as high as the box");
    }

    /// Steps of the caret on a page that has its lines must not lay the page out again.
    #[test]
    fn moving_the_caret_within_a_page_lays_out_nothing() {
        let mut doc = Document::new();
        let sentence = "The quick brown fox jumps over the lazy dog while the committee reviews. ";
        for i in 0..40 {
            doc.insert_str(&format!("Paragraph {i}. {}\n\n", sentence.repeat(5)));
        }
        let opts = LayoutOptions::default();
        let mut paged = PagedLayout::new();
        doc.set_cursor(doc.min_cursor());
        let full = layout_document_pages(&doc, &FallbackMetrics, &opts);
        assert!(full.pages.len() > 3);
        paged.view(&doc, &FallbackMetrics, &opts, 0..1);
        let before = paged.laid_out();
        for step in 0..60 {
            let moved = paged.move_cursor_vertical(&doc, &FallbackMetrics, &opts, 1, None);
            let wanted = full.move_cursor_vertical(doc.cursor(), 1, None, doc.min_cursor());
            assert_eq!(moved, wanted, "step {step}");
            doc.set_cursor(moved.unwrap().0);
            let shown = paged.view(&doc, &FallbackMetrics, &opts, 0..0);
            let all = layout_document_pages(&doc, &FallbackMetrics, &opts);
            assert_eq!(shown.cursor, all.cursor, "step {step}");
        }
        let pages = paged.view(&doc, &FallbackMetrics, &opts, 0..0).cursor.unwrap().page_index;
        assert!(pages >= 1, "the caret has left the first page");
        let work = paged.laid_out() - before;
        assert!(work <= 2 * (pages + 2), "{work} pages laid out for 60 lines down");
    }
}
