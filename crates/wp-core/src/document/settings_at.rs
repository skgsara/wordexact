//! What is set at the cursor, for dialogs that open with it.

use super::Document;
use crate::codes::{
    CenterPageMode, ColumnDef, PageNumberMethod, PageNumberPosition, PartNumber, PartNumberOp, RawVariableFunction, Token,
};

impl Document {
    /// Hyphenation on, and the percentages of its zone to the left and right of the margin.
    pub fn hyphenation_at_cursor(&self) -> (bool, u8, u8) {
        (
            self.last_code(RawVariableFunction::hyphenation_enabled).unwrap_or(false),
            self.last_code(RawVariableFunction::hzone_left_pct).unwrap_or(10),
            self.last_code(RawVariableFunction::hzone_right_pct).unwrap_or(4),
        )
    }

    pub fn widow_orphan_at_cursor(&self) -> bool {
        self.last_code(RawVariableFunction::widow_orphan).unwrap_or(false)
    }

    /// 0: pages are not centered, 1: this page is, 2: this and the following ones are.
    pub fn centered_pages_at_cursor(&self) -> usize {
        let pages = self.last_code(|v| match v.center_page_mode()? {
            CenterPageMode::PagesOn => Some(true),
            CenterPageMode::PagesOff => Some(false),
            _ => None,
        });
        let start = self.page_start_before(self.cursor);
        let current = self.tokens.iter_range(start..self.cursor).rev().find_map(|t| match t {
            Token::RawVariable(v) => match v.center_page_mode()? {
                CenterPageMode::CurrentOn => Some(true),
                CenterPageMode::CurrentOff => Some(false),
                _ => None,
            },
            _ => None,
        });
        if pages == Some(true) { 2 } else { usize::from(current == Some(true)) }
    }

    /// Place behind the last hard page in front of `at`.
    fn page_start_before(&self, at: usize) -> usize {
        let hard = |i: &usize| match self.tokens.get(*i) {
            Some(Token::HardPage) => true,
            Some(Token::RawVariable(v)) => v.is_hard_page(),
            _ => false,
        };
        (0..at.min(self.tokens.len())).rev().find(hard).map_or(0, |i| i + 1)
    }

    /// The mask of Suppress on the page of the cursor.
    pub fn suppressed_at_cursor(&self) -> u8 {
        let start = self.page_start_before(self.cursor);
        self.tokens
            .iter_range(start..self.cursor)
            .rev()
            .find_map(|t| match t {
                Token::RawVariable(v) => v.suppress_mask(),
                _ => None,
            })
            .unwrap_or(0)
    }

    pub fn page_number_position_at_cursor(&self) -> PageNumberPosition {
        self.last_code(|v| v.page_number_position().map(|p| p.0)).unwrap_or_default()
    }

    /// How the page number (`None`), secondary page, chapter or volume number is written.
    pub fn number_method_at_cursor(&self, part: Option<PartNumber>) -> PageNumberMethod {
        self.last_code(|v| match v.part_number_op()? {
            (p, PartNumberOp::Method(m)) if p == part => Some(m),
            _ => None,
        })
        .unwrap_or_default()
    }

    pub fn total_pages_method_at_cursor(&self) -> PageNumberMethod {
        self.last_code(RawVariableFunction::total_pages_method).unwrap_or_default()
    }

    /// The text of the page number with WP's names for its numbers, `[Pg #]` if none is set.
    pub fn page_number_format_at_cursor(&self) -> String {
        let text = self.last_code(RawVariableFunction::page_number_format_pid).and_then(|pid| self.page_num_format_by_pid(pid));
        let Some(text) = text else { return "[Pg #]".into() };
        let mut out = String::new();
        for c in text.chars() {
            match c {
                '\u{F920}' => out.push_str("[Pg #]"),
                '\u{F921}' => out.push_str("[SPg #]"),
                '\u{F922}' => out.push_str("[Chp #]"),
                '\u{F923}' => out.push_str("[Vol #]"),
                '\u{F926}' => out.push_str("[Tot Pages #]"),
                c => out.push(c),
            }
        }
        out
    }

    /// Name of the paper definition in force at the cursor, if its code has one.
    pub fn paper_name_at_cursor(&self) -> Option<String> {
        self.last_code(crate::paper::Paper::name_in)
    }

    /// Show the page number at `position` in a font of its own.
    pub fn insert_page_number_position_in(&mut self, position: PageNumberPosition, family: &str, size_50pt: u32) {
        let pid = self.ensure_wpd_prefix_mut().add_desired_font_packet(family);
        self.insert_token(Token::RawVariable(RawVariableFunction::page_number_pos_in(position, pid, size_50pt)));
    }

    /// Change the paper from the cursor on.
    pub fn insert_paper(&mut self, paper: &crate::paper::Paper) {
        let old = (self.page.width.0, self.page.height.0);
        self.insert_token(Token::RawVariable(paper.code(old)));
    }

    /// The columns in force at the cursor.
    pub fn columns_at_cursor(&self) -> Option<ColumnDef> {
        self.last_code(RawVariableFunction::column_def_info).flatten()
    }

    pub fn line_spacing_at_cursor(&self) -> f64 {
        self.last_code(RawVariableFunction::line_spacing_fp16).map_or(1.0, |s| f64::from(s) / 65536.0)
    }

    pub fn align_character_at_cursor(&self) -> char {
        self.last_code(RawVariableFunction::decimal_align_char).unwrap_or('.')
    }

    /// The character between tabs with dot leaders, and the spaces between two of them.
    pub fn dot_leader_at_cursor(&self) -> (char, u8) {
        self.last_code(RawVariableFunction::dot_leader_spec).unwrap_or(('.', 1))
    }
}
