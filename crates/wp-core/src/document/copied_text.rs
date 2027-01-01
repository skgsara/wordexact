//! Text on the clipboard and in the undo history. Plain characters take one byte or a few instead
//! of a whole token each.

use crate::codes::Token;

/// Tokens in the order they were pushed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopiedText {
    chars: String,
    /// All other tokens, with the length of the characters in front of them.
    codes: Vec<(usize, Token)>,
    /// Number of tokens.
    count: usize,
}

impl CopiedText {
    pub fn push(&mut self, token: Token) {
        self.count += 1;
        match token {
            Token::Char(c) => self.chars.push(c),
            code => self.codes.push((self.chars.len(), code)),
        }
    }

    /// Number of tokens.
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The tokens, one at a time.
    pub fn iter(&self) -> CopiedTokens<'_> {
        CopiedTokens {
            text: self,
            chars: self.chars.chars(),
            code: 0,
            left: self.count,
        }
    }

    pub fn tokens(&self) -> Vec<Token> {
        let mut out = Vec::with_capacity(self.count);
        out.extend(self.iter());
        out
    }

    /// Only characters and the simple codes that an insertion never has to adapt: no packets,
    /// tables, boxes or undo marks among them.
    pub(crate) fn is_plain(&self) -> bool {
        self.codes.iter().all(|(_, code)| {
            matches!(
                code,
                Token::HardReturn
                    | Token::SoftReturn
                    | Token::Tab
                    | Token::HardSpace
                    | Token::HardPage
                    | Token::AttrOn(_)
                    | Token::AttrOff(_)
            )
        })
    }

    /// Bytes this text holds, about.
    pub fn estimated_bytes(&self) -> usize {
        let code = |(_, t): &(usize, Token)| {
            std::mem::size_of::<(usize, Token)>()
                + match t {
                    Token::RawFixed { payload, .. } => payload.len(),
                    Token::RawVariable(rv) => rv.body.len(),
                    _ => 0,
                }
        };
        self.chars.len() + self.codes.iter().map(code).sum::<usize>()
    }
}

/// The tokens of a [`CopiedText`].
#[derive(Debug, Clone)]
pub struct CopiedTokens<'a> {
    text: &'a CopiedText,
    chars: std::str::Chars<'a>,
    code: usize,
    /// Tokens still to come.
    left: usize,
}

impl Iterator for CopiedTokens<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        let at = self.text.chars.len() - self.chars.as_str().len();
        self.left = self.left.saturating_sub(1);
        if let Some((_, code)) = self.text.codes.get(self.code).filter(|(place, _)| *place == at) {
            self.code += 1;
            return Some(code.clone());
        }
        self.chars.next().map(Token::Char)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl ExactSizeIterator for CopiedTokens<'_> {}

impl Extend<Token> for CopiedText {
    fn extend<I: IntoIterator<Item = Token>>(&mut self, tokens: I) {
        tokens.into_iter().for_each(|t| self.push(t));
    }
}

impl FromIterator<Token> for CopiedText {
    fn from_iter<I: IntoIterator<Item = Token>>(tokens: I) -> Self {
        let mut out = Self::default();
        out.extend(tokens);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::Attribute;

    #[test]
    fn copied_text_gives_its_tokens_back_one_by_one() {
        let on = Token::AttrOn(Attribute::Bold);
        let cases: [Vec<Token>; 5] = [
            vec![],
            vec![on.clone()],
            "plain \u{e9}\u{3b1}\u{1f600} text".chars().map(Token::Char).collect(),
            vec![on.clone(), on.clone(), Token::Char('a'), Token::HardReturn, Token::Char('\u{3b1}'), Token::Tab],
            vec![Token::Char('a'), Token::HardReturn, Token::HardReturn],
        ];
        for tokens in cases {
            let mut text: CopiedText = tokens.iter().cloned().collect();
            assert_eq!(text.iter().collect::<Vec<_>>(), tokens);
            assert_eq!((text.len(), text.is_empty()), (tokens.len(), tokens.is_empty()));
            let mut all = text.iter();
            for left in (1..=tokens.len()).rev() {
                assert_eq!(all.len(), left);
                all.next();
            }
            assert_eq!((all.len(), all.next()), (0, None));
            text.extend([Token::Char('z'), on.clone()]);
            assert_eq!(text.tokens().len(), tokens.len() + 2);
            assert_eq!(text.tokens()[tokens.len()..], [Token::Char('z'), on.clone()]);
        }
    }
}
