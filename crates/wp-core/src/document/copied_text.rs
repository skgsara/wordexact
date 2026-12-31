//! Text on the clipboard. Plain characters take one byte or a few instead of a whole token each.

use crate::codes::Token;

/// Tokens in the order they were pushed.
#[derive(Debug, Clone, Default)]
pub struct CopiedText {
    chars: String,
    /// All other tokens, with the length of the characters in front of them.
    codes: Vec<(usize, Token)>,
}

impl CopiedText {
    pub fn push(&mut self, token: Token) {
        match token {
            Token::Char(c) => self.chars.push(c),
            code => self.codes.push((self.chars.len(), code)),
        }
    }

    pub fn tokens(&self) -> Vec<Token> {
        let mut out = Vec::with_capacity(self.chars.chars().count() + self.codes.len());
        let mut from = 0;
        for (at, code) in &self.codes {
            out.extend(self.chars[from..*at].chars().map(Token::Char));
            out.push(code.clone());
            from = *at;
        }
        out.extend(self.chars[from..].chars().map(Token::Char));
        out
    }
}

impl FromIterator<Token> for CopiedText {
    fn from_iter<I: IntoIterator<Item = Token>>(tokens: I) -> Self {
        let mut out = Self::default();
        tokens.into_iter().for_each(|t| out.push(t));
        out
    }
}
