//! Headless WordPerfect document model backed by a linear token stream.

use crate::codes::{
    Attribute, ColumnDef, ColumnType, ColumnWidthSpec, HeaderFooterKind, HeaderFooterOccurrence,
    PageNumberMethod, PageNumberPosition, RawVariableFunction, StyleMarkerKind, TableCellSpan,
    Token,
};
use crate::token_buffer::TokenBuffer;
use crate::wpd::SaveLayout;
use crate::native_table::{
    self, row_format, CellCode, NumberMarks, ColumnFormat, FloatingCell, NumberType, RowFormat, TableFormat,
    UndoText, MIN_COLUMN_WPU,
};
use crate::merge_codes::{self, MergeFileKind};
use crate::sheet::{LabelForm, SheetCode};
use crate::undo::{PrefixDelta, TokenPatch, UndoEntry};
use crate::units::{
    Wpu, DEFAULT_MARGIN_WPU, PAGE_LETTER_HEIGHT_WPU, PAGE_LETTER_WIDTH_WPU,
};
use crate::wpd::{
    encode_paired_document_area, parse_wpd, ByteCharacters, StyleDefinition, StyleKind,
    WpdError, WpdPrefix, PACKET_MERGE_ASSOCIATED_FILE, PACKET_MERGE_FILE_KIND,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

mod outlines;
mod block_edit;
mod cell_block;
mod outline_items;
pub(crate) use outline_items::OutlineItem;
mod table_cells;
mod style_ends;
pub(crate) use style_ends::{closing, is_style_setting};
pub(crate) use table_cells::NumbersOf;
pub use cell_block::{CellBlock, CellCopy, CopiedCells, DeleteTable};
pub(crate) use block_edit::nested_tables_as_text;
pub use block_edit::DEFAULT_HIGHLIGHT;
mod aligned_text;
mod automatic_style;
use automatic_style::STYLE_HISTORY;
pub use aligned_text::TabKeyPlace;
mod named_styles;
mod places;
pub use places::{TablePlace, TextCounts};
mod search;
mod settings_at;
mod outline_families;
pub mod table_styles;
mod copied_text;
pub use copied_text::CopiedText;

const EDIT_RING_CAP: usize = 64;
const FULL_DOC_DIRTY_SENTINEL: isize = isize::MIN;

static NEXT_DOC_ID: AtomicU64 = AtomicU64::new(1);

fn next_doc_id() -> u64 {
    NEXT_DOC_ID.fetch_add(1, Ordering::Relaxed)
}

fn default_revision() -> u64 {
    1
}

fn default_edit_ring() -> [(u64, usize, usize, isize); EDIT_RING_CAP] {
    [(0, 0, 0, 0); EDIT_RING_CAP]
}

/// Summary of mutations applied to a `Document` since a cached layout revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyRange {
    /// Lowest token index (in the cached revision's coordinate space) affected by edits.
    pub min_dirty_tok: usize,
    /// When `Some((max_dirty_old_end, net_delta))`, all edits were local token edits
    /// (no page/prefix mutations), so suffix tokens strictly past `max_dirty_old_end`
    /// in the old revision shift by `net_delta` to match the new revision.
    pub exact_span: Option<(usize, isize)>,
}

#[derive(Debug, Clone)]
struct ActiveUndoCapture {
    token_patches: Vec<TokenPatch>,
    cursor_before: usize,
    page_before: PageGeometry,
    prefix_orig_len: Option<usize>,
    prefix_delta: PrefixDelta,
}

/// Page dimensions and margins in WPU (1200 units/inch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageGeometry {
    pub width: Wpu,
    pub height: Wpu,
    pub margin_left: Wpu,
    pub margin_right: Wpu,
    pub margin_top: Wpu,
    pub margin_bottom: Wpu,
}

impl Default for PageGeometry {
    fn default() -> Self {
        Self {
            width: Wpu(PAGE_LETTER_WIDTH_WPU),
            height: Wpu(PAGE_LETTER_HEIGHT_WPU),
            margin_left: Wpu(DEFAULT_MARGIN_WPU),
            margin_right: Wpu(DEFAULT_MARGIN_WPU),
            margin_top: Wpu(DEFAULT_MARGIN_WPU),
            margin_bottom: Wpu(DEFAULT_MARGIN_WPU),
        }
    }
}

/// Linear token-stream WordPerfect document backed by a gap buffer with a single insertion cursor.
#[derive(Debug, Serialize, Deserialize)]
pub struct Document {
    tokens: TokenBuffer,
    cursor: usize,
    /// Page settings at the start of the text: `base_page` changed by the codes before the text.
    page: PageGeometry,
    /// Page settings that no code sets.
    #[serde(skip, default)]
    base_page: PageGeometry,
    /// Number of tokens up to and including the first text, which decide [`Self::page`].
    #[serde(skip, default)]
    page_codes_len: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wpd_prefix: Option<WpdPrefix>,
    /// The loaded file holds codes in wordexact's short form, so saving leaves all of them alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keep_short_codes: bool,
    #[serde(skip, default = "next_doc_id")]
    doc_id: u64,
    #[serde(skip, default = "default_revision")]
    revision: u64,
    #[serde(skip, default = "default_edit_ring")]
    edit_ring: [(u64, usize, usize, isize); EDIT_RING_CAP],
    #[serde(skip, default)]
    edit_ring_head: usize,
    #[serde(skip, default)]
    edit_ring_len: usize,
    #[serde(skip, default)]
    undo_capture: Option<ActiveUndoCapture>,
    /// Cells of the loaded file whose stored number did not match their text ([`cell_key`]); WP
    /// keeps such cells, so they stay as they are until they are edited.
    #[serde(skip, default)]
    kept_numbers: std::sync::Arc<std::collections::HashSet<u64>>,
    /// Versions of the subdocument files expanded since the document was opened.
    #[serde(skip, default)]
    pub(crate) subdoc_digests: crate::generate::SubdocDigests,
    /// Whether the text holds WP's own undo markers (`0xF1`); `None` until looked up.
    #[serde(skip, default)]
    has_undo_marks: Option<bool>,
    /// A note, or a code that sets the numbers of notes, came or went since the numbers written
    /// in the text were last brought up to date.
    #[serde(skip, default)]
    notes_changed: bool,
    /// A code that a style can bring back at its end, or a style, was put in or taken out.
    formats_changed: bool,
    /// Revision and cursor straight after a letter was typed, see `mark_taken_by_typing`.
    #[serde(skip, default)]
    typed_last: Option<(u64, usize)>,
    /// The last alignment code was inserted into a line that had its end already.
    #[serde(skip, default)]
    fresh_alignment: bool,
}

/// Page settings of a text that starts with `tokens`, and the number of tokens that decide them.
fn page_settings<'a>(mut page: PageGeometry, tokens: impl Iterator<Item = &'a Token>) -> (PageGeometry, usize) {
    let mut len = 0;
    for tok in tokens {
        len += 1;
        if tok.to_plain_text().is_some() {
            break;
        }
        apply_page_code(&mut page, tok);
    }
    (page, len)
}

/// Change `page` as `tok` says. Returns `false` if it is not a page setting.
fn apply_page_code(page: &mut PageGeometry, tok: &Token) -> bool {
    match &*tok.typed() {
        Token::MarginLeft(w) => page.margin_left = *w,
        Token::MarginRight(w) => page.margin_right = *w,
        Token::MarginTop(w) => page.margin_top = *w,
        Token::MarginBottom(w) => page.margin_bottom = *w,
        Token::RawVariable(v) => {
            let Some((w, h)) = v.paper_size_wpu() else { return false };
            page.width = Wpu(w);
            page.height = Wpu(h);
        }
        _ => return false,
    }
    true
}

/// Identifies a cell by its code and its text.
fn cell_key(code: &RawVariableFunction, text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    (&code.body, text).hash(&mut h);
    h.finish()
}

/// Which kinds of codes a text holds, found in one pass, so that saving can leave out the passes
/// for codes that are not there. Most documents are text with a handful of codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct CodeKinds {
    /// One bit for each group `0xD0..=0xEF` that a variable-length code has.
    groups: u32,
    /// A code that only wordexact writes in this form (`complete::is_short_code`).
    short: bool,
    /// A code of a pair that `wpd::stream` may have to complete (`expansion_pair`).
    pub(crate) pairs: bool,
    /// The first code of a paragraph style (`0xDD 0x04`).
    pub(crate) paragraph_styles: bool,
    /// A code of a link (`0xD4 0x34..=0x37`), the only codes that make the text between them count.
    links: bool,
}

impl CodeKinds {
    /// As if every kind of code were there.
    const EVERY: Self = Self { groups: u32::MAX, short: true, pairs: true, paragraph_styles: true, links: true };

    pub(crate) fn of<'a>(tokens: impl Iterator<Item = &'a Token>) -> Self {
        tokens.fold(Self::default(), |mut kinds, tok| {
            match tok {
                Token::Char(_) | Token::HardReturn => {}
                Token::RawVariable(v) => {
                    kinds.groups |= 1 << (v.group.wrapping_sub(0xD0) & 31);
                    kinds.pairs |= v.expansion_pair().is_some();
                    kinds.paragraph_styles |= v.group == 0xDD && v.subgroup == 0x04;
                    kinds.short |= v.group == 0xD4 && crate::wpd::complete::is_short_code(tok);
                    kinds.links |= v.group == 0xD4 && matches!(v.subgroup, 0x34..=0x37);
                }
                _ => kinds.short |= crate::wpd::complete::is_short_code(tok),
            }
            kinds
        })
    }

    /// The kinds of two texts together.
    pub(crate) fn with(self, other: Self) -> Self {
        Self {
            groups: self.groups | other.groups,
            short: self.short || other.short,
            pairs: self.pairs || other.pairs,
            paragraph_styles: self.paragraph_styles || other.paragraph_styles,
            links: self.links || other.links,
        }
    }

    /// Whether a variable-length code of `group` was seen.
    pub(crate) fn has(&self, group: u8) -> bool {
        (0xD0..=0xEF).contains(&group) && self.groups & (1 << (group - 0xD0)) != 0
    }
}

/// The tokens of a document as they are saved: some replaced by a completed form, some followed
/// by codes that were missing. Both lists are in the order of the tokens; an entry is used when
/// its token comes, and one that does not follow the order stops its list.
#[derive(Clone)]
pub(crate) struct PatchedTokens<'a, I> {
    tokens: I,
    at: usize,
    replaced: std::slice::Iter<'a, (usize, Token)>,
    /// Where the next entry of `replaced` belongs; `usize::MAX` when there is none.
    next_replaced: usize,
    added: std::slice::Iter<'a, (usize, Vec<Token>)>,
    next_added: usize,
    /// Codes that follow the token given last.
    pending: std::slice::Iter<'a, Token>,
    /// A token that is left out.
    omitted: usize,
}

impl<'a, I: Iterator<Item = &'a Token>> PatchedTokens<'a, I> {
    pub(crate) fn new(
        tokens: I,
        replaced: &'a [(usize, Token)],
        added: &'a [(usize, Vec<Token>)],
    ) -> Self {
        Self {
            tokens,
            at: 0,
            next_replaced: replaced.first().map_or(usize::MAX, |(at, _)| *at),
            replaced: replaced.iter(),
            next_added: added.first().map_or(usize::MAX, |(at, _)| *at),
            added: added.iter(),
            pending: [].iter(),
            omitted: usize::MAX,
        }
    }

    /// The same without the token at place `at`.
    pub(crate) fn without(mut self, at: Option<usize>) -> Self {
        self.omitted = at.unwrap_or(usize::MAX);
        self
    }
}

impl<'a, I: Iterator<Item = &'a Token>> Iterator for PatchedTokens<'a, I> {
    type Item = &'a Token;

    #[inline]
    fn next(&mut self) -> Option<&'a Token> {
        if let Some(code) = self.pending.next() {
            return Some(code);
        }
        let mut tok = self.tokens.next()?;
        let at = self.at;
        self.at += 1;
        if at == self.omitted {
            self.omitted = usize::MAX;
            return self.next();
        }
        // Runs of plain text pass these tests and nothing else.
        if at == self.next_replaced {
            if let Some((_, completed)) = self.replaced.next() {
                tok = completed;
            }
            self.next_replaced = self.replaced.as_slice().first().map_or(usize::MAX, |(at, _)| *at);
        }
        if at == self.next_added {
            if let Some((_, codes)) = self.added.next() {
                self.pending = codes.iter();
            }
            self.next_added = self.added.as_slice().first().map_or(usize::MAX, |(at, _)| *at);
        }
        Some(tok)
    }

    /// Once nothing is left to replace or to add, the rest is a plain loop over the tokens.
    fn fold<B, F: FnMut(B, Self::Item) -> B>(mut self, init: B, mut f: F) -> B {
        let mut acc = init;
        loop {
            let plain = self.next_replaced == usize::MAX && self.next_added == usize::MAX && self.omitted == usize::MAX;
            if plain && self.pending.as_slice().is_empty() {
                return self.tokens.fold(acc, f);
            }
            match self.next() {
                Some(tok) => acc = f(acc, tok),
                None => return acc,
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let (least, most) = self.tokens.size_hint();
        let codes = |(_, c): &(usize, Vec<Token>)| c.len();
        let added = self.pending.len() + self.added.as_slice().iter().map(codes).sum::<usize>();
        (least.saturating_sub(usize::from(self.omitted != usize::MAX)), most.map(|n| n + added))
    }
}

impl Clone for Document {
    fn clone(&self) -> Self {
        Self {
            tokens: self.tokens.clone(),
            cursor: self.cursor,
            page: self.page,
            base_page: self.base_page,
            page_codes_len: self.page_codes_len,
            wpd_prefix: self.wpd_prefix.clone(),
            keep_short_codes: self.keep_short_codes,
            doc_id: next_doc_id(),
            revision: self.revision,
            edit_ring: self.edit_ring,
            edit_ring_head: self.edit_ring_head,
            edit_ring_len: self.edit_ring_len,
            undo_capture: None,
            has_undo_marks: None,
            notes_changed: false,
            formats_changed: false,
            typed_last: self.typed_last,
            fresh_alignment: self.fresh_alignment,
            kept_numbers: self.kept_numbers.clone(),
            subdoc_digests: self.subdoc_digests.clone(),
        }
    }
}

impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        self.tokens == other.tokens
            && self.cursor == other.cursor
            && self.page == other.page
            && self.wpd_prefix == other.wpd_prefix
    }
}

impl Eq for Document {}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

/// Text of a token run, without what WP keeps only for Undo (`0xF1 0x00` .. `0xF1 0x01`).
pub(crate) fn visible_text<'a>(tokens: impl Iterator<Item = &'a Token>) -> String {
    let mut out = String::new();
    let mut undone = 0u32;
    for tok in tokens {
        if let Token::RawFixed { code: 0xF1, payload } = tok {
            match payload.first() {
                Some(0) => undone += 1,
                Some(1) => undone = undone.saturating_sub(1),
                _ => {}
            }
        } else if undone == 0 {
            out.extend(tok.to_plain_text());
        }
    }
    out
}

/// What `Document::scan_attribute` finds about one attribute in a stretch of text.
struct AttrScan {
    /// On codes without their Off code in front of the stretch, and behind it.
    before: usize,
    after: usize,
    /// Every letter of the stretch has the attribute.
    all_on: bool,
    has_text: bool,
    /// The codes of the attribute in the stretch.
    own: Vec<usize>,
}

impl Document {
    /// Create an empty document with default US Letter geometry and 1" margins.
    pub fn new() -> Self {
        Self {
            tokens: TokenBuffer::new(),
            cursor: 0,
            page: PageGeometry::default(),
            base_page: PageGeometry::default(),
            page_codes_len: 0,
            wpd_prefix: None,
            keep_short_codes: false,
            doc_id: next_doc_id(),
            revision: 1,
            edit_ring: [(0, 0, 0, 0); EDIT_RING_CAP],
            edit_ring_head: 0,
            edit_ring_len: 0,
            undo_capture: None,
            has_undo_marks: None,
            notes_changed: false,
            formats_changed: false,
            typed_last: None,
            fresh_alignment: false,
            kept_numbers: Default::default(),
            subdoc_digests: Default::default(),
        }
    }

    /// Unique runtime identity for distinguishing separate documents in render caches.
    #[inline]
    pub fn doc_id(&self) -> u64 {
        self.doc_id
    }

    /// Decode a WP 6/7/8 `.wpd` byte buffer into a `Document`, preserving its prefix packets.
    pub fn from_wpd_bytes(bytes: &[u8]) -> Result<Self, WpdError> {
        let mut file = parse_wpd(bytes)?;
        let private_tables = crate::wpd::has_legacy_tables(&file.tokens);
        file.tokens = crate::wpd::upgrade_legacy_codes(&mut file.prefix, file.tokens);
        file.tokens = crate::wpd::complete_system_styles(&mut file.prefix, file.tokens);
        let (page, page_codes_len) = page_settings(PageGeometry::default(), file.tokens.iter());
        let keep_short_codes = file.tokens.iter().any(crate::wpd::complete::is_short_code);
        let mut doc = Self {
            tokens: TokenBuffer::from_vec(file.tokens),
            cursor: 0,
            page,
            base_page: PageGeometry::default(),
            page_codes_len,
            wpd_prefix: Some(file.prefix),
            keep_short_codes,
            doc_id: next_doc_id(),
            revision: 1,
            edit_ring: [(0, 0, 0, 0); EDIT_RING_CAP],
            edit_ring_head: 0,
            edit_ring_len: 0,
            undo_capture: None,
            has_undo_marks: None,
            notes_changed: false,
            formats_changed: false,
            typed_last: None,
            fresh_alignment: false,
            kept_numbers: Default::default(),
            subdoc_digests: Default::default(),
        };
        doc.cursor = doc.min_cursor();
        if private_tables {
            // The private codes had no stored numbers, and WP calculates with nothing else.
            for (at, tok, _) in doc.outdated_cell_numbers() {
                if let Some(old) = doc.tokens.get_mut(at) {
                    *old = tok;
                }
            }
        }
        let kept = doc.outdated_cell_numbers().into_iter().filter(|(_, _, key)| key.1).map(|(_, _, key)| key.0);
        doc.kept_numbers = std::sync::Arc::new(kept.collect());
        Ok(doc)
    }

    /// A document of `tokens` that refer to the packets of `prefix`: the text of a header, a note
    /// or another part of a document, opened for editing (`part_text`).
    pub(crate) fn of_part(prefix: Option<WpdPrefix>, tokens: Vec<Token>, page: PageGeometry) -> Self {
        let mut doc = Self::new();
        doc.tokens = TokenBuffer::from_vec(tokens);
        doc.page = page;
        doc.base_page = page;
        doc.wpd_prefix = prefix;
        doc.cursor = doc.tokens.len();
        doc
    }

    /// Serialize this document as a valid WP 6/7/8 `.wpd` byte buffer.
    ///
    /// Preserves the loaded `WpdPrefix` when present; otherwise generates a minimal
    /// WP 8.1 prefix and prepends matching InitialStyle Open Style tokens if absent.
    /// Codes keep wordexact's short form; see [`Self::to_wpd_bytes_with_layout`].
    pub fn to_wpd_bytes(&self) -> Vec<u8> {
        self.encode_wpd(None)
    }

    /// [`Self::to_wpd_bytes_with_layout`] with a layout that does not depend on installed fonts.
    pub fn to_wpd_bytes_laid_out(&self) -> Vec<u8> {
        let options = crate::layout::LayoutOptions::default();
        let metrics = &crate::layout::FallbackMetrics;
        self.to_wpd_bytes_with_layout(&crate::layout::layout_document_pages(self, metrics, &options))
    }

    /// Serialize this document with new tabs, hard pages, margins and font changes in the form
    /// that WP 8.1 writes, which includes their position in `layout` (the layout of this
    /// document). Codes that came from a file are never changed.
    pub fn to_wpd_bytes_with_layout(&self, layout: impl Into<SaveLayout>) -> Vec<u8> {
        self.encode_wpd(Some(&layout.into()))
    }

    /// Returns `true` if saving in WP format benefits from a layout: for a new document (page
    /// count) or when codes were added since the document was loaded.
    pub fn save_needs_layout(&self) -> bool {
        self.wpd_prefix.as_ref().is_none_or(|p| p.new_document)
            // Short codes are not characters.
            || (!self.keep_short_codes
                && self.tokens.non_chars().fold(false, |found, (_, tok)| found || crate::wpd::complete::is_short_code(tok)))
    }

    pub(crate) fn encode_wpd(&self, layout: Option<&SaveLayout>) -> Vec<u8> {
        self.encode_wpd_with(layout, false)
    }

    /// `encode_wpd`. With `every_pass`, nothing is left out because the document has no code
    /// for it: the result must be the same, which tests compare.
    fn encode_wpd_with(&self, layout: Option<&SaveLayout>, every_pass: bool) -> Vec<u8> {
        let minimal;
        let (prefix, open_style) = match &self.wpd_prefix {
            Some(prefix) => (prefix, &[][..]),
            None => {
                minimal = WpdPrefix::minimal_wp81();
                let has_open_style = matches!(
                    self.tokens.first(),
                    Some(Token::RawVariable(v)) if v.is_open_style_on()
                );
                (&minimal.0, if has_open_style { &[][..] } else { &minimal.1[..] })
            }
        };
        // One look at every token tells which of the passes below have anything to find.
        // Where the tokens are that are not characters: the passes for codes read only these.
        let mut codes: Vec<usize> = Vec::new();
        if !every_pass {
            self.tokens.non_chars().for_each(|(i, _)| codes.push(i));
        }
        let codes_at = || codes.iter().map(|&i| (i, &self.tokens[i]));
        let kinds = if every_pass { CodeKinds::EVERY } else { CodeKinds::of(codes_at().map(|(_, tok)| tok)) };
        // With the codes put in front of a document that has no prefix.
        let all = kinds.with(CodeKinds::of(open_style.iter()));
        let mut completed = match layout {
            // Only short codes are completed.
            Some(layout) if !self.keep_short_codes && kinds.short => crate::wpd::complete::complete_codes(
                self.tokens.iter(),
                prefix.initial_font_id_and_size(),
                layout,
            ),
            _ => Vec::new(),
        };
        // An unchanged file is written back as it was. The numbers are those of table cells,
        // and a table starts with a code of group `0xD4`.
        if self.revision > 1 && !self.keep_short_codes && kinds.has(0xD4) {
            completed.extend(self.outdated_cell_numbers().into_iter().map(|(at, tok, _)| (at, tok)));
            completed.sort_by_key(|(at, _)| *at);
        }
        // An edit between the two pairs of start codes of a paragraph style may leave a paragraph
        // without the second pair. Style codes have group `0xDD`.
        let second_codes: Vec<(usize, Vec<Token>)> = if kinds.has(0xDD) {
            let found = if every_pass {
                crate::wpd::legacy::incomplete_paragraph_styles(self.tokens.iter())
            } else {
                crate::wpd::legacy::incomplete_paragraph_styles_at(codes_at())
            };
            found
                .into_iter()
                .map(|(at, pid, hash)| (at, RawVariableFunction::para_style_second_codes(pid, hash, &[])))
                .collect()
        } else {
            Vec::new()
        };
        let characters = ByteCharacters::of(prefix);
        let omitted = self.mark_taken_by_typing();
        let as_it_stands = completed.is_empty() && second_codes.is_empty() && omitted.is_none();
        let mut doc_area = if as_it_stands && characters.is_none() && !every_pass {
            // Nothing to replace or to add: the tokens as they stand, in two plain loops.
            let body = open_style.iter().chain(self.tokens.iter());
            // Without a link the search for codes that lack their partner reads no character.
            let first = open_style.len();
            let sparse = open_style.iter().enumerate().chain(codes_at().map(|(i, tok)| (first + i, tok)));
            let unpaired = match (all.pairs, all.links) {
                (false, _) => Vec::new(),
                (true, false) => crate::wpd::stream::unpaired_expansion_codes_at(sparse),
                (true, true) => crate::wpd::stream::unpaired_expansion_codes(body.clone()),
            };
            if unpaired.is_empty() && !all.paragraph_styles {
                // Every token as it stands: text goes in as bytes, without a look at each token.
                crate::wpd::stream::encode_document_area_of(open_style, &self.tokens)
            } else {
                crate::wpd::stream::encode_without_unpaired(body, unpaired, all.paragraph_styles)
            }
        } else {
            let body = PatchedTokens::new(self.tokens.iter(), &completed, &second_codes).without(omitted);
            let body = open_style.iter().chain(body);
            match characters {
                Some(characters) => {
                    let body: Vec<Token> = body.map(|tok| characters.encode(tok).into_owned()).collect();
                    encode_paired_document_area(body.iter())
                }
                None => encode_paired_document_area(body),
            }
        };
        // The offsets belong to codes of groups `0xD3` and `0xD4`; none of the codes added above
        // is one of them.
        if self.wpd_prefix.as_ref().is_none_or(|p| p.new_document) && (all.has(0xD3) || all.has(0xD4)) {
            crate::refs::store_begin_offsets(&mut doc_area);
        }
        prefix.serialize_with_page_count(&doc_area, layout.map(|l| l.pages))
    }

    /// Load a bare, OLE2-wrapped, or XOR-encrypted WP 6/7/8 `.wpd` buffer.
    pub fn from_wpd_bytes_with_password(
        bytes: &[u8],
        password: Option<&str>,
    ) -> Result<Self, crate::convert::ConvertError> {
        let (doc, _) = crate::convert::import_document(bytes, None, None, password)?;
        Ok(doc)
    }

    /// Serialize this document as an XOR-encrypted WP 6/7/8 `.wpd` buffer.
    pub fn to_encrypted_wpd_bytes(
        &self,
        password: &str,
    ) -> Result<Vec<u8>, crate::convert::ConvertError> {
        crate::convert::encrypt_wpd_bytes(&self.to_wpd_bytes(), password)
    }

    /// Borrow the preserved `.wpd` prefix metadata, if this document was loaded from `.wpd`.
    pub fn wpd_prefix(&self) -> Option<&WpdPrefix> {
        self.wpd_prefix.as_ref()
    }

    /// Borrow the full linear token stream backed by a `GapBuffer`.
    pub fn tokens(&self) -> &TokenBuffer {
        &self.tokens
    }

    /// Monotonic revision counter bumped on every token, page geometry, or prefix mutation.
    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Compute the dirty token range covering all edits strictly after `cached_rev`.
    /// Returns `None` if `cached_rev == self.revision()`.
    pub fn dirty_since(&self, cached_rev: u64) -> Option<DirtyRange> {
        if cached_rev == self.revision {
            return None;
        }
        let delta_revs = self.revision.wrapping_sub(cached_rev);
        if delta_revs == 0 || delta_revs > self.edit_ring_len as u64 {
            return Some(DirtyRange {
                min_dirty_tok: 0,
                exact_span: None,
            });
        }
        let count = delta_revs as usize;
        let start = (self.edit_ring_head + EDIT_RING_CAP - count) % EDIT_RING_CAP;
        let mut min_dirty = usize::MAX;
        let mut max_old_end = 0usize;
        let mut net_delta: i128 = 0;

        for i in 0..count {
            let (_, lo, hi, d) = self.edit_ring[(start + i) % EDIT_RING_CAP];
            if d == FULL_DOC_DIRTY_SENTINEL {
                return Some(DirtyRange {
                    min_dirty_tok: 0,
                    exact_span: None,
                });
            }
            if i == 0 {
                min_dirty = lo;
                max_old_end = hi;
                net_delta = d as i128;
            } else {
                if lo < min_dirty {
                    min_dirty = lo;
                }
                let old_hi = (hi as i128 - net_delta).max(0) as usize;
                if old_hi > max_old_end {
                    max_old_end = old_hi;
                }
                net_delta += d as i128;
            }
        }

        let exact_span = isize::try_from(net_delta)
            .ok()
            .map(|nd| (max_old_end, nd));
        Some(DirtyRange {
            min_dirty_tok: if min_dirty == usize::MAX { 0 } else { min_dirty },
            exact_span,
        })
    }

    fn record_edit(&mut self, min_tok: usize, old_end: usize, net_delta: isize) {
        self.revision = self.revision.wrapping_add(1);
        let slot = self.edit_ring_head;
        self.edit_ring[slot] = (self.revision, min_tok, old_end, net_delta);
        self.edit_ring_head = (slot + 1) % EDIT_RING_CAP;
        if self.edit_ring_len < EDIT_RING_CAP {
            self.edit_ring_len += 1;
        }
    }

    /// Record a changed token range, and a change of the page settings that follows from it.
    fn record_token_edit(&mut self, min_tok: usize, old_end: usize, net_delta: isize) {
        self.record_edit(min_tok, old_end, net_delta);
        let decided = self.page_codes_len;
        if min_tok > decided {
            return;
        }
        let inserted = usize::try_from(net_delta).ok().filter(|&n| n > 0 && old_end == min_tok);
        if let Some(count) = inserted {
            // Codes in front of the first text, added one by one: do not read all of them again.
            let has_text = decided > 0 && self.tokens[decided - 1].to_plain_text().is_some();
            if min_tok == decided {
                if !has_text {
                    let (page, len) = page_settings(self.page, self.tokens.iter_range(decided..self.tokens.len()));
                    self.take_page_settings(page, decided + len);
                }
                return;
            }
            let decides = |t: &Token| t.to_plain_text().is_some() || apply_page_code(&mut PageGeometry::default(), t);
            if !self.tokens.iter_range(min_tok..min_tok + count).any(decides) {
                self.page_codes_len += count;
                return;
            }
        }
        self.refresh_page_settings();
    }

    fn refresh_page_settings(&mut self) {
        let (page, len) = page_settings(self.base_page, self.tokens.iter());
        self.take_page_settings(page, len);
    }

    fn take_page_settings(&mut self, page: PageGeometry, len: usize) {
        self.page_codes_len = len;
        if self.page != page {
            self.page = page;
            self.record_full_doc_dirty();
        }
    }

    fn record_full_doc_dirty(&mut self) {
        self.record_edit(0, 0, FULL_DOC_DIRTY_SENTINEL);
    }

    /// Begin capturing minimal reversible deltas into an `UndoEntry`.
    pub fn begin_undo_capture(&mut self) {
        let prefix_orig_len = self.wpd_prefix.as_ref().map(|p| p.packets.len());
        self.undo_capture = Some(ActiveUndoCapture {
            token_patches: Vec::new(),
            cursor_before: self.cursor,
            page_before: self.base_page,
            prefix_orig_len,
            prefix_delta: PrefixDelta::Unchanged,
        });
    }

    /// Cancel an active undo capture without producing an entry.
    pub fn cancel_undo_capture(&mut self) {
        self.undo_capture = None;
    }

    /// Complete the active undo capture, returning `None` if no mutation occurred.
    pub fn finish_undo_capture(
        &mut self,
        selection_before: Option<usize>,
        selection_after: Option<usize>,
    ) -> Option<UndoEntry> {
        let mut cap = self.undo_capture.take()?;
        let prefix_delta = match cap.prefix_delta {
            PrefixDelta::Replace { before, .. } => PrefixDelta::Replace {
                before,
                after: self.wpd_prefix.clone().map(Box::new),
            },
            PrefixDelta::Unchanged => match (cap.prefix_orig_len, self.wpd_prefix.as_ref()) {
                (Some(orig_len), Some(p)) if p.packets.len() > orig_len => {
                    PrefixDelta::AppendedPackets {
                        prev_len: orig_len,
                        added: p.packets[orig_len..].to_vec(),
                    }
                }
                (None, Some(p)) => PrefixDelta::Replace {
                    before: None,
                    after: Some(Box::new(p.clone())),
                },
                (Some(_), None) => PrefixDelta::Unchanged,
                _ => PrefixDelta::Unchanged,
            },
            other => other,
        };
        let changed = !cap.token_patches.is_empty()
            || cap.page_before != self.base_page
            || !matches!(prefix_delta, PrefixDelta::Unchanged);
        if !changed {
            return None;
        }
        // Preserve capacity only if needed; move vectors directly.
        let token_patches = std::mem::take(&mut cap.token_patches);
        Some(UndoEntry {
            token_patches,
            cursor_before: cap.cursor_before,
            cursor_after: self.cursor,
            selection_before,
            selection_after,
            page_before: cap.page_before,
            page_after: self.base_page,
            prefix_delta,
        })
    }

    pub(crate) fn snapshot_prefix_replace_if_capturing(&mut self) {
        if let Some(cap) = self.undo_capture.as_mut() {
            if !matches!(cap.prefix_delta, PrefixDelta::Replace { .. }) {
                // Packets the same edit added before are not part of the state to go back to.
                let mut before = self.wpd_prefix.clone();
                if let (Some(p), Some(len)) = (before.as_mut(), cap.prefix_orig_len) {
                    p.packets.truncate(len);
                }
                cap.prefix_delta = PrefixDelta::Replace { before: before.map(Box::new), after: None };
            }
        }
    }

    /// What decides which notes count has changed.
    pub(crate) fn count_notes_again(&mut self) {
        self.notes_changed = true;
        self.settle_note_numbers();
    }

    pub(crate) fn note_prefix_mutated(&mut self) {
        self.record_full_doc_dirty();
    }

    /// The prefix, for changing packets it already has.
    pub(crate) fn wpd_prefix_for_edit(&mut self) -> &mut crate::wpd::prefix::WpdPrefix {
        self.snapshot_prefix_replace_if_capturing();
        self.ensure_wpd_prefix_mut()
    }

    /// Put another code in place of the one at `at`, without moving the cursor.
    pub(crate) fn replace_code(&mut self, at: usize, code: Token) {
        let cursor = self.cursor;
        self.splice_tokens_raw(at, at + 1, vec![code]);
        self.cursor = cursor;
        self.note_prefix_mutated();
    }

    /// Change the settings of the graphics box at `at`, all but its content and caption.
    pub fn change_box(&mut self, at: usize, change: impl FnOnce(&mut crate::native_graphics::BoxSpec)) -> bool {
        let Some(Token::RawVariable(rv)) = self.tokens.get(at).map(|t| t.clone()) else { return false };
        let prefix = self.wpd_prefix_for_edit();
        let Some(code) = crate::native_graphics::change_box(prefix, &rv, change) else { return false };
        if code != rv {
            self.replace_code(at, Token::RawVariable(code));
        }
        true
    }

    /// Move the code at `from` to `to`, a position in the present tokens. Returns its new place.
    pub fn move_code(&mut self, from: usize, to: usize) -> usize {
        let cursor = self.cursor;
        let removed = self.splice_tokens_raw(from, from + 1, Vec::new());
        let to = if to > from { to - 1 } else { to };
        self.splice_tokens_raw(to, to, removed);
        // The cursor stays at the same text.
        let without = if cursor > from { cursor - 1 } else { cursor };
        self.cursor = if without >= to { without + 1 } else { without };
        self.note_prefix_mutated();
        to
    }

    /// The settings of the graphics box at `at`.
    pub fn box_at(&self, at: usize) -> Option<crate::native_graphics::BoxSpec> {
        match &*self.tokens.get(at)? {
            Token::RawVariable(rv) => crate::native_graphics::BoxSpec::read(rv, self.wpd_prefix.as_ref()?),
            _ => None,
        }
    }

    /// Put `text` into the caption of the box at `at`, adding or removing the caption if needed.
    pub fn set_box_caption(&mut self, at: usize, text: &str) -> bool {
        let Some(spec) = self.box_at(at) else { return false };
        if spec.caption_pid != 0 && !text.is_empty() {
            return self.set_caption_text(at, text);
        }
        let mut pid = 0;
        if !text.is_empty() {
            let prefix = self.wpd_prefix_for_edit();
            pid = crate::native_graphics::add_caption(prefix, spec.counter, &crate::codes::text_with_numbers(text));
        }
        self.change_box(at, |b| b.caption_pid = pid)
    }

    /// Delete the code at `at`.
    pub fn remove_code(&mut self, at: usize) {
        let cursor = self.cursor;
        self.splice_tokens_raw(at, at + 1, Vec::new());
        self.cursor = if cursor > at { cursor - 1 } else { cursor };
        self.note_prefix_mutated();
    }

    /// The tokens, `most` at most, that the edit being captured has put in, with their places now. `None` if it has
    /// taken anything out or put in more.
    pub(crate) fn captured_insertions(&self, most: usize) -> Option<Vec<(usize, Token)>> {
        let patches = &self.undo_capture.as_ref()?.token_patches;
        let mut out: Vec<(usize, Token)> = Vec::new();
        for p in patches {
            if !p.removed.is_empty() || p.inserted.len() > most || out.len() > most {
                return None;
            }
            let count = p.inserted.len();
            out.iter_mut().filter(|(at, _)| *at >= p.pos).for_each(|(at, _)| *at += count);
            out.extend(p.inserted.tokens().into_iter().enumerate().map(|(i, t)| (p.pos + i, t)));
        }
        (!out.is_empty()).then_some(out)
    }

    fn insert_token_raw(&mut self, pos: usize, token: Token) {
        let p = pos.min(self.tokens.len());
        if let Some(cap) = self.undo_capture.as_mut() {
            let joins = |last: &TokenPatch| last.removed.is_empty() && last.pos + last.inserted.len() == p;
            match cap.token_patches.last_mut().filter(|last| joins(last)) {
                Some(last) => last.inserted.push(token.clone()),
                None => cap.token_patches.push(TokenPatch {
                    pos: p,
                    removed: CopiedText::default(),
                    inserted: [token.clone()].into_iter().collect(),
                }),
            }
        }
        self.note_undo_marks(std::slice::from_ref(&token));
        self.notes_changed |= Self::numbers_notes(&token);
        self.formats_changed |= Self::touches_style_ends(&token);
        self.tokens.insert(p, token.clone());
        self.record_token_edit(p, p, 1);
        self.renumber_captions([&token]);
    }

    fn remove_token_raw(&mut self, pos: usize) -> Token {
        let removed = self.tokens.remove(pos);
        if let Some(cap) = self.undo_capture.as_mut() {
            cap.token_patches.push(TokenPatch {
                pos,
                removed: [removed.clone()].into_iter().collect(),
                inserted: CopiedText::default(),
            });
        }
        self.record_token_edit(pos, pos + 1, -1);
        self.notes_changed |= Self::numbers_notes(&removed);
        self.formats_changed |= Self::touches_style_ends(&removed);
        self.renumber_captions([&removed]);
        removed
    }

    pub(crate) fn splice_tokens_raw(
        &mut self,
        start: usize,
        end: usize,
        replacement: Vec<Token>,
    ) -> Vec<Token> {
        let boxes: Vec<Token> = replacement
            .iter()
            .filter(|t| matches!(t, Token::RawVariable(rv) if rv.group == 0xDF))
            .cloned()
            .collect();
        self.notes_changed |= replacement.iter().any(Self::numbers_notes);
        self.formats_changed |= replacement.iter().any(Self::touches_style_ends);
        let removed = self.splice_tokens_only(start, end, replacement);
        self.notes_changed |= removed.iter().any(Self::numbers_notes);
        self.formats_changed |= removed.iter().any(Self::touches_style_ends);
        self.renumber_captions(boxes.iter().chain(&removed));
        removed
    }

    /// `splice_tokens_raw` without the tokens that go: they are written into the undo history
    /// as text and codes, and never stand in a list of their own.
    fn replace_tokens_quietly(&mut self, lo: usize, hi: usize, replacement: Vec<Token>) {
        let boxes = replacement.iter().any(Self::has_caption)
            || self.tokens.iter_range(lo..hi).any(Self::has_caption);
        self.note_undo_marks(&replacement);
        self.notes_changed |= replacement.iter().any(Self::numbers_notes)
            || self.tokens.iter_range(lo..hi).any(Self::numbers_notes);
        self.formats_changed |= replacement.iter().any(Self::touches_style_ends)
            || self.tokens.iter_range(lo..hi).any(Self::touches_style_ends);
        if let Some(cap) = self.undo_capture.as_mut() {
            cap.token_patches.push(TokenPatch {
                pos: lo,
                removed: self.tokens.iter_range(lo..hi).cloned().collect(),
                inserted: replacement.iter().cloned().collect(),
            });
        }
        let count = replacement.len();
        self.tokens.discard_range(lo, hi);
        self.tokens.insert_iter(lo, replacement);
        self.record_token_edit(lo, hi, count as isize - (hi - lo) as isize);
        if boxes {
            self.renumber_all_captions();
        }
    }

    fn splice_tokens_only(
        &mut self,
        start: usize,
        end: usize,
        replacement: Vec<Token>,
    ) -> Vec<Token> {
        let len = self.tokens.len();
        let lo = start.min(end).min(len);
        let hi = start.max(end).min(len);
        let ins_len = replacement.len();
        let rem_len = hi - lo;
        if lo == hi && ins_len == 0 {
            return Vec::new();
        }
        self.note_undo_marks(&replacement);
        if let Some(cap) = self.undo_capture.as_mut() {
            let can_coalesce = rem_len == 0
                && cap
                    .token_patches
                    .last()
                    .is_some_and(|l| l.removed.is_empty() && l.pos + l.inserted.len() == lo);
            if can_coalesce {
                if let Some(last) = cap.token_patches.last_mut() {
                    last.inserted.extend(replacement.iter().cloned());
                }
                let removed = self.tokens.splice_range(lo, hi, replacement);
                self.record_token_edit(lo, hi, ins_len as isize - rem_len as isize);
                return removed;
            }
            // Text and codes for the history; the tokens themselves go into the document.
            let inserted = replacement.iter().cloned().collect();
            let removed = self.tokens.splice_range(lo, hi, replacement);
            cap.token_patches.push(TokenPatch {
                pos: lo,
                removed: removed.iter().cloned().collect(),
                inserted,
            });
            self.record_token_edit(lo, hi, ins_len as isize - rem_len as isize);
            removed
        } else {
            let removed = self.tokens.splice_range(lo, hi, replacement);
            self.record_token_edit(lo, hi, ins_len as isize - rem_len as isize);
            removed
        }
    }

    /// Revert a recorded `UndoEntry` in reverse patch order.
    pub fn apply_undo(&mut self, entry: &UndoEntry) {
        self.undo_capture = None;
        self.has_undo_marks = None;
        for patch in entry.token_patches.iter().rev() {
            let end = patch.pos + patch.inserted.len();
            self.tokens
                .replace_range(patch.pos, end, patch.removed.iter());
            let delta = patch.removed.len() as isize - patch.inserted.len() as isize;
            self.record_token_edit(patch.pos, end, delta);
        }
        let mut full_dirty = false;
        match &entry.prefix_delta {
            PrefixDelta::Unchanged => {}
            PrefixDelta::AppendedPackets { prev_len, .. } => {
                if let Some(prefix) = self.wpd_prefix.as_mut() {
                    prefix.packets.truncate(*prev_len);
                }
                full_dirty = true;
            }
            PrefixDelta::Replace { before, .. } => {
                self.wpd_prefix = before.as_deref().cloned();
                full_dirty = true;
            }
        }
        self.base_page = entry.page_before;
        self.refresh_page_settings();
        if full_dirty {
            self.record_full_doc_dirty();
        }
        self.cursor = entry.cursor_before.clamp(self.min_cursor(), self.tokens.len());
    }

    /// Re-apply a previously undone `UndoEntry` in forward patch order.
    pub fn apply_redo(&mut self, entry: &UndoEntry) {
        self.undo_capture = None;
        self.has_undo_marks = None;
        for patch in &entry.token_patches {
            let end = patch.pos + patch.removed.len();
            self.tokens
                .replace_range(patch.pos, end, patch.inserted.iter());
            let delta = patch.inserted.len() as isize - patch.removed.len() as isize;
            self.record_token_edit(patch.pos, end, delta);
        }
        let mut full_dirty = false;
        match &entry.prefix_delta {
            PrefixDelta::Unchanged => {}
            PrefixDelta::AppendedPackets { prev_len, added } => {
                if let Some(prefix) = self.wpd_prefix.as_mut() {
                    prefix.packets.truncate(*prev_len);
                    prefix.packets.extend(added.iter().cloned());
                }
                full_dirty = true;
            }
            PrefixDelta::Replace { after, .. } => {
                self.wpd_prefix = after.as_deref().cloned();
                full_dirty = true;
            }
        }
        self.base_page = entry.page_after;
        self.refresh_page_settings();
        if full_dirty {
            self.record_full_doc_dirty();
        }
        self.cursor = entry.cursor_after.clamp(self.min_cursor(), self.tokens.len());
    }

    /// Current insertion point index in `tokens()` (`min_cursor()..=tokens().len()`).
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Current page geometry in WPU.
    pub fn page(&self) -> &PageGeometry {
        &self.page
    }

    /// Replace the page settings used where no code before the text sets them.
    pub fn set_page_geometry(&mut self, page: PageGeometry) {
        if self.base_page != page {
            self.base_page = page;
            self.refresh_page_settings();
        }
    }

    /// Number of leading tokens belonging to an `[Open Style: InitialStyle]` pair.
    pub fn open_style_prefix_len(&self) -> usize {
        let Some(Token::RawVariable(first)) = self.tokens.first() else {
            return 0;
        };
        if !first.is_open_style_on() {
            return 0;
        }
        let mut depth = 0usize;
        for (idx, tok) in self.tokens.iter().enumerate() {
            if let Token::RawVariable(v) = tok {
                if v.is_open_style_on() {
                    depth += 1;
                } else if v.is_open_style_off() {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return idx + 1;
                    }
                }
            }
        }
        1
    }

    /// Minimum legal cursor position (immediately after any leading Open Style code).
    pub fn min_cursor(&self) -> usize {
        self.open_style_prefix_len()
    }

    /// Clamp and set the cursor position within `min_cursor()..=tokens.len()`.
    pub fn set_cursor(&mut self, pos: usize) -> usize {
        let old = self.cursor;
        self.cursor = pos.clamp(self.min_cursor(), self.tokens.len());
        if self.cursor != old {
            self.typed_last = None;
        }
        self.cursor
    }

    /// Insert a single token at the cursor and advance the cursor by 1.
    pub fn insert_token(&mut self, token: Token) {
        self.leave_expansion();
        let min = self.min_cursor();
        if self.cursor < min {
            self.cursor = min;
        }
        let pos = self.place_in_aligned_text(&token);
        let settles = self.disturbs_aligned_text(pos, &token);
        let strays = settles && self.mark_belongs_to_code(pos);
        self.note_alignment(pos, &token);
        self.insert_token_raw(pos, token);
        self.cursor = pos + 1;
        self.settle_paragraph_style(pos..pos + 1);
        if settles {
            self.settle_aligned_text(pos, self.cursor.max(pos + 1), strays);
        }
        self.settle_note_numbers();
    }

    /// The justification in force at `pos`, as the value of the last `[Just]` code in front of
    /// it: 0 left, 1 full, 2 centre, 3 right, 4 all. `None` without such a code.
    pub fn justification_code_at(&self, pos: usize) -> Option<u8> {
        let min = self.min_cursor();
        (min..pos.min(self.tokens.len())).rev().find_map(|i| match &self.tokens[i] {
            Token::RawVariable(v) => v.justification_code(),
            _ => None,
        })
    }

    /// Insert a character (mapping `'\n'` to `HardReturn` and `'\t'` to `Tab`).
    pub fn insert_char(&mut self, ch: char) {
        let token = match ch {
            '\n' => Token::HardReturn,
            '\t' => Token::Tab,
            '\u{A0}' => Token::HardSpace,
            other => Token::Char(other),
        };
        self.insert_token(token);
        self.note_typing();
    }

    /// Insert all characters of a string at the current cursor position in one batched edit.
    pub fn insert_str(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.leave_expansion();
        let mut chars = text.chars();
        let first = chars.next().unwrap();
        if let Some(second) = chars.next() {
            let min = self.min_cursor();
            if self.cursor < min {
                self.cursor = min;
            }
            let map_ch = |ch: char| match ch {
                '\n' => Token::HardReturn,
                '\t' => Token::Tab,
                '\u{A0}' => Token::HardSpace,
                other => Token::Char(other),
            };
            let mut batch = Vec::with_capacity(text.len());
            batch.push(map_ch(first));
            batch.push(map_ch(second));
            for ch in chars {
                batch.push(map_ch(ch));
            }
            let count = batch.len();
            let pos = self.place_in_aligned_text(&batch[0]);
            let strays = self.settles_after(pos, &batch);
            self.splice_tokens_raw(pos, pos, batch);
            self.cursor = pos + count;
            self.settle_paragraph_style(pos..pos + count);
            if let Some(strays) = strays {
                self.settle_aligned_text(pos, self.cursor.max(pos + count), strays);
            }
            self.note_typing();
        } else {
            self.insert_char(first);
        }
    }

    /// Delete the token immediately before the cursor, if allowed.
    ///
    /// Text WP keeps for its own undo is invisible and is stepped over: deleting one of its
    /// `0xF1` markers would hide everything up to the next one.
    ///
    /// Codes that make up a table are stepped over too and never deleted, as in WP 8.1.
    ///
    /// Deleting one half of a paired `AttrOn`/`AttrOff` token also deletes its matching partner,
    /// and so does deleting one of the two codes of a merge command.
    pub fn delete_backward(&mut self) -> Option<Token> {
        let strays = self.settles_after_key(self.cursor.saturating_sub(1));
        let removed = self.delete_backward_unsettled();
        if removed.as_ref().is_some_and(Token::is_paragraph_end) {
            self.unstyle_joined_paragraph();
            self.hold_return_here();
        }
        if let Some(strays) = strays {
            self.settle_aligned_text(self.cursor, self.cursor, strays);
        }
        self.settle_note_numbers();
        removed
    }

    /// After two paragraphs were joined at the cursor: the second one loses its paragraph
    /// style, begin and end codes, and the first keeps its own. Seen in live WP 8.1 for
    /// Delete at the end of a Heading 1 in front of a Heading 2, for Backspace at the start of
    /// the second, and for plain text in front of a heading (docs/re/18).
    fn unstyle_joined_paragraph(&mut self) {
        self.unstyle_joined_paragraph_at(self.cursor, true);
    }

    /// The same for the paragraph that holds token position `at`, after any edit that can
    /// bring two paragraphs together. The cursor stays at its text. After a block was deleted
    /// WP leaves the begin codes of a style behind plain text where the block began
    /// (docs/re/21), so there only a second style goes (`after_text` false).
    fn unstyle_joined_paragraph_at(&mut self, at: usize, after_text: bool) {
        let is_begin = |t: &Token| {
            matches!(t, Token::RawVariable(v) if matches!(v.style_marker(), Some((StyleMarkerKind::ParaBeginOn1, _))))
        };
        loop {
            let min = self.min_cursor();
            let len = self.tokens.len();
            let at = at.clamp(min, len);
            // The paragraph around the place. A Hard Return inside the end codes of a style
            // belongs to the paragraph in front of it.
            let start = (min..at).rev().find(|&i| self.tokens[i].is_paragraph_end()).map_or(min, |i| i + 1);
            let end = (at..len).find(|&i| self.tokens[i].is_paragraph_end()).unwrap_or(len);
            let mut content = false;
            let mut second = None;
            let mut hidden = self.undo_depth_at(start);
            for i in start..end {
                let tok = &self.tokens[i];
                match Self::undo_mark(tok) {
                    Some(0) => hidden += 1,
                    Some(1) => hidden = hidden.saturating_sub(1),
                    _ => {}
                }
                if hidden > 0 {
                    continue;
                }
                if is_begin(tok) {
                    if content {
                        second = Some(i);
                        break;
                    }
                    content = true;
                } else if after_text && matches!(tok, Token::Char(_) | Token::ExtendedChar { .. } | Token::HardSpace) {
                    content = true;
                }
            }
            let Some(second) = second else {
                return;
            };
            let Some(begin_end) = self.expansion_end(second) else {
                return;
            };
            let pid = match &self.tokens[second] {
                Token::RawVariable(v) => v.style_marker().and_then(|m| m.1),
                _ => None,
            };
            let is_end = |t: &Token| {
                matches!(t, Token::RawVariable(v)
                    if matches!(v.style_marker(), Some((StyleMarkerKind::ParaEndOn, p)) if p == pid))
            };
            let end_codes = (begin_end..len)
                .take_while(|&i| !is_begin(&self.tokens[i]))
                .find(|&i| is_end(&self.tokens[i]))
                .and_then(|i| Some(i..self.para_style_codes_end(i)?));
            // The end codes first: they stand behind the begin codes.
            for gone in end_codes.into_iter().chain([second..begin_end]) {
                // A Hard Return held by the end codes stays; so do halves of WP's undo marks.
                let mut kept = self.unpaired_undo_marks(gone.start, gone.end);
                kept.extend(self.return_in(gone.clone()));
                let shrink = gone.len() - kept.len().min(gone.len());
                self.splice_tokens_raw(gone.start, gone.end, kept);
                if self.cursor >= gone.end {
                    self.cursor -= shrink;
                } else if self.cursor > gone.start {
                    self.cursor = gone.start;
                }
            }
            // Without the style, pairs that switched its attributes off have nothing to do.
            let len = self.tokens.len();
            let end = (second..len).find(|&i| self.tokens[i].is_paragraph_end()).unwrap_or(len);
            self.drop_orphan_attribute_codes(second, end);
        }
    }

    fn delete_backward_unsettled(&mut self) -> Option<Token> {
        let min = self.min_cursor();
        let mut pos = self.skip_undo_text_backward(self.cursor);
        // Backspace passes over the marks WP keeps for itself, such as the end of centred text.
        while pos > min && self.tokens.get(pos - 1).is_some_and(Token::is_unseen_mark) {
            pos = self.skip_undo_text_backward(pos - 1);
        }
        if pos <= min {
            return None;
        }
        self.cursor = pos;
        if let Some(run) = self.due_delay_run_ending_at(pos - 1).filter(|run| run.start >= min) {
            self.cursor = run.start;
            return self.splice_tokens_raw(run.start, run.end, Vec::new()).into_iter().next();
        }
        if let Some(before) = self.step_over_table_code_backward(pos) {
            self.cursor = before;
            return None;
        }
        if let Some(removed) = self.delete_return_in_style_codes(true) {
            return removed;
        }
        if let Some(codes) = self.style_end_at(self.cursor - 1) {
            self.cursor = codes.start;
            return self.delete_backward_unsettled();
        }
        if let Some(codes) = self.columns_end_at(self.cursor - 1) {
            if codes.end > self.cursor {
                self.cursor = codes.start;
                return self.delete_backward_unsettled();
            }
            self.cursor = codes.start;
            return self.splice_tokens_raw(codes.start, codes.end, Vec::new()).pop();
        }
        if let Some(removed) = self.delete_char_style_at(self.cursor - 1) {
            return Some(removed);
        }
        self.free_tabs_of_list_mark();
        if let Some(removed) = self.delete_expansion_at(self.cursor - 1) {
            return Some(removed);
        }
        if let Some(removed) = self.delete_merge_command_at(self.cursor - 1) {
            return Some(removed);
        }
        if let Some(removed) = self.delete_mark_at(self.cursor - 1) {
            return Some(removed);
        }
        self.cursor -= 1;
        let removed = self.remove_token_raw(self.cursor);
        self.remove_matching_attr_partner(self.cursor, &removed);
        Some(removed)
    }

    /// Delete the token immediately at the cursor, if any, stepping over WP's undo text. Codes that
    /// make up a table are not deleted.
    ///
    /// Deleting one half of a paired `AttrOn`/`AttrOff` token also deletes its matching partner,
    /// and so does deleting one of the two codes of a merge command.
    pub fn delete_forward(&mut self) -> Option<Token> {
        let strays = self.settles_after_key(self.cursor);
        let removed = self.delete_forward_unsettled();
        if removed.as_ref().is_some_and(Token::is_paragraph_end) {
            self.unstyle_joined_paragraph();
            self.hold_return_here();
        }
        if let Some(strays) = strays {
            self.settle_aligned_text(self.cursor, self.cursor, strays);
        }
        self.settle_note_numbers();
        removed
    }

    fn delete_forward_unsettled(&mut self) -> Option<Token> {
        let mut pos = self.skip_undo_text_forward(self.cursor);
        // The invisible end of centred text is no stop: what follows it is deleted, and with the
        // line end gone the text does not end there any more.
        let is_end_mark = |t: Option<&Token>| t == Some(&Token::RawSingleByte(crate::refs::END_OF_ALIGNED_TEXT));
        let mut after = pos;
        while self.tokens.get(after).is_some_and(Token::is_unseen_mark) {
            after = self.skip_undo_text_forward(after + 1);
        }
        if after >= self.tokens.len() {
            return None;
        }
        // The other marks stay where they are: WP drops them itself when it formats the text.
        loop {
            if is_end_mark(self.tokens.get(pos)) {
                self.remove_token_raw(pos);
                pos = self.skip_undo_text_forward(pos);
            } else if self.tokens.get(pos).is_some_and(Token::is_unseen_mark) {
                pos = self.skip_undo_text_forward(pos + 1);
            } else {
                break;
            }
        }
        self.cursor = self.skip_table_codes_forward(pos)?;
        if self.cursor >= self.tokens.len() {
            return None;
        }
        if let Some(run) = self.due_delay_run_at(self.cursor) {
            return self.splice_tokens_raw(run.start, run.end, Vec::new()).into_iter().next();
        }
        if let Some(removed) = self.delete_return_in_style_codes(false) {
            return removed;
        }
        if let Some(codes) = self.paragraph_style_end_at(self.cursor) {
            self.cursor = codes.end;
            let removed = self.delete_forward_unsettled();
            // A paragraph joined to a styled one loses its own style.
            if removed.as_ref().is_some_and(Token::is_paragraph_end) {
                let begins_style = matches!(self.tokens.get(self.cursor), Some(Token::RawVariable(v))
                    if matches!(v.style_marker(), Some((StyleMarkerKind::ParaBeginOn1, _))));
                if begins_style {
                    self.delete_expansion_at(self.cursor);
                }
            }
            return removed;
        }
        if let Some(codes) = self.char_style_end_at(self.cursor) {
            self.cursor = codes.end;
            return self.delete_forward_unsettled();
        }
        if let Some(codes) = self.columns_end_at(self.cursor) {
            self.cursor = codes.start;
            return self.splice_tokens_raw(codes.start, codes.end, Vec::new()).pop();
        }
        if let Some(removed) = self.delete_char_style_at(self.cursor) {
            return Some(removed);
        }
        if let Some(removed) = self.delete_expansion_at(self.cursor) {
            return Some(removed);
        }
        if let Some(removed) = self.delete_merge_command_at(self.cursor) {
            return Some(removed);
        }
        if let Some(removed) = self.delete_mark_at(self.cursor) {
            return Some(removed);
        }
        let removed = self.remove_token_raw(self.cursor);
        self.remove_matching_attr_partner(self.cursor, &removed);
        Some(removed)
    }

    /// Second byte of a `0xF1` undo marker: `0`/`1` start and end text WP deleted (hidden),
    /// `2`/`3` start and end text it inserted (shown).
    fn undo_mark(token: &Token) -> Option<u8> {
        match token {
            Token::RawFixed { code: 0xF1, payload } => payload.first().copied(),
            _ => None,
        }
    }

    fn note_undo_marks(&mut self, inserted: &[Token]) {
        if inserted.iter().any(|t| Self::undo_mark(t).is_some()) {
            self.has_undo_marks = Some(true);
        }
    }

    fn has_undo_marks(&mut self) -> bool {
        let tokens = &self.tokens;
        *self
            .has_undo_marks
            .get_or_insert_with(|| tokens.iter().any(|t| Self::undo_mark(t).is_some()))
    }

    /// Nesting depth of hidden undo text before token `pos`, counted as the layout counts it.
    fn undo_depth_at(&self, pos: usize) -> usize {
        self.tokens.iter_range(0..pos).fold(0usize, |d, t| match Self::undo_mark(t) {
            Some(0) => d + 1,
            Some(1) => d.saturating_sub(1),
            _ => d,
        })
    }

    /// Nearest position at or before `pos` whose previous token is visible text or a code.
    fn skip_undo_text_backward(&mut self, mut pos: usize) -> usize {
        if !self.has_undo_marks() {
            return pos;
        }
        let min = self.min_cursor();
        let mut depth = self.undo_depth_at(pos);
        while pos > min {
            match Self::undo_mark(&self.tokens[pos - 1]) {
                Some(0) => depth = depth.saturating_sub(1),
                Some(1) => depth += 1,
                Some(_) => {}
                None if depth == 0 => break,
                None => {}
            }
            pos -= 1;
        }
        pos
    }

    /// Nearest position at or after `pos` that holds visible text or a code.
    fn skip_undo_text_forward(&mut self, mut pos: usize) -> usize {
        if !self.has_undo_marks() {
            return pos;
        }
        let mut depth = self.undo_depth_at(pos);
        while let Some(tok) = self.tokens.get(pos) {
            match Self::undo_mark(tok) {
                Some(0) => depth += 1,
                Some(1) => depth = depth.saturating_sub(1),
                Some(_) => {}
                None if depth == 0 => break,
                None => {}
            }
            pos += 1;
        }
        pos
    }

    /// Move the cursor out of hidden undo text, where typed text would not show.
    fn leave_undo_text(&mut self) {
        if self.has_undo_marks() && self.undo_depth_at(self.cursor) > 0 {
            let mut depth = self.undo_depth_at(self.cursor);
            let end = (self.cursor..self.tokens.len()).find(|&i| {
                match Self::undo_mark(&self.tokens[i]) {
                    Some(0) => depth += 1,
                    Some(1) => depth -= 1,
                    _ => {}
                }
                depth == 0
            });
            if let Some(end) = end {
                self.cursor = end + 1;
            }
        }
    }

    /// Which tokens of `[lo, hi)` must survive a deletion so that every remaining undo marker
    /// keeps its partner: markers paired with one outside, and hidden text that starts or ends
    /// outside.
    fn undo_text_to_keep(&mut self, lo: usize, hi: usize) -> Vec<bool> {
        let mut keep = vec![false; hi - lo];
        if !self.has_undo_marks() {
            return keep;
        }
        let mut open_hidden: Vec<usize> = Vec::new();
        let mut open_shown: Vec<usize> = Vec::new();
        let mut outer = self.undo_depth_at(lo);
        for i in lo..hi {
            let mark = Self::undo_mark(&self.tokens[i]);
            keep[i - lo] = outer > 0;
            match mark {
                Some(0) => open_hidden.push(i),
                Some(1) if open_hidden.pop().is_none() => outer = outer.saturating_sub(1),
                Some(2) => open_shown.push(i),
                Some(3) if open_shown.pop().is_none() => keep[i - lo] = true,
                _ => {}
            }
        }
        for i in open_shown {
            keep[i - lo] = true;
        }
        if let Some(&first) = open_hidden.first() {
            keep[first - lo..].fill(true);
        }
        keep
    }

    /// Tokens of `[lo, hi)` that `undo_text_to_keep` selects.
    fn unpaired_undo_marks(&mut self, lo: usize, hi: usize) -> Vec<Token> {
        let keep = self.undo_text_to_keep(lo, hi);
        self.tokens
            .iter_range(lo..hi)
            .zip(keep)
            .filter(|(_, k)| *k)
            .map(|(t, _)| t.clone())
            .collect()
    }

    /// If token `pos` belongs to a paragraph number, counter display, note reference, date or the
    /// expansion that starts a paragraph style, delete that whole unit as WP 8.1 does and
    /// return the token that was at `pos`. A half-deleted unit makes WP 8.1 hang.
    fn delete_expansion_at(&mut self, pos: usize) -> Option<Token> {
        let unit = self.expansion_containing(pos)?;
        let removed = self.tokens.get(pos).cloned();
        let para_style = match self.tokens.get(unit.start) {
            Some(Token::RawVariable(v)) => match v.style_marker() {
                Some((StyleMarkerKind::ParaBeginOn1, pid)) => pid,
                _ => None,
            },
            _ => None,
        };
        if let Some(pid) = para_style {
            // The end codes of the same paragraph style go with it.
            let is_end = |t: &Token| {
                matches!(t, Token::RawVariable(v)
                    if v.style_marker() == Some((StyleMarkerKind::ParaEndOn, Some(pid))))
            };
            let is_start = |t: &Token| {
                matches!(t, Token::RawVariable(v)
                    if matches!(v.style_marker(), Some((StyleMarkerKind::ParaBeginOn1, _))))
            };
            let end = (unit.end..self.tokens.len())
                .take_while(|&i| !is_start(&self.tokens[i]))
                .find(|&i| is_end(&self.tokens[i]))
                .and_then(|i| Some(i..self.para_style_codes_end(i)?));
            if let Some(end) = end {
                // The Hard Return in them stays.
                let mut kept = self.unpaired_undo_marks(end.start, end.end);
                kept.extend(self.return_in(end.clone()));
                self.splice_tokens_raw(end.start, end.end, kept);
            }
        }
        let mut start = unit.start;
        if let Some(other) = self.other_link_end(&unit) {
            let kept = self.unpaired_undo_marks(other.start, other.end);
            if other.start < start {
                start -= other.len() - kept.len();
            }
            self.splice_tokens_raw(other.start, other.end, kept);
        }
        let end = start + unit.len();
        let kept = self.unpaired_undo_marks(start, end);
        self.splice_tokens_raw(start, end, kept);
        self.cursor = start;
        if para_style.is_some() {
            // Without the style, pairs that switched its attributes off have nothing to do.
            let len = self.tokens.len();
            let end = (start..len).find(|&i| self.tokens[i].is_paragraph_end()).unwrap_or(len);
            self.drop_orphan_attribute_codes(start, end);
            self.cursor = start;
        }
        removed
    }

    /// The paragraph end among the style codes `codes`.
    fn return_in(&self, codes: std::ops::Range<usize>) -> Option<Token> {
        self.tokens.iter_range(codes).find(|t| t.is_paragraph_end()).cloned()
    }

    /// The codes at the other end of the hypertext link of which `unit` is one end.
    fn other_link_end(&self, unit: &std::ops::Range<usize>) -> Option<std::ops::Range<usize>> {
        let code = |i: usize| match self.tokens.get(i) {
            Some(Token::RawVariable(v)) if v.group == 0xD4 => Some(v.subgroup),
            _ => None,
        };
        let is_end = |&i: &usize| matches!(code(i), Some(0x34 | 0x36));
        let other = match code(unit.start)? {
            0x34 => (unit.end..self.tokens.len()).find(is_end).filter(|&i| code(i) == Some(0x36))?,
            0x36 => (0..unit.start).rev().find(is_end).filter(|&i| code(i) == Some(0x34))?,
            _ => return None,
        };
        Some(other..self.expansion_end(other)?)
    }

    /// Outermost unit (see `delete_expansion_at`) that contains token `pos`.
    fn expansion_containing(&self, pos: usize) -> Option<std::ops::Range<usize>> {
        // Units are a few dozen tokens long; the limit keeps typing in long paragraphs fast.
        const MAX_UNIT: usize = 256;
        let limit = self.min_cursor().max(pos.saturating_sub(MAX_UNIT));
        (limit..=pos)
            .rev()
            .take_while(|&i| {
                let in_style = || matches!(i.checked_sub(1).map(|k| &self.tokens[k]),
                    Some(Token::RawVariable(v)) if (v.group, v.subgroup) == (0xDD, 0x04));
                i == pos || !self.tokens.get(i).is_some_and(Token::is_line_break) || in_style()
            })
            .filter(|&i| matches!(self.tokens.get(i), Some(Token::RawVariable(_))))
            .filter_map(|i| Some(i..self.expansion_end(i)?))
            .filter(|unit| unit.end > pos)
            .last()
    }

    /// Move the cursor from behind the end codes of a paragraph style to the end of its text.
    pub fn enter_paragraph_style(&mut self) {
        let before = self.cursor.checked_sub(1);
        if let Some(codes) = before.and_then(|pos| self.paragraph_style_end_at(pos)) {
            if !codes.clone().any(|i| self.tokens[i].is_paragraph_end()) {
                self.cursor = codes.start;
            }
        }
    }

    fn style_end_at(&self, pos: usize) -> Option<std::ops::Range<usize>> {
        self.paragraph_style_end_at(pos).or_else(|| self.char_style_end_at(pos))
    }

    /// The end codes of a paragraph style at token `pos`. WP 8.1 steps over them: without them the
    /// style would run on through the document.
    fn paragraph_style_end_at(&self, pos: usize) -> Option<std::ops::Range<usize>> {
        self.expansion_containing(pos).filter(|unit| {
            matches!(&self.tokens[unit.start], Token::RawVariable(v)
                if matches!(v.style_marker(), Some((StyleMarkerKind::ParaEndOn, _))))
        })
    }

    /// Extend the clamped range `[lo, hi)` so that it covers units (see `delete_expansion_at`)
    /// completely: in WP 8.1 each of them is one code that a block cannot split.
    fn cover_whole_units(&self, lo: usize, hi: usize) -> (usize, usize) {
        if lo == hi {
            return (lo, hi);
        }
        let mut start = self.expansion_containing(lo).map_or(lo, |unit| unit.start);
        let mut end = match self.expansion_containing(hi) {
            Some(unit) if unit.start < hi => unit.end,
            _ => hi,
        };
        if let Some(codes) = self.columns_end_at(start).filter(|codes| codes.start < start) {
            start = if end >= codes.end { codes.start } else { end };
        }
        if let Some(codes) = self.columns_end_at(end).filter(|codes| (start..end).contains(&codes.start)) {
            end = codes.start;
        }
        (start, end)
    }

    /// Move the cursor out of the inside of a unit: WP 8.1 regenerates the contents and would
    /// drop whatever is typed there.
    fn leave_expansion(&mut self) {
        self.leave_undo_text();
        if let Some(unit) = self.expansion_containing(self.cursor) {
            if unit.start < self.cursor {
                self.cursor = unit.end;
            }
        }
        self.cursor = self.leave_style_codes(self.cursor);
        self.cursor = self.leave_table_definition(self.cursor);
        self.cursor = self.leave_columns_end(self.cursor);
    }

    /// End (exclusive) of the unit whose first code is token `start`; see `delete_expansion_at`.
    fn expansion_end(&self, start: usize) -> Option<usize> {
        let code = |i: usize| match self.tokens.get(i) {
            Some(Token::RawVariable(v)) => v.expansion_pair(),
            _ => None,
        };
        let close = |start: usize| {
            let (group, on, is_on) = code(start)?;
            if !is_on {
                return None;
            }
            (start + 1..self.tokens.len())
                // The first part of some styles is a blank line.
                .take_while(|&i| !self.tokens[i].is_line_break() || code(i - 1) == Some((0xDD, 4, true)))
                .find(|&i| code(i) == Some((group, on, false)))
                .map(|i| i + 1)
        };
        if let Some(end) = crate::dates::date_code_end(&self.tokens, start) {
            return Some(end + 1);
        }
        match code(start)? {
            (0xDD, 0x04, true) => {
                let end = close(start)?;
                match code(end) {
                    Some((0xDD, 0x06, true)) => close(end),
                    _ => Some(end),
                }
            }
            // `06` begins a unit of its own where tabs stand between the two pairs of start codes.
            (0xD4 | 0xD5 | 0xD7 | 0xDA, ..) | (0xDD, 0x06 | 0x08 | 0x0A, true) => close(start),
            _ => None,
        }
    }

    /// The partner of an attribute code that was just removed at `removed_idx`: for an On code
    /// the Off code that ended it (`forward`), for an Off code the On code that started it.
    ///
    /// The codes a style brings with it and the text WP keeps for its undo are never partners:
    /// they belong to the style or are not part of the document. The search stays inside the
    /// paragraph or character style that holds the removed code, because the end of a style ends
    /// its attributes. With `reversed` it looks for the other half of an Off/On pair instead, the
    /// form that switches an attribute off for some words inside a longer run.
    fn attr_partner(
        &self,
        removed_idx: usize,
        attr: Attribute,
        forward: bool,
        reversed: bool,
        in_style: bool,
    ) -> Result<usize, bool> {
        use StyleMarkerKind as K;
        let min = self.min_cursor();
        let len = self.tokens.len();
        let wanted_on = forward == reversed;
        let (mut depth, mut hidden, mut in_codes, mut styles) = (0usize, 0usize, false, 0usize);
        let mut step = |i: usize| -> Option<bool> {
            let tok = &self.tokens[i];
            match Self::undo_mark(tok) {
                Some(m @ (0 | 1)) => {
                    // Seen backward, the end marker comes first.
                    if (m == 0) == forward { hidden += 1 } else { hidden = hidden.saturating_sub(1) }
                    return Some(false);
                }
                _ if hidden > 0 => return Some(false),
                _ => {}
            }
            if let Token::RawVariable(v) = tok {
                if let Some((kind, _)) = v.style_marker() {
                    let opens = matches!(kind, K::ParaBeginOn1 | K::ParaBeginOn2 | K::ParaEndOn
                        | K::CharBeginOn | K::CharEndOn | K::OpenOn);
                    in_codes = opens == forward;
                    let (begin, end) = (
                        matches!(kind, K::ParaBeginOn1 | K::CharBeginOn),
                        matches!(kind, K::ParaEndOn | K::CharEndOn),
                    );
                    let (enters, leaves) = if forward { (begin, end) } else { (end, begin) };
                    if enters {
                        styles += 1;
                    } else if leaves {
                        if styles == 0 && in_style {
                            return None;
                        }
                        styles = styles.saturating_sub(1);
                    }
                    return Some(false);
                }
            }
            if in_codes {
                return Some(false);
            }
            let (is_on, same) = match tok {
                Token::AttrOn(a) => (true, *a == attr),
                Token::AttrOff(a) => (false, *a == attr),
                _ => return Some(false),
            };
            if !same {
                return Some(false);
            }
            if reversed {
                // Only the nearest code can be the other half.
                return (is_on == wanted_on).then_some(true);
            }
            if is_on == wanted_on {
                if depth == 0 {
                    return Some(true);
                }
                depth -= 1;
            } else {
                depth += 1;
            }
            Some(false)
        };
        let mut visit = |i: usize| match step(i) {
            Some(true) => Some(Ok(i)),
            Some(false) => None,
            None => Some(Err(true)),
        };
        let found = if forward {
            (removed_idx..len).find_map(&mut visit)
        } else {
            (min..removed_idx).rev().find_map(&mut visit)
        };
        found.unwrap_or(Err(false))
    }

    fn remove_matching_attr_partner(&mut self, removed_idx: usize, removed: &Token) {
        let (attr, is_on) = match removed {
            Token::AttrOn(attr) => (*attr, true),
            Token::AttrOff(attr) => (*attr, false),
            _ => return,
        };
        // An On code ends at the next Off code behind it, an Off code belongs to the On code
        // before it. Where a style has switched the attribute on, the pair is Off then On.
        let target = match self.attr_partner(removed_idx, attr, is_on, false, true) {
            Ok(i) => Some(i),
            Err(true) => self
                .attr_partner(removed_idx, attr, !is_on, true, true)
                // A pair may also start in front of a styled paragraph and end inside it.
                .or_else(|_| self.attr_partner(removed_idx, attr, is_on, false, false))
                .ok(),
            Err(false) => None,
        };
        if let Some(i) = target {
            self.remove_token_raw(i);
            if self.cursor > i {
                self.cursor -= 1;
            }
        }
        self.cursor = self.cursor.clamp(self.min_cursor(), self.tokens.len());
    }

    /// The place at or behind `pos` whose next token is seen: not a mark, and no text WP keeps for its Undo.
    fn seen_forward(&mut self, mut pos: usize) -> usize {
        loop {
            let from = pos;
            pos = self.skip_undo_text_forward(pos);
            while self.tokens.get(pos).is_some_and(Token::is_unseen_mark) {
                pos += 1;
            }
            if pos == from {
                return pos;
            }
        }
    }

    /// The place at or in front of `pos` whose last token is seen.
    fn seen_backward(&mut self, mut pos: usize) -> usize {
        let min = self.min_cursor();
        loop {
            let from = pos;
            pos = self.skip_undo_text_backward(pos);
            while pos > min && self.tokens[pos - 1].is_unseen_mark() {
                pos -= 1;
            }
            if pos == from {
                return pos;
            }
        }
    }

    /// A code that can stand within a word.
    fn is_code_in_word(tok: &Token) -> bool {
        match &*tok.typed() {
            Token::AttrOn(_) | Token::AttrOff(_) => true,
            Token::RawVariable(v) => matches!(v.group, 0xD4 | 0xDD),
            _ => false,
        }
    }

    /// Move the cursor one place left (never crossing before `min_cursor()`). The marks WP keeps
    /// for itself are no places, and a run of due delayed codes is one.
    pub fn move_cursor_left(&mut self) -> bool {
        self.typed_last = None;
        let min = self.min_cursor();
        if self.cursor <= min {
            self.cursor = min;
            return false;
        }
        let mut pos = self.seen_backward(self.cursor);
        if pos > min {
            pos = self.due_delay_run_ending_at(pos - 1).map_or(pos - 1, |run| run.start.max(min));
            pos = self.shown_number_around(pos).map_or(pos, |unit| unit.start.max(min));
        }
        let moved = pos != self.cursor;
        self.cursor = pos;
        moved
    }

    /// Move the cursor one place right, returning whether it moved.
    pub fn move_cursor_right(&mut self) -> bool {
        self.typed_last = None;
        let len = self.tokens.len();
        if self.cursor >= len {
            return false;
        }
        // The cursor can stand in front of a mark, behind text typed at the end of centred
        // text; that is the same place as behind the mark.
        let from = self.seen_forward(self.cursor);
        if from >= len {
            self.cursor = len;
            return false;
        }
        let mut pos = self.due_delay_run_at(from).map_or(from + 1, |run| run.end);
        pos = self.shown_number_around(pos).map_or(pos, |unit| unit.end);
        while pos < len && self.tokens[pos].is_unseen_mark() {
            pos += 1;
        }
        self.cursor = pos;
        true
    }

    /// The note reference, date or number that `pos` lies inside of: one place for the cursor.
    fn shown_number_around(&self, pos: usize) -> Option<std::ops::Range<usize>> {
        let unit = self.expansion_containing(pos).filter(|unit| unit.start < pos)?;
        matches!(self.tokens.get(unit.start), Some(Token::RawVariable(v)) if matches!(v.group, 0xD4 | 0xD5 | 0xD7 | 0xDA)).then_some(unit)
    }

    /// The run of delayed codes that have come due (`D1 16` .. `D1 17`) which begins at `pos`.
    fn due_delay_run_at(&self, pos: usize) -> Option<std::ops::Range<usize>> {
        if self.tokens.get(pos)?.due_delay_codes() != Some(true) {
            return None;
        }
        // The run holds page codes only; a line end means its end code is lost.
        let end = (pos + 1..self.tokens.len())
            .take_while(|&i| !self.tokens[i].is_line_break() && self.tokens[i].due_delay_codes() != Some(true))
            .find(|&i| self.tokens[i].due_delay_codes() == Some(false))?;
        Some(pos..end + 1)
    }

    /// The same run, found from its end code at `pos`.
    fn due_delay_run_ending_at(&self, pos: usize) -> Option<std::ops::Range<usize>> {
        if self.tokens.get(pos)?.due_delay_codes() != Some(false) {
            return None;
        }
        let min = self.min_cursor();
        let start = (min..pos)
            .rev()
            .take_while(|&i| !self.tokens[i].is_line_break() && self.tokens[i].due_delay_codes() != Some(false))
            .find(|&i| self.tokens[i].due_delay_codes() == Some(true))?;
        Some(start..pos + 1)
    }

    /// Move the cursor to the beginning of the editable document (`min_cursor()`).
    pub fn move_cursor_doc_start(&mut self) {
        self.typed_last = None;
        self.cursor = self.min_cursor();
    }

    /// Move the cursor to the end of the document (`tokens.len()`).
    pub fn move_cursor_doc_end(&mut self) {
        self.typed_last = None;
        self.cursor = self.tokens.len();
    }

    fn line_bounds(&self, pos: usize) -> (usize, usize) {
        let min = self.min_cursor();
        let clamped = pos.clamp(min, self.tokens.len());
        let mut start = clamped;
        while start > min && !self.tokens[start - 1].is_line_break() {
            start -= 1;
        }
        let mut end = clamped;
        while end < self.tokens.len() && !self.tokens[end].is_line_break() {
            end += 1;
        }
        (start, end)
    }

    /// Move the cursor to the start of the current line (clamped at `min_cursor()`).
    pub fn move_cursor_line_start(&mut self) {
        self.typed_last = None;
        let (start, _) = self.line_bounds(self.cursor);
        self.cursor = start;
    }

    /// Move the cursor to the end of the current line (just before any line break token).
    pub fn move_cursor_line_end(&mut self) {
        self.typed_last = None;
        let (_, end) = self.line_bounds(self.cursor);
        self.cursor = end;
    }

    fn is_word_token(tok: &Token) -> bool {
        tok.to_plain_text()
            .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
    }

    /// Move the cursor left to the start of the previous word.
    pub fn move_cursor_word_left(&mut self) -> bool {
        self.typed_last = None;
        let min = self.min_cursor();
        let old = self.cursor;
        if self.cursor <= min {
            self.cursor = min;
            return false;
        }
        let mut pos = self.seen_backward(self.cursor);
        while pos > min && !Self::is_word_token(&self.tokens[pos - 1]) {
            pos = self.seen_backward(pos - 1);
        }
        let mut word = pos;
        while pos > min && (Self::is_word_token(&self.tokens[pos - 1]) || Self::is_code_in_word(&self.tokens[pos - 1])) {
            pos -= 1;
            if Self::is_word_token(&self.tokens[pos]) {
                word = pos;
            }
            pos = self.seen_backward(pos);
        }
        self.cursor = word;
        self.cursor != old
    }

    /// Move the cursor right to the start of the next word.
    pub fn move_cursor_word_right(&mut self) -> bool {
        self.typed_last = None;
        let len = self.tokens.len();
        let old = self.cursor;
        if self.cursor >= len {
            return false;
        }
        let mut pos = self.seen_forward(self.cursor);
        while pos < len && (Self::is_word_token(&self.tokens[pos]) || Self::is_code_in_word(&self.tokens[pos])) {
            pos = self.seen_forward(pos + 1);
        }
        while pos < len && !Self::is_word_token(&self.tokens[pos]) {
            pos = self.seen_forward(pos + 1);
        }
        self.cursor = pos;
        self.cursor != old
    }

    /// Move the cursor up one line, preserving token column offset within the line.
    pub fn move_cursor_up(&mut self) -> bool {
        self.typed_last = None;
        let min = self.min_cursor();
        let (line_start, _) = self.line_bounds(self.cursor);
        if line_start <= min {
            return false;
        }
        let col = self.cursor - line_start;
        let prev_end = line_start - 1;
        let (prev_start, _) = self.line_bounds(prev_end);
        self.cursor = (prev_start + col).min(prev_end);
        true
    }

    /// Move the cursor down one line, preserving token column offset within the line.
    pub fn move_cursor_down(&mut self) -> bool {
        self.typed_last = None;
        let (line_start, line_end) = self.line_bounds(self.cursor);
        if line_end >= self.tokens.len() {
            return false;
        }
        let col = self.cursor - line_start;
        let next_start = line_end + 1;
        let (_, next_end) = self.line_bounds(next_start);
        self.cursor = (next_start + col).min(next_end);
        true
    }

    /// Return the list of character attributes currently active at the cursor.
    pub fn active_attributes(&self) -> Vec<Attribute> {
        self.active_attributes_at(self.cursor)
    }

    /// Attributes that are on at token boundary `pos`, in the order they came on. Codes in the
    /// text WP keeps for its undo do not count: they are not part of the document.
    ///
    /// Pairs may be nested: live WP 8.1 shows `[Bold On]a[Bold On]b[Bold Off]c[Bold Off]` with a
    /// bold `c` (docs/re/18), so an attribute is on until every On code has had its Off code.
    fn active_attributes_at(&self, pos: usize) -> Vec<Attribute> {
        let mut active: Vec<(Attribute, usize)> = Vec::new();
        let mut hidden = 0usize;
        for tok in self.tokens.iter_range(0..pos.min(self.tokens.len())) {
            match tok {
                Token::RawFixed { code: 0xF1, .. } => match Self::undo_mark(tok) {
                    Some(0) => hidden += 1,
                    Some(1) => hidden = hidden.saturating_sub(1),
                    _ => {}
                },
                _ if hidden > 0 => {}
                Token::AttrOn(attr) => match active.iter_mut().find(|(a, _)| a == attr) {
                    Some((_, n)) => *n += 1,
                    None => active.push((*attr, 1)),
                },
                Token::AttrOff(attr) => {
                    if let Some(k) = active.iter().position(|(a, _)| a == attr) {
                        active[k].1 -= 1;
                        if active[k].1 == 0 {
                            active.remove(k);
                        }
                    }
                }
                _ => {}
            }
        }
        active.into_iter().map(|(a, _)| a).collect()
    }

    /// How many On codes of `attr` are without their Off code at token boundary `pos`.
    fn attribute_depth_at(&self, attr: Attribute, pos: usize) -> usize {
        let mut hidden = 0usize;
        let mut depth = 0usize;
        for tok in self.tokens.iter_range(0..pos.min(self.tokens.len())) {
            match tok {
                Token::RawFixed { code: 0xF1, .. } => match Self::undo_mark(tok) {
                    Some(0) => hidden += 1,
                    Some(1) => hidden = hidden.saturating_sub(1),
                    _ => {}
                },
                _ if hidden > 0 => {}
                Token::AttrOn(a) if *a == attr => depth += 1,
                Token::AttrOff(a) if *a == attr => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        depth
    }

    /// Returns `true` if `attr` is currently active at the cursor position.
    pub fn is_attribute_active(&self, attr: Attribute) -> bool {
        self.active_attributes().contains(&attr)
    }

    /// Toggle a paired character attribute at the cursor using WordPerfect semantics.
    ///
    /// - With the cursor inside a word (a letter or digit on both sides) the whole word is
    ///   toggled, as if it were a block: live WP 8.1 gave `[Bold On]AlXpha[Bold Off]` after a
    ///   toggle and an `X` typed between `Al` and `pha`, and no code after two toggles.
    /// - If inactive and immediately before `AttrOn`, steps past it into the existing run.
    /// - If inactive otherwise, inserts `[AttrOn, AttrOff]` and leaves the cursor between them.
    /// - If active and immediately before `AttrOff`, steps past `AttrOff`.
    /// - If active inside a span, splits it by inserting `[AttrOff, AttrOn]` with cursor between.
    pub fn toggle_attribute(&mut self, attr: Attribute) {
        let in_word = |t: Option<&Token>| matches!(t, Some(Token::Char(c)) if c.is_alphanumeric());
        let min = self.min_cursor();
        if self.cursor > min && in_word(self.tokens.get(self.cursor - 1)) && in_word(self.tokens.get(self.cursor)) {
            // The word runs from space to space, over punctuation, hyphens and attribute codes
            // inside it, and ends with its first and last letter: live WP 8.1 made all of
            // `ab,cd` bold in `ab,cd.`, all of `ab/cd=ef`, `don't` and `well-known`, and
            // all of `abcdef` where `cd` was bold already.
            let letter = |t: Option<&Token>| match t {
                Some(Token::Char(c)) => c.is_alphanumeric(),
                Some(Token::ExtendedChar { set, char_num }) => {
                    crate::wp_extended_char_to_unicode(*set, *char_num).is_some_and(char::is_alphanumeric)
                }
                _ => false,
            };
            let inside = |t: Option<&Token>| match t {
                Some(Token::Char(c)) => !c.is_whitespace(),
                Some(Token::ExtendedChar { .. } | Token::AttrOn(_) | Token::AttrOff(_)) => true,
                Some(Token::RawSingleByte(b)) => matches!(*b, crate::codes::HYPH_SOFT | crate::codes::HYPH_SOFT_AT_END | crate::codes::HYPH_HARD),
                _ => false,
            };
            let lo = (min..self.cursor).rev().find(|&i| !inside(self.tokens.get(i))).map_or(min, |i| i + 1);
            let hi = (self.cursor..self.tokens.len()).find(|&i| !inside(self.tokens.get(i))).unwrap_or(self.tokens.len());
            let lo = (lo..self.cursor).find(|&i| letter(self.tokens.get(i))).unwrap_or(self.cursor - 1);
            let hi = (self.cursor..hi).rev().find(|&i| letter(self.tokens.get(i))).map_or(self.cursor + 1, |i| i + 1);
            self.toggle_attribute_over(attr, lo, hi);
            return;
        }
        // Not inside the codes of a style, a note reference or a number: WP writes those anew.
        self.leave_expansion();
        self.cursor = self.place_in_aligned_text(&Token::AttrOn(attr));
        let next = self.tokens.get(self.cursor);
        if !self.is_attribute_active(attr) {
            if next == Some(&Token::AttrOn(attr)) {
                self.cursor += 1;
                return;
            }
            let pos = self.cursor.max(self.min_cursor());
            self.splice_tokens_raw(pos, pos, vec![Token::AttrOn(attr), Token::AttrOff(attr)]);
            self.cursor = pos + 1;
        } else if next == Some(&Token::AttrOff(attr)) {
            self.cursor += 1;
        } else {
            let pos = self.cursor.max(self.min_cursor());
            self.splice_tokens_raw(pos, pos, vec![Token::AttrOff(attr), Token::AttrOn(attr)]);
            self.cursor = pos + 1;
        }
    }

    /// Wrap `[start, end)` with paired `AttrOn`/`AttrOff` tokens, clamped to `min_cursor()..=len`.
    pub fn apply_attribute_to_range(&mut self, attr: Attribute, start: usize, end: usize) {
        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).clamp(min, len);
        let hi = start.max(end).clamp(min, len);
        let hi = self.block_end_in_aligned_text(lo, hi);
        let (lo, hi) = self.cover_whole_units(lo, hi);
        let (lo, hi) = self.cover_style_codes(lo, hi);
        for (lo, hi) in self.cell_parts(lo, hi).into_iter().rev() {
            self.insert_token_raw(hi, Token::AttrOff(attr));
            self.insert_token_raw(lo, Token::AttrOn(attr));
            if self.cursor >= hi {
                self.cursor += 2;
            } else if self.cursor >= lo {
                self.cursor += 1;
            }
        }
    }

    /// Toggle `attr` over the block `[start, end)` as WP 8.1 does (docs/re/18).
    ///
    /// The block gets the attribute unless all of its text has it already; then it loses it.
    /// Codes of the same attribute inside the block go away, and a code is written at an edge
    /// only where the state changes there: a block that ends inside a bold run needs no Off code
    /// of its own, and taking bold from words inside a bold run writes Off before and On behind.
    pub fn toggle_attribute_over(&mut self, attr: Attribute, start: usize, end: usize) {
        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).clamp(min, len);
        let hi = start.max(end).clamp(min, len);
        let hi = self.block_end_in_aligned_text(lo, hi);
        let (lo, hi) = self.cover_whole_units(lo, hi);
        let (lo, hi) = self.cover_style_codes(lo, hi);
        // The codes of a style end the attributes of its text, so the text of each styled
        // paragraph and each stretch between styles gets codes of its own.
        let mut parts = Vec::new();
        for (lo, hi) in self.cell_parts(lo, hi) {
            let mut from = None;
            let mut i = lo;
            while i < hi {
                use StyleMarkerKind as K;
                let style_codes = matches!(
                    self.style_kind(i),
                    Some(K::ParaBeginOn1 | K::ParaBeginOn2 | K::ParaEndOn | K::CharBeginOn | K::CharEndOn | K::OpenOn)
                );
                if style_codes {
                    if let Some(start) = from.take() {
                        parts.push((start, i));
                    }
                    i = self.style_codes_end(i).unwrap_or(i + 1).min(hi);
                    continue;
                }
                from.get_or_insert(i);
                // A note reference, a number or a date is one code.
                i = self.expansion_end(i).filter(|&end| end > i).unwrap_or(i + 1).min(hi);
            }
            if let Some(start) = from {
                parts.push((start, hi));
            }
        }
        // A code of the attribute that stands directly at an edge belongs to the block: live WP
        // leaves no pair without text behind (docs/re/18, cases r3 and r6).
        for part in &mut parts {
            *part = self.with_edge_codes(attr, part.0, part.1);
        }
        let scans: Vec<AttrScan> = parts.iter().map(|&(lo, hi)| self.scan_attribute(attr, lo, hi)).collect();
        let has_text = scans.iter().any(|s| s.has_text);
        let all_on = scans.iter().filter(|s| s.has_text).all(|s| s.all_on);
        let target = match scans.first() {
            _ if has_text => !all_on,
            Some(first) => first.before == 0,
            None => return,
        };
        for (&(lo, hi), scan) in parts.iter().zip(&scans).rev() {
            if !scan.has_text && has_text {
                continue;
            }
            let mut hi = hi;
            for &i in scan.own.iter().rev() {
                self.remove_token_raw(i);
                hi -= 1;
                if self.cursor > i {
                    self.cursor -= 1;
                }
            }
            // Without its own codes the stretch is as deep in On codes as the text before it.
            let inside = if target { scan.before.max(1) } else { 0 };
            let put = |doc: &mut Self, at: usize, from: usize, to: usize| {
                let code = if to > from { Token::AttrOn(attr) } else { Token::AttrOff(attr) };
                for _ in 0..from.abs_diff(to) {
                    doc.insert_token_raw(at, code.clone());
                    if doc.cursor >= at {
                        doc.cursor += 1;
                    }
                }
            };
            put(self, hi, inside, scan.after);
            put(self, lo, scan.before, inside);
        }
    }

    /// `[lo, hi)` widened over the codes of `attr` that stand directly in front of it or behind
    /// it, with nothing but other attribute codes between.
    fn with_edge_codes(&self, attr: Attribute, lo: usize, hi: usize) -> (usize, usize) {
        if self.undo_depth_at(lo) > 0 || self.undo_depth_at(hi) > 0 {
            return (lo, hi);
        }
        let code = |i: usize| match self.tokens.get(i) {
            Some(Token::AttrOn(a) | Token::AttrOff(a)) => Some(*a == attr),
            _ => None,
        };
        let min = self.min_cursor();
        let (mut new_lo, mut i) = (lo, lo);
        while i > min {
            let Some(same) = code(i - 1) else { break };
            i -= 1;
            if same {
                new_lo = i;
            }
        }
        let (mut new_hi, mut i) = (hi, hi);
        while let Some(same) = code(i) {
            i += 1;
            if same {
                new_hi = i;
            }
        }
        (new_lo, new_hi)
    }

    /// How `attr` stands in `[lo, hi)`, a stretch of text without style codes.
    fn scan_attribute(&self, attr: Attribute, lo: usize, hi: usize) -> AttrScan {
        let before = self.attribute_depth_at(attr, lo);
        let mut scan = AttrScan { before, after: before, all_on: true, has_text: false, own: Vec::new() };
        let mut hidden = self.undo_depth_at(lo);
        let mut unit_end = lo;
        for i in lo..hi {
            let tok = &self.tokens[i];
            match Self::undo_mark(tok) {
                Some(0) => hidden += 1,
                Some(1) => hidden = hidden.saturating_sub(1),
                _ => {}
            }
            if hidden > 0 {
                continue;
            }
            // The codes inside a note reference, a number or a date are not the text's own.
            if i >= unit_end {
                unit_end = self.expansion_end(i).filter(|&end| end > i).unwrap_or(i);
            }
            let in_unit = i < unit_end;
            match tok {
                Token::AttrOn(a) | Token::AttrOff(a) if *a == attr && in_unit => {
                    scan.after = match tok {
                        Token::AttrOn(_) => scan.after + 1,
                        _ => scan.after.saturating_sub(1),
                    };
                }
                Token::AttrOn(a) | Token::AttrOff(a) if *a == attr => {
                    scan.after = match tok {
                        Token::AttrOn(_) => scan.after + 1,
                        _ => scan.after.saturating_sub(1),
                    };
                    scan.own.push(i);
                }
                _ if tok.to_plain_text().is_some_and(|c| !c.is_whitespace()) => {
                    scan.has_text = true;
                    scan.all_on &= scan.after > 0;
                }
                _ => {}
            }
        }
        scan
    }

    /// Insert a slice of tokens sequentially at the cursor position. Copies of notes, headers,
    /// comments and boxes that are in the text already get packets of their own.
    pub fn insert_tokens(&mut self, tokens: &[Token]) {
        self.insert_owned_tokens(tokens.to_vec());
    }

    fn insert_owned_tokens(&mut self, tokens: Vec<Token>) {
        if tokens.is_empty() {
            return;
        }
        self.leave_expansion();
        let min = self.min_cursor();
        if self.cursor < min {
            self.cursor = min;
        }
        let mut tokens = self.fit_into_table(Self::without_split_undo_text(tokens));
        if let Some(prefix) = self.wpd_prefix.as_mut() {
            prefix.separate_own_packets(self.tokens.iter(), &mut tokens);
        }
        // Nothing can be left of halves of codes.
        let Some(first) = tokens.first() else { return };
        let count = tokens.len();
        let pos = self.place_in_aligned_text(first);
        self.cursor = pos;
        let strays = self.settles_after(pos, &tokens);
        let has_attr = tokens.iter().any(|t| matches!(t, Token::AttrOn(_) | Token::AttrOff(_)));
        self.splice_tokens_raw(pos, pos, tokens);
        self.cursor += count;
        self.settle_paragraph_style(pos..pos + count);
        if has_attr {
            // Copied text may switch off an attribute of the style it came from.
            self.drop_orphan_attribute_codes(pos.min(self.cursor), self.cursor);
        }
        self.unstyle_joined_paragraph_at(pos, false);
        self.unstyle_joined_paragraph_at(self.cursor, false);
        if let Some(strays) = strays {
            self.settle_aligned_text(pos.min(self.cursor), self.cursor.max(pos), strays);
        }
        self.settle_note_numbers();
    }

    /// Copied text may hold one half of a pair of undo markers. Drop the markers and the hidden
    /// text then, so they cannot hide what follows the insertion.
    fn without_split_undo_text(tokens: Vec<Token>) -> Vec<Token> {
        let (mut hidden, mut shown, mut split) = (0i32, 0i32, false);
        for t in &tokens {
            match Self::undo_mark(t) {
                Some(0) => hidden += 1,
                Some(1) => hidden -= 1,
                Some(2) => shown += 1,
                Some(3) => shown -= 1,
                _ => {}
            }
            split |= hidden < 0 || shown < 0;
        }
        if !split && hidden == 0 && shown == 0 {
            return tokens;
        }
        // An end marker without a start means the copied text began inside hidden text.
        let mut depth = 0i32;
        let mut lowest = 0i32;
        for t in &tokens {
            match Self::undo_mark(t) {
                Some(0) => depth += 1,
                Some(1) => depth -= 1,
                _ => {}
            }
            lowest = lowest.min(depth);
        }
        let mut depth = -lowest;
        let mut out = Vec::with_capacity(tokens.len());
        for t in tokens {
            match Self::undo_mark(&t) {
                Some(0) => depth += 1,
                Some(1) => depth -= 1,
                Some(_) => {}
                None if depth == 0 => out.push(t),
                None => {}
            }
        }
        out
    }

    /// Insert `tokens` copied from a document whose prefix was `source`, as `insert_tokens` does.
    ///
    /// Notes, styles, counters and other codes refer to prefix packets by number. Packets that
    /// this document does not hold under the same number are copied into it, so that no code ends
    /// up pointing at an unrelated packet.
    pub fn insert_tokens_from(&mut self, source: Option<&WpdPrefix>, tokens: &[Token]) {
        self.insert_owned_tokens_from(source, tokens.to_vec());
    }

    /// [`Self::insert_tokens_from`] for tokens that are not needed afterwards: a long text is
    /// not copied on its way into the document.
    pub fn insert_owned_tokens_from(&mut self, source: Option<&WpdPrefix>, mut tokens: Vec<Token>) {
        if let Some(source) = source {
            let has_refs = |t: &Token| {
                matches!(t, Token::RawVariable(v) if v.prefix_ids().iter().any(|&p| p != 0))
            };
            let held = |p: &WpdPrefix| p.holds_packets_of(source, &tokens);
            if tokens.iter().any(has_refs) && !self.wpd_prefix.as_ref().is_some_and(held) {
                self.snapshot_prefix_replace_if_capturing();
                self.ensure_wpd_prefix_mut().adopt_packets(source, &mut tokens);
            }
        }
        // A table does not stand in a paragraph style.
        if tokens.iter().any(|t| matches!(t, Token::RawVariable(v) if v.is_table_def_on())) && !self.is_inside_table(self.cursor) {
            self.leave_expansion();
            self.end_paragraph_style_here();
        }
        let items = tokens.iter().any(|t| matches!(t, Token::RawVariable(v) if v.outline_item_on().is_some()));
        self.insert_owned_tokens(tokens);
        if items {
            self.renumber_outline_items();
        }
    }

    /// [`Self::insert_tokens_from`] for text from the clipboard. Plain text with simple codes
    /// goes into the document one token at a time, and into the undo history as it is: it never
    /// stands in a list of tokens.
    pub fn insert_copied_from(&mut self, source: Option<&WpdPrefix>, text: &CopiedText) {
        if !text.is_plain() {
            return self.insert_owned_tokens_from(source, text.tokens());
        }
        if text.is_empty() {
            return;
        }
        // What `insert_owned_tokens` does when no token has to be changed on its way in.
        self.leave_expansion();
        self.cursor = self.cursor.max(self.min_cursor());
        if let Some(first) = text.iter().next() {
            self.cursor = self.place_in_aligned_text(&first);
        }
        let (pos, count) = (self.cursor, text.len());
        // Simple codes do not align text, so only a line that is aligned already has an end to move.
        let aligned = self.mark_belongs_to_code(pos);
        let at = pos.min(self.tokens.len());
        if let Some(cap) = self.undo_capture.as_mut() {
            let joins = |last: &TokenPatch| last.removed.is_empty() && last.pos + last.inserted.len() == at;
            match cap.token_patches.last_mut().filter(|last| joins(last)) {
                Some(last) => last.inserted.extend(text.iter()),
                None => cap.token_patches.push(TokenPatch {
                    pos: at,
                    removed: CopiedText::default(),
                    inserted: text.clone(),
                }),
            }
        }
        self.tokens.insert_iter(at, text.iter());
        self.record_token_edit(at, at, count as isize);
        self.cursor += count;
        self.settle_paragraph_style(pos..pos + count);
        if text.iter().any(|t| matches!(t, Token::AttrOn(_) | Token::AttrOff(_))) {
            // Copied text may switch off an attribute of the style it came from.
            self.drop_orphan_attribute_codes(pos.min(self.cursor), self.cursor);
        }
        self.unstyle_joined_paragraph_at(pos, false);
        self.unstyle_joined_paragraph_at(self.cursor, false);
        if aligned {
            self.settle_aligned_text(pos.min(self.cursor), self.cursor.max(pos), true);
        }
    }

    /// Whether `token` takes part in the numbering of notes.
    fn numbers_notes(token: &Token) -> bool {
        matches!(token, Token::RawVariable(rv)
            if rv.note_on().is_some()
                || rv.note_set_number().is_some()
                || rv.note_number_step().is_some()
                || rv.note_numbering().is_some()
                || rv.hidden_text().is_some()
                || rv.is_endnote_placement())
    }

    /// After an edit that added or removed a note, write the numbers of all notes anew.
    fn settle_note_numbers(&mut self) {
        if std::mem::take(&mut self.notes_changed) {
            self.renumber_notes();
            self.notes_changed = false;
        }
        self.settle_formats();
    }

    /// After an edit of codes, write what styles end with anew.
    fn settle_formats(&mut self) {
        if std::mem::take(&mut self.formats_changed) {
            self.settle_style_ends();
            self.formats_changed = false;
        }
    }

    /// Write the number of each note as text between its number codes, in the reference and at
    /// the start of the note, as WP 8.1 does when it saves (docs/re/18): `[Ftn Num Disp]` is
    /// `DA 0E`, the digits, `DA 0F`. The page layout does not read these digits; it counts
    /// itself. Footnotes that start at 1 on every page are left as they are: their numbers are
    /// known only after layout.
    fn renumber_notes(&mut self) {
        use crate::codes::{InlineNumberKind, NoteKind};
        let slot = |kind: NoteKind| usize::from(kind == NoteKind::Endnote);
        let number_kind = |kind: NoteKind| kind.inline_number();
        let mut seq = [0u32; 2];
        let mut methods = [crate::codes::NoteNumbering::default(); 2];
        let mut by_page = false;
        let (mut hidden, mut generated) = (0usize, 0usize);
        // The note that is open, and where its number code started.
        let mut open: Option<(NoteKind, String)> = None;
        let mut number_on: Option<usize> = None;
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        let mut notes: Vec<(u16, NoteKind, String)> = Vec::new();
        let mut hidden_text = crate::merge_codes::MergeView::new(self.wpd_prefix());
        for (i, tok) in self.tokens.iter().enumerate() {
            match Self::undo_mark(tok) {
                Some(0) => hidden += 1,
                Some(1) => hidden = hidden.saturating_sub(1),
                _ => {}
            }
            let Token::RawVariable(rv) = tok else { continue };
            let unseen = hidden_text.hides(tok);
            if hidden > 0 {
                continue;
            }
            if rv.is_gen_txt_begin() {
                generated += 1;
            } else if rv.is_gen_txt_end() {
                generated = generated.saturating_sub(1);
            }
            if generated > 0 {
                continue;
            }
            if let Some(opts) = rv.footnote_option() {
                if let crate::note_options::FootnoteOption::RestartEachPage(r) = opts {
                    by_page = r;
                }
            } else if let Some((kind, value)) = rv.note_set_number() {
                seq[slot(kind)] = value.saturating_sub(1);
            } else if let Some((kind, step)) = rv.note_number_step() {
                seq[slot(kind)] = crate::note_options::stepped(seq[slot(kind)], step, 0);
            } else if let Some((kind, method)) = rv.note_numbering() {
                methods[slot(kind)] = method;
            } else if let Some((kind, pid)) = rv.note_on().filter(|_| !unseen) {
                seq[slot(kind)] += 1;
                let text = methods[slot(kind)].format_number(seq[slot(kind)]);
                open = Some((kind, text.clone())).filter(|_| !(by_page && kind == NoteKind::Footnote));
                if open.is_some() {
                    notes.push((pid, kind, text));
                }
                number_on = None;
            } else if rv.note_off().is_some() {
                open = None;
            } else if let Some((kind, text)) = &open {
                if rv.inline_number_on() == Some(number_kind(*kind)) {
                    number_on = Some(i);
                } else if rv.inline_number_off() == Some(number_kind(*kind)) {
                    if let Some(on) = number_on.take() {
                        edits.push((on + 1, i, text.clone()));
                    }
                }
            }
        }
        let is_number = |kind: InlineNumberKind, on: bool| {
            move |t: &Token| matches!(t, Token::RawVariable(rv)
                if (if on { rv.inline_number_on() } else { rv.inline_number_off() }) == Some(kind))
        };
        // The same number at the start of the note itself.
        let mut bodies = Vec::new();
        for (pid, kind, text) in notes {
            let Some(mut body) = self.subdocument_tokens(pid) else { continue };
            let Some(on) = body.iter().position(is_number(number_kind(kind), true)) else { continue };
            let Some(len) = body[on + 1..].iter().position(is_number(number_kind(kind), false)) else { continue };
            let digits: Vec<Token> = text.chars().map(Token::Char).collect();
            if body[on + 1..on + 1 + len] != digits[..] && body[on + 1..on + 1 + len].iter().all(|t| matches!(t, Token::Char(_))) {
                body.splice(on + 1..on + 1 + len, digits);
                bodies.push((pid, body));
            }
        }
        if !bodies.is_empty() {
            self.snapshot_prefix_replace_if_capturing();
            if let Some(prefix) = self.wpd_prefix.as_mut() {
                for (pid, body) in &bodies {
                    prefix.update_subdocument_packet(*pid, body);
                }
            }
            self.note_prefix_mutated();
        }
        for (start, end, text) in edits.into_iter().rev() {
            let digits: Vec<Token> = text.chars().map(Token::Char).collect();
            let old = start..end;
            let same = old.len() == digits.len() && old.clone().zip(&digits).all(|(i, d)| &self.tokens[i] == d);
            if same || !old.clone().all(|i| matches!(self.tokens[i], Token::Char(_))) {
                continue;
            }
            let new_len = digits.len();
            self.splice_tokens_raw(start, end, digits);
            if self.cursor >= end {
                self.cursor = self.cursor - (end - start) + new_len;
            } else if self.cursor > start {
                self.cursor = start + new_len;
            }
        }
    }

    /// Number the captions of boxes again after `changed` tokens came or went.
    fn renumber_captions<'a>(&mut self, changed: impl IntoIterator<Item = &'a Token>) {
        if changed.into_iter().any(Self::has_caption) {
            self.renumber_all_captions();
        }
    }

    /// A graphics box, whose caption has a number.
    fn has_caption(t: &Token) -> bool {
        matches!(t, Token::RawVariable(rv) if rv.group == 0xDF && rv.subgroup < 3)
    }

    fn renumber_all_captions(&mut self) {
        let Some(prefix) = &self.wpd_prefix else { return };
        let updates = crate::native_graphics::caption_updates(prefix, self.tokens.iter());
        if updates.is_empty() {
            return;
        }
        self.snapshot_prefix_replace_if_capturing();
        if let Some(prefix) = self.wpd_prefix.as_mut() {
            for (pid, text) in updates {
                prefix.update_subdocument_packet(pid, &text);
            }
        }
        // Pages with these boxes can stand anywhere in the document.
        self.note_prefix_mutated();
    }

    /// Delete tokens within `[start, end)` while keeping paired attributes balanced across boundaries.
    ///
    /// - Paired `AttrOn`/`AttrOff` tokens with both ends inside `[lo, hi)` are removed together.
    /// - An unmatched `AttrOff` inside `[lo, hi)` matching an open `AttrOn` before `lo` is kept.
    /// - An unmatched `AttrOn` inside `[lo, hi)` matching a closing `AttrOff` at or after `hi` is kept.
    /// - A number, counter display or note that is partly inside `[lo, hi)` is removed as a whole.
    /// - Styles, tables and merge commands that are partly inside keep their codes (see
    ///   `block_edit`).
    pub fn delete_range(&mut self, start: usize, end: usize) -> Vec<Token> {
        let strays = self.mark_belongs_to_code(start.max(end));
        let removed = self.delete_range_and(start, end, true);
        self.unstyle_joined_paragraph_at(self.cursor, false);
        self.hold_return_here();
        self.settle_aligned_text(self.cursor, self.cursor, strays);
        self.settle_note_numbers();
        removed
    }

    /// [`Self::delete_range`] for a caller that does not want the tokens: a long text is not
    /// copied on its way out.
    pub fn delete_range_quietly(&mut self, start: usize, end: usize) {
        let strays = self.mark_belongs_to_code(start.max(end));
        self.delete_range_and(start, end, false);
        self.unstyle_joined_paragraph_at(self.cursor, false);
        self.hold_return_here();
        self.settle_aligned_text(self.cursor, self.cursor, strays);
        self.settle_note_numbers();
    }

    fn delete_range_and(&mut self, start: usize, end: usize, collect: bool) -> Vec<Token> {
        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).clamp(min, len);
        let hi = start.max(end).clamp(min, len);
        let (lo, hi) = self.cover_whole_units(lo, hi);
        let (lo, hi) = self.cover_style_codes(lo, hi);
        if lo == hi {
            self.cursor = lo;
            return Vec::new();
        }

        let range_len = hi - lo;
        let mut keep = self.undo_text_to_keep(lo, hi);

        // The underline of a link and the attributes of a style belong to their codes, which stay
        // or go together. The attributes of a style are still on for its text: an Off code there
        // is one half of a pair that switches such an attribute off for some words.
        let mut link = crate::refs::LinkCodes::default();
        let mut style = block_edit::StyleCodes::default();
        let mut open_before = [0usize; 18];
        // Attributes that styles have switched on.
        let mut by_style = [0usize; 18];
        for tok in self.tokens.iter_range(min..lo).filter(|t| !link.holds(t)) {
            let depth = if style.holds(tok) { &mut by_style } else { &mut open_before };
            match tok {
                Token::AttrOn(attr) => {
                    let slot = attr.to_wpd_code() as usize;
                    depth[slot] = depth[slot].saturating_add(1);
                }
                Token::AttrOff(attr) => {
                    let slot = attr.to_wpd_code() as usize;
                    depth[slot] = depth[slot].saturating_sub(1);
                }
                _ => {}
            }
        }

        let mut inside_on_stack: [Vec<usize>; 18] = std::array::from_fn(|_| Vec::new());
        let mut kept_off: [Vec<usize>; 18] = std::array::from_fn(|_| Vec::new());
        for (offset, tok) in self.tokens.iter_range(lo..hi).enumerate() {
            let i = lo + offset;
            let in_style = style.holds(tok);
            match tok {
                _ if link.holds(tok) => {}
                Token::AttrOn(attr) if in_style => {
                    let slot = attr.to_wpd_code() as usize;
                    by_style[slot] = by_style[slot].saturating_add(1);
                }
                Token::AttrOff(attr) if in_style => {
                    let slot = attr.to_wpd_code() as usize;
                    // The end of the style ends an On code that had its Off code in front of
                    // the block.
                    match inside_on_stack[slot].pop() {
                        Some(on) => keep[on - lo] = true,
                        None => by_style[slot] = by_style[slot].saturating_sub(1),
                    }
                }
                _ if in_style => {}
                Token::AttrOn(attr) => {
                    let slot = attr.to_wpd_code() as usize;
                    // Off then On inside the block, for an attribute of the style: the whole
                    // pair goes.
                    if let Some(off) = kept_off[slot].pop() {
                        keep[off] = false;
                        by_style[slot] += 1;
                    } else {
                        inside_on_stack[slot].push(i);
                    }
                }
                Token::AttrOff(attr) => {
                    let slot = attr.to_wpd_code() as usize;
                    if inside_on_stack[slot].pop().is_some() {
                    } else if open_before[slot] > 0 {
                        keep[offset] = true;
                        open_before[slot] -= 1;
                    } else if by_style[slot] > 0 {
                        // One half of a pair that switches an attribute of the style off.
                        keep[offset] = true;
                        kept_off[slot].push(offset);
                        by_style[slot] -= 1;
                    }
                }
                _ => {}
            }
        }

        let mut nested_on_after = [0usize; 18];
        let mut unmatched_off_after = [0usize; 18];
        for tok in self.tokens.iter_range(hi..len).filter(|t| !link.holds(t)) {
            match tok {
                Token::AttrOn(attr) => {
                    let slot = attr.to_wpd_code() as usize;
                    nested_on_after[slot] = nested_on_after[slot].saturating_add(1);
                }
                Token::AttrOff(attr) => {
                    let slot = attr.to_wpd_code() as usize;
                    if nested_on_after[slot] > 0 {
                        nested_on_after[slot] -= 1;
                    } else {
                        unmatched_off_after[slot] = unmatched_off_after[slot].saturating_add(1);
                    }
                }
                _ => {}
            }
        }

        for slot in 0..18 {
            let need = unmatched_off_after[slot];
            let stack = &inside_on_stack[slot];
            let keep_count = need.min(stack.len());
            for &idx in &stack[stack.len() - keep_count..] {
                keep[idx - lo] = true;
            }
        }

        let style_end = self.keep_split_groups(lo, hi, &mut keep);

        let mut removed = Vec::with_capacity(if collect { range_len } else { 0 });
        let mut kept = Vec::new();
        let mut kept_before_first_on = 0usize;
        let mut saw_kept_on = false;

        for (offset, tok) in self.tokens.iter_range(lo..hi).enumerate() {
            if keep[offset] {
                if matches!(tok, Token::AttrOn(_) | Token::RawVariable(_)) {
                    saw_kept_on = true;
                } else if !saw_kept_on && matches!(tok, Token::AttrOff(_)) {
                    kept_before_first_on += 1;
                }
                kept.push(tok.clone());
            } else if collect {
                removed.push(tok.clone());
            }
        }

        if let Some((at, codes)) = style_end {
            self.splice_tokens_raw(at.start, at.end, codes);
        }
        if collect {
            self.splice_tokens_raw(lo, hi, kept);
        } else {
            self.replace_tokens_quietly(lo, hi, kept);
        }
        self.cursor = (lo + kept_before_first_on).clamp(self.min_cursor(), self.tokens.len());
        // Text that came into a paragraph with another style may hold pairs that switched off
        // an attribute of its old style.
        let len = self.tokens.len();
        let end = (lo..len).find(|&i| self.tokens[i].is_paragraph_end()).unwrap_or(len);
        self.drop_orphan_attribute_codes(lo, end);
        removed
    }

    /// Extract plain text content within `[start, end)` (clamped to editable document bounds).
    pub fn plain_text_range(&self, start: usize, end: usize) -> String {
        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).clamp(min, len);
        let hi = start.max(end).clamp(min, len);
        visible_text(self.tokens.iter_range(lo..hi))
    }

    /// Return a self-contained copy of `[start, end)` with balanced paired attributes. It covers
    /// the same tokens that `delete_range` removes, but parts of styles and tables are copied
    /// without their codes (see `block_edit`).
    pub fn tokens_range(&self, start: usize, end: usize) -> Vec<Token> {
        let mut out = Vec::new();
        self.copy_range(start, end, &mut |t| out.push(t));
        out
    }

    /// The same as [`Self::tokens_range`] for the clipboard, in much less memory.
    pub fn copied_range(&self, start: usize, end: usize) -> CopiedText {
        let mut out = CopiedText::default();
        self.copy_range(start, end, &mut |t| out.push(t));
        out
    }

    fn copy_range(&self, start: usize, end: usize, out: &mut impl FnMut(Token)) {
        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).clamp(min, len);
        let hi = start.max(end).clamp(min, len);
        let (lo, hi) = self.cover_whole_units(lo, hi);
        let (lo, hi) = self.cover_style_codes(lo, hi);
        if lo == hi {
            return;
        }

        let mut open_attrs: Vec<Attribute> = Vec::new();
        for tok in self.tokens.iter_range(min..lo) {
            match tok {
                Token::AttrOn(attr) => open_attrs.push(*attr),
                Token::AttrOff(attr) => {
                    if let Some(pos) = open_attrs.iter().rposition(|a| a == attr) {
                        open_attrs.remove(pos);
                    }
                }
                _ => {}
            }
        }

        open_attrs.iter().copied().map(Token::AttrOn).for_each(&mut *out);
        let mut in_open_style = false;
        self.tokens_without_split_groups(lo, hi, &mut |tok| {
            match &tok {
                Token::RawVariable(v) if v.is_open_style_on() || v.is_open_style_off() => {
                    in_open_style = v.is_open_style_on();
                    out(tok);
                }
                // Nothing ends the attributes of an open style.
                Token::AttrOn(_) | Token::AttrOff(_) if in_open_style => out(tok),
                Token::AttrOn(attr) => {
                    open_attrs.push(*attr);
                    out(tok);
                }
                Token::AttrOff(attr) => {
                    if let Some(pos) = open_attrs.iter().rposition(|a| a == attr) {
                        open_attrs.remove(pos);
                        out(tok);
                    }
                }
                _ => out(tok),
            }
        });
        for attr in open_attrs.into_iter().rev() {
            out(Token::AttrOff(attr));
        }
    }

    /// Return token bounds `(start, end)` for the word, whitespace run, or token at `pos`.
    pub fn word_bounds_at(&self, pos: usize) -> (usize, usize) {
        let min = self.min_cursor();
        let len = self.tokens.len();
        if min >= len {
            return (min, min);
        }
        let p = pos.clamp(min, len);
        let anchor = if p < len && Self::is_word_token(&self.tokens[p]) {
            p
        } else if p > min && Self::is_word_token(&self.tokens[p - 1]) {
            p - 1
        } else if p < len {
            p
        } else {
            p - 1
        };

        if Self::is_word_token(&self.tokens[anchor]) {
            let mut start = anchor;
            while start > min && Self::is_word_token(&self.tokens[start - 1]) {
                start -= 1;
            }
            let mut end = anchor + 1;
            while end < len && Self::is_word_token(&self.tokens[end]) {
                end += 1;
            }
            (start, end)
        } else if self.tokens[anchor].to_plain_text() == Some(' ') {
            let mut start = anchor;
            while start > min && self.tokens[start - 1].to_plain_text() == Some(' ') {
                start -= 1;
            }
            let mut end = anchor + 1;
            while end < len && self.tokens[end].to_plain_text() == Some(' ') {
                end += 1;
            }
            (start, end)
        } else {
            (anchor, (anchor + 1).min(len))
        }
    }

    /// Return token bounds `(start, end)` for the logical paragraph/line containing `pos`.
    pub fn line_token_bounds(&self, pos: usize) -> (usize, usize) {
        self.line_bounds(pos)
    }

    /// Extract plain text content without inline formatting codes.
    pub fn plain_text(&self) -> String {
        visible_text(self.tokens.iter())
    }

    /// Render the linear token stream as a Reveal Codes representation.
    pub fn reveal_codes_string(&self) -> String {
        let mut out = String::new();
        let mut hidden = crate::refs::HiddenCodes::default();
        for tok in self.tokens.iter().filter(|t| !hidden.hides(t)) {
            out.push_str(&tok.to_string());
        }
        out
    }

    /// Ensure this document owns a materialized `WpdPrefix`, initializing a minimal WP 8.1
    /// prefix and leading `[Open Style: InitialStyle]` pair if absent.
    pub fn ensure_wpd_prefix_mut(&mut self) -> &mut WpdPrefix {
        if self.wpd_prefix.is_none() {
            self.snapshot_prefix_replace_if_capturing();
            let (prefix, open_style) = WpdPrefix::minimal_wp81();
            let has_open_style = matches!(
                self.tokens.first(),
                Some(Token::RawVariable(v)) if v.is_open_style_on()
            );
            if !has_open_style {
                let shift = open_style.len();
                self.splice_tokens_raw(0, 0, open_style);
                self.cursor = self.cursor.saturating_add(shift);
            }
            self.wpd_prefix = Some(prefix);
        }
        self.note_prefix_mutated();
        self.wpd_prefix.as_mut().expect("just initialized")
    }

    /// Like `ensure_wpd_prefix_mut`, but return how many tokens were inserted at the start of the
    /// document. Token positions taken before the call must be moved by that amount.
    pub fn ensure_initial_codes(&mut self) -> usize {
        let before = self.tokens.len();
        self.ensure_wpd_prefix_mut();
        self.tokens.len() - before
    }

    /// Decode and return the token stream inside a referenced type-`0x08` Subdocument packet.
    pub fn subdocument_tokens(&self, pid: u16) -> Option<Vec<Token>> {
        self.wpd_prefix.as_ref()?.subdocument_tokens(pid)
    }

    /// Return the decoded UTF-16LE format string from a type-`0x62` Page Number Format packet.
    pub fn page_num_format_by_pid(&self, pid: u16) -> Option<String> {
        self.wpd_prefix
            .as_ref()?
            .packet_by_id(pid)?
            .page_num_format_string()
    }

    /// Append a Header/Footer subdocument packet and insert its `0xD6` token at the cursor.
    pub fn insert_header_footer(
        &mut self,
        kind: HeaderFooterKind,
        occurrence: HeaderFooterOccurrence,
        content_tokens: &[Token],
    ) -> u16 {
        let pid = self
            .ensure_wpd_prefix_mut()
            .add_subdocument_packet(content_tokens);
        self.insert_token(Token::RawVariable(RawVariableFunction::header_footer(
            kind,
            occurrence,
            Some(pid),
        )));
        pid
    }

    /// Insert a Header/Footer discontinue token (`0xD6`, `occ=0`, `pid=0`) at the cursor.
    pub fn discontinue_header_footer(&mut self, kind: HeaderFooterKind) {
        self.insert_token(Token::RawVariable(RawVariableFunction::header_footer(
            kind,
            HeaderFooterOccurrence::Discontinue,
            None,
        )));
    }

    /// Insert a Page Number Position token (`0xD1 0x03`) at the cursor using the initial font size.
    pub fn insert_page_number_position(&mut self, pos: PageNumberPosition) {
        let size_50pt = self
            .wpd_prefix
            .as_ref()
            .and_then(|p| p.initial_font())
            .map(|(_, sz)| sz)
            .unwrap_or(600);
        self.insert_token(Token::RawVariable(RawVariableFunction::page_number_pos(
            pos, size_50pt,
        )));
    }

    /// Insert a Page Numbering Method token (`0xD9 0x02`) at the cursor.
    pub fn insert_page_number_method(&mut self, method: PageNumberMethod) {
        self.insert_token(Token::RawVariable(
            RawVariableFunction::page_number_method_code(method),
        ));
    }

    /// Insert a Set New Page Number Value token (`0xD8 0x02`) at the cursor.
    pub fn insert_new_page_number(&mut self, value: u16) {
        self.insert_token(Token::RawVariable(
            RawVariableFunction::new_page_number_code(value),
        ));
    }

    /// Set or change a secondary page, chapter or volume number (or with `None` step the page
    /// number) at the cursor.
    pub fn insert_part_number_code(
        &mut self,
        part: Option<crate::codes::PartNumber>,
        op: crate::codes::PartNumberOp,
    ) {
        self.insert_token(Token::RawVariable(RawVariableFunction::part_number_code(part, op)));
    }

    /// Show a page, secondary page, chapter or volume number or the number of pages at the cursor.
    pub fn insert_inline_number(&mut self, kind: crate::codes::InlineNumberKind) {
        self.insert_tokens(&kind.tokens());
    }

    /// Store a page number format string in packet `0x62` and insert `0xD1 0x18` at the cursor.
    ///
    /// Knows `[Pg #]` (or `^B`), `[Total Pgs]` and WP 8.1's `[SPg #]`, `[Chp #]`, `[Vol #]` and
    /// `[Tot Pages #]`.
    pub fn insert_page_number_format(&mut self, format_str: &str) -> u16 {
        let normalized = format_str
            .replace("[Pg #]", "\u{F920}")
            .replace("^B", "\u{F920}")
            .replace("[Total Pgs]", "\u{F926}")
            .replace("[Tot Pages #]", "\u{F926}")
            .replace("[SPg #]", "\u{F921}")
            .replace("[Chp #]", "\u{F922}")
            .replace("[Vol #]", "\u{F923}");
        let pid = self
            .ensure_wpd_prefix_mut()
            .add_page_num_format_packet(&normalized);
        self.insert_token(Token::RawVariable(RawVariableFunction::page_number_format(
            pid,
        )));
        pid
    }

    /// Insert a Suppress Page Characteristics bitmask token (`0xD1 0x02`) at the cursor.
    pub fn insert_suppress(&mut self, mask: u8) {
        self.insert_token(Token::RawVariable(RawVariableFunction::suppress(mask)));
    }

    /// Insert a Header Separation Distance token (`0xD1 0x1A`) at the cursor.
    pub fn insert_header_distance(&mut self, wpu: Wpu) {
        self.insert_token(Token::RawVariable(RawVariableFunction::header_distance(
            wpu,
        )));
    }

    /// Insert a Footer Separation Distance token (`0xD1 0x1B`) at the cursor.
    pub fn insert_footer_distance(&mut self, wpu: Wpu) {
        self.insert_token(Token::RawVariable(RawVariableFunction::footer_distance(
            wpu,
        )));
    }

    /// Insert a Text Color (`0xD4 0x18`) token at the cursor.
    pub fn insert_text_color(&mut self, r: u8, g: u8, b: u8) {
        self.insert_token(Token::RawVariable(RawVariableFunction::text_color(r, g, b)));
    }

    /// Label form and subdivision in force at the cursor.
    pub fn sheet_at_cursor(&self) -> (Option<LabelForm>, (u8, u8)) {
        let mut state = (None, (1, 1));
        for tok in self.tokens.iter_range(0..self.cursor) {
            let Token::RawVariable(rv) = tok else { continue };
            state = match rv.sheet_code() {
                Some(SheetCode::Labels(form)) => (Some(form), (1, 1)),
                Some(SheetCode::LabelsOff) => (None, state.1),
                Some(SheetCode::Subdivide(cols, rows)) => (None, (cols.max(1), rows.max(1))),
                None => continue,
            };
        }
        state
    }

    /// Width between the margins of the page, or of the label or part of a page at the cursor.
    pub(crate) fn text_width_on_sheet(&self) -> i32 {
        let page = &self.page;
        match self.sheet_at_cursor() {
            (Some(form), _) => {
                let [left, right, ..] = form.page_margins();
                form.label.0 - left - right
            }
            (None, (cols, _)) => {
                page.width.0 / i32::from(cols.max(1)) - page.margin_left.0 - page.margin_right.0
            }
        }
    }

    /// Start labels from the current page, or end them with `None`.
    pub fn insert_labels(&mut self, form: Option<&LabelForm>) {
        let (old, _) = self.sheet_at_cursor();
        let page = &self.page;
        let margins =
            [page.margin_left.0, page.margin_right.0, page.margin_top.0, page.margin_bottom.0];
        let code = RawVariableFunction::labels_code(form, old.as_ref(), margins);
        self.insert_page_code(Token::RawVariable(code));
    }

    /// Divide the pages from the current one into `cols` by `rows` pages; 1 by 1 ends it.
    pub fn insert_subdivided_page(&mut self, cols: u8, rows: u8) {
        let (_, old) = self.sheet_at_cursor();
        let code = RawVariableFunction::subdivide_code(cols, rows, old);
        self.insert_page_code(Token::RawVariable(code));
    }

    /// Insert `token` after the last hard page before the cursor, where WP puts page codes.
    fn insert_page_code(&mut self, token: Token) {
        let cursor = self.cursor;
        let start = (0..cursor).rev().find(|i| match self.tokens.get(*i) {
            Some(Token::HardPage) => true,
            Some(Token::RawVariable(rv)) => {
                rv.is_hard_page() || rv.group == 0xD4 && rv.subgroup == 0x5F || rv.sheet_code().is_some()
            }
            _ => false,
        });
        // The cursor may be past the codes at the start, but stays behind the new one.
        self.set_cursor(start.map_or(0, |i| i + 1));
        let before = self.tokens.len();
        self.insert_token(token);
        self.set_cursor(cursor + (self.tokens.len() - before));
    }

    /// Insert a margin code at the cursor in place of the codes for the same margin beside it, one
    /// of which would otherwise still decide the margin.
    pub fn insert_margin(&mut self, margin: Token) {
        let kind = std::mem::discriminant(&margin);
        let is_setting = |t: &Token| matches!(t, Token::RawVariable(v) if matches!(v.group, 0xD1..=0xD4))
            || matches!(&*t.typed(), Token::MarginLeft(_) | Token::MarginRight(_) | Token::MarginTop(_) | Token::MarginBottom(_));
        self.leave_expansion();
        let cursor = self.cursor.max(self.min_cursor());
        let from = (self.min_cursor()..cursor).rev().take_while(|i| is_setting(&self.tokens[*i])).last();
        let to = (cursor..self.tokens.len()).take_while(|i| is_setting(&self.tokens[*i])).last();
        self.cursor = cursor;
        for i in (from.unwrap_or(cursor)..to.map_or(cursor, |i| i + 1)).rev() {
            if std::mem::discriminant(&*self.tokens[i].typed()) == kind {
                self.remove_token_raw(i);
                self.cursor -= usize::from(i < self.cursor);
            }
        }
        self.insert_token(margin);
    }

    /// Insert a Paper Size/Orientation (`0xD1 0x11`) token at the cursor.
    ///
    /// Before the first printable text it also changes [`Self::page`].
    pub fn insert_paper_size(&mut self, width: Wpu, height: Wpu) {
        let w = width.0.clamp(1200, u16::MAX as i32);
        let h = height.0.clamp(1200, u16::MAX as i32);
        self.insert_token(Token::RawVariable(RawVariableFunction::paper_size(w, h)));
    }

    /// Ensure a Desired Font (`0x55`) packet exists for `family` and insert `0xD4 0x1A` at the cursor.
    ///
    /// Empirically verified on live WP 8.1 (`xwp`): `0xD4 0x1A` changes font face only, so when an
    /// explicit `size_50pt` is supplied, `0xD4 0x1B` is emitted immediately after it. When
    /// `size_50pt` is `None`, preserves the latest font size active before the cursor (falling back
    /// to the document's initial font size or `600` = `12 pt`) without emitting `0xD4 0x1B`.
    pub fn insert_font_face(&mut self, family: &str, size_50pt: Option<u32>) -> u16 {
        let active_size = size_50pt.unwrap_or_else(|| {
            for tok in self.tokens.iter_range(0..self.cursor).rev() {
                if let Token::RawVariable(rv) = tok {
                    if let Some(sz) = rv.font_size_50pt() {
                        return sz;
                    }
                }
            }
            self.wpd_prefix
                .as_ref()
                .and_then(|p| p.initial_font())
                .map(|(_, sz)| sz)
                .unwrap_or(600)
        });
        let pid = self
            .ensure_wpd_prefix_mut()
            .add_desired_font_packet(family);
        self.insert_token(Token::RawVariable(RawVariableFunction::font_face(
            pid,
            active_size,
        )));
        if let Some(sz) = size_50pt {
            self.insert_token(Token::RawVariable(RawVariableFunction::font_size(sz)));
        }
        pid
    }

    /// Insert an Overstrike code (`0xD4 0x29`, Format > Typesetting > Overstrike): `chars` are
    /// printed over each other, centered, in the room of the widest.
    pub fn insert_overstrike(&mut self, chars: &str) {
        let chars = crate::overstrike::overstrike_parts(chars);
        if !chars.is_empty() {
            self.insert_token(Token::RawVariable(RawVariableFunction::overstrike(&chars)));
        }
    }

    /// Insert a Font Size (`0xD4 0x1B`) token at the cursor (in 1/50th points; `600` = `12 pt`).
    pub fn insert_font_size(&mut self, size_50pt: u32) {
        self.insert_token(Token::RawVariable(RawVariableFunction::font_size(
            size_50pt,
        )));
    }

    // ---- Tables (Phase 5 M2) ----

    /// Insert a WP 8.1-compatible table (`0xD4 0x2A..0x2B`, `0xD0 0x0B`/`0x0A`, `0xD0 0x11`).
    ///
    /// Equal column widths default to filling the current page content width. Horizontally merged
    /// cells omit absorbed column boundaries; vertically covered cells emit `covered_from_above`
    /// placeholder boundaries matching WP 8.1 corpus files.
    ///
    /// Returns `false` and does nothing when the cursor is in a table: WP 8.1 has no tables inside
    /// tables and disables the command there.
    pub fn insert_table(
        &mut self,
        cols: usize,
        rows: usize,
        col_widths_wpu: Option<&[i32]>,
        cells: &[Vec<Token>],
        spans: Option<&[TableCellSpan]>,
    ) -> bool {
        self.leave_expansion();
        if self.is_inside_table(self.cursor) {
            return false;
        }
        let cols = cols.max(1);
        let rows = rows.max(1);
        let content_w = self.text_width_on_sheet().max(cols as i32 * 120);
        let widths: Vec<i32> = if let Some(custom) = col_widths_wpu {
            if custom.len() == cols {
                custom.iter().map(|&w| w.max(120)).collect()
            } else {
                equal_widths(content_w, cols)
            }
        } else {
            equal_widths(content_w, cols)
        };

        let stream = Self::table_tokens(self.ensure_wpd_prefix_mut(), &widths, rows, cells, spans);
        self.end_paragraph_style_here();
        self.insert_tokens(&stream);
        true
    }

    /// The codes of a table as [`Self::insert_table`] inserts it, its text among them.
    pub(crate) fn table_tokens(
        prefix: &mut WpdPrefix,
        widths: &[i32],
        rows: usize,
        cells: &[Vec<Token>],
        spans: Option<&[TableCellSpan]>,
    ) -> Vec<Token> {
        let cols = widths.len();
        let line_pid = prefix.add_line_style_packet(crate::codes::BorderEdgeStyle::default());
        let (number_pid, name_pid) = prefix.add_table_identity_packets();

        let mut stream = Vec::new();
        stream.push(Token::RawVariable(RawVariableFunction::table_def_on(
            cols.min(u8::MAX as usize) as u8,
            [number_pid, 0, line_pid, name_pid],
        )));
        let first_row = 2 + widths.len();
        for &w in widths {
            stream.push(Token::RawVariable(RawVariableFunction::table_col_def_fn(
                w, 100, 100,
            )));
        }
        stream.push(Token::RawVariable(RawVariableFunction::table_def_off()));

        // Track vertical row-span coverage for upcoming rows (`covered[r][c] = col_span`).
        let mut covered_above: Vec<Vec<Option<u8>>> = vec![vec![None; cols]; rows];

        for r in 0..rows {
            let mut c = 0usize;
            while c < cols {
                let idx = r * cols + c;
                let explicit_span = spans.and_then(|s| s.get(idx).copied());

                if let Some(cov_cs) = covered_above[r][c] {
                    let cs = cov_cs.max(1);
                    let sp = TableCellSpan {
                        col_span: cs,
                        row_span: 1,
                        covered_from_above: true,
                    };
                    if c == 0 {
                        stream.push(Token::RawVariable(RawVariableFunction::table_row(Some(sp))));
                    } else {
                        stream.push(Token::RawVariable(RawVariableFunction::table_cell(Some(
                            sp,
                        ))));
                    }
                    c += cs as usize;
                    continue;
                }

                let sp = explicit_span.unwrap_or_default();
                let cs = (sp.col_span.max(1) as usize).min(cols - c);
                let rs = (sp.row_span.max(1) as usize).min(rows - r);
                let eff_span = if cs > 1 || rs > 1 || sp.covered_from_above {
                    Some(TableCellSpan {
                        col_span: cs as u8,
                        row_span: rs as u8,
                        covered_from_above: sp.covered_from_above,
                    })
                } else {
                    None
                };

                if c == 0 {
                    stream.push(Token::RawVariable(RawVariableFunction::table_row(eff_span)));
                } else {
                    stream.push(Token::RawVariable(RawVariableFunction::table_cell(
                        eff_span,
                    )));
                }

                if !sp.covered_from_above {
                    if let Some(cell_toks) = cells.get(idx) {
                        stream.extend(cell_toks.iter().cloned());
                    }
                    if rs > 1 {
                        for rr in (r + 1)..(r + rs) {
                            covered_above[rr][c] = Some(cs as u8);
                        }
                    }
                }
                c += cs;
            }
        }

        stream.push(Token::RawVariable(RawVariableFunction::table_off()));
        if let Some(Token::RawVariable(code)) = stream.get_mut(first_row) {
            crate::native_table::place_first_row(code);
        }
        stream
    }

    // ---- Columns (Phase 5 M2) ----

    /// Insert a Column Define (`0xD2 0x02`) token at the cursor.
    pub fn insert_columns_define(
        &mut self,
        col_type: ColumnType,
        num_cols: u8,
        gutter_wpu: i32,
        custom_widths: Option<&[i32]>,
        row_spacing_fp16: u32,
    ) {
        let n = num_cols.max(2);
        let def = if let Some(ws) = custom_widths {
            if ws.len() == n as usize {
                let mut specs = Vec::with_capacity(n as usize * 2 - 1);
                for (i, &w) in ws.iter().enumerate() {
                    specs.push(ColumnWidthSpec::FixedWpu(w.max(120)));
                    if i + 1 < n as usize {
                        specs.push(ColumnWidthSpec::FixedWpu(gutter_wpu.max(0)));
                    }
                }
                ColumnDef {
                    col_type,
                    row_spacing_fp16,
                    num_cols: n,
                    specs,
                }
            } else {
                ColumnDef::equal(col_type, n, gutter_wpu, row_spacing_fp16)
            }
        } else {
            ColumnDef::equal(col_type, n, gutter_wpu, row_spacing_fp16)
        };
        self.insert_token(Token::RawVariable(RawVariableFunction::column_define(&def)));
    }

    /// Insert a Hard Column break (`0xD0 0x07`) at the cursor.
    pub fn insert_column_break(&mut self) {
        self.insert_token(Token::RawVariable(RawVariableFunction::hard_column()));
    }

    /// `true` if columns are defined and not yet turned off at the cursor.
    pub fn in_columns(&self) -> bool {
        self.tokens
            .iter_range(0..self.cursor.min(self.tokens.len()))
            .rev()
            .find_map(|t| match t {
                Token::RawVariable(rv) => rv.column_def_info(),
                _ => None,
            })
            .is_some_and(|def| def.is_some())
    }

    /// The code that Ctrl+Enter inserts: a column break inside columns, else a page break.
    pub fn break_token_at_cursor(&self) -> Token {
        if self.in_columns() && self.table_context_at_cursor().is_none() {
            Token::RawVariable(RawVariableFunction::hard_column())
        } else {
            Token::HardPage
        }
    }

    /// Discontinue columns (`[THCol]` `0xD0 0x1A` + `0xD2 0x02` `num_cols = 1`).
    pub fn insert_columns_off(&mut self) {
        self.insert_tokens(&[
            Token::RawVariable(RawVariableFunction::terminating_hard_column()),
            Token::RawVariable(RawVariableFunction::column_off()),
        ]);
    }

    // ---- Styles (Phase 5 M2) ----

    /// Decode and return all active Style Data (`0x30`) definitions in the prefix table.
    pub fn styles(&self) -> Vec<StyleDefinition> {
        let Some(prefix) = &self.wpd_prefix else {
            return Vec::new();
        };
        prefix
            .packets
            .iter()
            .filter_map(|p| p.parse_style_data())
            .collect()
    }

    /// Resolve a style's display name from its prefix packet ID (`0x30`).
    pub fn style_name_by_pid(&self, pid: u16) -> Option<String> {
        self.wpd_prefix
            .as_ref()?
            .packet_by_id(pid)?
            .parse_style_data()
            .map(|d| d.name)
    }

    /// Format a Reveal Codes label for `tok` using document prefix metadata (such as style names,
    /// bookmark names, comment previews, note previews, counter names, and outline styles).
    pub fn reveal_label_for_token(&self, tok: &Token) -> Option<String> {
        let typed = tok.typed();
        let Token::RawVariable(v) = &*typed else {
            return None;
        };
        if v.bookmark_pid().is_some() {
            if let Some(bm) = self.wpd_prefix.as_ref().and_then(|p| p.bookmark_of(v)) {
                return Some(if bm.is_quickmark {
                    "[QuickMark]".to_string()
                } else if bm.is_selected && bm.is_selected_end {
                    format!("[Bookmark End: {}]", bm.name)
                } else if bm.is_selected {
                    format!("[Bookmark Start: {}]", bm.name)
                } else {
                    format!("[Bookmark: {}]", bm.name)
                });
            }
            return Some("[Bookmark]".to_string());
        }
        if let Some(pid) = v.comment_pid() {
            let preview = self.comment_text(pid).unwrap_or_default();
            let trimmed: String = preview.trim().chars().take(24).collect();
            return Some(if trimmed.is_empty() {
                "[Comment]".to_string()
            } else {
                format!("[Comment: {trimmed}]")
            });
        }
        if let Some((kind, pid)) = v.note_on() {
            let preview = self
                .subdocument_tokens(pid)
                .map(|toks| {
                    toks.iter()
                        .filter_map(|t| t.to_plain_text())
                        .collect::<String>()
                })
                .unwrap_or_default();
            let trimmed: String = preview.trim().chars().take(20).collect();
            return Some(if trimmed.is_empty() {
                format!("[{}]", kind.reveal_name())
            } else {
                format!("[{}: {trimmed}]", kind.reveal_name())
            });
        }
        if let Some((pid, _)) = v.outline_define() {
            let style = pid.and_then(|p| self.wpd_prefix.as_ref()?.outline_style_by_pid(p));
            return Some(match style {
                Some(style) => format!("[Outline: {}]", style.name),
                None => "[Outline]".to_string(),
            });
        }
        if let Some((pid, op)) = v.counter_op() {
            let def = self.wpd_prefix.as_ref().and_then(|p| p.counter_by_pid(pid))?;
            return Some(format!("[{}: {}]", op.label(), def.name));
        }
        if let Some((name, ..)) = v.ref_reveal_name() {
            use crate::refs::{RefCode, RefDefinition};
            let detail = match self.ref_code(v) {
                Some(RefCode::TocMark(level)) => level.to_string(),
                Some(RefCode::ListMark(s) | RefCode::ToaShort(s) | RefCode::Target(s)) => s,
                Some(RefCode::Subdoc(s) | RefCode::SubdocBegin(s) | RefCode::CrossRef(_, s)) => s,
                Some(RefCode::ToaFull { section, short_form, .. }) => format!("{section}; {short_form}"),
                Some(RefCode::IndexMark { heading, subheading }) if subheading.is_empty() => heading,
                Some(RefCode::IndexMark { heading, subheading }) => format!("{heading}; {subheading}"),
                Some(RefCode::Define(RefDefinition::Toc(d))) => format!("ToC,{}", d.num_levels),
                Some(RefCode::Define(RefDefinition::List(d))) => format!("List,{}", d.name),
                Some(RefCode::Define(RefDefinition::Index { .. })) => "Index".to_string(),
                Some(RefCode::Define(RefDefinition::Toa(d))) => format!("ToA,{}", d.section),
                Some(RefCode::LinkBegin(d)) if d.bookmark.is_empty() => d.target,
                Some(RefCode::LinkBegin(d)) => format!("{}#{}", d.target, d.bookmark),
                _ => String::new(),
            };
            return Some(if detail.is_empty() {
                format!("[{name}]")
            } else {
                format!("[{name}: {detail}]")
            });
        }
        let (kind, pid) = v.style_marker()?;
        let label = match kind {
            StyleMarkerKind::CharBeginOn | StyleMarkerKind::CharEndOn => "Char Style",
            StyleMarkerKind::ParaBeginOn1 | StyleMarkerKind::ParaEndOn => "Para Style",
            StyleMarkerKind::OpenOn => "Open Style",
            StyleMarkerKind::CharBeginOff
            | StyleMarkerKind::CharEndOff
            | StyleMarkerKind::ParaBeginOff1
            | StyleMarkerKind::ParaBeginOn2
            | StyleMarkerKind::ParaBeginOff2
            | StyleMarkerKind::ParaEndOff
            | StyleMarkerKind::OpenOff => return Some(String::new()),
        };
        if let Some(name) = pid.and_then(|id| self.style_name_by_pid(id)) {
            Some(format!("[{label}: {name}]"))
        } else if kind == StyleMarkerKind::OpenOn && v.open_style_system_number() == Some(0x21) {
            Some("[Open Style: InitialStyle]".to_string())
        } else {
            Some(format!("[{label}]"))
        }
    }

    /// Create a new Style Data (`0x30`) packet and return its 1-based prefix ID.
    ///
    /// When `off_tokens` is empty on a Character or Paragraph style, matching `AttrOff` tokens
    /// (and `Just:Left` when `on_tokens` sets justification) are synthesized automatically.
    pub fn create_style(
        &mut self,
        name: &str,
        kind: StyleKind,
        on_tokens: &[Token],
        off_tokens: &[Token],
    ) -> u16 {
        let resolved_off: Vec<Token> = if off_tokens.is_empty() && kind != StyleKind::Open {
            closing(on_tokens)
        } else {
            off_tokens.to_vec()
        };
        let (pid, _hash) = self.ensure_wpd_prefix_mut().add_style_data_packet(
            name,
            kind,
            on_tokens,
            &[],
            &[],
            &resolved_off,
        );
        pid
    }

    /// Ensure built-in `"Heading 1"`..=`"Heading 5"` exists in the prefix table and return its PID.
    pub fn ensure_builtin_heading_style(&mut self, level: u8) -> u16 {
        let lvl = level.clamp(1, 5);
        let name = format!("Heading {lvl}");
        if let Some(existing) = self.styles().into_iter().find(|s| s.name == name) {
            return existing.pid;
        }
        use Attribute::{Bold, Italic, Large, VeryLarge};
        let on = |attrs: &[Attribute]| attrs.iter().map(|a| Token::AttrOn(*a)).collect::<Vec<_>>();
        let indent = || vec![Token::RawVariable(RawVariableFunction::hard_left_indent())];
        let [mark, mark_end] = crate::refs::toc_mark(lvl);
        // The codes, the flags and the numbers of WP 8.1's own headings, as its files have them.
        let (attrs, mut on_part1, mut on_part2, flags, hash): (&[Attribute], _, _, u8, u16) = match lvl {
            1 => {
                let center = vec![Token::RawVariable(RawVariableFunction::center_on_margins())];
                (&[Bold, VeryLarge], on(&[Bold, VeryLarge]), center, 0x57, 0x7C66)
            }
            2 => (&[Bold, Large], on(&[Bold, Large]), Vec::new(), 0x57, 0xEBD9),
            3 => (&[Bold], on(&[Bold]), Vec::new(), 0x57, 0x2056),
            4 => (&[Bold], Vec::new(), [indent(), on(&[Bold])].concat(), 0x5F, 0xA937),
            _ => (&[Italic], Vec::new(), [indent(), on(&[Italic])].concat(), 0x5F, 0xC7B8),
        };
        if on_part2.is_empty() { &mut on_part1 } else { &mut on_part2 }.push(mark);
        let off_part2: Vec<Token> = attrs.iter().map(|a| Token::AttrOff(*a)).collect();
        let prefix = self.ensure_wpd_prefix_mut();
        let (pid, _) =
            prefix.add_style_data_packet(&name, StyleKind::Paragraph, &on_part1, &on_part2, &[mark_end], &off_part2);
        if let Some(packet) = prefix.packets.iter_mut().find(|p| p.id == pid) {
            packet.data[27] = flags;
            packet.data[28..30].copy_from_slice(&hash.to_le_bytes());
        }
        pid
    }

    /// End (exclusive) of the codes that start a paragraph style at `start`, or of those that end
    /// one. Unlike `expansion_end` this allows paragraph ends inside: WP 8.1 puts the paragraph's
    /// own Hard Return between `0xDD 0x08` and `0xDD 0x09`.
    fn para_style_codes_end(&self, start: usize) -> Option<usize> {
        let marker = |i: usize| match self.tokens.get(i) {
            Some(Token::RawVariable(v)) => v.style_marker().map(|m| m.0),
            _ => None,
        };
        let after = |from: usize, kind: StyleMarkerKind| {
            let end = (from..self.tokens.len()).find(|&i| marker(i) == Some(kind))?;
            Some(end + 1)
        };
        match marker(start)? {
            StyleMarkerKind::ParaBeginOn1 => {
                let end = after(start, StyleMarkerKind::ParaBeginOff1)?;
                match marker(end) {
                    Some(StyleMarkerKind::ParaBeginOn2) => after(end, StyleMarkerKind::ParaBeginOff2),
                    _ => Some(end),
                }
            }
            StyleMarkerKind::ParaEndOn => after(start, StyleMarkerKind::ParaEndOff),
            _ => None,
        }
    }

    /// End (exclusive) of the deleted text that WP 8.1 keeps for its own undo from token `start`,
    /// between `0xF1 0x00` and `0xF1 0x01`. It is not part of the document.
    fn undo_text_end(&self, start: usize) -> Option<usize> {
        let mark = |i: usize| match self.tokens.get(i) {
            Some(Token::RawFixed { code: 0xF1, payload }) => payload.first().copied(),
            _ => None,
        };
        if mark(start) != Some(0) {
            return None;
        }
        let mut depth = 0usize;
        for i in start..self.tokens.len() {
            match mark(i) {
                Some(0) => depth += 1,
                Some(1) => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return Some(i + 1);
            }
        }
        None
    }

    /// Paragraphs touched by `[lo, hi)`: the range of each up to its end code, extended over
    /// style end codes that reach beyond it. When there are several, only those with visible
    /// text are returned.
    fn paragraphs_in(&self, lo: usize, hi: usize) -> Vec<std::ops::Range<usize>> {
        let len = self.tokens.len();
        // Behind the Hard Return in the end codes of a style the next paragraph begins.
        let lo = match self.style_codes_around(lo) {
            Some(codes) if (codes.start..lo).any(|i| self.tokens[i].is_paragraph_end()) => codes.end,
            _ => lo,
        };
        // An empty range at the start of a paragraph, as on an empty line, is in that paragraph.
        let hi = hi.max(lo + 1);
        let mut out = Vec::new();
        let mut start = self.min_cursor();
        let mut i = start;
        loop {
            if let Some(after) = self.undo_text_end(i) {
                i = after;
                continue;
            }
            let codes = self.para_style_codes_end(i);
            let ends = |i: usize| self.tokens.get(i).is_none_or(Token::is_paragraph_end);
            let is_end = matches!(self.tokens.get(i), Some(Token::RawVariable(v))
                if v.subgroup == 0x08);
            // Text before and behind a generated list, or before the definition of one, is on
            // lines of its own. WP 8.1 hangs on a style that reaches over such a definition.
            let list_edge = match self.tokens.get(i) {
                Some(Token::RawVariable(v)) if v.group == 0xD3 && v.subgroup == 0x16 => Some(i),
                Some(Token::RawVariable(v)) if v.group == 0xD3 && v.subgroup == 0x09 => Some(i + 1),
                _ => None,
            };
            let list_edge = list_edge.filter(|&at| {
                let text = |t: &Token| t.to_plain_text().is_some_and(|c| c != '\n');
                let end = (at..len).find(|&k| self.tokens[k].is_paragraph_end()).unwrap_or(len);
                let style_kind = |t: &Token| match t {
                    Token::RawVariable(v) => v.style_marker().map(|m| m.0),
                    _ => None,
                };
                let open = self.tokens.iter_range(start..at).filter_map(style_kind).fold(false, |open, kind| match kind {
                    StyleMarkerKind::ParaBeginOn1 => true,
                    StyleMarkerKind::ParaEndOff => false,
                    _ => open,
                });
                !open && self.tokens.iter_range(start..at).any(text) && (at == i || self.tokens.iter_range(at..end).any(text))
            });
            let (end, next) = match codes {
                _ if list_edge.is_some() => (list_edge.unwrap_or(i), list_edge.unwrap_or(i)),
                Some(after) if is_end && (i..after).any(ends) => (after, after),
                Some(after) => {
                    i = after;
                    continue;
                }
                None if ends(i) => (i, i + 1),
                None => {
                    i += 1;
                    continue;
                }
            };
            if next > lo || next > len {
                out.push(start..end);
            }
            if next >= hi || next > len {
                break;
            }
            start = next;
            i = next;
        }
        let has_text = |p: &std::ops::Range<usize>| {
            self.tokens
                .iter_range(p.clone())
                .any(|t| t.to_plain_text().is_some_and(|c| c != '\n'))
        };
        // In front of the first cell of a table there is no paragraph, only the table's definition.
        let is_definition = |p: &std::ops::Range<usize>| {
            self.tokens.iter_range(p.clone()).any(|t| matches!(t, Token::RawVariable(v) if v.is_table_def_on()))
        };
        if out.iter().any(has_text) {
            out.retain(has_text);
        } else {
            out.retain(|p| !is_definition(p));
            out.truncate(1);
        }
        out
    }

    /// Put `open` .. `close` around one paragraph, replacing any paragraph style it already has.
    /// Page, column, line and number setting codes before its text stay in front, where WP 8.1 has
    /// them: it drops the document's last character if an outline definition is inside.
    fn set_paragraph_style(
        &mut self,
        para: std::ops::Range<usize>,
        open: &[Token],
        close: &[Token],
    ) {
        let is_setting = |t: &Token| match t {
            Token::MarginLeft(_) | Token::MarginRight(_) => true,
            Token::MarginTop(_) | Token::MarginBottom(_) => true,
            Token::RawVariable(v) => matches!(v.group, 0xD1 | 0xD2 | 0xD3 | 0xD6 | 0xD8),
            _ => false,
        };
        // The style starts after the last setting code that precedes all text.
        let mut style_start = para.start;
        let mut i = para.start;
        while i < para.end {
            match (&self.tokens[i], self.undo_text_end(i).or(self.para_style_codes_end(i))) {
                (_, Some(after)) => i = after,
                (Token::RawVariable(v), None) if v.expansion_pair().is_some() => break,
                (t, None) if t.to_plain_text().is_some() => break,
                (t, None) => {
                    i += 1;
                    if is_setting(t) {
                        style_start = i;
                    }
                }
            }
        }
        let mut new = Vec::new();
        let mut opened = false;
        let mut cursor = 0;
        let mut end_codes = Vec::new();
        let mut i = para.start;
        while i < para.end {
            let undo_text = self.undo_text_end(i);
            let old_style = self.para_style_codes_end(i);
            let next = undo_text.or(old_style).unwrap_or(i + 1).min(para.end);
            if !opened && i >= style_start {
                new.extend_from_slice(open);
                opened = true;
                if self.cursor >= i {
                    cursor = new.len();
                }
            }
            match old_style {
                None => new.extend(self.tokens.iter_range(i..next).cloned()),
                Some(_) if next == para.end => {
                    end_codes = (i..next)
                        .map(|k| self.tokens[k].clone())
                        .filter(Token::is_paragraph_end)
                        .collect();
                }
                Some(_) => {}
            }
            if self.cursor >= next {
                cursor = new.len();
            }
            i = next;
        }
        if !opened {
            new.extend_from_slice(open);
        }
        // On an empty line the cursor stays inside the style, where typing goes on.
        if para.is_empty() {
            cursor = new.len();
        }
        new.extend_from_slice(close);
        new.append(&mut end_codes);
        if self.cursor > para.end || (self.cursor == para.end && !para.is_empty()) {
            self.cursor = self.cursor - para.len() + new.len();
        } else if self.cursor >= para.start {
            self.cursor = para.start + cursor;
        }
        let new_len = new.len();
        let strays = self.mark_belongs_to_code(para.start);
        self.splice_tokens_raw(para.start, para.end, new);
        self.drop_orphan_attribute_codes(para.start, para.start + new_len);
        self.hold_returns(para.start, para.start + new_len);
        self.settle_aligned_text(para.start, para.start, strays);
    }

    /// Take from `[lo, hi)` every Off code of the text that has no On code before it, together
    /// with the On code that followed it. Such a pair switched off an attribute of a paragraph
    /// style; when the style goes or changes, the pair has nothing to switch.
    pub(crate) fn drop_orphan_attribute_codes(&mut self, lo: usize, hi: usize) {
        let hi = hi.min(self.tokens.len());
        let mut depth = [0usize; 32];
        let mut hidden = 0usize;
        let mut codes = block_edit::StyleCodes::default();
        let mut pending = [0usize; 32];
        let mut drop = Vec::new();
        for (i, tok) in self.tokens.iter_range(0..hi).enumerate() {
            match Self::undo_mark(tok) {
                Some(0) => hidden += 1,
                Some(1) => hidden = hidden.saturating_sub(1),
                _ => {}
            }
            let own = !codes.holds(tok) && i >= lo;
            if hidden > 0 {
                continue;
            }
            match tok {
                Token::AttrOn(a) => {
                    let slot = a.to_wpd_code() as usize & 31;
                    if own && pending[slot] > 0 {
                        pending[slot] -= 1;
                        drop.push(i);
                    } else {
                        depth[slot] += 1;
                    }
                }
                Token::AttrOff(a) => {
                    let slot = a.to_wpd_code() as usize & 31;
                    if depth[slot] > 0 {
                        depth[slot] -= 1;
                    } else if own {
                        pending[slot] += 1;
                        drop.push(i);
                    }
                }
                _ => {}
            }
        }
        for &i in drop.iter().rev() {
            self.remove_token_raw(i);
            if self.cursor > i {
                self.cursor -= 1;
            }
        }
    }

    /// Apply a Character, Paragraph, or Open style to `[start, end)` using live WP 8.1's inline
    /// expanded formatting layout (`0xDD 0x00..0x0B`).
    ///
    /// A Paragraph style is applied to every paragraph touched by the range, each with its own
    /// codes: WP 8.1 hangs on or drops text from one such style around several paragraphs.
    pub fn apply_style_to_range(&mut self, pid: u16, start: usize, end: usize) -> bool {
        let Some(def) = self
            .wpd_prefix
            .as_ref()
            .and_then(|p| p.packet_by_id(pid))
            .and_then(|pkt| pkt.parse_style_data())
        else {
            return false;
        };

        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).clamp(min, len);
        let hi = start.max(end).clamp(min, len);

        if def.kind == StyleKind::Open {
            self.set_cursor(lo);
            return self.insert_open_style(pid);
        }

        let mut open_seq = Vec::new();
        let mut close_seq = Vec::new();
        match def.kind {
            StyleKind::Character => {
                open_seq.push(Token::RawVariable(
                    RawVariableFunction::style_char_begin_on(pid, def.hash),
                ));
                open_seq.extend(def.on_part1);
                open_seq.extend(def.on_part2);
                open_seq.push(Token::RawVariable(
                    RawVariableFunction::style_char_begin_off(),
                ));
                close_seq.push(Token::RawVariable(
                    RawVariableFunction::style_char_end_on(pid, def.hash),
                ));
                close_seq.extend(def.off_part1);
                close_seq.extend(def.off_part2);
                close_seq.push(Token::RawVariable(
                    RawVariableFunction::style_char_end_off(),
                ));
            }
            StyleKind::Paragraph => {
                open_seq = RawVariableFunction::para_style_on_tokens(&def);
                close_seq = RawVariableFunction::para_style_off_tokens(&def);
            }
            StyleKind::Open => unreachable!(),
        }

        if def.kind == StyleKind::Paragraph {
            for para in self.paragraphs_in(lo, hi).into_iter().rev() {
                self.set_paragraph_style(para, &open_seq, &close_seq);
            }
            self.settle_formats();
            return true;
        }

        let open_len = open_seq.len();
        let close_len = close_seq.len();
        let (lo, hi) = self.cover_whole_units(lo, hi);
        let (lo, hi) = self.cover_style_codes(lo, hi);
        for (lo, hi) in self.cell_parts(lo, hi).into_iter().rev() {
            // The end codes of a heading stay behind those of the text in it.
            let hi = match self.paragraph_style_end_at(hi.saturating_sub(1)) {
                Some(codes) if codes.start > lo => codes.start,
                _ => hi,
            };
            self.splice_tokens_raw(hi, hi, close_seq.clone());
            self.splice_tokens_raw(lo, lo, open_seq.clone());
            if self.cursor >= hi {
                self.cursor += open_len + close_len;
            } else if self.cursor >= lo {
                self.cursor += open_len;
            }
        }
        self.settle_formats();
        true
    }

    /// Insert an Open Style (`0xDD 0x0A ... 0xDD 0x0B`) expansion at the cursor.
    pub fn insert_open_style(&mut self, pid: u16) -> bool {
        let Some(def) = self
            .wpd_prefix
            .as_ref()
            .and_then(|p| p.packet_by_id(pid))
            .and_then(|pkt| pkt.parse_style_data())
        else {
            return false;
        };
        // WP writes no system number where a style is switched on in the text.
        let sys_num = 0xFF;
        let mut seq = Vec::new();
        seq.push(Token::RawVariable(RawVariableFunction::style_open_on(
            pid, def.hash, sys_num,
        )));
        // WP's styles of notes and boxes begin with that of the document; in the text it is left out.
        let nested = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_open_style_on() || v.is_open_style_off());
        seq.extend(def.on_part1.into_iter().chain(def.on_part2).filter(|t| !nested(t)));
        seq.push(Token::RawVariable(RawVariableFunction::style_open_off()));
        self.insert_tokens(&seq);
        true
    }

    /// Update an existing style's `0x30` packet and refresh any matching inline `0xDD` spans.
    pub fn update_style(
        &mut self,
        pid: u16,
        on_tokens: &[Token],
        off_tokens: &[Token],
    ) -> bool {
        let kind = match self
            .wpd_prefix
            .as_ref()
            .and_then(|p| p.packet_by_id(pid))
            .and_then(|pkt| pkt.parse_style_data())
        {
            Some(d) => d.kind,
            None => return false,
        };
        let resolved_off: Vec<Token> = if off_tokens.is_empty() && kind != StyleKind::Open {
            closing(on_tokens)
        } else {
            off_tokens.to_vec()
        };
        self.update_style_parts(pid, on_tokens, &[], &resolved_off)
    }

    /// [`Self::update_style`] with both start parts of a paragraph style.
    pub(crate) fn update_style_parts(&mut self, pid: u16, on_tokens: &[Token], second: &[Token], resolved_off: &[Token]) -> bool {
        let whole = [on_tokens, second].concat();
        self.snapshot_prefix_replace_if_capturing();
        let ok = self
            .wpd_prefix
            .as_mut()
            .is_some_and(|p| p.update_style_data_packet(pid, on_tokens, second, &[], resolved_off));
        if !ok {
            return false;
        }
        self.note_prefix_mutated();
        // Keep inline expanded tokens synchronized with the updated style definition.
        let mut i = 0usize;
        while i < self.tokens.len() {
            let marker = match &self.tokens[i] {
                Token::RawVariable(v) => v.style_marker(),
                _ => None,
            };
            let (end_kind, replacement) = match marker {
                Some((StyleMarkerKind::CharBeginOn, Some(p))) if p == pid => {
                    (StyleMarkerKind::CharBeginOff, whole.as_slice())
                }
                Some((StyleMarkerKind::CharEndOn, Some(p))) if p == pid => {
                    (StyleMarkerKind::CharEndOff, resolved_off)
                }
                Some((StyleMarkerKind::ParaBeginOn1, Some(p))) if p == pid => {
                    (StyleMarkerKind::ParaBeginOff1, on_tokens)
                }
                Some((StyleMarkerKind::ParaBeginOn2, Some(p))) if p == pid => {
                    (StyleMarkerKind::ParaBeginOff2, second)
                }
                Some((StyleMarkerKind::ParaEndOn, Some(p))) if p == pid => {
                    (StyleMarkerKind::ParaEndOff, resolved_off)
                }
                Some((StyleMarkerKind::OpenOn, Some(p))) if p == pid => {
                    (StyleMarkerKind::OpenOff, whole.as_slice())
                }
                _ => {
                    i += 1;
                    continue;
                }
            };
            if let Some(rel_end) = self.tokens.iter_range(i + 1..self.tokens.len()).position(|t| {
                matches!(
                    t,
                    Token::RawVariable(v) if matches!(v.style_marker(), Some((k, _)) if k == end_kind)
                )
            }) {
                let span_start = i + 1;
                let span_end = span_start + rel_end;
                let old_len = rel_end;
                // The paragraph's own Hard Return can stand in the end codes, with WP's marks.
                let mut replacement = replacement.to_vec();
                if end_kind == StyleMarkerKind::ParaEndOff {
                    let own = |t: &&Token| t.is_paragraph_end() || t.is_unseen_mark();
                    replacement.extend(self.tokens.iter_range(span_start..span_end).filter(own).cloned());
                }
                let new_len = replacement.len();
                self.splice_tokens_raw(span_start, span_end, replacement);
                if self.cursor >= span_end {
                    if new_len >= old_len {
                        self.cursor += new_len - old_len;
                    } else {
                        self.cursor = self.cursor.saturating_sub(old_len - new_len);
                    }
                } else if self.cursor > span_start {
                    self.cursor = (span_start + new_len).min(self.tokens.len());
                }
                i = span_start + new_len + 1;
            } else {
                i += 1;
            }
        }
        self.cursor = self.cursor.clamp(self.min_cursor(), self.tokens.len());
        self.settle_formats();
        true
    }

    // ---- Extended Document Summary (0x12) (Phase 5 M4) ----

    /// Return the decoded Extended Document Summary (`0x12`) packet, if present.
    pub fn document_summary(&self) -> Option<crate::wpd::DocumentSummary> {
        self.wpd_prefix.as_ref().and_then(|p| p.document_summary())
    }

    /// Store or update the Extended Document Summary (`0x12`) packet and return its PID.
    pub fn set_document_summary(&mut self, summary: &crate::wpd::DocumentSummary) -> u16 {
        self.snapshot_prefix_replace_if_capturing();
        self.ensure_wpd_prefix_mut().set_document_summary(summary)
    }

    pub fn delete_document_summary(&mut self) {
        self.snapshot_prefix_replace_if_capturing();
        self.ensure_wpd_prefix_mut().clear_packets(&[crate::wpd::PACKET_EXTENDED_DOC_SUMMARY]);
    }

    /// Insert a Justification (`0xD3 0x05`) token at the cursor.
    pub fn insert_justification(&mut self, just: crate::layout::Justification) {
        self.insert_token(Token::RawVariable(RawVariableFunction::justification(
            just.to_wpd_code(),
        )));
    }

    /// Insert a Line Spacing (`0xD3 0x01`) token at the cursor (clamped to `0.5..=8.0`).
    pub fn insert_line_spacing(&mut self, spacing: f64) {
        let clamped = spacing.clamp(0.5, 8.0);
        let fp16 = (clamped * 65_536.0).round() as u32;
        self.insert_token(Token::RawVariable(RawVariableFunction::line_spacing(fp16)));
    }

    // ---- Phase 9 M1: WP Charsets, Tabs, Indents, Hyphenation, Keep Together, Center Page, Advance, Delay ----

    /// Insert a WordPerfect extended character `(set, char_num)` (`0xF0` token; ASCII for printable set 0).
    pub fn insert_wp_char(&mut self, set: u8, char_num: u8) {
        if set == 0 && (32..=126).contains(&char_num) {
            self.insert_token(Token::Char(char_num as char));
        } else {
            self.insert_token(Token::ExtendedChar { set, char_num });
        }
    }

    /// Insert a Tab Set (`0xD3 0x04`) definition at the cursor.
    pub fn insert_tab_set(&mut self, def: &crate::codes::TabSetDef) {
        self.insert_token(Token::RawVariable(RawVariableFunction::tab_set(def)));
    }

    /// Insert a `0xE0` Tab, Indent, Back Tab, Center on Margins, or Flush Right action code.
    pub fn insert_tab_action(&mut self, action: crate::codes::TabAction) {
        if self.toggle_dot_leader_of_alignment(action) {
            return;
        }
        self.insert_token(Token::RawVariable(RawVariableFunction::tab_action_code(
            action,
        )));
    }

    /// Insert a hard left tab (`0xE0 0x10`, `[Hd Left Tab]`), as WP's Other Codes dialog does.
    /// The Tab key writes `0xE0 0x11`.
    pub fn insert_hard_left_tab(&mut self) {
        self.insert_token(Token::RawVariable(RawVariableFunction::new(0xE0, 0x10, vec![0x00, 0x00, 0x00])));
    }

    /// Insert a Hanging Indent (`[Hd Left Ind]` followed by `[Hd Back Tab]`) at the cursor.
    pub fn insert_hanging_indent(&mut self) {
        self.insert_tab_action(crate::codes::TabAction::LeftIndent);
        self.insert_tab_action(crate::codes::TabAction::BackTab);
    }

    /// Insert a Decimal/Align Character (`0xD4 0x00`) token at the cursor.
    pub fn insert_decimal_align_char(&mut self, ch: char) {
        let code = |before| RawVariableFunction::decimal_align_char_code_after(ch, before);
        self.insert_setting(ch, '.', RawVariableFunction::decimal_align_char, code);
    }

    /// Underline spaces, or with `tabs` tabs, in underlined text from the cursor on, or stop it.
    /// Without a code spaces are underlined and tabs are not.
    pub fn insert_underline_gaps(&mut self, tabs: bool, on: bool) {
        let read = |v: &RawVariableFunction| v.underlines_gaps().filter(|g| g.0 == tabs).map(|g| g.1);
        self.insert_setting(on, !tabs, read, |before| RawVariableFunction::underline_gaps_code(tabs, on, before));
    }

    /// Whether spaces and tabs are underlined at the cursor, in underlined text.
    pub fn underline_gaps(&self) -> [bool; 2] {
        [false, true].map(|tabs| {
            let read = |v: &RawVariableFunction| v.underlines_gaps().filter(|g| g.0 == tabs).map(|g| g.1);
            self.last_code(read).unwrap_or(!tabs)
        })
    }

    /// Insert a Thousands Separator (`0xD4 0x01`): tables behind it write their numbers with `ch`.
    pub fn insert_thousands_separator(&mut self, ch: char) {
        let code = |before| RawVariableFunction::thousands_separator_code(ch, before);
        self.insert_setting(ch, ',', RawVariableFunction::thousands_separator, code);
    }

    /// Insert `[Kern]` (`0xD4 0x16`). WP 8.1 sets no text differently for it.
    pub fn insert_kerning(&mut self, on: bool) {
        let read = |v: &RawVariableFunction| {
            let nd = v.non_deletable_and_deletable().filter(|_| (v.group, v.subgroup) == (0xD4, 0x16))?.0;
            nd.first().map(|&on| on != 0)
        };
        let code = |before| RawVariableFunction::new(0xD4, 0x16, vec![0x00, 0x01, 0x00, u8::from(on), u8::from(before)]);
        self.insert_setting(on, false, read, code);
    }

    /// Insert the code that sets something to `value` from the cursor on; `code` makes it from
    /// the value before. As in the files of WP 8.1, it takes the place of such a code that has
    /// no text behind it yet, and there is none that changes nothing.
    fn insert_setting<T: PartialEq>(
        &mut self,
        value: T,
        default: T,
        read: impl Fn(&RawVariableFunction) -> Option<T>,
        code: impl Fn(T) -> RawVariableFunction,
    ) {
        self.leave_expansion();
        let min = self.min_cursor();
        let mut at = self.cursor;
        while at > min {
            at -= 1;
            match &self.tokens[at] {
                Token::AttrOn(_) | Token::AttrOff(_) => {}
                Token::RawVariable(v) if read(v).is_some() => {
                    self.remove_token_raw(at);
                    self.cursor -= 1;
                }
                Token::RawVariable(v) if v.group == 0xD4 && matches!(v.subgroup, 0x00..=0x03 | 0x16) => {}
                _ => break,
            }
        }
        let before = self.last_code(read).unwrap_or(default);
        if before != value {
            self.insert_token(Token::RawVariable(code(before)));
        }
    }

    /// What `read` finds in the last code in front of the cursor that it knows.
    pub(crate) fn last_code<T>(&self, read: impl Fn(&RawVariableFunction) -> Option<T>) -> Option<T> {
        self.tokens.iter_range(0..self.cursor).rev().find_map(|t| match t {
            Token::RawVariable(v) => read(v),
            _ => None,
        })
    }

    /// Insert a Dot Leader specification (`0xD4 0x1E`) token at the cursor.
    pub fn insert_dot_leader(&mut self, ch: char, spaces: u8) {
        self.insert_token(Token::RawVariable(RawVariableFunction::dot_leader_code(
            ch, spaces,
        )));
    }

    /// Insert a Hyphenation On/Off (`0xD3 0x06`) token at the cursor.
    pub fn insert_hyphenation(&mut self, enabled: bool) {
        self.insert_token(Token::RawVariable(RawVariableFunction::hyphenation_code(
            enabled,
        )));
    }

    /// Insert Left (`0xD3 0x02`) and Right (`0xD3 0x03`) H-Zone percentage tokens at the cursor.
    pub fn insert_hzone(&mut self, left_pct: u8, right_pct: u8) {
        self.insert_token(Token::RawVariable(RawVariableFunction::hzone_left_code(
            left_pct,
        )));
        self.insert_token(Token::RawVariable(RawVariableFunction::hzone_right_code(
            right_pct,
        )));
    }

    /// Insert a Soft Hyphen (`0x82`) at the cursor.
    pub fn insert_soft_hyphen(&mut self) {
        self.insert_token(Token::RawSingleByte(crate::codes::HYPH_SOFT));
    }

    /// Insert a non-breaking Hard Hyphen (`0x84`) at the cursor.
    pub fn insert_hard_hyphen(&mut self) {
        self.insert_token(Token::RawSingleByte(crate::codes::HYPH_HARD));
    }

    /// Insert a Hyphenation Soft Return (`0x86`) at the cursor.
    pub fn insert_hyphenation_soft_return(&mut self) {
        self.insert_token(Token::RawSingleByte(crate::codes::HYPH_SOFT_RETURN));
    }

    /// Insert a Cancel Hyphenation (`0x90`) token at the cursor.
    pub fn insert_cancel_hyphenation(&mut self) {
        self.insert_token(Token::RawSingleByte(crate::codes::HYPH_CANCEL));
    }

    /// Insert a Widow/Orphan On/Off (`0xD1 0x06`) token at the cursor.
    pub fn insert_widow_orphan(&mut self, enabled: bool) {
        self.insert_token(Token::RawVariable(RawVariableFunction::widow_orphan_code(
            enabled,
        )));
    }

    /// Insert a Conditional End of Page (`0xD4 0x1F`) token at the cursor.
    pub fn insert_cond_eop(&mut self, lines: u8) {
        self.insert_token(Token::RawVariable(RawVariableFunction::cond_eop_code(
            lines,
        )));
    }

    /// Insert a Block Protect On (`0xD4 0x26`) or Off (`0xD4 0x27`) token at the cursor.
    pub fn insert_block_protect(&mut self, on: bool) {
        self.insert_token(Token::RawVariable(RawVariableFunction::block_protect_code(
            on,
        )));
    }

    /// Insert a Center Current Page (`0xD1 0x04`) or Center Pages (`0xD1 0x05`) token at the cursor.
    pub fn insert_center_page(&mut self, mode: crate::codes::CenterPageMode) {
        self.insert_token(Token::RawVariable(RawVariableFunction::center_page_code(
            mode,
        )));
    }

    /// Insert a Horizontal (`0xD4 0x04`) or Vertical (`0xD4 0x05`) Advance token at the cursor.
    pub fn insert_advance(&mut self, kind: crate::codes::AdvanceKind, amount_wpu: i32) {
        self.insert_token(Token::RawVariable(RawVariableFunction::advance_code(
            kind, amount_wpu,
        )));
    }

    /// Append a type-`0x08` subdocument packet containing `deferred_tokens` and insert its
    /// Delay Codes (`0xD1 0x15`) reference at the cursor.
    pub fn insert_delay_codes(&mut self, pages_to_delay: u16, deferred_tokens: &[Token]) -> u16 {
        let pid = self
            .ensure_wpd_prefix_mut()
            .add_subdocument_packet(deferred_tokens);
        self.insert_token(Token::RawVariable(RawVariableFunction::delay_codes_code(
            pid,
            pages_to_delay,
        )));
        pid
    }

    /// Return the active `TabSetDef` governing the current cursor position (or default `0.5"` stops).
    pub fn active_tab_set_at_cursor(&self) -> crate::codes::TabSetDef {
        let end = self.cursor.min(self.tokens.len());
        for i in (0..end).rev() {
            if let Token::RawVariable(rv) = &self.tokens[i] {
                if let Some(ts) = rv.tab_set_def() {
                    return ts;
                }
            }
        }
        crate::codes::TabSetDef::default()
    }

    // ---- Find, Replace & Case Conversion (Phase 5 M4) ----

    /// Search visible document text across formatting tokens starting from `start_pos`. Numbers
    /// and bullets that WP 8.1 generates are not text and never match.
    /// Returns exact `(start_tok, end_tok)` token bounds covering the match.
    pub fn find_text(
        &self,
        needle: &str,
        start_pos: usize,
        opts: FindOptions,
    ) -> Option<(usize, usize)> {
        if needle.is_empty() {
            return None;
        }
        let fold = |c: char| match opts.case_sensitive {
            true => c,
            false => c.to_lowercase().next().unwrap_or(c),
        };
        let needle: Vec<char> = needle.chars().map(fold).collect();
        let is_word_char = |c: char| c.is_alphanumeric() || c == '_';

        // The last characters read, as many as are searched for, and the one in front of them. The
        // whole text of a long document would take many times its size.
        let mut window: VecDeque<(usize, char)> = VecDeque::with_capacity(needle.len() + 1);
        let mut before: Option<char> = None;
        // The match to take if there is none on the wanted side of `start_pos`, and the last one
        // in front of it.
        let mut other_side = None;
        let mut last_in_front = None;
        let mut text = self.visible_chars().peekable();
        while let Some(item) = text.next() {
            window.push_back(item);
            if window.len() > needle.len() {
                before = window.pop_front().map(|w| w.1);
            }
            let first = window[0].0;
            if opts.backward && first >= start_pos && last_in_front.is_some() {
                return last_in_front;
            }
            if window.len() < needle.len() || !window.iter().map(|w| fold(w.1)).eq(needle.iter().copied()) {
                continue;
            }
            let after = text.peek().map(|t| t.1);
            if opts.whole_word && (before.is_some_and(is_word_char) || after.is_some_and(is_word_char)) {
                continue;
            }
            let span = Some((first, item.0 + 1));
            match (opts.backward, first < start_pos) {
                (false, false) => return span,
                (false, true) if other_side.is_none() => other_side = span,
                (false, true) => {}
                (true, true) => last_in_front = span,
                (true, false) => other_side = span,
            }
        }
        last_in_front.or(other_side.filter(|_| opts.wrap))
    }

    /// The characters of the text as they are searched, with their tokens. A number that WP 8.1
    /// shows separates the text before it from the text after it and is given as one `\0`.
    fn visible_chars(&self) -> impl Iterator<Item = (usize, char)> + '_ {
        let len = self.tokens.len();
        let mut idx = self.min_cursor();
        std::iter::from_fn(move || {
            while idx < len {
                let at = idx;
                // Deleted text that WP keeps for its own undo is not part of the document.
                if Self::undo_mark(&self.tokens[at]) == Some(0) {
                    idx = self.undo_text_end(at).unwrap_or(len);
                } else if let Some(end) = self.expansion_end(at) {
                    idx = end;
                    if self.tokens.iter_range(at..end).any(|t| t.to_plain_text().is_some()) {
                        return Some((at, '\0'));
                    }
                } else {
                    idx += 1;
                    if let Some(ch) = self.tokens[at].to_plain_text() {
                        return Some((at, ch));
                    }
                }
            }
            None
        })
    }

    /// Replace `[start, end)` with plain text while keeping surrounding paired attributes balanced.
    /// Returns the new `(inserted_start, inserted_end)` token bounds.
    pub fn replace_range_with_text(
        &mut self,
        start: usize,
        end: usize,
        replacement: &str,
    ) -> (usize, usize) {
        self.delete_range(start, end);
        let ins_start = self.cursor;
        self.insert_str(replacement);
        self.typed_last = None;
        (ins_start, self.cursor)
    }

    /// The next typed text is not one change with what came before.
    pub(crate) fn forget_typed(&mut self) {
        self.typed_last = None;
    }

    /// Replace every occurrence matching `needle` according to `opts`, returning replacement count.
    pub fn replace_all(&mut self, needle: &str, replacement: &str, opts: FindOptions) -> usize {
        if needle.is_empty() {
            return 0;
        }
        let fwd_opts = FindOptions {
            case_sensitive: opts.case_sensitive,
            whole_word: opts.whole_word,
            backward: false,
            wrap: false,
        };
        let mut count = 0usize;
        let mut pos = self.min_cursor();
        while let Some((lo, hi)) = self.find_text(needle, pos, fwd_opts) {
            let len_before = self.tokens.len();
            let (start, new_end) = self.replace_range_with_text(lo, hi, replacement);
            count += 1;
            // Never search the same text again, even if nothing could be deleted.
            let kept_all = self.tokens.len() == len_before + (new_end - start);
            pos = if kept_all { hi + (new_end - start) } else { new_end };
            if pos >= self.tokens.len() {
                break;
            }
        }
        count
    }

    /// Convert visible text characters within `[start, end)` to Uppercase, Lowercase, or Initial Caps.
    /// Returns `true` if any token changed.
    pub fn convert_case_range(&mut self, start: usize, end: usize, mode: CaseMode) -> bool {
        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).clamp(min, len);
        let hi = start.max(end).clamp(min, len);
        if lo == hi {
            return false;
        }
        let mut changed = false;
        let mut at_word_start = true;
        let mut updated: Vec<Token> = Vec::with_capacity(hi - lo);
        for tok in self.tokens.iter_range(lo..hi) {
            match tok {
                Token::Char(ch) => {
                    let new_ch = match mode {
                        CaseMode::Upper => ch.to_uppercase().next().unwrap_or(*ch),
                        CaseMode::Lower => ch.to_lowercase().next().unwrap_or(*ch),
                        CaseMode::InitialCap => {
                            if at_word_start && ch.is_alphabetic() {
                                at_word_start = false;
                                ch.to_uppercase().next().unwrap_or(*ch)
                            } else if ch.is_alphabetic() || *ch == '\'' {
                                at_word_start = false;
                                ch.to_lowercase().next().unwrap_or(*ch)
                            } else {
                                at_word_start = true;
                                *ch
                            }
                        }
                    };
                    if mode != CaseMode::InitialCap {
                        at_word_start = !ch.is_alphanumeric();
                    }
                    if new_ch != *ch {
                        changed = true;
                    }
                    updated.push(Token::Char(new_ch));
                }
                other => {
                    if other.is_line_break() || other.is_tab() || matches!(other, Token::HardSpace) {
                        at_word_start = true;
                    }
                    updated.push(other.clone());
                }
            }
        }
        if changed {
            self.splice_tokens_raw(lo, hi, updated);
        }
        changed
    }

    // ---- Phase 9 M2: Notes, Watermarks, Comments, Bookmarks, Hyperlinks, Outlines, Counters, Lists, Subdocs ----

    /// Replace all editable body tokens (strictly after `min_cursor()`) while preserving
    /// any leading `[Open Style: InitialStyle]` prefix and recording undo/dirty tracking.
    pub fn replace_body_tokens_preserving_prefix(&mut self, new_body: Vec<Token>) {
        let min = self.min_cursor();
        let len = self.tokens.len();
        self.splice_tokens_raw(min, len, new_body);
        self.cursor = self.cursor.clamp(min, self.tokens.len());
    }

    /// Atomically replace the document's `WpdPrefix` and editable body tokens (used by Master
    /// Document expand with undo capture).
    pub fn replace_wpd_prefix_and_body(&mut self, new_prefix: WpdPrefix, new_body: Vec<Token>) {
        self.snapshot_prefix_replace_if_capturing();
        self.wpd_prefix = Some(new_prefix);
        self.note_prefix_mutated();
        self.replace_body_tokens_preserving_prefix(new_body);
    }

    fn insert_note_internal(&mut self, kind: crate::codes::NoteKind, body_tokens: &[Token]) -> u16 {
        let num_kind = kind.inline_number();
        let has_inline_num = body_tokens.iter().any(|t| {
            matches!(t, Token::RawVariable(rv) if rv.inline_number_on() == Some(num_kind))
        });
        let mut sub_toks = if has_inline_num { Vec::new() } else { self.note_start_codes(kind) };
        sub_toks.extend(body_tokens.iter().cloned());
        let pid = self.ensure_wpd_prefix_mut().add_subdocument_packet(&sub_toks);
        let mut seq = vec![Token::RawVariable(RawVariableFunction::note_on_code(kind, pid))];
        seq.extend(self.note_reference_codes(kind));
        seq.push(Token::RawVariable(RawVariableFunction::note_off_code(kind)));
        self.insert_tokens(&seq);
        pid
    }

    /// The codes of a note with this text and WP's standard numbers, and the number of the packet
    /// that holds it. For a document that is being built; [`Self::insert_footnote`] follows its styles.
    pub(crate) fn note_tokens(
        prefix: &mut WpdPrefix,
        kind: crate::codes::NoteKind,
        body_tokens: &[Token],
    ) -> (u16, Vec<Token>) {
        let num_kind = kind.inline_number();
        let has_inline_num = body_tokens.iter().any(|t| {
            matches!(t, Token::RawVariable(rv) if rv.inline_number_on() == Some(num_kind))
        });
        let mut sub_toks = Vec::with_capacity(body_tokens.len() + 6);
        if !has_inline_num {
            sub_toks.push(Token::AttrOn(Attribute::Superscript));
            sub_toks.push(Token::RawVariable(RawVariableFunction::inline_number_on_code(num_kind)));
            sub_toks.push(Token::RawVariable(RawVariableFunction::inline_number_off_code(num_kind)));
            sub_toks.push(Token::AttrOff(Attribute::Superscript));
            sub_toks.push(Token::Char(' '));
        }
        sub_toks.extend(body_tokens.iter().cloned());
        let pid = prefix.add_subdocument_packet(&sub_toks);
        let style = prefix.ensure_note_ref_style(kind);
        let seq = vec![
            Token::RawVariable(RawVariableFunction::note_on_code(kind, pid)),
            Token::RawVariable(RawVariableFunction::note_ref_style_on(kind, style)),
            Token::AttrOn(Attribute::Superscript),
            Token::RawVariable(RawVariableFunction::inline_number_on_code(num_kind)),
            Token::RawVariable(RawVariableFunction::inline_number_off_code(num_kind)),
            Token::AttrOff(Attribute::Superscript),
            Token::RawVariable(RawVariableFunction::note_ref_style_off()),
            Token::RawVariable(RawVariableFunction::note_off_code(kind)),
        ];
        (pid, seq)
    }

    /// Take the text and the packets of `before`, an earlier state of this document. The cursor goes
    /// where the two differ, behind what has come back.
    pub(crate) fn go_back_to(&mut self, before: &Document) {
        self.snapshot_prefix_replace_if_capturing();
        self.wpd_prefix = before.wpd_prefix.clone();
        self.mark_prefix_dirty();
        let (now, then) = (self.tokens.len(), before.tokens.len());
        let front = (0..now.min(then)).take_while(|&i| self.tokens.get(i) == before.tokens.get(i)).count();
        let back = (1..=now.min(then) - front).take_while(|&i| self.tokens.get(now - i) == before.tokens.get(then - i)).count();
        let returned: Vec<Token> = before.tokens.iter_range(front..then - back).cloned().collect();
        let mut end = front + returned.len();
        self.splice_tokens_raw(front, now - back, returned);
        // Live WP 8.1 puts the cursor in front of the space behind a deleted word.
        if end > front && matches!(self.tokens.get(end - 1), Some(Token::Char(' '))) {
            end -= 1;
        }
        self.cursor = end.clamp(self.min_cursor(), self.tokens.len());
    }

    /// Put `new` in the place of `[start, end)`; the cursor stays at its text.
    pub(crate) fn replace_tokens(&mut self, start: usize, end: usize, new: Vec<Token>) {
        let new_end = start + new.len();
        self.splice_tokens_raw(start, end, new);
        if self.cursor >= end {
            self.cursor = self.cursor - end + new_end;
        } else if self.cursor > start {
            self.cursor = new_end;
        }
    }

    /// Insert a Footnote (`0xD7 0x00/0x01`) with a `0x08` subdocument packet and inline number.
    pub fn insert_footnote(&mut self, body_tokens: &[Token]) -> u16 {
        self.insert_note_internal(crate::codes::NoteKind::Footnote, body_tokens)
    }

    /// Insert an Endnote (`0xD7 0x02/0x03`) with a `0x08` subdocument packet and inline number.
    pub fn insert_endnote(&mut self, body_tokens: &[Token]) -> u16 {
        self.insert_note_internal(crate::codes::NoteKind::Endnote, body_tokens)
    }

    /// Insert an Endnote Placement (`0xD3 0x14/0x15`) marker at the cursor.
    pub fn insert_endnote_placement(&mut self, restart_numbering: bool) {
        self.insert_tokens(&[
            Token::RawVariable(RawVariableFunction::endnote_placement_on()),
            Token::RawVariable(RawVariableFunction::endnote_placement_off()),
        ]);
        if restart_numbering {
            // WP 8.1 restarts the numbers with a code of its own.
            self.set_note_number(crate::codes::NoteKind::Endnote, 1);
        }
    }

    /// Insert a Footnote (`0xD8 0x03`) or Endnote (`0xD8 0x04`) Set Number token at the cursor.
    pub fn set_note_number(&mut self, kind: crate::codes::NoteKind, value: u16) {
        self.insert_token(Token::RawVariable(RawVariableFunction::note_set_number_code(
            kind, value,
        )));
    }

    /// Insert a Footnote (`0xD9 0x03`) or Endnote (`0xD9 0x04`) Numbering Method token at the cursor.
    pub fn set_note_method(
        &mut self,
        kind: crate::codes::NoteKind,
        method: impl Into<crate::codes::NoteNumbering>,
    ) {
        self.insert_token(Token::RawVariable(RawVariableFunction::note_numbering_code(
            kind,
            method.into(),
        )));
    }

    /// Insert Footnote Options (`0xD1 0x0E` / `0x07` / `0x0B`) at the cursor.
    pub fn set_footnote_options(&mut self, opts: crate::codes::FootnoteOptions) {
        let line = self.ensure_wpd_prefix_mut().add_default_table_border_packet();
        // At the start of the page, where WP puts them: in the middle of a line they end it.
        let codes = RawVariableFunction::footnote_options_codes(opts, line).to_vec();
        self.put_page_codes(codes, self.hard_page_start());
    }

    /// Enumerate all Footnotes/Endnotes in document order as `(token_idx, kind, subdoc_pid, plain_text)`.
    pub fn list_notes(
        &self,
        filter: Option<crate::codes::NoteKind>,
    ) -> Vec<(usize, crate::codes::NoteKind, u16, String)> {
        let mut out = Vec::new();
        for (idx, tok) in self.tokens.iter().enumerate() {
            if let Token::RawVariable(rv) = tok {
                if let Some((kind, pid)) = rv.note_on() {
                    if filter.is_none_or(|f| f == kind) {
                        let text = self
                            .subdocument_tokens(pid)
                            .map(|toks| toks.iter().filter_map(|t| t.to_plain_text()).collect())
                            .unwrap_or_default();
                        out.push((idx, kind, pid, text));
                    }
                }
            }
        }
        out
    }

    /// Replace the contents of an existing Footnote or Endnote `0x08` subdocument packet.
    pub fn edit_note_subdoc(&mut self, pid: u16, body_tokens: &[Token]) -> bool {
        self.snapshot_prefix_replace_if_capturing();
        let Some(prefix) = self.wpd_prefix.as_mut() else {
            return false;
        };
        let ok = prefix.update_subdocument_packet(pid, body_tokens);
        if ok {
            self.note_prefix_mutated();
        }
        ok
    }

    /// Insert a Watermark A/B (`0xD6 0x04/0x05`). With `shading_pct` its text gets that shade, if it
    /// has none yet, and is centered on the page; otherwise WP shows it black, from the top margin.
    pub fn insert_watermark(
        &mut self,
        kind: crate::codes::WatermarkKind,
        occurrence: HeaderFooterOccurrence,
        content_tokens: &[Token],
        shading_pct: Option<u8>,
    ) -> u16 {
        let mut sub_toks = Vec::with_capacity(content_tokens.len() + 1);
        let has_shading = content_tokens.iter().any(|t| {
            matches!(t, Token::RawVariable(rv) if rv.text_shading_pct().is_some())
        });
        if let Some(pct) = shading_pct {
            if !has_shading {
                sub_toks.push(Token::RawVariable(RawVariableFunction::text_shading(pct)));
            }
            // The Watermark macro of WP 8.1 writes both codes.
            let center = RawVariableFunction::center_page_code(crate::codes::CenterPageMode::CurrentOn);
            sub_toks.push(Token::RawVariable(center));
        }
        sub_toks.extend(content_tokens.iter().cloned());
        let pid = self
            .ensure_wpd_prefix_mut()
            .add_subdocument_packet(&sub_toks);
        self.insert_token(Token::RawVariable(RawVariableFunction::watermark(
            kind,
            occurrence,
            Some(pid),
        )));
        pid
    }

    /// Insert a Watermark A/B discontinue token (`0xD6 0x04/0x05`, `occ=0`, `pid=0`).
    pub fn discontinue_watermark(&mut self, kind: crate::codes::WatermarkKind) {
        self.insert_token(Token::RawVariable(RawVariableFunction::watermark(
            kind,
            HeaderFooterOccurrence::Discontinue,
            None,
        )));
    }

    /// Insert a non-printing Comment (`0xD4 0x1D` -> `0x1B` wrapper -> `0x08` subdocument).
    pub fn insert_comment(&mut self, content_tokens: &[Token]) -> u16 {
        let prefix = self.ensure_wpd_prefix_mut();
        let sub_pid = prefix.add_subdocument_packet(content_tokens);
        let wrapper_pid = prefix.add_comment_ref_packet(sub_pid);
        self.insert_token(Token::RawVariable(RawVariableFunction::comment_ref(
            wrapper_pid,
        )));
        wrapper_pid
    }

    /// Resolve plain text inside a Comment packet (`0x1B` wrapper or direct `0x08` subdoc PID).
    pub fn comment_text(&self, comment_pid: u16) -> Option<String> {
        let sub_pid = self
            .wpd_prefix
            .as_ref()?
            .resolve_comment_subdoc_pid(comment_pid)?;
        let toks = self.subdocument_tokens(sub_pid)?;
        Some(toks.iter().filter_map(|t| t.to_plain_text()).collect())
    }

    /// Enumerate all Comments in document order as `(token_idx, comment_pid, plain_text)`.
    pub fn comments(&self) -> Vec<(usize, u16, String)> {
        let mut out = Vec::new();
        for (idx, tok) in self.tokens.iter().enumerate() {
            if let Token::RawVariable(rv) = tok {
                if let Some(pid) = rv.comment_pid() {
                    out.push((idx, pid, self.comment_text(pid).unwrap_or_default()));
                }
            }
        }
        out
    }

    /// Update the subdocument contents of an existing Comment (`0x1B` or direct `0x08`).
    pub fn edit_comment(&mut self, comment_pid: u16, content_tokens: &[Token]) -> bool {
        let Some(sub_pid) = self
            .wpd_prefix
            .as_ref()
            .and_then(|p| p.resolve_comment_subdoc_pid(comment_pid))
        else {
            return false;
        };
        self.snapshot_prefix_replace_if_capturing();
        let ok = self
            .wpd_prefix
            .as_mut()
            .is_some_and(|p| p.update_subdocument_packet(sub_pid, content_tokens));
        if ok {
            self.note_prefix_mutated();
        }
        ok
    }

    /// Replace the Comment token at `tok_idx` with its decoded subdocument tokens inline.
    pub fn convert_comment_to_text(&mut self, tok_idx: usize) -> bool {
        let Some(Token::RawVariable(rv)) = self.tokens.get(tok_idx) else {
            return false;
        };
        let Some(comment_pid) = rv.comment_pid() else {
            return false;
        };
        let Some(sub_pid) = self
            .wpd_prefix
            .as_ref()
            .and_then(|p| p.resolve_comment_subdoc_pid(comment_pid))
        else {
            return false;
        };
        let Some(inner) = self.subdocument_tokens(sub_pid) else {
            return false;
        };
        let ins_len = inner.len();
        self.splice_tokens_raw(tok_idx, tok_idx + 1, inner);
        self.cursor = (tok_idx + ins_len).clamp(self.min_cursor(), self.tokens.len());
        true
    }

    /// Insert a point Bookmark (`0xD4 0x25` -> Packet `0x09` flags `0x08`) at the cursor.
    pub fn insert_bookmark(&mut self, name: &str) -> u16 {
        let pid = self
            .ensure_wpd_prefix_mut()
            .add_bookmark_packet(&crate::wpd::BookmarkPacketData {
                name: name.to_string(),
                is_quickmark: false,
                is_selected: false,
                is_selected_end: false, generated: false
            });
        self.insert_token(Token::RawVariable(RawVariableFunction::bookmark_ref(pid)));
        pid
    }

    /// Put a bookmark around `[start, end)`, as WP does with text selected.
    pub fn insert_selected_bookmark(&mut self, name: &str, start: usize, end: usize) -> u16 {
        let shift = self.ensure_initial_codes();
        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).saturating_add(shift).clamp(min, len);
        let hi = start.max(end).saturating_add(shift).clamp(min, len);
        let prefix = self.ensure_wpd_prefix_mut();
        let pid = prefix.add_bookmark_packet(&crate::wpd::BookmarkPacketData {
            name: name.to_string(),
            is_quickmark: false,
            is_selected: true,
            is_selected_end: false, generated: false
        });
        self.insert_token_raw(hi, Token::RawVariable(RawVariableFunction::bookmark_around(pid, true)));
        self.insert_token_raw(lo, Token::RawVariable(RawVariableFunction::bookmark_around(pid, false)));
        if self.cursor >= hi {
            self.cursor += 2;
        } else if self.cursor >= lo {
            self.cursor += 1;
        }
        pid
    }

    /// Set or move the unique QuickMark (`0x09` flag `0x48`) to the current cursor position.
    pub fn set_quickmark(&mut self) -> u16 {
        let existing: Vec<usize> = self
            .bookmarks()
            .into_iter()
            .filter(|(_, _, data)| data.is_quickmark)
            .map(|(idx, _, _)| idx)
            .collect();
        for idx in existing.into_iter().rev() {
            self.remove_token_raw(idx);
            if self.cursor > idx {
                self.cursor -= 1;
            }
        }
        let pid = self
            .ensure_wpd_prefix_mut()
            .add_bookmark_packet(&crate::wpd::BookmarkPacketData {
                name: String::new(),
                is_quickmark: true,
                is_selected: false,
                is_selected_end: false, generated: false
            });
        self.insert_token(Token::RawVariable(RawVariableFunction::bookmark_ref(pid)));
        pid
    }

    /// Enumerate all Bookmark and QuickMark tokens in document order.
    pub fn bookmarks(&self) -> Vec<(usize, u16, crate::wpd::BookmarkPacketData)> {
        let Some(prefix) = &self.wpd_prefix else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (idx, tok) in self.tokens.iter().enumerate() {
            if let Token::RawVariable(rv) = tok {
                if let Some(pid) = rv.bookmark_pid() {
                    if let Some(data) = prefix.bookmark_of(rv) {
                        out.push((idx, pid, data));
                    }
                }
            }
        }
        out
    }

    /// Find the token index of a named Bookmark (point or selected start), case-insensitive.
    pub fn find_bookmark(&self, name: &str) -> Option<usize> {
        self.bookmarks()
            .into_iter()
            .find(|(_, _, d)| {
                !d.is_quickmark && !d.is_selected_end && d.name.eq_ignore_ascii_case(name)
            })
            .map(|(idx, _, _)| idx)
    }

    /// Find the token index of the document's QuickMark, if set.
    pub fn find_quickmark(&self) -> Option<usize> {
        self.bookmarks()
            .into_iter()
            .find(|(_, _, d)| d.is_quickmark)
            .map(|(idx, _, _)| idx)
    }

    /// Delete all tokens belonging to the named Bookmark (both ends for selected bookmarks).
    pub fn delete_bookmark(&mut self, name: &str) -> bool {
        let end = self.bookmark_range(name).map(|r| r.1);
        let targets: Vec<usize> = self
            .bookmarks()
            .into_iter()
            .filter(|(idx, _, d)| !d.is_quickmark && (d.name.eq_ignore_ascii_case(name) || Some(*idx) == end))
            .map(|(idx, _, _)| idx)
            .collect();
        if targets.is_empty() {
            return false;
        }
        for idx in targets.into_iter().rev() {
            self.remove_token_raw(idx);
            if self.cursor > idx {
                self.cursor -= 1;
            }
        }
        self.cursor = self.cursor.clamp(self.min_cursor(), self.tokens.len());
        true
    }

    /// What the link or reference code `code` of this document means.
    pub fn ref_code(&self, code: &RawVariableFunction) -> Option<crate::refs::RefCode> {
        crate::refs::decode(self.wpd_prefix.as_ref(), code)
    }

    /// Put the codes that `make` returns before and after `[start, end)`.
    fn wrap_range<T: IntoIterator<Item = Token>>(
        &mut self,
        start: usize,
        end: usize,
        make: impl FnOnce(&mut WpdPrefix) -> [T; 2],
    ) {
        let shift = self.ensure_initial_codes();
        let (min, len) = (self.min_cursor(), self.tokens.len());
        let lo = start.min(end).saturating_add(shift).clamp(min, len);
        let hi = start.max(end).saturating_add(shift).clamp(min, len);
        let (lo, hi) = self.cover_whole_units(lo, hi);
        let (lo, hi) = self.cover_style_codes(lo, hi);
        // A mark or link that begins in a table cell ends there.
        let Some(&(lo, hi)) = self.cell_parts(lo, hi).first() else { return };
        let [open, close] =
            make(self.ensure_wpd_prefix_mut()).map(|t| t.into_iter().collect::<Vec<_>>());
        if self.cursor >= hi {
            self.cursor += open.len() + close.len();
        } else if self.cursor >= lo {
            self.cursor += open.len();
        }
        self.splice_tokens_raw(hi, hi, close);
        self.splice_tokens_raw(lo, lo, open);
    }

    /// Insert a hypertext link (`0xD4 0x34`..`0x37`) with visible `label` text at the cursor.
    pub fn insert_hyperlink(&mut self, def: &crate::codes::HyperlinkDef, label: &str) {
        let [mut seq, close] = self.ensure_wpd_prefix_mut().hyperlink(def);
        seq.extend(label.chars().map(Token::Char));
        seq.extend(close);
        self.insert_tokens(&seq);
    }

    /// Make `[start, end)` a hypertext link.
    pub fn apply_hyperlink_to_range(
        &mut self,
        def: &crate::codes::HyperlinkDef,
        start: usize,
        end: usize,
    ) {
        self.wrap_range(start, end, |prefix| prefix.hyperlink(def));
    }

    /// Enumerate all hypertext links as `(begin_idx, end_idx, def, label)`; `end_idx` is the
    /// last code of the link.
    pub fn hyperlinks(&self) -> Vec<(usize, usize, crate::codes::HyperlinkDef, String)> {
        let len = self.tokens.len();
        let code = |i: usize| match &self.tokens[i] {
            Token::RawVariable(v) => self.ref_code(v),
            _ => None,
        };
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < len {
            let Some(crate::refs::RefCode::LinkBegin(def)) = code(i) else {
                i += 1;
                continue;
            };
            let text = self.expansion_end(i).unwrap_or(i + 1);
            let stop = (text..len)
                .find(|&k| {
                    use crate::refs::RefCode::{LinkBegin, LinkEnd};
                    matches!(code(k), Some(LinkEnd | LinkBegin(_)))
                })
                .unwrap_or(len);
            let label = self.tokens.iter_range(text..stop).filter_map(Token::to_plain_text).collect();
            let end = self.expansion_end(stop).map_or(stop, |e| e - 1).max(i);
            out.push((i, end, def, label));
            i = end + 1;
        }
        out
    }

    /// Remove the hypertext link around token `pos`, keeping its text.
    pub fn remove_hyperlink_at(&mut self, pos: usize) -> bool {
        let found = self.hyperlinks().into_iter().find(|&(b, e, ..)| pos >= b && pos <= e);
        let Some((begin, ..)) = found else {
            return false;
        };
        let cursor = self.cursor;
        let before = self.tokens.len();
        self.delete_expansion_at(begin);
        // Everything removed so far that lay before the cursor.
        self.cursor = cursor
            .saturating_sub(before - self.tokens.len())
            .clamp(self.min_cursor(), self.tokens.len());
        true
    }

    /// Start a new outline at the cursor: definition (`0xD3 0x0E`, `0x31` packet) and number reset.
    pub fn insert_outline_define(
        &mut self,
        preset: crate::outline::OutlinePreset,
        style_name: Option<&str>,
    ) -> u16 {
        let name = style_name.unwrap_or_else(|| preset.display_name());
        let style = crate::outline::OutlineStylePacket::from_preset(preset, name);
        let pid = self.ensure_wpd_prefix_mut().add_outline_style_packet(&style);
        self.insert_tokens(
            &RawVariableFunction::outline_start_codes(pid, &style).map(Token::RawVariable),
        );
        pid
    }

    /// Outline definition and running paragraph numbers in force before token `pos`.
    fn outline_state_at(&self, pos: usize) -> crate::outline::OutlineState {
        let mut state = crate::outline::OutlineState::default();
        for tok in self.tokens.iter_range(0..pos) {
            if let Token::RawVariable(rv) = tok {
                state.apply(rv);
            }
        }
        state
    }

    /// Tokens of a `level` item placed at `pos`, or `None` when no outline is defined there.
    fn outline_item_at(&self, pos: usize, level: u8) -> Option<Vec<Token>> {
        let mut state = self.outline_state_at(pos);
        let style = self.wpd_prefix.as_ref()?.outline_style_by_pid(state.pid?)?;
        crate::outline::advance_outline_counts(&mut state.counts, level);
        Some(crate::outline::outline_item_tokens(&state, &style, level))
    }

    /// Insert an Outline item (`0xD4 0x32` .. number .. `0xD4 0x33` `[Tab]`) or a bullet.
    ///
    /// The number is computed from the outline in force at the cursor; without one, WP 8.1's
    /// default Paragraph outline is defined first. `_marker` is accepted for older callers.
    pub fn insert_outline_item(&mut self, level: u8, is_bullet: bool, _marker: &str) {
        let level = level.clamp(1, 8);
        if is_bullet {
            return self.insert_bullet_item(level);
        }
        self.leave_expansion();
        // Without an outline it is an item of WP's Paragraph, and no definition is written, as in WP.
        self.ensure_wpd_prefix_mut();
        if self.insert_level_style(level) {
            return;
        }
        let pos = self.cursor.max(self.min_cursor());
        let mut seq = match self.outline_item_at(pos, level) {
            Some(seq) => seq,
            None => {
                self.insert_outline_define(crate::outline::OutlinePreset::Paragraph, None);
                self.outline_item_at(self.cursor, level).unwrap_or_default()
            }
        };
        // In WP's own definition "numbers only" nothing stands between the number and the text.
        let plain = self.outline_in_force(self.cursor).is_some_and(|(_, d)| d.is_numbers_only());
        if !plain {
            seq.push(Token::Tab);
        }
        self.insert_tokens(&seq);
    }

    /// Give the paragraph at the cursor a bullet at `level` (`1..=8`) in place of its style, as
    /// WP 8.1 does wherever in the paragraph the cursor is.
    pub fn insert_bullet_item(&mut self, level: u8) {
        self.leave_expansion();
        let pid = self.ensure_wpd_prefix_mut().ensure_bullet_style(level).pid;
        self.cursor = self.cursor.max(self.min_cursor());
        self.apply_style_to_range(pid, self.cursor, self.cursor);
        self.enter_paragraph_style();
    }

    fn shift_outline_level_at_cursor(&mut self, delta: i8) -> bool {
        if let Some(level) = self.outline_item_level() {
            let next = (level as i8 + delta).clamp(1, 8) as u8;
            let moved = next != level && self.insert_level_style(next);
            if moved {
                self.renumber_outline_items();
            }
            return moved;
        }
        let (line_start, line_end) = self.line_bounds(self.cursor);
        let scan_end = (line_end + 1).min(self.tokens.len());
        let shifted = |level: u8| (level as i8 + delta).clamp(1, 8) as u8;
        let mut found = None;
        for idx in line_start..scan_end {
            let Some(Token::RawVariable(rv)) = self.tokens.get(idx) else {
                continue;
            };
            if let Some(level) = rv.outline_item_on() {
                found = Some((idx, level, None));
                break;
            }
            if let Some((StyleMarkerKind::ParaBeginOn1, Some(pid))) = rv.style_marker() {
                let name = self.style_name_by_pid(pid);
                let bullet = |l: &u8| name.as_deref() == Some(&*crate::wpd::bullet_style_name(*l));
                if let Some(level) = (1..=8).find(bullet) {
                    found = Some((idx, level, Some(pid)));
                    break;
                }
            }
        }
        let Some((start, level, bullet_pid)) = found else {
            let Some(level) = self.next_plain_level(delta) else { return false };
            self.insert_outline_item(level, false, "");
            return true;
        };
        let next = shifted(level);
        if next == level {
            return false;
        }
        let is_end = |t: &Token| match t {
            Token::RawVariable(v) if bullet_pid.is_some() => {
                matches!(v.style_marker(), Some((StyleMarkerKind::ParaBeginOff2, _)))
            }
            Token::RawVariable(v) => v.is_outline_item_off(),
            _ => false,
        };
        let Some(len) = self.tokens.iter_range(start..scan_end).position(is_end) else {
            return false;
        };
        let end = start + len + 1;
        let new = match bullet_pid {
            Some(old_pid) => {
                let style = self.ensure_wpd_prefix_mut().ensure_bullet_style(next);
                // Keep an optional end-of-paragraph style code on the same style.
                for i in end..scan_end {
                    let ends_old = matches!(self.tokens.get(i), Some(Token::RawVariable(v))
                        if v.style_marker() == Some((StyleMarkerKind::ParaEndOn, Some(old_pid))));
                    if ends_old {
                        let code = RawVariableFunction::style_para_end_on(style.pid, style.hash);
                        self.splice_tokens_raw(i, i + 1, vec![Token::RawVariable(code)]);
                    }
                }
                RawVariableFunction::para_style_on_tokens(&style)
            }
            None => match self.outline_item_at(start, next) {
                Some(new) => new,
                None => return false,
            },
        };
        let new_end = start + new.len();
        self.splice_tokens_raw(start, end, new);
        if self.cursor >= end {
            self.cursor = self.cursor - end + new_end;
        } else if self.cursor > start {
            self.cursor = new_end;
        }
        true
    }

    /// Promote the Outline/Bullet item on the current line (decrement level toward 1).
    pub fn promote_outline_at_cursor(&mut self) -> bool {
        self.shift_outline_level_at_cursor(-1)
    }

    /// Demote the Outline/Bullet item on the current line (increment level toward 8).
    pub fn demote_outline_at_cursor(&mut self) -> bool {
        self.shift_outline_level_at_cursor(1)
    }

    /// Define a named multi-level Counter (`0x11` packet) and set its initial values (`0xD8 0x00`).
    pub fn define_counter(&mut self, def: &crate::wpd::CounterPacketDef) -> u16 {
        let pid = self.ensure_wpd_prefix_mut().add_counter_packet(def);
        let set = crate::codes::CounterCode::set(def.levels, &def.initial_values);
        self.insert_token(Token::RawVariable(RawVariableFunction::counter_code(pid, &set)));
        pid
    }

    /// Change a counter's definition as WP's Counter > Edit does, or make one. No code goes into the text.
    pub fn store_counter(&mut self, old: Option<&str>, def: &crate::wpd::CounterPacketDef) -> u16 {
        self.snapshot_prefix_replace_if_capturing();
        let data = crate::wpd::PrefixPacket::make_counter_data(def);
        let known = old.and_then(|name| self.wpd_prefix.as_ref()?.counter_by_name(name)).map(|k| k.0);
        let prefix = self.ensure_wpd_prefix_mut();
        let pid = match known {
            Some(pid) => {
                if let Some(p) = prefix.packets.iter_mut().find(|p| p.id == pid) {
                    p.data = data;
                }
                pid
            }
            None => prefix.add_counter_packet(def),
        };
        self.note_prefix_mutated();
        pid
    }

    /// Take a counter away. Its codes stay where they are, with the number they show.
    pub fn delete_counter(&mut self, pid: u16) {
        let used = self.tokens.iter().any(|t| matches!(t, Token::RawVariable(v) if v.counter_op().is_some_and(|c| c.0 == pid)));
        self.snapshot_prefix_replace_if_capturing();
        self.ensure_wpd_prefix_mut().drop_definition(pid, used);
        self.note_prefix_mutated();
    }

    /// Insert Counter codes (`0xD8`/`0xDB`/`0xDC`/`0xDA` `0x00`), with the current number as
    /// cached text for displaying actions. An unknown counter is defined first.
    pub fn insert_counter_op(
        &mut self,
        name: &str,
        level: u8,
        action: crate::outline::CounterAction,
    ) {
        use crate::codes::CounterCode;
        use crate::outline::CounterAction;
        let level = level.clamp(1, 5);
        let known = self.wpd_prefix.as_ref().and_then(|p| p.counter_by_name(name));
        let (pid, def) = match known {
            Some((pid, def)) if level <= def.levels => (pid, def),
            _ => {
                let mut def = known.map(|k| k.1).unwrap_or_else(|| crate::wpd::CounterPacketDef {
                    name: crate::outline::counter_name(name),
                    levels: level,
                    methods: Default::default(),
                    initial_values: [1; 5],
                });
                def.levels = def.levels.max(level);
                self.snapshot_prefix_replace_if_capturing();
                let pid = self.ensure_wpd_prefix_mut().add_counter_packet(&def);
                self.note_prefix_mutated();
                (pid, def)
            }
        };
        let mut state = crate::outline::CounterState::new();
        state.define(&def.name, def.levels, def.methods, def.initial_values);
        self.leave_expansion();
        let pos = self.cursor.max(self.min_cursor());
        for tok in self.tokens.iter_range(0..pos) {
            if let Token::RawVariable(rv) = tok {
                if let Some((_, op)) = rv.counter_op().filter(|(p, _)| *p == pid) {
                    state.apply(&def, &op);
                }
            }
        }
        let op = match action {
            CounterAction::Set { value } => {
                state.set(&def.name, level, value);
                Some(CounterCode::set(def.levels, &state.entries[&def.name].values))
            }
            CounterAction::Increase | CounterAction::IncreaseAndDisplay => {
                Some(CounterCode::Increase(level))
            }
            CounterAction::Decrease => Some(CounterCode::Decrease(level)),
            CounterAction::Display => None,
        };
        let mut seq = Vec::new();
        if let Some(op) = op {
            state.apply(&def, &op);
            seq.push(Token::RawVariable(RawVariableFunction::counter_code(pid, &op)));
        }
        if matches!(action, CounterAction::Display | CounterAction::IncreaseAndDisplay) {
            let text = state.display(&def.name, level);
            seq.extend(RawVariableFunction::counter_display_tokens(pid, level, &text));
        }
        self.insert_tokens(&seq);
    }

    /// Mark `[start, end)` as a Table of Contents entry (`0xD4 0x0A`..`0x0B`).
    pub fn mark_toc_range(&mut self, level: u8, start: usize, end: usize) {
        let (start, end) = (start.min(end), start.max(end));
        let end = self.before_paragraph_end(start, end);
        self.wrap_range(start, end, |_| crate::refs::toc_mark(level).map(Some));
    }

    /// WP leaves the hard return at the end of a marked paragraph outside the mark.
    fn before_paragraph_end(&self, start: usize, end: usize) -> usize {
        (start..end.min(self.tokens.len())).rev().find(|&i| !self.tokens[i].is_paragraph_end()).map_or(start, |i| i + 1)
    }

    /// Mark `[start, end)` as an entry of the list `name` (`0xD4 0x0C`..`0x0D`).
    pub fn mark_list_range(&mut self, name: &str, start: usize, end: usize) {
        let (start, end) = (start.min(end), start.max(end));
        let end = self.before_paragraph_end(start, end);
        self.wrap_range(start, end, |prefix| prefix.list_mark(name).map(Some));
    }

    fn insert_ref_code(&mut self, code: &crate::refs::RefCode) {
        if let Some(tok) = self.ensure_wpd_prefix_mut().ref_code(code) {
            self.insert_token(tok);
        }
    }

    /// Insert an Index mark (`0xD4 0x06`) at the cursor.
    pub fn insert_index_mark(&mut self, heading: &str, subheading: &str) {
        self.insert_ref_code(&crate::refs::RefCode::IndexMark {
            heading: heading.to_string(),
            subheading: subheading.to_string(),
        });
    }

    /// Insert a Table of Authorities full form (`0xD4 0x07`) for the section of this name.
    pub fn insert_toa_full(&mut self, section: &str, short_form: &str, full_tokens: &[Token]) -> u16 {
        let text_pid = self.ensure_wpd_prefix_mut().toa_text_packet(full_tokens);
        self.insert_ref_code(&crate::refs::RefCode::ToaFull {
            section: section.to_string(),
            short_form: short_form.to_string(),
            text_pid,
        });
        text_pid
    }

    /// Insert a Table of Authorities short form (`0xD4 0x07`).
    pub fn insert_toa_short(&mut self, short_form: &str) {
        self.insert_ref_code(&crate::refs::RefCode::ToaShort(short_form.to_string()));
    }

    /// Insert a cross-reference target (`0xD4 0x08`) at the cursor.
    pub fn insert_cross_ref_target(&mut self, name: &str) {
        self.insert_ref_code(&crate::refs::RefCode::Target(name.to_string()));
    }

    /// Insert a cross-reference (`0xD5`) at the cursor; it shows `?` until it is generated.
    pub fn insert_cross_ref(&mut self, kind: &crate::codes::CrossRefKind, target: &str) {
        let codes = self.ensure_wpd_prefix_mut().cross_ref(kind, target, "?");
        self.insert_tokens(&codes);
    }

    /// Insert the definition of a table or list (`0xD3 0x16`), followed by the place of its
    /// text (`0xD3 0x08`..`0x09`) with WP's own note in it and a line break, all as WP does.
    fn insert_definition(&mut self, def: crate::refs::RefDefinition) {
        if let Some(code) = self.ensure_wpd_prefix_mut().ref_code(&crate::refs::RefCode::Define(def.clone())) {
            self.insert_definition_code(&def, code, true);
        }
    }

    pub(crate) fn insert_definition_code(&mut self, def: &crate::refs::RefDefinition, code: Token, line_end: bool) {
        use crate::refs::{generated_begin, generated_end, RefDefinition};
        let what = match def {
            RefDefinition::Toc(_) => "Table of Contents",
            RefDefinition::List(_) => "List",
            RefDefinition::Index { .. } => "Index",
            RefDefinition::Toa(_) => "Table of Authorities",
        };
        let mut seq = vec![code, generated_begin()];
        seq.extend(format!("<< {what} will generate here >>").chars().map(Token::Char));
        seq.push(generated_end());
        if line_end {
            seq.push(Token::HardReturn);
        }
        self.insert_tokens(&seq);
    }

    /// Insert a Table of Contents definition.
    pub fn insert_def_toc(&mut self, def: &crate::codes::DefToc) {
        self.insert_definition(crate::refs::RefDefinition::Toc(*def));
    }

    /// Insert the definition of a named list.
    pub fn insert_def_list(&mut self, def: &crate::codes::DefList) {
        self.insert_definition(crate::refs::RefDefinition::List(def.clone()));
    }

    /// Insert an Index definition.
    pub fn insert_def_index(&mut self, format: crate::codes::TocPageFormat) {
        self.insert_definition(crate::refs::RefDefinition::Index { format, combine: true });
    }

    /// Insert the definition of a Table of Authorities section.
    pub fn insert_def_toa(&mut self, def: &crate::codes::DefToa) {
        self.insert_definition(crate::refs::RefDefinition::Toa(def.clone()));
    }

    /// Insert a subdocument link (`0xD4 0x09`).
    pub fn insert_subdoc_link(&mut self, path: &str) {
        self.insert_ref_code(&crate::refs::RefCode::Subdoc(path.to_string()));
    }

    // ---- Graphics Boxes, Vector/Chart & Equation Boxes (Phase 9 M3) ----

    /// The picture in a Graphics Data (`0x6F`) packet (or behind a `0x40` ref packet), or `None`
    /// if it cannot be decoded.
    pub fn graphics_packet(&self, pid: u16) -> Option<crate::graphics::SharedGraphic> {
        let prefix = self.wpd_prefix.as_ref()?;
        match prefix.graphics_ref_data_pid(pid) {
            Some(data_pid) => crate::graphics::SharedGraphic::from_encoded(prefix.graphics_data_bytes(data_pid)?),
            None => crate::graphics::SharedGraphic::on_disk(&prefix.picture_on_disk(pid)?),
        }
    }

    /// The chart in the box at `at`, WP's or ours.
    pub fn box_chart(&self, at: usize) -> Option<crate::chart::ChartSpec> {
        crate::chart::ChartSpec::from_wpg2_bytes(self.box_picture(at)?)
    }

    /// The drawing in the box at `at` as shapes, if it is one.
    pub fn box_drawing(&self, at: usize) -> Option<crate::chart::VectorScene> {
        crate::chart::VectorScene::from_wpg2_bytes(self.box_picture(at)?)
    }

    /// The picture in the box at `at` as it is stored.
    fn box_picture(&self, at: usize) -> Option<&[u8]> {
        let pid = self.box_at(at)?.image_pid;
        let prefix = self.wpd_prefix.as_ref()?;
        prefix.graphics_data_bytes(prefix.graphics_ref_data_pid(pid)?)
    }

    /// The formula WP has set for an equation box, if the document has it.
    pub fn formula(&self, b: &crate::native_graphics::BoxSpec) -> Option<Vec<crate::equation::EqItem>> {
        let packet = self.wpd_prefix.as_ref()?.packet_by_id(b.equation_pid)?;
        if packet.packet_type != 0x64 {
            return None;
        }
        crate::equation::read_formula(&packet.data)
    }

    /// Insert a graphics box as WP 8.1 stores it, and number the captions again.
    fn insert_box(
        &mut self,
        def: &crate::codes::GraphicsBoxDef,
        content: crate::native_graphics::NewContent,
        caption: Option<&[Token]>,
    ) -> Option<u16> {
        let prefix = self.ensure_wpd_prefix_mut();
        let caption = caption.unwrap_or_default();
        let (code, pid) = crate::native_graphics::new_box(prefix, def, content, caption, (0, 0))?;
        self.insert_box_code(code);
        Some(pid)
    }

    /// Insert a graphics box that is described by WP's own settings.
    pub(crate) fn insert_box_spec(
        &mut self,
        spec: crate::native_graphics::BoxSpec,
        content: Option<crate::native_graphics::NewContent>,
        caption: &[Token],
    ) {
        let prefix = self.ensure_wpd_prefix_mut();
        if let Some((code, _)) = crate::native_graphics::write_box(prefix, spec, content, caption, (0, 0)) {
            self.insert_box_code(code);
        }
    }

    fn insert_box_code(&mut self, code: RawVariableFunction) {
        self.insert_token(Token::RawVariable(code));
    }

    /// Insert a graphics line (`0xDF 0x03`).
    pub fn insert_graphics_line(&mut self, line: &crate::native_graphics::LineSpec) {
        let code = line.write(self.ensure_wpd_prefix_mut());
        self.insert_token(Token::RawVariable(code));
    }

    /// Insert a box with a picture, converted to WPG 2. Returns the ID of its packet.
    pub fn insert_image_box(
        &mut self,
        image_bytes: &[u8],
        mut def: crate::codes::GraphicsBoxDef,
        caption_tokens: Option<&[Token]>,
    ) -> Result<u16, crate::graphics::GraphicsError> {
        if def.width_wpu <= 0 {
            let (nat_w, _) = crate::graphics::decode_graphic(image_bytes)?.natural_size_wpu();
            def.width_wpu = nat_w.min(6000);
        }
        self.insert_box(&def, crate::native_graphics::NewContent::Image(image_bytes), caption_tokens)
            .ok_or(crate::graphics::GraphicsError::UnsupportedFormat)
    }

    /// Insert a text box. Returns the ID of its text packet.
    pub fn insert_text_box(
        &mut self,
        body_tokens: &[Token],
        mut def: crate::codes::GraphicsBoxDef,
        caption_tokens: Option<&[Token]>,
    ) -> u16 {
        def.kind = crate::codes::GraphicsBoxKind::TextBox;
        self.insert_box(&def, crate::native_graphics::NewContent::Text(body_tokens), caption_tokens)
            .unwrap_or(0)
    }

    /// Insert a box with a drawing, stored as WPG 2.
    pub fn insert_vector_box(
        &mut self,
        scene: &crate::chart::VectorScene,
        mut def: crate::codes::GraphicsBoxDef,
        caption_tokens: Option<&[Token]>,
    ) -> u16 {
        def.kind = crate::codes::GraphicsBoxKind::VectorDrawing;
        def.width_wpu = if def.width_wpu > 0 { def.width_wpu } else { scene.width_wpu };
        def.height_wpu = if def.height_wpu > 0 { def.height_wpu } else { scene.height_wpu };
        let wpg = scene.to_wpg2_bytes();
        self.insert_box(&def, crate::native_graphics::NewContent::Image(&wpg), caption_tokens)
            .unwrap_or(0)
    }

    /// Insert a box with a chart, stored as WPG 2.
    pub fn insert_chart_box(
        &mut self,
        chart: &crate::chart::ChartSpec,
        mut def: crate::codes::GraphicsBoxDef,
        caption_tokens: Option<&[Token]>,
    ) -> u16 {
        def.kind = crate::codes::GraphicsBoxKind::Chart;
        def.width_wpu = if def.width_wpu > 0 { def.width_wpu } else { chart.width_wpu };
        def.height_wpu = if def.height_wpu > 0 { def.height_wpu } else { chart.height_wpu };
        let wpg = chart.to_wpg2_bytes();
        self.insert_box(&def, crate::native_graphics::NewContent::Image(&wpg), caption_tokens)
            .unwrap_or(0)
    }

    /// Insert an equation box, or an equation in the text line.
    pub fn insert_equation_box(
        &mut self,
        source: &str,
        mut def: crate::codes::GraphicsBoxDef,
        inline: bool,
        caption_tokens: Option<&[Token]>,
    ) -> u16 {
        if inline {
            def.kind = crate::codes::GraphicsBoxKind::InlineEquation;
            def.anchor = crate::codes::BoxAnchor::Character;
            def.border = crate::codes::BorderEdgeStyle::none();
            def.inside_pad_wpu = 0;
            def.outside_space_wpu = 24;
        } else {
            def.kind = crate::codes::GraphicsBoxKind::Equation;
        }
        self.insert_box(
            &def,
            crate::native_graphics::NewContent::Equation(source),
            caption_tokens.filter(|_| !inline),
        )
        .unwrap_or(0)
    }

    // ---- Table Pro Cursor Context, Navigation, Structure, Styling & Formulas ----

    /// Put `replacement`, which holds everything that is to stay, in place of `[start, end)`.
    /// Unlike `delete_range`, this keeps no codes of its own accord.
    fn replace_tok_span(&mut self, start: usize, end: usize, replacement: &[Token]) {
        let s = start.min(self.tokens.len());
        let e = end.max(s).min(self.tokens.len());
        let old_cursor = self.cursor;
        let replacement = if self.unpaired_undo_marks(s, e).is_empty() {
            Self::without_split_undo_text(replacement.to_vec())
        } else {
            replacement.to_vec()
        };
        let inserted = replacement.len();
        self.splice_tokens_raw(s, e, replacement);
        let next_cursor = if old_cursor >= e {
            old_cursor.saturating_sub(e - s).saturating_add(inserted)
        } else if old_cursor > s {
            s.saturating_add(inserted)
        } else {
            old_cursor
        };
        self.cursor = next_cursor.clamp(self.min_cursor(), self.tokens.len());
    }

    fn restore_table_cursor(&mut self, table_index: usize, row: usize, col: usize) {
        if let Some(nt) = scan_doc_tables(&self.tokens).get(table_index) {
            if let Some(r) = nt.rows.get(row).or_else(|| nt.rows.last()) {
                let cell = r
                    .cells
                    .get(col)
                    .filter(|c| !c.covered_from_above)
                    .or_else(|| r.cells.iter().find(|c| !c.covered_from_above))
                    .or_else(|| r.cells.first());
                if let Some(c) = cell {
                    self.cursor = c.content_start().clamp(self.min_cursor(), self.tokens.len());
                }
            }
        }
    }

    /// Return structured info about the table surrounding the cursor, if any.
    pub fn table_context_at_cursor(&self) -> Option<TableCursorContext> {
        let tables = scan_doc_tables(&self.tokens);
        for (ti, t) in tables.iter().enumerate() {
            // A damaged file may hold a table definition without any rows.
            if !t.rows.is_empty() && self.cursor >= t.table_start && self.cursor < t.table_end {
                let mut cur_r = 0usize;
                let mut cur_c = 0usize;
                let mut cstart = self.cursor;
                let mut cend = self.cursor;
                let mut found = false;
                for (r, row) in t.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        if self.cursor >= cell.marker_tok && self.cursor <= cell.end_tok {
                            cur_r = r;
                            cur_c = c;
                            cstart = cell.body_start;
                            cend = cell.end_tok;
                            found = true;
                            break;
                        }
                    }
                    if found {
                        break;
                    }
                }
                return Some(TableCursorContext {
                    table_index: ti,
                    table_name: self.table_name_at(t.table_start, ti),
                    table_start_tok: t.table_start,
                    table_def_tok: t.table_start,
                    table_end_tok: t.table_end,
                    row: cur_r,
                    col: cur_c,
                    num_rows: t.rows.len(),
                    num_cols: t.col_widths.len().max(1),
                    cell_body_start: cstart,
                    cell_body_end: cend,
                });
            }
        }
        None
    }

    /// Table, row and grid column of the cell that holds position `pos`.
    pub(crate) fn table_cell_at(&self, pos: usize) -> Option<(usize, usize, usize)> {
        scan_doc_tables(&self.tokens).iter().enumerate().find_map(|(ti, t)| {
            t.rows.iter().enumerate().find_map(|(r, row)| {
                let cell = row.cells.iter().find(|c| (c.body_start..=c.end_tok).contains(&pos))?;
                Some((ti, r, cell.col_idx))
            })
        })
    }

    /// Where the text of a cell begins: `B2` in the table of the cursor (or the first one), or with
    /// the name of a table, `Calendar.B2`, or of a cell, `Calendar.Month`.
    pub(crate) fn find_table_cell(&self, name: &str) -> Option<usize> {
        let tables = scan_doc_tables(&self.tokens);
        let (table, cell) = match name.trim().rsplit_once('.') {
            Some((table, cell)) => (Some(table.trim()), cell.trim()),
            None => (None, name.trim()),
        };
        let here = self.table_cell_at(self.cursor).map_or(0, |c| c.0);
        let named = |i: usize, t: &ScannedTable| match table {
            Some(table) => self.table_name_at(t.table_start, i).eq_ignore_ascii_case(table),
            None => i == here,
        };
        let (_, t) = tables.iter().enumerate().find(|(i, t)| named(*i, t))?;
        let names = match (self.tokens.get(t.table_start), self.wpd_prefix()) {
            (Some(Token::RawVariable(v)), Some(prefix)) => prefix.table_cell_names(v),
            _ => Vec::new(),
        };
        let (row, column) = match names.iter().find(|n| n.0.eq_ignore_ascii_case(cell)) {
            Some(n) => (n.1, n.2),
            None => crate::table_formula::CalcTable::parse_cell_ref(cell)?,
        };
        let found = t.rows.get(row)?.cells.iter().find(|c| (c.col_idx..c.col_idx + usize::from(c.col_span.max(1))).contains(&column))?;
        Some(found.body_start)
    }

    /// The text of the cell of the cursor.
    pub(crate) fn cell_body_at_cursor(&self) -> Option<std::ops::Range<usize>> {
        let (table, row, column) = self.table_cell_at(self.cursor)?;
        let tables = scan_doc_tables(&self.tokens);
        let cell = tables.get(table)?.rows.get(row)?.cells.iter().find(|c| c.col_idx == column)?;
        Some(cell.body_start..cell.end_tok)
    }

    /// Start of every cell in the row (or column) of the cursor.
    pub(crate) fn table_line(&self, row: bool) -> Option<Vec<usize>> {
        let (table, r, col) = self.table_cell_at(self.cursor)?;
        let tables = scan_doc_tables(&self.tokens);
        let rows = &tables.get(table)?.rows;
        Some(match row {
            true => rows.get(r)?.cells.iter().map(|c| c.body_start).collect(),
            false => {
                let holds = |c: &&ScannedCell| (c.col_idx..c.col_idx + usize::from(c.col_span.max(1))).contains(&col);
                rows.iter().filter_map(|r| r.cells.iter().find(holds)).map(|c| c.body_start).collect()
            }
        })
    }

    pub fn is_in_table(&self) -> bool {
        self.table_context_at_cursor().is_some()
    }

    /// Extract visible cell strings for charting directly from the table at the cursor.
    pub fn current_table_grid_text(&self) -> Option<Vec<Vec<String>>> {
        let ctx = self.table_context_at_cursor()?;
        let tables = scan_doc_tables(&self.tokens);
        let t = tables.get(ctx.table_index)?;
        let mut out = Vec::with_capacity(t.rows.len());
        for row in &t.rows {
            let mut rv = Vec::with_capacity(t.col_widths.len());
            for c in 0..t.col_widths.len() {
                if let Some(cell) = row.cells.iter().find(|cl| cl.col_idx == c) {
                    rv.push(tokens_plain_text_slice(&self.tokens, cell.body_start, cell.end_tok));
                } else {
                    rv.push(String::new());
                }
            }
            out.push(rv);
        }
        Some(out)
    }

    /// Move cursor to the next table cell (`Tab`). Optionally appends a new row from the last cell.
    pub fn table_move_next_cell(&mut self, auto_append_row: bool) -> bool {
        let Some(ctx) = self.table_context_at_cursor() else {
            return false;
        };
        let tables = scan_doc_tables(&self.tokens);
        let t = &tables[ctx.table_index];
        let mut flat = Vec::new();
        for (r, row) in t.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                if !cell.covered_from_above {
                    flat.push((r, c, cell.content_start()));
                }
            }
        }
        let pos = flat.iter().position(|&(r, c, _)| r == ctx.row && c == ctx.col);
        if let Some(p) = pos {
            if p + 1 < flat.len() {
                self.cursor = flat[p + 1].2.clamp(self.min_cursor(), self.tokens.len());
                return true;
            }
            if auto_append_row {
                let cols = t.col_widths.len().max(1);
                let insert_at = t.table_end.saturating_sub(1);
                let mut new_row = Vec::with_capacity(cols);
                new_row.push(Token::RawVariable(RawVariableFunction::table_row(None)));
                for _ in 1..cols {
                    new_row.push(Token::RawVariable(RawVariableFunction::table_cell(None)));
                }
                let saved = insert_at + 1;
                self.replace_tok_span(insert_at, insert_at, &new_row);
                self.cursor = saved.clamp(self.min_cursor(), self.tokens.len());
                return true;
            }
        }
        false
    }

    /// Move cursor to the previous table cell (`Shift+Tab`).
    pub fn table_move_prev_cell(&mut self) -> bool {
        let Some(ctx) = self.table_context_at_cursor() else {
            let tables = scan_doc_tables(&self.tokens);
            if let Some(t) = tables.iter().rev().find(|t| t.table_end == self.cursor) {
                for row in t.rows.iter().rev() {
                    for cell in row.cells.iter().rev() {
                        if !cell.covered_from_above {
                            self.cursor = cell.content_start().clamp(self.min_cursor(), self.tokens.len());
                            return true;
                        }
                    }
                }
            }
            return false;
        };
        let tables = scan_doc_tables(&self.tokens);
        let t = &tables[ctx.table_index];
        let mut flat = Vec::new();
        for (r, row) in t.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                if !cell.covered_from_above {
                    flat.push((r, c, cell.content_start()));
                }
            }
        }
        if let Some(p) = flat.iter().position(|&(r, c, _)| r == ctx.row && c == ctx.col) {
            if p > 0 {
                self.cursor = flat[p - 1].2.clamp(self.min_cursor(), self.tokens.len());
                return true;
            }
        }
        false
    }

    /// Insert a row above or below the cursor's current row (shifting formula references).
    pub fn insert_table_row(&mut self, above: bool) -> bool {
        let Some(ctx) = self.table_context_at_cursor() else {
            return false;
        };
        let at = if above { ctx.row } else { ctx.row + 1 };
        self.edit_table_at_cursor(|t, ctx, _| {
            shift_table_formulas(t, true, at, 1);
            t.insert_row(at, ctx.row);
            true
        }) && {
            // The cursor stays in its column (live WP 8.1).
            self.restore_table_cursor(ctx.table_index, at, ctx.col);
            true
        }
    }

    /// Delete the cursor's current row (refuses to delete the last remaining row).
    pub fn delete_table_row(&mut self) -> bool {
        self.edit_table_at_cursor(|t, ctx, _| {
            if t.rows.len() <= 1 || ctx.row >= t.rows.len() {
                return false;
            }
            shift_table_formulas(t, true, ctx.row, -1);
            t.delete_row(ctx.row);
            true
        })
    }

    /// Insert a column to the left or right of the cursor's column.
    pub fn insert_table_col(&mut self, left: bool) -> bool {
        let Some(ctx) = self.table_context_at_cursor() else {
            return false;
        };
        self.edit_table_at_cursor(|t, ctx, _| {
            let Some(col) = t.grid_column(ctx.row, ctx.col, !left) else { return false };
            shift_table_formulas(t, false, if left { col } else { col + 1 }, 1);
            t.insert_column(col, left)
        }) && {
            self.restore_table_cursor(ctx.table_index, ctx.row, if left { ctx.col } else { ctx.col + 1 });
            true
        }
    }

    /// Delete the cursor's current column (refuses to delete the last remaining column).
    pub fn delete_table_col(&mut self) -> bool {
        self.edit_table_at_cursor(|t, ctx, _| {
            let Some(col) = t.grid_column(ctx.row, ctx.col, false).filter(|_| t.col_widths.len() > 1) else {
                return false;
            };
            shift_table_formulas(t, false, col, -1);
            t.delete_column(col);
            true
        })
    }

    /// Merge rectangular range `(r0..=r1, c0..=c1)` inside the current table.
    pub fn merge_table_cells(&mut self, r0: usize, c0: usize, r1: usize, c1: usize) -> bool {
        let Some(ctx) = self.table_context_at_cursor() else {
            return false;
        };
        let tables = scan_doc_tables(&self.tokens);
        let mut ed = tables[ctx.table_index].clone().into_editable(&self.tokens);
        let ra = r0.min(r1).min(ed.rows.len().saturating_sub(1));
        let rb = r0.max(r1).min(ed.rows.len().saturating_sub(1));
        let ca = c0.min(c1).min(ed.col_widths.len().saturating_sub(1));
        let cb = c0.max(c1).min(ed.col_widths.len().saturating_sub(1));
        if ra == rb && ca == cb {
            return false;
        }
        let cs = (cb - ca + 1) as u8;
        let rs = (rb - ra + 1) as u8;
        // As in WP: the cells of a row are joined as they are, those of different rows on lines
        // of their own.
        let mut merged_content = Vec::new();
        for r in ra..=rb {
            let mut row_content = Vec::new();
            for cell in ed.rows[r].cells.iter().filter(|c| (ca..=cb).contains(&c.col_idx)) {
                row_content.extend(cell.content.iter().cloned());
            }
            if !row_content.is_empty() && !merged_content.is_empty() {
                merged_content.push(Token::HardReturn);
            }
            merged_content.extend(row_content);
        }
        for r in ra..=rb {
            let mut next_cells = Vec::new();
            for cell in std::mem::take(&mut ed.rows[r].cells) {
                if cell.col_idx == ca {
                    if r == ra {
                        next_cells.push(EditableCell {
                            col_idx: ca,
                            col_span: cs,
                            row_span: rs,
                            covered_from_above: false,
                            formula: cell.formula,
                            content: merged_content.clone(),
                            code: cell.code,
                        });
                    } else {
                        next_cells.push(EditableCell {
                            col_idx: ca,
                            col_span: cs,
                            row_span: 1,
                            covered_from_above: true,
                            formula: None,
                            content: Vec::new(),
                            code: None,
                        });
                    }
                } else if cell.col_idx > ca && cell.col_idx <= cb {
                    continue; // absorbed horizontally
                } else {
                    next_cells.push(cell);
                }
            }
            ed.rows[r].cells = next_cells;
        }
        let rebuilt = ed.to_tokens();
        self.replace_tok_span(ctx.table_start_tok, ctx.table_end_tok, &rebuilt);
        self.restore_table_cursor(ctx.table_index, ra, ca);
        true
    }

    /// Split the cursor's current cell into `split_cols` x `split_rows` (unmerging spans first).
    pub fn split_table_cell(&mut self, split_cols: usize, split_rows: usize) -> bool {
        let Some(ctx) = self.table_context_at_cursor() else {
            return false;
        };
        let tables = scan_doc_tables(&self.tokens);
        let mut ed = tables[ctx.table_index].clone().into_editable(&self.tokens);
        let cell = ed.rows.get(ctx.row).and_then(|r| r.cells.get(ctx.col)).cloned();
        let Some(c) = cell else {
            return false;
        };
        if c.col_span > 1 || c.row_span > 1 {
            // Unmerge span back into 1x1 cells.
            let cs = c.col_span as usize;
            let rs = c.row_span as usize;
            let base_col = c.col_idx;
            for r in ctx.row..(ctx.row + rs).min(ed.rows.len()) {
                let mut rebuilt_row = Vec::new();
                for existing in std::mem::take(&mut ed.rows[r].cells) {
                    if existing.col_idx == base_col {
                        rebuilt_row.push(EditableCell {
                            col_idx: base_col,
                            col_span: 1,
                            row_span: 1,
                            covered_from_above: false,
                            formula: if r == ctx.row { c.formula.clone() } else { None },
                            content: if r == ctx.row { c.content.clone() } else { Vec::new() },
                            code: existing.code,
                        });
                        for k in 1..cs {
                            rebuilt_row.push(EditableCell {
                                col_idx: base_col + k,
                                col_span: 1,
                                row_span: 1,
                                covered_from_above: false,
                                formula: None,
                                content: Vec::new(),
                                code: None,
                            });
                        }
                    } else {
                        rebuilt_row.push(existing);
                    }
                }
                ed.rows[r].cells = rebuilt_row;
            }
            let rebuilt = ed.to_tokens();
            self.replace_tok_span(ctx.table_start_tok, ctx.table_end_tok, &rebuilt);
            self.restore_table_cursor(ctx.table_index, ctx.row, base_col);
            return true;
        }
        self.edit_table_at_cursor(|t, ctx, _| {
            let mut changed = false;
            if let (Some(extra), Some(col)) = (split_cols.checked_sub(1), t.grid_column(ctx.row, ctx.col, false)) {
                if extra > 0 && t.split_column(ctx.row, ctx.col, extra) {
                    shift_table_formulas(t, false, col + 1, extra as isize);
                    changed = true;
                }
            }
            if let Some(extra) = split_rows.checked_sub(1).filter(|n| *n > 0) {
                shift_table_formulas(t, true, ctx.row + 1, extra as isize);
                t.split_row(ctx.row, ctx.col, extra);
                changed = true;
            }
            changed
        })
    }

    /// Change the table at the cursor and keep the cursor in its cell.
    fn edit_table_at_cursor(
        &mut self,
        f: impl FnOnce(&mut EditableTable, &TableCursorContext, &mut WpdPrefix) -> bool,
    ) -> bool {
        let Some(ctx) = self.table_context_at_cursor() else {
            return false;
        };
        let tables = scan_doc_tables(&self.tokens);
        let mut ed = tables[ctx.table_index].clone().into_editable(&self.tokens);
        if !f(&mut ed, &ctx, self.ensure_wpd_prefix_mut()) {
            return false;
        }
        let rebuilt = ed.to_tokens();
        self.replace_tok_span(ctx.table_start_tok, ctx.table_end_tok, &rebuilt);
        self.restore_table_cursor(ctx.table_index, ctx.row, ctx.col);
        true
    }

    /// Change the name, position, border, default line or fill of the cursor's table.
    pub fn set_table_format(&mut self, format: &TableFormat) -> bool {
        self.edit_table_at_cursor(|t, _, prefix| t.set_format(format, prefix))
    }

    /// Set the default line and name of the cursor's table, the number of header rows, and fills
    /// for the header rows and for every other row below them.
    pub fn set_table_pro_meta(&mut self, meta: crate::codes::TableProMeta) -> bool {
        self.edit_table_at_cursor(|t, _, prefix| t.set_borders_and_shading(&meta, prefix))
    }

    /// Format of row `row` (or the cursor's row).
    pub fn table_row_format(&self, row: Option<usize>) -> Option<RowFormat> {
        let ctx = self.table_context_at_cursor()?;
        let code = self.table_code_at(ctx.table_index, row.unwrap_or(ctx.row), 0)?;
        Some(row_format(code))
    }

    /// Set height, margins, header and page break attributes of row `row` (or the cursor's row).
    pub fn set_table_row_format(&mut self, row: Option<usize>, format: &RowFormat) -> bool {
        self.edit_table_at_cursor(|t, ctx, _| {
            t.edit_cell(row.unwrap_or(ctx.row), 0, |c, _| c.set_row_format(format))
        })
    }

    /// Mark or unmark the cursor's table row as a repeating header row.
    pub fn set_table_row_header(&mut self, is_header: bool) -> bool {
        let format = self.table_row_format(None).unwrap_or_default();
        self.set_table_row_format(None, &RowFormat { is_header, ..format })
    }

    /// Format of column `col` (or the cursor's column).
    pub fn table_column_format(&self, col: Option<usize>) -> Option<ColumnFormat> {
        let ctx = self.table_context_at_cursor()?;
        self.tokens
            .iter_range(ctx.table_def_tok..ctx.table_end_tok)
            .filter_map(|t| match t {
                Token::RawVariable(v) => ColumnFormat::parse(v),
                _ => None,
            })
            .nth(col.unwrap_or_else(|| self.cursor_table_column(&ctx)))
    }

    /// Set width, margins, alignment, attributes and number type of column `col` (or the
    /// cursor's column).
    pub fn set_table_column_format(&mut self, col: Option<usize>, format: &ColumnFormat) -> bool {
        self.edit_table_at_cursor(|t, ctx, _| {
            let at_cursor = || t.rows.get(ctx.row).and_then(|r| r.cells.get(ctx.col)).map(|c| c.col_idx);
            let Some(col) = col.or_else(at_cursor) else {
                return false;
            };
            let (Some(code), Some(width)) = (t.col_codes.get_mut(col), t.col_widths.get_mut(col)) else {
                return false;
            };
            let code = code.get_or_insert_with(|| RawVariableFunction::table_col_def_fn(*width, 100, 100));
            format.apply(code);
            *width = i32::from(format.width_wpu).max(MIN_COLUMN_WPU);
            true
        })
    }

    fn cursor_table_column(&self, ctx: &TableCursorContext) -> usize {
        let tables = scan_doc_tables(&self.tokens);
        let cell = tables.get(ctx.table_index).and_then(|t| t.rows.get(ctx.row)?.cells.get(ctx.col));
        cell.map_or(ctx.col, |c| c.col_idx)
    }

    fn table_code_at(&self, table: usize, row: usize, col: usize) -> Option<&RawVariableFunction> {
        let tables = scan_doc_tables(&self.tokens);
        let at = tables.get(table)?.rows.get(row)?.cells.get(col)?.marker_tok;
        match self.tokens.get(at)? {
            Token::RawVariable(v) => Some(v),
            _ => None,
        }
    }

    /// Attributes of cell `(row, col)` (or the cursor's cell).
    pub fn table_cell_style(
        &self,
        row: Option<usize>,
        col: Option<usize>,
    ) -> Option<crate::codes::TableCellStyle> {
        let ctx = self.table_context_at_cursor()?;
        let (row, col) = (row.unwrap_or(ctx.row), col.unwrap_or(ctx.col));
        let tables = scan_doc_tables(&self.tokens);
        let col_idx = tables.get(ctx.table_index)?.rows.get(row)?.cells.get(col)?.col_idx;
        let code = CellCode::parse(self.table_code_at(ctx.table_index, row, col)?)?;
        Some(code.style(self.wpd_prefix.as_ref(), row, col_idx))
    }

    /// Set the lines, fill, alignment, formula and number type of cell `(row, col)` (or the
    /// cursor's cell).
    pub fn set_table_cell_style(
        &mut self,
        row: Option<usize>,
        col: Option<usize>,
        style: crate::codes::TableCellStyle,
    ) -> bool {
        self.edit_table_at_cursor(|t, ctx, prefix| {
            let (row, index) = (row.unwrap_or(ctx.row), col.unwrap_or(ctx.col));
            t.edit_cell(row, index, |c, col| c.set_style(&style, prefix, row, col))
        })
    }

    /// Set a formula & number format on a table cell and immediately recalculate.
    pub fn set_table_cell_formula(
        &mut self,
        row: Option<usize>,
        col: Option<usize>,
        formula: &str,
        num_format: crate::table_formula::CellNumberFormat,
    ) -> bool {
        let Some(ctx) = self.table_context_at_cursor() else {
            return false;
        };
        let formula = formula.trim();
        // A number that is too large for a cell.
        if formula.parse::<f64>().is_ok_and(f64::is_infinite) && formula.starts_with(|c: char| c.is_ascii_digit() || c == '-') {
            return false;
        }
        let done = self.edit_table_at_cursor(|t, ctx, _| {
            let (row, index) = (row.unwrap_or(ctx.row), col.unwrap_or(ctx.col));
            t.edit_cell(row, index, |c, col| {
                c.set_number_format(num_format);
                c.set_formula(Some(formula).filter(|f| !f.is_empty()), row, col);
            })
        });
        if done {
            // A single number is typed text to WP, not a formula to calculate.
            let (row, index) = (row.unwrap_or(ctx.row), col.unwrap_or(ctx.col));
            let number = crate::native_formula::literal_number(&crate::native_formula::encode_formula(formula, 0, 0));
            let text = number.and_then(|v| native_table::NumberType::encode(num_format).format(v));
            let marks = NumberMarks::all_of(&self.tokens);
            let tables = scan_doc_tables(&self.tokens);
            let cell = tables.get(ctx.table_index).and_then(|t| t.rows.get(row)?.cells.get(index));
            if let (Some(text), Some(cell)) = (text, cell) {
                let text = NumberMarks::at(&marks, cell.end_tok).write(text);
                self.replace_cell_text(cell.body_start, cell.end_tok, &text);
            }
            let _ = self.recalculate_tables();
            self.restore_table_cursor(ctx.table_index, ctx.row, ctx.col);
        }
        done
    }

    /// Insert a Floating Cell: a formula in body text.
    pub fn insert_floating_cell(
        &mut self,
        name: &str,
        formula: &str,
        num_format: crate::table_formula::CellNumberFormat,
    ) {
        let def = crate::codes::FloatingCellDef {
            name: name.to_string(),
            formula: formula.to_string(),
            num_format,
        };
        let begin = native_table::floating_cell_begin(&def, self.ensure_wpd_prefix_mut());
        self.insert_tokens(&[
            Token::RawVariable(begin),
            Token::Char('0'),
            Token::RawVariable(native_table::floating_cell_end()),
        ]);
        let _ = self.recalculate_tables();
    }

    /// Colour the lines of the cursor's cell.
    pub fn set_table_cell_line_color(&mut self, rgb: [u8; 3]) -> bool {
        self.edit_table_at_cursor(|t, ctx, _| t.edit_cell(ctx.row, ctx.col, |c, _| c.set_line_color(rgb)))
    }

    /// Change the floating cell the cursor stands in or behind, and recalculate.
    pub fn edit_floating_cell_at_cursor(&mut self, f: impl FnOnce(&mut crate::codes::FloatingCellDef)) -> bool {
        let begin = |t: &Token| matches!(t, Token::RawVariable(v) if FloatingCell::parse(v).is_some());
        let Some(at) = (0..self.cursor.min(self.tokens.len())).rev().find(|&i| begin(&self.tokens[i])) else {
            return false;
        };
        let Some(Token::RawVariable(rv)) = self.tokens.get(at) else { return false };
        let mut rv = rv.clone();
        let Some(old) = native_table::floating_cell_def(&rv, self.wpd_prefix.as_ref()) else {
            return false;
        };
        let mut new = old.clone();
        f(&mut new);
        let cursor = self.cursor;
        native_table::change_floating_cell(&mut rv, &old, &new, self.ensure_wpd_prefix_mut());
        self.replace_tok_span(at, at + 1, &[Token::RawVariable(rv)]);
        self.cursor = cursor.min(self.tokens.len());
        let _ = self.recalculate_tables();
        true
    }

    fn table_name_at(&self, define_tok: usize, index: usize) -> String {
        let name = match (self.tokens.get(define_tok), &self.wpd_prefix) {
            (Some(Token::RawVariable(v)), Some(prefix)) => prefix.table_name(v),
            _ => None,
        };
        name.unwrap_or_else(|| format!("Table{}", index + 1))
    }

    /// Row and Cell codes whose stored number no longer matches the text of their cell. WP
    /// calculates with the stored numbers. The last part is the key for `kept_numbers`, and whether
    /// the code comes from WP itself.
    fn outdated_cell_numbers(&self) -> Vec<(usize, Token, (u64, bool))> {
        let mut out = Vec::new();
        let marks = NumberMarks::all_of(&self.tokens);
        for t in scan_doc_tables(&self.tokens) {
            let columns = &t.number_types;
            for cell in t.rows.iter().flat_map(|r| &r.cells).filter(|c| !c.covered_from_above) {
                let Some(Token::RawVariable(rv)) = self.tokens.get(cell.marker_tok) else { continue };
                let Some(mut code) = CellCode::parse(rv) else { continue };
                let text = tokens_plain_text_slice(&self.tokens, cell.body_start, cell.end_tok);
                let column = columns.get(cell.col_idx).copied().unwrap_or_default();
                if code.sync_number(&text, column, NumberMarks::at(&marks, cell.end_tok)) {
                    let key = cell_key(rv, &text);
                    if !self.kept_numbers.contains(&key) {
                        out.push((cell.marker_tok, Token::RawVariable(code.to_code(rv)), (key, !code.is_from_wordexact(rv))));
                    }
                }
            }
        }
        out
    }

    /// Replace the text at `start..end` by `text`, keeping the codes around it.
    fn replace_cell_text(&mut self, start: usize, end: usize, text: &str) {
        let end = end.min(self.tokens.len());
        if tokens_plain_text_slice(&self.tokens, start, end) == text {
            return;
        }
        let mut new = Vec::new();
        let mut placed = false;
        for tok in self.tokens.iter_range(start..end) {
            if tok.to_plain_text().is_none() {
                new.push(tok.clone());
            } else if !placed {
                new.extend(text.chars().map(crate::merge::char_to_token));
                placed = true;
            }
        }
        if !placed {
            new.extend(text.chars().map(crate::merge::char_to_token));
        }
        self.replace_tok_span(start, end, &new);
    }

    /// Recalculate all table formulas and floating cells across the entire document.
    ///
    /// A formula that uses something wordexact cannot calculate keeps the result it has.
    pub fn recalculate_tables(&mut self) -> crate::table_formula::RecalcReport {
        self.recalculate_tables_at(None)
    }

    /// [`Self::recalculate_tables`] with `now` as the time for `TIME()`, `DATE()` and the like.
    pub fn recalculate_tables_at(&mut self, now: Option<crate::dates::DateTime>) -> crate::table_formula::RecalcReport {
        use crate::table_formula::{
            eval_formula_value, needs_another_pass, wp_error_number, CalcTable, FormulaClock, FormulaEnv, FormulaValue,
            RecalcReport, NOT_CALCULATED,
        };
        use std::collections::{BTreeMap, BTreeSet};
        /// Largest table that is calculated (rows times columns).
        const MAX_CELLS: usize = 1 << 20;

        let mut report = RecalcReport::default();
        for (at, tok, _) in self.outdated_cell_numbers() {
            self.replace_tok_span(at, at + 1, &[tok]);
        }
        let marks = NumberMarks::all_of(&self.tokens);
        let marks_at = |at: usize| NumberMarks::at(&marks, at);
        let scanned = scan_doc_tables(&self.tokens);
        // Formula cells: table, row, scanned cell and number type.
        let mut cells = Vec::new();
        let mut calc_tables = Vec::with_capacity(scanned.len());
        let mut clock = FormulaClock { now: now.or_else(|| Some(crate::dates::DateTime::now())), ..FormulaClock::default() };
        for (ti, t) in scanned.iter().enumerate() {
            let cols = t.col_widths.len().max(1);
            let rows = if t.rows.len() * cols > MAX_CELLS { 0 } else { t.rows.len() };
            let mut values = vec![vec![None; cols]; rows];
            let mut formulas = vec![vec![None; cols]; rows];
            let mut texts = vec![vec![String::new(); cols]; rows];
            clock.date_formats.push(self.date_format_at(t.table_start));
            let columns = &t.number_types;
            for (r, row) in t.rows.iter().enumerate().take(rows) {
                for cell in &row.cells {
                    let Some(Token::RawVariable(rv)) = self.tokens.get(cell.marker_tok) else { continue };
                    let Some(code) = CellCode::parse(rv).filter(|_| cell.col_idx < cols) else { continue };
                    let c = cell.col_idx;
                    if !code.text_format().ignore_calc {
                        texts[r][c] = tokens_plain_text_slice(&self.tokens, cell.body_start, cell.end_tok).trim().to_string();
                        values[r][c] = code.value().or_else(|| {
                            let txt = tokens_plain_text_slice(&self.tokens, cell.body_start, cell.end_tok);
                            marks_at(cell.end_tok).read(&txt)
                        });
                    }
                    if code.has_formula() {
                        // One that cannot be read counts as a function that is not known here.
                        formulas[r][c] = Some(code.formula(r, c).unwrap_or_else(|| "\"".into()));
                        let column = columns.get(c).copied().unwrap_or_default();
                        cells.push((ti, r, cell.clone(), code.number_type().unwrap_or(column)));
                    }
                }
            }
            calc_tables.push(CalcTable { name: self.table_name_at(t.table_start, ti), rows, cols, values, formulas, texts });
        }

        let mut floating_map: BTreeMap<String, (Option<String>, Option<f64>)> = BTreeMap::new();
        let mut floating = Vec::new();
        let mut open = None;
        for i in 0..self.tokens.len() {
            let Token::RawVariable(rv) = &self.tokens[i] else { continue };
            if let Some(cell) = FloatingCell::parse(rv) {
                // WP writes the code twice when the cell has a formula or value.
                open = Some((i, cell));
            } else if native_table::is_floating_cell_end(rv) {
                let Some((begin, cell)) = open.take() else { continue };
                let name = cell.name(self.wpd_prefix.as_ref()).unwrap_or_default();
                let txt = tokens_plain_text_slice(&self.tokens, begin + 1, i);
                floating_map.insert(name.clone(), (cell.formula(), marks_at(i).read(&txt)));
                if let Some(formula) = cell.formula() {
                    floating.push((begin, i, name, formula, cell.number()));
                }
            }
        }

        let mut env = FormulaEnv {
            tables: &mut calc_tables,
            floating: &floating_map,
            cur_table: None,
            cur_row: 0,
            cur_col: 0,
            visiting: BTreeSet::new(),
            results: BTreeMap::new(),
            clock: &clock,
            cells_read: 0,
        };
        let mut results: Vec<Option<Result<FormulaValue, String>>> = vec![None; cells.len()];
        // Long chains of cells that refer to cells further down need several passes.
        for _ in 0..64 {
            let mut progress = false;
            let mut waiting = false;
            for (slot, (ti, r, cell, _)) in results.iter_mut().zip(&cells) {
                if slot.as_ref().is_some_and(|res| !needs_another_pass(res)) {
                    continue;
                }
                let key = (*ti, *r, cell.col_idx);
                env.cur_table = Some(*ti);
                env.cur_row = *r;
                env.cur_col = cell.col_idx;
                env.visiting = BTreeSet::from([key]);
                let formula = env.tables[*ti].formulas[*r][cell.col_idx].clone().unwrap_or_default();
                let res = eval_formula_value(&formula, &mut env);
                env.remember(key, &res);
                if let Ok(v) = &res {
                    env.tables[*ti].values[*r][cell.col_idx] = if let FormulaValue::Number(n) = v { Some(*n) } else { None };
                }
                progress |= !needs_another_pass(&res);
                waiting |= needs_another_pass(&res);
                *slot = Some(res);
            }
            if !waiting || !progress {
                break;
            }
        }

        // (code, text start, text end, result, number type), changed from the back.
        let mut changes = Vec::new();
        let mut last_table = None;
        for (res, (ti, r, cell, number)) in results.into_iter().zip(&cells) {
            if last_table != Some(*ti) {
                last_table = Some(*ti);
                report.tables_recalculated += 1;
            }
            report.cells_evaluated += 1;
            let res = res.unwrap_or_else(|| Err(NOT_CALCULATED.into()));
            if let Err(e) = &res {
                let label = CalcTable::col_label(cell.col_idx);
                report.errors.push(format!("{}.{label}{}: {e}", env.tables[*ti].name, r + 1));
            }
            changes.push((cell.marker_tok, cell.body_start, cell.end_tok, res, *number));
        }
        env.cur_table = None;
        for (begin, end, name, formula, number) in floating {
            env.visiting = BTreeSet::new();
            let res = eval_formula_value(&formula, &mut env);
            if let Err(e) = &res {
                report.errors.push(format!("Floating {name}: {e}"));
            }
            report.floating_cells_evaluated += 1;
            changes.push((begin, begin + 1, end, res, number));
        }

        changes.sort_by_key(|c| std::cmp::Reverse(c.0));
        for (code_tok, start, end, res, number) in changes {
            let (stored, text) = match res {
                Ok(FormulaValue::Number(v)) => (Ok(Some(v)), number.format(v)),
                Ok(FormulaValue::Text(text)) => (Ok(None), Some(text)),
                Ok(FormulaValue::Nothing) => (Ok(None), Some(String::new())),
                Err(e) => match wp_error_number(&e) {
                    Some(0x19) => (Err(0x19), Some("ERR".to_string())),
                    Some(n) => (Err(n), Some("??".to_string())),
                    None => continue,
                },
            };
            // A date or another currency: the text would be wrong, so the cell stays as it is.
            let Some(text) = text else { continue };
            // Cells are changed from the back, so the places of the codes in front are the same.
            self.replace_cell_text(start, end, &NumberMarks::at(&marks, end).write(text));
            let Some(Token::RawVariable(rv)) = self.tokens.get(code_tok) else { continue };
            let mut new = rv.clone();
            match CellCode::parse(rv) {
                Some(mut code) => {
                    code.set_result(stored);
                    new = code.to_code(rv);
                }
                None => native_table::set_floating_result(&mut new, stored),
            }
            if new != *rv {
                self.replace_tok_span(code_tok, code_tok + 1, &[Token::RawVariable(new)]);
            }
        }
        report
    }

    // ---- Mail Merge & Sort Helpers (Phase 9 M4) ----

    /// Insert `FIELD(name)`.
    pub fn insert_merge_field(&mut self, name: &str) {
        self.make_merge_file(MergeFileKind::Form);
        self.insert_tokens(&merge_codes::merge_field(name));
    }

    /// Insert `ENDFIELD` and, as WP does, a hard return.
    pub fn insert_merge_end_field(&mut self) {
        self.make_merge_file(MergeFileKind::TextData);
        self.insert_tokens(&[merge_codes::merge_single(merge_codes::cmd::ENDFIELD), Token::HardReturn]);
    }

    /// Insert `ENDRECORD` and, as WP does, a hard page.
    pub fn insert_merge_end_record(&mut self) {
        self.make_merge_file(MergeFileKind::TextData);
        self.insert_tokens(&[merge_codes::merge_single(merge_codes::cmd::ENDRECORD), Token::HardPage]);
    }

    /// Insert the names of the fields at the start of a data file.
    pub fn insert_merge_field_names(&mut self, names: &[&str]) {
        self.make_merge_file(MergeFileKind::TextData);
        self.insert_tokens(&merge_codes::merge_field_names(names));
    }

    /// Insert any merge command. `params` may hold other commands, such as `FIELD(Name)`.
    /// The commands of data files get the line and page ends that WP inserts with them.
    pub fn insert_merge_command(&mut self, command: u8, params: &str) {
        match command {
            merge_codes::cmd::ENDFIELD => self.insert_merge_end_field(),
            merge_codes::cmd::ENDRECORD => self.insert_merge_end_record(),
            merge_codes::cmd::FIELDNAMES => self.insert_merge_field_names(&[params]),
            _ => {
                self.make_merge_file(MergeFileKind::Form);
                self.insert_tokens(&merge_codes::merge_command_from_text(command, params));
            }
        }
    }

    /// Make this a merge file of `kind`, unless it is one already.
    fn make_merge_file(&mut self, kind: MergeFileKind) {
        if self.merge_file_kind().is_none() {
            self.set_merge_file(Some(kind), None);
        }
    }

    pub fn merge_file_kind(&self) -> Option<MergeFileKind> {
        let packets = &self.wpd_prefix()?.packets;
        let packet = packets.iter().find(|p| p.packet_type == PACKET_MERGE_FILE_KIND)?;
        match packet.data.first()? {
            1 => Some(MergeFileKind::Form),
            2 => Some(MergeFileKind::TableData),
            4 => Some(MergeFileKind::TextData),
            _ => None,
        }
    }

    /// Say what kind of merge file this is and which data file goes with a form.
    pub fn set_merge_file(&mut self, kind: Option<MergeFileKind>, associated: Option<&str>) {
        let types = [PACKET_MERGE_FILE_KIND, PACKET_MERGE_ASSOCIATED_FILE];
        if self.wpd_prefix().is_some_and(|p| p.packets.iter().any(|p| types.contains(&p.packet_type))) {
            self.snapshot_prefix_replace_if_capturing();
        }
        let prefix = self.ensure_wpd_prefix_mut();
        prefix.clear_packets(&types);
        if let Some(kind) = kind {
            prefix.append_packet(0x08, PACKET_MERGE_FILE_KIND, 1, vec![kind as u8, 0]);
        }
        if let Some(name) = associated {
            let data = name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            prefix.append_packet(0x08, PACKET_MERGE_ASSOCIATED_FILE, 1, data);
        }
        self.mark_prefix_dirty();
    }

    /// How the merge codes of this document are displayed.
    pub fn merge_display(&self) -> merge_codes::MergeDisplay {
        merge_codes::merge_display(self.wpd_prefix())
    }

    pub fn set_merge_display(&mut self, display: merge_codes::MergeDisplay) {
        if self.merge_display() != display {
            merge_codes::set_merge_display(self.ensure_wpd_prefix_mut(), display);
            self.mark_prefix_dirty();
        }
    }

    /// Insert a date that WP and [`Self::refresh_dates`] bring up to date.
    pub fn insert_date_code(&mut self, now: &crate::dates::DateTime) {
        let text = now.format(&self.date_format_at_cursor());
        self.insert_tokens(&crate::dates::date_code_tokens(&text));
    }

    /// The date format in force at the cursor.
    pub fn date_format_at_cursor(&self) -> Vec<u16> {
        self.date_format_at(self.cursor)
    }

    fn date_format_at(&self, pos: usize) -> Vec<u16> {
        let before = (0..pos.min(self.tokens.len())).rev();
        before
            .filter_map(|i| match &self.tokens[i] {
                Token::RawVariable(rv) => crate::dates::date_format(rv),
                _ => None,
            })
            .next()
            .unwrap_or_else(|| crate::dates::DEFAULT_DATE_FORMAT.to_vec())
    }

    /// Set the format of the dates after the cursor.
    pub fn insert_date_format(&mut self, items: &[u16]) {
        let old = self.date_format_at_cursor();
        self.insert_token(Token::RawVariable(crate::dates::date_format_code(items, Some(&old))));
    }

    /// Undo the changes WP 8.1 made by itself to its automatic paragraph styles, as WP does
    /// when it opens a document, and return how many paragraphs changed.
    ///
    /// When an attribute is switched inside a heading of WP's own (`Auto Heading 1`), WP
    /// changes the style: new codes and a new hash in the style packet, a copy of the old
    /// style in a packet of type `0x7B`, and a `D4 54` code at the cursor that names both
    /// (docs/re/18). Opened again, WP shows such a file with the old style: it writes the
    /// packet and the codes of every paragraph back as they were. This does the same. Like
    /// [`Self::refresh_dates`] it is no edit of the user's; plain loading never calls it, so a
    /// file is still saved as it came.
    pub fn refresh_styles(&mut self) -> usize {
        let Some(prefix) = self.wpd_prefix.as_ref() else {
            return 0;
        };
        let system_paragraph_style = |data: &[u8]| {
            let as_style = crate::wpd::PrefixPacket {
                id: 0,
                flags: 0,
                packet_type: crate::wpd::PACKET_STYLE_DATA,
                use_count: 0,
                hidden_count: 0,
                data: data.to_vec(),
            };
            as_style.parse_style_data().filter(|d| d.kind == StyleKind::Paragraph).and_then(|d| d.system_id)
        };
        // For each changed style the oldest copy: it has the lowest number.
        let mut restore: std::collections::BTreeMap<u16, u16> = Default::default();
        for tok in self.tokens.iter() {
            let Token::RawVariable(v) = tok else { continue };
            if (v.group, v.subgroup) != (0xD4, 0x54) {
                continue;
            }
            let [style, copy] = v.prefix_ids()[..] else { continue };
            let (Some(now), Some(before)) = (prefix.packet_by_id(style), prefix.packet_by_id(copy)) else { continue };
            if now.packet_type != crate::wpd::PACKET_STYLE_DATA || before.packet_type != STYLE_HISTORY || now.data == before.data {
                continue;
            }
            let system = system_paragraph_style(&now.data);
            if system.is_some() && system == system_paragraph_style(&before.data) {
                let oldest = restore.entry(style).or_insert(copy);
                *oldest = (*oldest).min(copy);
            }
        }
        if restore.is_empty() {
            return 0;
        }
        self.snapshot_prefix_replace_if_capturing();
        let mut defs: std::collections::BTreeMap<u16, Option<crate::wpd::StyleDefinition>> = Default::default();
        if let Some(prefix) = self.wpd_prefix.as_mut() {
            for (&style, &copy) in &restore {
                let Some(data) = prefix.packet_by_id(copy).map(|p| p.data.clone()) else { continue };
                if let Some(packet) = prefix.packets.iter_mut().find(|p| p.id == style) {
                    packet.data = data;
                    defs.insert(style, packet.parse_style_data());
                }
            }
        }
        self.note_prefix_mutated();
        self.rewrite_styled_paragraphs(&defs)
    }

    /// Bring the date codes of the text, headers, footers and notes up to date. Returns the
    /// number of dates changed. This is no edit of the user's: it cannot be undone.
    pub fn refresh_dates(&mut self, now: &crate::dates::DateTime) -> usize {
        let capture = self.undo_capture.take();
        let mut changed = 0;
        for (range, text) in crate::dates::outdated_dates(self.tokens.iter(), now).into_iter().rev() {
            let new: Vec<Token> = text.chars().map(Token::Char).collect();
            let (len, cursor) = (new.len(), self.cursor);
            self.splice_tokens_raw(range.start, range.end, new);
            self.cursor = if cursor >= range.end {
                cursor - range.len() + len
            } else {
                cursor.min(range.start)
            };
            changed += 1;
        }
        let mut packets = Vec::new();
        for (prefix, pkt) in self.wpd_prefix.iter().flat_map(|p| p.packets.iter().map(move |pkt| (p, pkt))) {
            if pkt.subdocument_stream_bytes().is_none() {
                continue;
            }
            let Some(mut tokens) = prefix.subdocument_tokens(pkt.id) else { continue };
            let dates = crate::dates::outdated_dates(tokens.iter(), now);
            changed += dates.len();
            for (range, text) in dates.iter().rev() {
                tokens.splice(range.clone(), text.chars().map(Token::Char));
            }
            if !dates.is_empty() {
                packets.push((pkt.id, tokens));
            }
        }
        if let (Some(prefix), false) = (&mut self.wpd_prefix, packets.is_empty()) {
            for (pid, tokens) in &packets {
                prefix.update_subdocument_packet(*pid, tokens);
            }
            self.mark_prefix_dirty();
        }
        self.undo_capture = capture;
        changed
    }

    /// Insert > Other > Filename, or Path and Filename: the name of the file at `path`, kept up
    /// to date by `refresh_filenames`. An unnamed document shows nothing yet.
    pub fn insert_filename(&mut self, with_path: bool, path: Option<&str>) {
        use crate::filename::{filename_tokens, shown_name, PACKET_FILENAME, PACKET_FILENAME_DATA};
        let held = self.wpd_prefix().and_then(|p| {
            let same = |k: &&crate::wpd::PrefixPacket| k.packet_type == PACKET_FILENAME && k.data == PACKET_FILENAME_DATA;
            p.packets.iter().find(same).map(|k| k.id)
        });
        let pid = match held {
            Some(pid) => pid,
            None => {
                self.snapshot_prefix_replace_if_capturing();
                let prefix = self.ensure_wpd_prefix_mut();
                let pid = prefix.append_packet(0, PACKET_FILENAME, 1, PACKET_FILENAME_DATA.to_vec());
                self.mark_prefix_dirty();
                pid
            }
        };
        let shown = path.map_or("", |p| shown_name(p, with_path));
        self.insert_tokens(&filename_tokens(pid, with_path, shown));
    }

    /// Write the name of the file at `path` into every file name code of the text, headers,
    /// footers and notes, as WP does when it opens or saves a document. Returns the number of
    /// names changed. The change moves the text behind a name, so a caller that keeps an undo
    /// history must record it like an edit (inside an undo capture): entries made before it would
    /// otherwise be undone at the wrong place.
    pub fn refresh_filenames(&mut self, path: &str) -> usize {
        use crate::filename::outdated_filenames;
        let mut changed = 0;
        // A file name code has group `0xD4`; a text without one is not read a second time.
        let is_name = |tok: &Token| matches!(tok, Token::RawVariable(rv) if rv.group == 0xD4);
        let names = if self.tokens.kept_codes().any(is_name) {
            outdated_filenames(self.tokens.iter(), path)
        } else {
            Vec::new()
        };
        for (code_at, range, code, text) in names.into_iter().rev() {
            let mut new: Vec<Token> = vec![Token::RawVariable(code)];
            new.extend(text.chars().map(Token::Char));
            let (len, cursor) = (new.len(), self.cursor);
            let old = range.end - code_at;
            self.splice_tokens_raw(code_at, range.end, new);
            self.cursor = if cursor >= range.end {
                cursor - old + len
            } else {
                cursor.min(code_at + 1)
            };
            changed += 1;
        }
        let mut packets = Vec::new();
        for (prefix, pkt) in self.wpd_prefix.iter().flat_map(|p| p.packets.iter().map(move |pkt| (p, pkt))) {
            if pkt.subdocument_stream_bytes().is_none() {
                continue;
            }
            let Some(mut tokens) = prefix.subdocument_tokens(pkt.id) else { continue };
            let names = outdated_filenames(tokens.iter(), path);
            changed += names.len();
            for (code_at, range, code, text) in names.iter().rev() {
                let new = std::iter::once(Token::RawVariable(code.clone())).chain(text.chars().map(Token::Char));
                tokens.splice(*code_at..range.end, new);
            }
            if !names.is_empty() {
                packets.push((pkt.id, tokens));
            }
        }
        if !packets.is_empty() {
            self.snapshot_prefix_replace_if_capturing();
        }
        if let (Some(prefix), false) = (&mut self.wpd_prefix, packets.is_empty()) {
            for (pid, tokens) in &packets {
                prefix.update_subdocument_packet(*pid, tokens);
            }
            self.mark_prefix_dirty();
        }
        changed
    }

    /// Create an empty document preserving this document's prefix packets and open style prefix.
    pub fn clone_shell_for_output(&self) -> Self {
        let min_c = self.min_cursor();
        let open_prefix: Vec<Token> = self.tokens.iter().take(min_c).cloned().collect();
        let mut out = Self {
            tokens: TokenBuffer::from_vec(open_prefix),
            cursor: min_c,
            page: self.page,
            base_page: self.page,
            page_codes_len: self.page_codes_len,
            wpd_prefix: self.wpd_prefix.clone(),
            keep_short_codes: self.keep_short_codes,
            doc_id: next_doc_id(),
            revision: 1,
            edit_ring: [(0, 0, 0, 0); EDIT_RING_CAP],
            edit_ring_head: 0,
            edit_ring_len: 0,
            undo_capture: None,
            has_undo_marks: None,
            notes_changed: false,
            formats_changed: false,
            typed_last: None,
            fresh_alignment: false,
            kept_numbers: Default::default(),
            subdoc_digests: Default::default(),
        };
        out.cursor = out.min_cursor();
        out
    }

    /// Extract visible cell strings from the first table in the document (for Mail Merge data files).
    pub fn first_table_grid_text(&self) -> Option<Vec<Vec<String>>> {
        let tables = scan_doc_tables(&self.tokens);
        let t = tables.first()?;
        let mut out = Vec::with_capacity(t.rows.len());
        for row in &t.rows {
            let mut rv = Vec::with_capacity(t.col_widths.len());
            for c in 0..t.col_widths.len() {
                if let Some(cell) = row.cells.iter().find(|cl| cl.col_idx == c) {
                    rv.push(tokens_plain_text_slice(
                        &self.tokens,
                        cell.body_start,
                        cell.end_tok,
                    ));
                } else {
                    rv.push(String::new());
                }
            }
            out.push(rv);
        }
        Some(out)
    }

    /// Append a `0x6F` graphics data packet to this document's prefix and return its PID.
    pub fn add_graphics_data_packet_public(&mut self, bytes: &[u8]) -> u16 {
        self.ensure_wpd_prefix_mut().add_graphics_data_packet(bytes)
    }

    /// Replace token span `[start, end)` with `replacement` while recording undo/dirty tracking.
    pub fn replace_range_with_tokens(&mut self, start: usize, end: usize, replacement: &[Token]) {
        let lo = start.max(self.min_cursor()).min(self.tokens.len());
        let hi = end.max(lo).min(self.tokens.len());
        self.replace_tok_span(lo, hi, replacement);
    }

    /// Sort non-header rows of the table at the cursor, keeping `is_header` rows pinned at top.
    pub fn sort_table_rows_at_cursor<F, C>(&mut self, keep_pred: F, cmp: C) -> Option<usize>
    where
        F: Fn(&[String]) -> bool,
        C: Fn(&[String], &[String]) -> std::cmp::Ordering,
    {
        let ctx = self.table_context_at_cursor()?;
        let tables = scan_doc_tables(&self.tokens);
        let t = tables[ctx.table_index].clone();
        let mut ed = t.into_editable(&self.tokens);
        let mut headers = Vec::new();
        let mut data_rows = Vec::new();
        for row in ed.rows {
            let is_hdr = row.code.as_ref().is_some_and(|c| row_format(c).is_header);
            if is_hdr && data_rows.is_empty() {
                headers.push(row);
            } else {
                data_rows.push(row);
            }
        }
        let row_texts = |row: &EditableRow| -> Vec<String> {
            row.cells
                .iter()
                .map(|c| c.content.iter().filter_map(Token::to_plain_text).collect())
                .collect()
        };
        data_rows.retain(|r| keep_pred(&row_texts(r)));
        data_rows.sort_by(|a, b| cmp(&row_texts(a), &row_texts(b)));
        let sorted_count = data_rows.len();
        headers.extend(data_rows);
        ed.rows = headers;
        let rebuilt = ed.to_tokens();
        self.replace_tok_span(ctx.table_start_tok, ctx.table_end_tok, &rebuilt);
        self.restore_table_cursor(ctx.table_index, 0, 0);
        Some(sorted_count)
    }

    /// Replace the document's prefix packet table (used by converters importing RTF/HTML/WP metadata).
    pub fn set_wpd_prefix(&mut self, prefix: WpdPrefix) {
        self.wpd_prefix = Some(prefix);
        self.record_edit(0, 0, FULL_DOC_DIRTY_SENTINEL);
    }

    /// Record a full-document layout invalidation (e.g. after bulk prefix updates).
    pub fn mark_prefix_dirty(&mut self) {
        self.record_edit(0, 0, FULL_DOC_DIRTY_SENTINEL);
    }
}

/// Cursor location inside a document table (returned by `Document::table_context_at_cursor`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableCursorContext {
    pub table_index: usize,
    pub table_name: String,
    pub table_start_tok: usize,
    pub table_def_tok: usize,
    pub table_end_tok: usize,
    pub row: usize,
    pub col: usize,
    pub num_rows: usize,
    pub num_cols: usize,
    pub cell_body_start: usize,
    pub cell_body_end: usize,
}

#[derive(Debug, Clone)]
struct ScannedCell {
    marker_tok: usize,
    body_start: usize,
    end_tok: usize,
    col_idx: usize,
    col_span: u8,
    row_span: u8,
    covered_from_above: bool,
}

impl ScannedCell {
    fn content_start(&self) -> usize {
        self.body_start
    }
}

#[derive(Debug, Clone)]
struct ScannedRow {
    cells: Vec<ScannedCell>,
}

#[derive(Debug, Clone)]
struct ScannedTable {
    table_start: usize,
    table_end: usize,
    col_widths: Vec<i32>,
    /// Number type of each column definition.
    number_types: Vec<NumberType>,
    rows: Vec<ScannedRow>,
}

#[derive(Debug, Clone)]
pub(crate) struct EditableCell {
    pub(crate) col_idx: usize,
    pub(crate) col_span: u8,
    pub(crate) row_span: u8,
    pub(crate) covered_from_above: bool,
    /// Formula with references to the cells of this table as they were when it was read.
    pub(crate) formula: Option<String>,
    pub(crate) content: Vec<Token>,
    /// The original Table Row/Cell code (`None` for a new cell).
    pub(crate) code: Option<RawVariableFunction>,
}

#[derive(Debug, Clone)]
pub(crate) struct EditableRow {
    /// The original Table Row code (`None` for a new row).
    pub(crate) code: Option<RawVariableFunction>,
    pub(crate) cells: Vec<EditableCell>,
}

#[derive(Debug, Clone)]
pub(crate) struct EditableTable {
    pub(crate) col_widths: Vec<i32>,
    /// The original column code for each entry of `col_widths` (`None` for a new column).
    pub(crate) col_codes: Vec<Option<RawVariableFunction>>,
    /// Original codes from Table Define up to the first row.
    pub(crate) definition: Vec<Token>,
    pub(crate) off_code: RawVariableFunction,
    pub(crate) rows: Vec<EditableRow>,
}

impl ScannedTable {
    fn into_editable(self, tokens: &crate::token_buffer::TokenBuffer) -> EditableTable {
        let raw = |i: usize| match tokens.get(i) {
            Some(Token::RawVariable(v)) => Some(v.clone()),
            _ => None,
        };
        let first_row = self.rows.first().and_then(|r| r.cells.first());
        let definition_end = first_row.map_or(self.table_end.saturating_sub(1), |c| c.marker_tok);
        let definition: Vec<Token> =
            tokens.iter_range(self.table_start..definition_end).cloned().collect();
        let mut undo = UndoText::default();
        let mut col_codes: Vec<_> = definition
            .iter()
            .filter(|t| !undo.hides(t))
            .filter_map(|t| match t {
                Token::RawVariable(v) if v.table_col_def().is_some() => Some(Some(v.clone())),
                _ => None,
            })
            .collect();
        col_codes.resize(self.col_widths.len(), None);
        let off_code = raw(self.table_end.saturating_sub(1))
            .filter(|v| v.is_table_off())
            .unwrap_or_else(RawVariableFunction::table_off);
        let rows = self
            .rows
            .into_iter()
            .enumerate()
            .map(|(row_idx, r)| EditableRow {
                code: r.cells.first().and_then(|c| raw(c.marker_tok)),
                cells: r
                    .cells
                    .into_iter()
                    .map(|c| {
                        let mut content = Vec::new();
                        for i in c.body_start..c.end_tok.min(tokens.len()) {
                            content.push(tokens[i].clone());
                        }
                        let code = raw(c.marker_tok);
                        let formula = code
                            .as_ref()
                            .and_then(CellCode::parse)
                            .and_then(|code| code.formula(row_idx, c.col_idx));
                        EditableCell {
                            col_idx: c.col_idx,
                            col_span: c.col_span,
                            row_span: c.row_span,
                            covered_from_above: c.covered_from_above,
                            formula,
                            content,
                            code,
                        }
                    })
                    .collect(),
            })
            .collect();
        EditableTable {
            col_widths: self.col_widths,
            col_codes,
            definition,
            off_code,
            rows,
        }
    }
}

impl EditableTable {
    fn to_tokens(&self) -> Vec<Token> {
        let mut out = Vec::new();
        let ncols = self.col_widths.len().clamp(1, usize::from(u8::MAX)) as u8;
        let mut columns = self.col_widths.iter().zip(&self.col_codes).map(|(&w, code)| {
            let w = w.max(MIN_COLUMN_WPU);
            Token::RawVariable(match code {
                Some(code) if code.table_col_def().is_some_and(|d| d.width_wpu == w) => code.clone(),
                Some(code) => {
                    let mut code = code.clone();
                    let w = w.min(i32::from(u16::MAX)) as u16;
                    code.patch_non_deletable(1, &w.to_le_bytes());
                    code
                }
                None => RawVariableFunction::table_col_def_fn(w, 100, 100),
            })
        });
        let mut undo = UndoText::default();
        for tok in &self.definition {
            match tok {
                tok if undo.hides(tok) => out.push(tok.clone()),
                Token::RawVariable(v) if v.is_table_def_on() => {
                    let mut v = v.clone();
                    v.set_table_column_count(ncols);
                    out.push(Token::RawVariable(v));
                }
                Token::RawVariable(v) if v.is_table_col_def() => out.extend(columns.next()),
                Token::RawVariable(v) if v.is_table_def_off() => {
                    out.extend(columns.by_ref());
                    out.push(tok.clone());
                }
                _ => out.push(tok.clone()),
            }
        }
        for (ri, row) in self.rows.iter().enumerate() {
            for (ci, cell) in row.cells.iter().enumerate() {
                let sp = if cell.col_span > 1 || cell.row_span > 1 || cell.covered_from_above {
                    Some(TableCellSpan {
                        col_span: cell.col_span.max(1),
                        row_span: cell.row_span.max(1),
                        covered_from_above: cell.covered_from_above,
                    })
                } else {
                    None
                };
                // A row that lost its first cell keeps its row attributes.
                let own_row_code = cell.code.as_ref().filter(|c| c.is_table_row());
                let original = match ci {
                    0 => own_row_code.or(row.code.as_ref()).or(cell.code.as_ref()),
                    _ => cell.code.as_ref(),
                };
                let mut code = match original {
                    Some(code) => code.table_boundary_with(ci == 0, sp),
                    None if ci == 0 => RawVariableFunction::table_row(sp),
                    None => RawVariableFunction::table_cell(sp),
                };
                if let (Some(f), Some(mut c)) = (&cell.formula, CellCode::parse(&code)) {
                    c.rewrite_formula(f, ri, cell.col_idx);
                    code = c.to_code(&code);
                }
                if (ri, ci) == (0, 0) {
                    crate::native_table::place_first_row(&mut code);
                }
                out.push(Token::RawVariable(code));
                out.extend(cell.content.iter().cloned());
            }
        }
        out.push(Token::RawVariable(self.off_code.clone()));
        out
    }

    fn set_format(&mut self, format: &TableFormat, prefix: &mut WpdPrefix) -> bool {
        for tok in &mut self.definition {
            if let Token::RawVariable(v) = tok {
                if v.is_table_def_on() {
                    format.apply(v, prefix);
                    return true;
                }
            }
        }
        false
    }

    /// See [`Document::set_table_pro_meta`].
    fn set_borders_and_shading(
        &mut self,
        meta: &crate::codes::TableProMeta,
        prefix: &mut WpdPrefix,
    ) -> bool {
        let format = TableFormat {
            name: Some(meta.name.clone()).filter(|n| n != "Table1"),
            default_line: Some(meta.default_border),
            ..TableFormat::default()
        };
        let done = self.set_format(&format, prefix);
        let headers = usize::from(meta.header_rows);
        let shade = |pct: u8| if pct == 0 { 100 } else { pct };
        for r in 0..self.rows.len() {
            let format = self.rows[r].code.as_ref().map(row_format).unwrap_or_default();
            self.edit_cell(r, 0, |c, _| {
                c.set_row_format(&RowFormat { is_header: r < headers, ..format });
            });
            let fill = if r < headers {
                meta.header_fill_rgb.map(|rgb| (rgb, shade(meta.header_shading_pct)))
            } else if (r - headers) % 2 == 1 {
                meta.alt_row_fill_rgb.map(|rgb| (rgb, shade(meta.alt_row_shading_pct)))
            } else {
                None
            };
            if fill.is_some() {
                for i in 0..self.rows[r].cells.len() {
                    self.edit_cell(r, i, |c, _| c.set_fill(fill, prefix));
                }
            }
        }
        done
    }

    /// Change the attributes of cell `(row, index)`.
    fn edit_cell(&mut self, row: usize, index: usize, f: impl FnOnce(&mut CellCode, usize)) -> bool {
        let row_code = self.rows.get(row).and_then(|r| r.code.clone());
        let Some(cell) = self.rows.get_mut(row).and_then(|r| r.cells.get_mut(index)) else {
            return false;
        };
        let code = cell.code.take().or(row_code.filter(|_| index == 0));
        let code = code.unwrap_or_else(|| match index {
            0 => RawVariableFunction::table_row(None),
            _ => RawVariableFunction::table_cell(None),
        });
        let mut attrs = CellCode::parse(&code);
        if let Some(c) = &mut attrs {
            f(c, cell.col_idx);
            cell.formula = c.formula(row, cell.col_idx);
        }
        let code = attrs.map_or_else(|| code.clone(), |c| c.to_code(&code));
        if index == 0 {
            self.rows[row].code = Some(code.clone());
        }
        self.rows[row].cells[index].code = Some(code);
        // The next code describes the attributes this cell had; WP does not need that copy.
        let next = match self.rows[row].cells.get_mut(index + 1) {
            Some(c) => c.code.as_mut(),
            None => match self.rows.get_mut(row + 1) {
                Some(r) => {
                    if let Some(code) = &mut r.code {
                        forget_previous_cell(code);
                    }
                    r.cells.first_mut().and_then(|c| c.code.as_mut())
                }
                None => {
                    self.off_code = RawVariableFunction::table_off();
                    None
                }
            },
        };
        if let Some(code) = next {
            forget_previous_cell(code);
        }
        true
    }
}

fn forget_previous_cell(code: &mut RawVariableFunction) {
    if let Some(mut c) = CellCode::parse(code) {
        c.drop_previous_cell();
        *code = c.to_code(code);
    }
}

fn shift_table_formulas(t: &mut EditableTable, is_row: bool, at_idx: usize, delta: isize) {
    for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
        if let Some(f) = &mut cell.formula {
            *f = crate::table_formula::shift_formula_refs(f, is_row, at_idx, delta);
        }
    }
}

fn tokens_plain_text_slice(tokens: &crate::token_buffer::TokenBuffer, start: usize, end: usize) -> String {
    let mut s = String::new();
    let mut undo = UndoText::default();
    for i in start..end.min(tokens.len()) {
        if undo.hides(&tokens[i]) {
            continue;
        }
        if let Some(txt) = tokens[i].to_plain_text() {
            s.push(txt);
        }
    }
    s
}

fn scan_doc_tables(tokens: &crate::token_buffer::TokenBuffer) -> Vec<ScannedTable> {
    let mut tables = Vec::new();
    // Most documents have no table.
    if !tokens.iter().any(|t| matches!(t, Token::RawVariable(v) if v.is_table_def_on())) {
        return tables;
    }
    let mut i = 0usize;
    let mut undo = UndoText::default();
    while i < tokens.len() {
        if undo.hides(&tokens[i]) {
            i += 1;
            continue;
        }
        if let Token::RawVariable(rv) = &tokens[i] {
            if rv.is_table_def_on() {
                let table_start = i;
                i += 1;
                let mut col_widths = Vec::new();
                let mut number_types = Vec::new();
                while i < tokens.len() {
                    match &tokens[i] {
                        tok if undo.hides(tok) => i += 1,
                        Token::RawVariable(v) if v.is_table_col_def() => {
                            if let Some(cd) = v.table_col_def() {
                                col_widths.push(cd.width_wpu.max(MIN_COLUMN_WPU));
                                number_types.push(ColumnFormat::number_type(v));
                            }
                            i += 1;
                        }
                        Token::RawVariable(v) if v.is_table_def_off() => {
                            i += 1;
                            break;
                        }
                        Token::RawVariable(v) if v.is_table_row() || v.is_table_off() => break,
                        _ => i += 1,
                    }
                }
                let mut rows: Vec<ScannedRow> = Vec::new();
                let mut cur_cells: Vec<ScannedCell> = Vec::new();
                let mut cur_open: Option<ScannedCell> = None;
                let mut depth = 1usize;
                let mut table_end = tokens.len();

                while i < tokens.len() {
                    if undo.hides(&tokens[i]) {
                        i += 1;
                        continue;
                    }
                    if let Token::RawVariable(v) = &tokens[i] {
                        if v.is_table_def_on() {
                            depth += 1;
                            i += 1;
                            continue;
                        }
                        if v.is_table_off() {
                            if depth > 1 {
                                depth -= 1;
                                i += 1;
                                continue;
                            }
                            if let Some(mut c) = cur_open.take() {
                                c.end_tok = i;
                                cur_cells.push(c);
                            }
                            if !cur_cells.is_empty() {
                                rows.push(ScannedRow { cells: std::mem::take(&mut cur_cells) });
                            }
                            table_end = i + 1;
                            i += 1;
                            break;
                        }
                        if depth == 1 && v.is_table_row() {
                            if let Some(mut c) = cur_open.take() {
                                c.end_tok = i;
                                cur_cells.push(c);
                            }
                            if !cur_cells.is_empty() {
                                rows.push(ScannedRow { cells: std::mem::take(&mut cur_cells) });
                            }
                            let sp = v.table_cell_meta().span;
                            let bs = i + 1;
                            cur_open = Some(ScannedCell {
                                marker_tok: i,
                                body_start: bs,
                                end_tok: bs,
                                col_idx: 0,
                                col_span: sp.col_span.max(1),
                                row_span: sp.row_span.max(1),
                                covered_from_above: sp.covered_from_above,
                            });
                            i = bs;
                            continue;
                        }
                        if depth == 1 && v.is_table_cell() {
                            let next_col = if let Some(mut c) = cur_open.take() {
                                c.end_tok = i;
                                let nc = c.col_idx + c.col_span as usize;
                                cur_cells.push(c);
                                nc
                            } else {
                                0
                            };
                            let sp = v.table_cell_meta().span;
                            let bs = i + 1;
                            cur_open = Some(ScannedCell {
                                marker_tok: i,
                                body_start: bs,
                                end_tok: bs,
                                col_idx: next_col,
                                col_span: sp.col_span.max(1),
                                row_span: sp.row_span.max(1),
                                covered_from_above: sp.covered_from_above,
                            });
                            i = bs;
                            continue;
                        }
                    }
                    i += 1;
                }
                if col_widths.is_empty() {
                    let max_c = rows
                        .iter()
                        .flat_map(|r| r.cells.iter().map(|c| c.col_idx + c.col_span as usize))
                        .max()
                        .unwrap_or(1);
                    col_widths = equal_widths(9600, max_c);
                }
                tables.push(ScannedTable {
                    table_start,
                    table_end,
                    col_widths,
                    number_types,
                    rows,
                });
                continue;
            }
        }
        i += 1;
    }
    tables
}

/// Apply the table-wide attributes of files that old wordexact versions wrote to the tables with
/// the given numbers.
pub(crate) fn apply_legacy_table_meta(
    tokens: Vec<Token>,
    metas: &[(usize, crate::codes::TableProMeta)],
    prefix: &mut WpdPrefix,
) -> Vec<Token> {
    let tokens = TokenBuffer::from_vec(tokens);
    let tables = scan_doc_tables(&tokens);
    let mut out = Vec::with_capacity(tokens.len());
    let mut at = 0;
    for (index, meta) in metas {
        let Some(t) = tables.get(*index).filter(|t| t.table_start >= at) else { continue };
        out.extend(tokens.iter_range(at..t.table_start).cloned());
        at = t.table_end;
        let mut t = t.clone().into_editable(&tokens);
        // A fill of its own takes precedence over that of the row.
        let own: Vec<Vec<bool>> = (t.rows.iter())
            .map(|r| r.cells.iter().map(|c| c.code.as_ref().is_some_and(has_own_fill)).collect())
            .collect();
        let before = t.clone();
        t.set_borders_and_shading(meta, prefix);
        for (r, row) in own.iter().enumerate() {
            for (i, _) in row.iter().enumerate().filter(|(_, own)| **own) {
                let Some(old) = before.rows[r].cells[i].code.as_ref().and_then(CellCode::parse) else {
                    continue;
                };
                t.edit_cell(r, i, |c, _| c.copy_fill(&old));
            }
        }
        out.extend(t.to_tokens());
    }
    out.extend(tokens.iter_range(at..tokens.len()).cloned());
    out
}

fn has_own_fill(code: &RawVariableFunction) -> bool {
    CellCode::parse(code).is_some_and(|c| c.has_fill())
}

/// Options controlling `Document::find_text` and `Document::replace_all`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub backward: bool,
    pub wrap: bool,
}

/// Case conversion mode for `Document::convert_case_range`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseMode {
    Upper,
    Lower,
    InitialCap,
}

fn equal_widths(total_wpu: i32, cols: usize) -> Vec<i32> {
    let base = (total_wpu / cols as i32).max(120);
    let mut widths = vec![base; cols];
    let used = base * (cols as i32 - 1);
    widths[cols - 1] = (total_wpu - used).max(120);
    widths
}

#[cfg(test)]
mod patched_tests {
    use super::*;

    /// The chain of iterators that `PatchedTokens` replaces.
    fn slow<'a>(
        tokens: &'a [Token],
        replaced: &'a [(usize, Token)],
        added: &'a [(usize, Vec<Token>)],
    ) -> Vec<&'a Token> {
        let mut next = replaced.iter().peekable();
        let mut second = added.iter().peekable();
        let body = tokens.iter().enumerate().flat_map(move |(i, tok)| {
            let tok = next.next_if(|(at, _)| *at == i).map_or(tok, |(_, t)| t);
            let added = second.next_if(|(at, _)| *at == i).map_or(&[][..], |(_, codes)| codes);
            std::iter::once(tok).chain(added)
        });
        body.collect()
    }

    #[test]
    fn patched_tokens_are_those_of_the_chain_of_iterators() {
        let tokens: Vec<Token> = "The quick brown fox".chars().map(Token::Char).collect();
        let big = |c: char| Token::Char(c.to_ascii_uppercase());
        let codes = |n: usize| vec![Token::HardSpace; n];
        let cases: [(Vec<(usize, Token)>, Vec<(usize, Vec<Token>)>); 6] = [
            (vec![], vec![]),
            (vec![(0, big('t')), (4, big('q')), (18, big('x'))], vec![]),
            (vec![], vec![(0, codes(2)), (3, codes(0)), (4, codes(1)), (18, codes(3))]),
            (vec![(4, big('q')), (5, big('u'))], vec![(4, codes(2)), (5, codes(1)), (40, codes(1))]),
            // Out of order or twice at one place: the list goes no further, as before.
            (vec![(4, big('q')), (4, big('z')), (9, big('k'))], vec![(7, codes(1)), (2, codes(2))]),
            (vec![(30, big('q')), (2, big('e'))], vec![(6, codes(1)), (6, codes(2)), (8, codes(1))]),
        ];
        for (i, (replaced, added)) in cases.iter().enumerate() {
            let fast = PatchedTokens::new(tokens.iter(), replaced, added);
            let (least, most) = fast.size_hint();
            // `for_each` goes through `fold`, `collect` through `next`.
            let mut folded = Vec::new();
            fast.clone().for_each(|t| folded.push(t));
            let fast: Vec<&Token> = fast.collect();
            assert_eq!(fast, slow(&tokens, replaced, added), "case {i}");
            assert_eq!(folded, fast, "case {i}");
            assert!(least <= fast.len() && fast.len() <= most.unwrap(), "case {i}");
        }
    }

    /// Saving leaves out the passes for codes that a document does not have. The file must be
    /// the one that every pass gives, for the fixtures as they are and after edits that add the
    /// codes those passes look for.
    #[test]
    fn saving_leaves_out_only_passes_that_find_nothing() {
        let same = |doc: &Document, what: &str| {
            let options = crate::layout::LayoutOptions::default();
            let pages = crate::layout::layout_document_pages(doc, &crate::layout::FallbackMetrics, &options);
            let layout: SaveLayout = (&pages).into();
            for layout in [None, Some(&layout)] {
                let laid = layout.is_some();
                assert!(doc.encode_wpd_with(layout, false) == doc.encode_wpd_with(layout, true), "{what}, layout {laid}");
            }
            let mut named = doc.clone();
            let mut thorough = doc.clone();
            let changed = named.refresh_filenames("/home/somebody/a name.wpd");
            let found = crate::filename::outdated_filenames(thorough.tokens.iter(), "/home/somebody/a name.wpd").len();
            thorough.refresh_filenames("/home/somebody/a name.wpd");
            assert!(changed >= found && named.tokens.to_vec() == thorough.tokens.to_vec(), "{what}: file names");
        };
        let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures"));
        let mut paths: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect();
        paths.sort();
        let mut docs = 0;
        for path in paths {
            let Ok(mut doc) = Document::from_wpd_bytes(&std::fs::read(&path).unwrap()) else { continue };
            docs += 1;
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            same(&doc, &name);
            // An edit makes the numbers of table cells count; then the short codes of wordexact.
            doc.set_cursor(doc.tokens().len());
            doc.insert_str("typed 12.5");
            same(&doc, &format!("{name}, typed"));
            doc.insert_token(Token::Tab);
            doc.insert_token(Token::HardPage);
            doc.insert_margin(Token::MarginLeft(Wpu(1800)));
            doc.insert_font_size(700);
            same(&doc, &format!("{name}, short codes"));
            doc.insert_filename(true, Some("/tmp/old name.wpd"));
            doc.insert_str(" and a footnote");
            doc.insert_footnote(&[Token::Char('n')]);
            doc.insert_merge_field("name");
            same(&doc, &format!("{name}, more codes"));
        }
        assert!(docs >= 10, "{docs} fixtures");
        // The kinds that decide: text alone has none of them.
        let mut doc = Document::new();
        doc.insert_str("Plain text.\nIn two paragraphs.\n");
        assert_eq!(CodeKinds::of(doc.tokens.iter()), CodeKinds::default());
        same(&doc, "plain text");
        doc.insert_token(Token::Tab);
        assert!(CodeKinds::of(doc.tokens.iter()).short);
        doc.insert_filename(false, Some("/tmp/a.wpd"));
        assert!(CodeKinds::of(doc.tokens.iter()).has(0xD4) && !CodeKinds::of(doc.tokens.iter()).has(0xD3));
        same(&doc, "a tab and a file name");
    }

    /// Saving walked every character through four nested iterators, twice.
    #[test]
    fn a_long_plain_text_is_encoded_as_before() {
        let mut doc = Document::new();
        for i in 0..300 {
            doc.insert_str(&format!("Paragraph {i}.\tThe quick brown fox jumps over the lazy dog.\n"));
        }
        let bytes = doc.to_wpd_bytes_laid_out();
        let back = Document::from_wpd_bytes(&bytes).unwrap();
        assert_eq!(back.plain_text_range(0, back.tokens().len()), doc.plain_text_range(0, doc.tokens().len()));
        assert_eq!(back.to_wpd_bytes_laid_out(), bytes);
    }
}
