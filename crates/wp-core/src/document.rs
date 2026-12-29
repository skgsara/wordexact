//! Headless WordPerfect document model backed by a linear token stream.

use crate::codes::{
    Attribute, HeaderFooterKind, HeaderFooterOccurrence, PageNumberMethod, PageNumberPosition,
    RawVariableFunction, Token,
};
use crate::units::{
    Wpu, DEFAULT_MARGIN_WPU, PAGE_LETTER_HEIGHT_WPU, PAGE_LETTER_WIDTH_WPU,
};
use crate::wpd::{decode_document_area, encode_document_area, parse_wpd, WpdError, WpdPrefix};
use serde::{Deserialize, Serialize};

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

/// Linear token-stream WordPerfect document with a single insertion cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    tokens: Vec<Token>,
    cursor: usize,
    page: PageGeometry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wpd_prefix: Option<WpdPrefix>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// Create an empty document with default US Letter geometry and 1" margins.
    pub fn new() -> Self {
        Self {
            tokens: Vec::new(),
            cursor: 0,
            page: PageGeometry::default(),
            wpd_prefix: None,
        }
    }

    /// Decode a WP 6/7/8 `.wpd` byte buffer into a `Document`, preserving its prefix packets.
    pub fn from_wpd_bytes(bytes: &[u8]) -> Result<Self, WpdError> {
        let file = parse_wpd(bytes)?;
        let mut page = PageGeometry::default();
        for tok in &file.tokens {
            if tok.to_plain_text().is_some() {
                break;
            }
            match tok {
                Token::MarginLeft(w) => page.margin_left = *w,
                Token::MarginRight(w) => page.margin_right = *w,
                Token::MarginTop(w) => page.margin_top = *w,
                Token::MarginBottom(w) => page.margin_bottom = *w,
                Token::RawVariable(v) => {
                    if let Some((w, h)) = v.paper_size_wpu() {
                        page.width = Wpu(w);
                        page.height = Wpu(h);
                    }
                }
                _ => {}
            }
        }
        let mut doc = Self {
            tokens: file.tokens,
            cursor: 0,
            page,
            wpd_prefix: Some(file.prefix),
        };
        doc.cursor = doc.min_cursor();
        Ok(doc)
    }

    /// Serialize this document as a valid WP 6/7/8 `.wpd` byte buffer.
    ///
    /// Preserves the loaded `WpdPrefix` when present; otherwise generates a minimal
    /// WP 8.1 prefix and prepends matching InitialStyle Open Style tokens if absent.
    pub fn to_wpd_bytes(&self) -> Vec<u8> {
        if let Some(prefix) = &self.wpd_prefix {
            let doc_area = encode_document_area(&self.tokens);
            prefix.serialize_with_doc_area(&doc_area)
        } else {
            let (prefix, open_style) = WpdPrefix::minimal_wp81();
            let has_open_style = matches!(
                self.tokens.first(),
                Some(Token::RawVariable(v)) if v.is_open_style_on()
            );
            let doc_area = if has_open_style {
                encode_document_area(&self.tokens)
            } else {
                let mut stream = Vec::with_capacity(open_style.len() + self.tokens.len());
                stream.extend(open_style);
                stream.extend(self.tokens.iter().cloned());
                encode_document_area(&stream)
            };
            prefix.serialize_with_doc_area(&doc_area)
        }
    }

    /// Borrow the preserved `.wpd` prefix metadata, if this document was loaded from `.wpd`.
    pub fn wpd_prefix(&self) -> Option<&WpdPrefix> {
        self.wpd_prefix.as_ref()
    }

    /// Borrow the full linear token stream.
    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    /// Current insertion point index in `tokens()` (`min_cursor()..=tokens().len()`).
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Current page geometry in WPU.
    pub fn page(&self) -> &PageGeometry {
        &self.page
    }

    /// Replace the document's page geometry metadata.
    pub fn set_page_geometry(&mut self, page: PageGeometry) {
        self.page = page;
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
        self.cursor = pos.clamp(self.min_cursor(), self.tokens.len());
        self.cursor
    }

    /// Insert a single token at the cursor and advance the cursor by 1.
    pub fn insert_token(&mut self, token: Token) {
        let min = self.min_cursor();
        if self.cursor < min {
            self.cursor = min;
        }
        self.tokens.insert(self.cursor, token);
        self.cursor += 1;
    }

    /// Insert a character (mapping `'\n'` to `HardReturn` and `'\t'` to `Tab`).
    pub fn insert_char(&mut self, ch: char) {
        let token = match ch {
            '\n' => Token::HardReturn,
            '\t' => Token::Tab,
            other => Token::Char(other),
        };
        self.insert_token(token);
    }

    /// Insert all characters of a string at the current cursor position.
    pub fn insert_str(&mut self, text: &str) {
        for ch in text.chars() {
            self.insert_char(ch);
        }
    }

    /// Delete the token immediately before the cursor, if allowed.
    ///
    /// Deleting one half of a paired `AttrOn`/`AttrOff` token also deletes its matching partner.
    pub fn delete_backward(&mut self) -> Option<Token> {
        let min = self.min_cursor();
        if self.cursor <= min {
            return None;
        }
        self.cursor -= 1;
        let removed = self.tokens.remove(self.cursor);
        self.remove_matching_attr_partner(self.cursor, &removed);
        Some(removed)
    }

    /// Delete the token immediately at the cursor, if any.
    ///
    /// Deleting one half of a paired `AttrOn`/`AttrOff` token also deletes its matching partner.
    pub fn delete_forward(&mut self) -> Option<Token> {
        if self.cursor >= self.tokens.len() {
            return None;
        }
        let removed = self.tokens.remove(self.cursor);
        self.remove_matching_attr_partner(self.cursor, &removed);
        Some(removed)
    }

    fn remove_matching_attr_partner(&mut self, removed_idx: usize, removed: &Token) {
        let min = self.min_cursor();
        match removed {
            Token::AttrOn(attr) => {
                let mut depth = 0usize;
                for i in removed_idx..self.tokens.len() {
                    match &self.tokens[i] {
                        Token::AttrOn(a) if a == attr => depth += 1,
                        Token::AttrOff(a) if a == attr => {
                            if depth == 0 {
                                self.tokens.remove(i);
                                break;
                            }
                            depth -= 1;
                        }
                        _ => {}
                    }
                }
            }
            Token::AttrOff(attr) => {
                let mut depth = 0usize;
                for i in (min..removed_idx).rev() {
                    match &self.tokens[i] {
                        Token::AttrOff(a) if a == attr => depth += 1,
                        Token::AttrOn(a) if a == attr => {
                            if depth == 0 {
                                self.tokens.remove(i);
                                if self.cursor > i {
                                    self.cursor -= 1;
                                }
                                break;
                            }
                            depth -= 1;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        self.cursor = self.cursor.clamp(self.min_cursor(), self.tokens.len());
    }

    /// Move the cursor one token left (never crossing before `min_cursor()`).
    pub fn move_cursor_left(&mut self) -> bool {
        let min = self.min_cursor();
        if self.cursor <= min {
            self.cursor = min;
            return false;
        }
        self.cursor -= 1;
        true
    }

    /// Move the cursor one token right, returning whether it moved.
    pub fn move_cursor_right(&mut self) -> bool {
        if self.cursor >= self.tokens.len() {
            return false;
        }
        self.cursor += 1;
        true
    }

    /// Move the cursor to the beginning of the editable document (`min_cursor()`).
    pub fn move_cursor_doc_start(&mut self) {
        self.cursor = self.min_cursor();
    }

    /// Move the cursor to the end of the document (`tokens.len()`).
    pub fn move_cursor_doc_end(&mut self) {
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
        let (start, _) = self.line_bounds(self.cursor);
        self.cursor = start;
    }

    /// Move the cursor to the end of the current line (just before any line break token).
    pub fn move_cursor_line_end(&mut self) {
        let (_, end) = self.line_bounds(self.cursor);
        self.cursor = end;
    }

    fn is_word_token(tok: &Token) -> bool {
        tok.to_plain_text()
            .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
    }

    /// Move the cursor left to the start of the previous word.
    pub fn move_cursor_word_left(&mut self) -> bool {
        let min = self.min_cursor();
        let old = self.cursor;
        if self.cursor <= min {
            self.cursor = min;
            return false;
        }
        while self.cursor > min && !Self::is_word_token(&self.tokens[self.cursor - 1]) {
            self.cursor -= 1;
        }
        while self.cursor > min && Self::is_word_token(&self.tokens[self.cursor - 1]) {
            self.cursor -= 1;
        }
        self.cursor != old
    }

    /// Move the cursor right to the start of the next word.
    pub fn move_cursor_word_right(&mut self) -> bool {
        let len = self.tokens.len();
        let old = self.cursor;
        if self.cursor >= len {
            return false;
        }
        while self.cursor < len && Self::is_word_token(&self.tokens[self.cursor]) {
            self.cursor += 1;
        }
        while self.cursor < len && !Self::is_word_token(&self.tokens[self.cursor]) {
            self.cursor += 1;
        }
        self.cursor != old
    }

    /// Move the cursor up one line, preserving token column offset within the line.
    pub fn move_cursor_up(&mut self) -> bool {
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
        let mut active: Vec<Attribute> = Vec::new();
        for tok in &self.tokens[..self.cursor.min(self.tokens.len())] {
            match tok {
                Token::AttrOn(attr) => {
                    if !active.contains(attr) {
                        active.push(*attr);
                    }
                }
                Token::AttrOff(attr) => {
                    if let Some(pos) = active.iter().rposition(|a| a == attr) {
                        active.remove(pos);
                    }
                }
                _ => {}
            }
        }
        active
    }

    /// Returns `true` if `attr` is currently active at the cursor position.
    pub fn is_attribute_active(&self, attr: Attribute) -> bool {
        self.active_attributes().contains(&attr)
    }

    /// Toggle a paired character attribute at the cursor using WordPerfect semantics.
    ///
    /// - If inactive, inserts `[AttrOn, AttrOff]` and leaves the cursor between them.
    /// - If active and immediately before `AttrOff`, steps past `AttrOff`.
    /// - If active inside a span, splits it by inserting `[AttrOff, AttrOn]` with cursor between.
    pub fn toggle_attribute(&mut self, attr: Attribute) {
        if !self.is_attribute_active(attr) {
            let pos = self.cursor.max(self.min_cursor());
            self.tokens.insert(pos, Token::AttrOff(attr));
            self.tokens.insert(pos, Token::AttrOn(attr));
            self.cursor = pos + 1;
        } else if self.tokens.get(self.cursor) == Some(&Token::AttrOff(attr)) {
            self.cursor += 1;
        } else {
            let pos = self.cursor.max(self.min_cursor());
            self.tokens.insert(pos, Token::AttrOn(attr));
            self.tokens.insert(pos, Token::AttrOff(attr));
            self.cursor = pos + 1;
        }
    }

    /// Wrap `[start, end)` with paired `AttrOn`/`AttrOff` tokens, clamped to `min_cursor()..=len`.
    pub fn apply_attribute_to_range(&mut self, attr: Attribute, start: usize, end: usize) {
        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).clamp(min, len);
        let hi = start.max(end).clamp(min, len);
        self.tokens.insert(hi, Token::AttrOff(attr));
        self.tokens.insert(lo, Token::AttrOn(attr));
        if self.cursor >= hi {
            self.cursor += 2;
        } else if self.cursor >= lo {
            self.cursor += 1;
        }
    }

    /// Insert a slice of tokens sequentially at the cursor position.
    pub fn insert_tokens(&mut self, tokens: &[Token]) {
        if tokens.is_empty() {
            return;
        }
        let min = self.min_cursor();
        if self.cursor < min {
            self.cursor = min;
        }
        let count = tokens.len();
        self.tokens
            .splice(self.cursor..self.cursor, tokens.iter().cloned());
        self.cursor += count;
    }

    /// Delete tokens within `[start, end)` while keeping paired attributes balanced across boundaries.
    ///
    /// - Paired `AttrOn`/`AttrOff` tokens with both ends inside `[lo, hi)` are removed together.
    /// - An unmatched `AttrOff` inside `[lo, hi)` matching an open `AttrOn` before `lo` is kept.
    /// - An unmatched `AttrOn` inside `[lo, hi)` matching a closing `AttrOff` at or after `hi` is kept.
    pub fn delete_range(&mut self, start: usize, end: usize) -> Vec<Token> {
        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).clamp(min, len);
        let hi = start.max(end).clamp(min, len);
        if lo == hi {
            self.cursor = lo;
            return Vec::new();
        }

        let range_len = hi - lo;
        let mut keep = vec![false; range_len];

        let mut open_before = [0usize; 18];
        for tok in &self.tokens[min..lo] {
            match tok {
                Token::AttrOn(attr) => {
                    let slot = attr.to_wpd_code() as usize;
                    open_before[slot] = open_before[slot].saturating_add(1);
                }
                Token::AttrOff(attr) => {
                    let slot = attr.to_wpd_code() as usize;
                    open_before[slot] = open_before[slot].saturating_sub(1);
                }
                _ => {}
            }
        }

        let mut inside_on_stack: [Vec<usize>; 18] = std::array::from_fn(|_| Vec::new());
        for i in lo..hi {
            match &self.tokens[i] {
                Token::AttrOn(attr) => {
                    inside_on_stack[attr.to_wpd_code() as usize].push(i);
                }
                Token::AttrOff(attr) => {
                    let slot = attr.to_wpd_code() as usize;
                    if inside_on_stack[slot].pop().is_none() && open_before[slot] > 0 {
                        keep[i - lo] = true;
                        open_before[slot] -= 1;
                    }
                }
                _ => {}
            }
        }

        let mut nested_on_after = [0usize; 18];
        let mut unmatched_off_after = [0usize; 18];
        for tok in &self.tokens[hi..len] {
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

        let mut removed = Vec::with_capacity(range_len);
        let mut kept = Vec::new();
        let mut kept_before_first_on = 0usize;
        let mut saw_kept_on = false;

        for (offset, tok) in self.tokens.drain(lo..hi).enumerate() {
            if keep[offset] {
                if matches!(tok, Token::AttrOn(_)) {
                    saw_kept_on = true;
                } else if !saw_kept_on && matches!(tok, Token::AttrOff(_)) {
                    kept_before_first_on += 1;
                }
                kept.push(tok);
            } else {
                removed.push(tok);
            }
        }

        self.tokens.splice(lo..lo, kept);
        self.cursor = (lo + kept_before_first_on).clamp(self.min_cursor(), self.tokens.len());
        removed
    }

    /// Extract plain text content within `[start, end)` (clamped to editable document bounds).
    pub fn plain_text_range(&self, start: usize, end: usize) -> String {
        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).clamp(min, len);
        let hi = start.max(end).clamp(min, len);
        let mut out = String::new();
        for tok in &self.tokens[lo..hi] {
            if let Some(ch) = tok.to_plain_text() {
                out.push(ch);
            }
        }
        out
    }

    /// Return a self-contained copy of `[start, end)` with balanced paired attributes.
    pub fn tokens_range(&self, start: usize, end: usize) -> Vec<Token> {
        let min = self.min_cursor();
        let len = self.tokens.len();
        let lo = start.min(end).clamp(min, len);
        let hi = start.max(end).clamp(min, len);
        if lo == hi {
            return Vec::new();
        }

        let mut open_attrs: Vec<Attribute> = Vec::new();
        for tok in &self.tokens[min..lo] {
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

        let mut out: Vec<Token> = open_attrs.iter().copied().map(Token::AttrOn).collect();
        for tok in &self.tokens[lo..hi] {
            match tok {
                Token::AttrOn(attr) => {
                    open_attrs.push(*attr);
                    out.push(tok.clone());
                }
                Token::AttrOff(attr) => {
                    if let Some(pos) = open_attrs.iter().rposition(|a| a == attr) {
                        open_attrs.remove(pos);
                        out.push(tok.clone());
                    }
                }
                _ => out.push(tok.clone()),
            }
        }
        for attr in open_attrs.into_iter().rev() {
            out.push(Token::AttrOff(attr));
        }
        out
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
        let mut out = String::new();
        for tok in &self.tokens {
            if let Some(ch) = tok.to_plain_text() {
                out.push(ch);
            }
        }
        out
    }

    /// Render the linear token stream as a Reveal Codes representation.
    pub fn reveal_codes_string(&self) -> String {
        let mut out = String::new();
        for tok in &self.tokens {
            out.push_str(&tok.to_string());
        }
        out
    }

    /// Ensure this document owns a materialized `WpdPrefix`, initializing a minimal WP 8.1
    /// prefix and leading `[Open Style: InitialStyle]` pair if absent.
    pub fn ensure_wpd_prefix_mut(&mut self) -> &mut WpdPrefix {
        if self.wpd_prefix.is_none() {
            let (prefix, open_style) = WpdPrefix::minimal_wp81();
            let has_open_style = matches!(
                self.tokens.first(),
                Some(Token::RawVariable(v)) if v.is_open_style_on()
            );
            if !has_open_style {
                let shift = open_style.len();
                self.tokens.splice(0..0, open_style);
                self.cursor = self.cursor.saturating_add(shift);
            }
            self.wpd_prefix = Some(prefix);
        }
        self.wpd_prefix.as_mut().expect("just initialized")
    }

    /// Decode and return the token stream inside a referenced type-`0x08` Subdocument packet.
    pub fn subdocument_tokens(&self, pid: u16) -> Option<Vec<Token>> {
        let pkt = self.wpd_prefix.as_ref()?.packet_by_id(pid)?;
        let stream = pkt.subdocument_stream_bytes()?;
        decode_document_area(stream).ok()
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

    /// Store a page number format string in packet `0x62` and insert `0xD1 0x18` at the cursor.
    ///
    /// Normalizes `"[Pg #]"` and `"^B"` to `'\u{F920}'` and `"[Total Pgs]"` to `'\u{F924}'`.
    pub fn insert_page_number_format(&mut self, format_str: &str) -> u16 {
        let normalized = format_str
            .replace("[Pg #]", "\u{F920}")
            .replace("^B", "\u{F920}")
            .replace("[Total Pgs]", "\u{F924}");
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
}
