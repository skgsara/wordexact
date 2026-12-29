//! WordPerfect linear streaming tokens and Reveal Codes formatting.

use crate::units::Wpu;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Character formatting attributes represented as paired On/Off tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Attribute {
    Bold,
    Italic,
    Underline,
    DoubleUnderline,
    Strikeout,
    Redline,
    Superscript,
    Subscript,
}

impl Attribute {
    /// Human-readable Reveal Codes label for this attribute.
    pub fn reveal_name(self) -> &'static str {
        match self {
            Attribute::Bold => "Bold",
            Attribute::Italic => "Italic",
            Attribute::Underline => "Und",
            Attribute::DoubleUnderline => "Dbl Und",
            Attribute::Strikeout => "Stkout",
            Attribute::Redline => "Redln",
            Attribute::Superscript => "Suprscpt",
            Attribute::Subscript => "Subscpt",
        }
    }
}

/// A single element in WordPerfect's linear document token stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Token {
    Char(char),
    HardReturn,
    SoftReturn,
    Tab,
    AttrOn(Attribute),
    AttrOff(Attribute),
    MarginLeft(Wpu),
    MarginRight(Wpu),
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Token::Char(ch) => write!(f, "{ch}"),
            Token::HardReturn => write!(f, "[HRt]"),
            Token::SoftReturn => write!(f, "[SRt]"),
            Token::Tab => write!(f, "[Tab]"),
            Token::AttrOn(attr) => write!(f, "[{} On]", attr.reveal_name()),
            Token::AttrOff(attr) => write!(f, "[{} Off]", attr.reveal_name()),
            Token::MarginLeft(wpu) => write!(f, "[Lft Mar:{wpu}]"),
            Token::MarginRight(wpu) => write!(f, "[Rgt Mar:{wpu}]"),
        }
    }
}
