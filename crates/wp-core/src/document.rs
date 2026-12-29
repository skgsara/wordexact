//! Headless WordPerfect document model backed by a linear token stream.

use crate::codes::Token;
use crate::units::{
    Wpu, DEFAULT_MARGIN_WPU, PAGE_LETTER_HEIGHT_WPU, PAGE_LETTER_WIDTH_WPU,
};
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
        }
    }

    /// Borrow the full linear token stream.
    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    /// Current insertion point index in `tokens()` (`0..=tokens().len()`).
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Current page geometry in WPU.
    pub fn page(&self) -> &PageGeometry {
        &self.page
    }

    /// Insert a single token at the cursor and advance the cursor by 1.
    pub fn insert_token(&mut self, token: Token) {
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

    /// Delete the token immediately before the cursor, if any.
    pub fn delete_backward(&mut self) -> Option<Token> {
        if self.cursor == 0 {
            return None;
        }
        self.cursor -= 1;
        Some(self.tokens.remove(self.cursor))
    }

    /// Move the cursor one token left, returning whether it moved.
    pub fn move_cursor_left(&mut self) -> bool {
        if self.cursor == 0 {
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

    /// Extract plain text content without inline formatting codes.
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for tok in &self.tokens {
            match tok {
                Token::Char(ch) => out.push(*ch),
                Token::HardReturn => out.push('\n'),
                Token::SoftReturn => out.push(' '),
                Token::Tab => out.push('\t'),
                Token::AttrOn(_)
                | Token::AttrOff(_)
                | Token::MarginLeft(_)
                | Token::MarginRight(_) => {}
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
}
