//! Clean-room WordPerfect 8.1 PerfectScript macro engine, `.wcm` codec, and recorder.
//!
//! Empirically verified against live WP 8.1 (`xwp`): `.wcm` files are standard WP 6/7/8 `.wpd`
//! containers (`file_type = 10`, `2.1`, `index_area_ptr = 0x0200`) carrying PerfectScript source
//! in the document area. Writing uncompiled `.wcm` files (no `0x0A`/`0x13`/`0x15` packets) allows
//! live `xwp -macro` to auto-compile and execute them in place with zero proprietary bytecode.

use crate::codes::{
    Attribute, ColumnType, HeaderFooterKind, HeaderFooterOccurrence, PageNumberMethod,
    PageNumberPosition, RawVariableFunction, Token,
};
use crate::document::{CaseMode, Document, FindOptions};
use crate::layout::Justification;
use crate::prefs::Preferences;
use crate::units::Wpu;
use crate::wpd::{WpdError, WPD_MAGIC};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

/// Default maximum interpreter execution steps to prevent infinite macro loops.
pub const DEFAULT_MAX_MACRO_STEPS: usize = 100_000;

/// Maximum `Call(...)` subroutine nesting depth.
pub const MAX_MACRO_CALL_DEPTH: usize = 64;

/// Errors produced by `.wcm` decoding, PerfectScript parsing, or execution.
#[derive(Debug, Error, PartialEq)]
pub enum MacroError {
    #[error("WPD container error while decoding .wcm: {0}")]
    Wpd(#[from] WpdError),
    #[error("invalid UTF-8 in macro source: {0}")]
    InvalidUtf8(String),
    #[error("syntax error at line {line}: {message}")]
    SyntaxError { line: usize, message: String },
    #[error("runtime error: {0}")]
    RuntimeError(String),
    #[error("unknown label '{0}'")]
    UnknownLabel(String),
    #[error("macro execution exceeded step limit ({0})")]
    StepLimitExceeded(usize),
    #[error("macro call stack exceeded depth limit ({0})")]
    CallDepthExceeded(usize),
}

/// Decode a `.wcm` binary container (or plain UTF-8 PerfectScript file) into normalized `LF` text.
pub fn decode_wcm_source(bytes: &[u8]) -> Result<String, MacroError> {
    let raw = if bytes.starts_with(&WPD_MAGIC) {
        Document::from_wpd_bytes(bytes)?.plain_text()
    } else {
        String::from_utf8(bytes.to_vec()).map_err(|e| MacroError::InvalidUtf8(e.to_string()))?
    };
    Ok(raw.replace("\r\n", "\n").replace('\r', "\n"))
}

/// Encode PerfectScript source as an uncompiled WP 8.1-compatible `.wcm` file.
///
/// Omits proprietary `0x0A`/`0x13`/`0x15` packets; live WP 8.1 (`xwp -macro`) automatically
/// compiles and executes the resulting `.wcm` cleanly.
pub fn encode_wcm_bytes(source: &str) -> Vec<u8> {
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    let mut doc = Document::new();
    doc.insert_str(&normalized);
    doc.to_wpd_bytes()
}

/// Runtime value in the PerfectScript interpreter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MacroValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Enum(String),
    Label(String),
    Empty,
}

impl MacroValue {
    pub fn as_bool(&self) -> bool {
        match self {
            MacroValue::Bool(b) => *b,
            MacroValue::Int(n) => *n != 0,
            MacroValue::Float(f) => *f != 0.0,
            MacroValue::Str(s) => !s.is_empty() && !s.eq_ignore_ascii_case("false") && s != "0",
            MacroValue::Enum(e) => {
                let low = e.to_ascii_lowercase();
                !matches!(low.as_str(), "off" | "no" | "false" | "none")
            }
            MacroValue::Label(_) => true,
            MacroValue::Empty => false,
        }
    }

    pub fn as_i64(&self) -> i64 {
        match self {
            MacroValue::Int(n) => *n,
            MacroValue::Float(f) => f.round() as i64,
            MacroValue::Bool(b) => i64::from(*b),
            MacroValue::Str(s) => s.trim().parse::<i64>().unwrap_or_else(|_| {
                s.trim().parse::<f64>().map(|f| f.round() as i64).unwrap_or(0)
            }),
            MacroValue::Enum(_) | MacroValue::Label(_) | MacroValue::Empty => 0,
        }
    }

    pub fn as_f64(&self) -> f64 {
        match self {
            MacroValue::Int(n) => *n as f64,
            MacroValue::Float(f) => *f,
            MacroValue::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            MacroValue::Str(s) => s.trim().parse::<f64>().unwrap_or(0.0),
            MacroValue::Enum(_) | MacroValue::Label(_) | MacroValue::Empty => 0.0,
        }
    }

    pub fn as_string(&self) -> String {
        match self {
            MacroValue::Int(n) => n.to_string(),
            MacroValue::Float(f) => {
                if (f - f.round()).abs() < 1e-9 {
                    format!("{:.0}", f.round())
                } else {
                    format!("{f}")
                }
            }
            MacroValue::Bool(b) => if *b { "True" } else { "False" }.to_string(),
            MacroValue::Str(s) => s.clone(),
            MacroValue::Enum(e) => e.clone(),
            MacroValue::Label(l) => l.clone(),
            MacroValue::Empty => String::new(),
        }
    }

    fn is_numeric(&self) -> bool {
        matches!(self, MacroValue::Int(_) | MacroValue::Float(_) | MacroValue::Bool(_))
    }

    fn compare_eq(&self, other: &MacroValue) -> bool {
        match (self, other) {
            (MacroValue::Str(a), MacroValue::Str(b)) => a == b,
            (MacroValue::Enum(a), MacroValue::Enum(b)) => a.eq_ignore_ascii_case(b),
            (MacroValue::Enum(a), MacroValue::Str(b))
            | (MacroValue::Str(b), MacroValue::Enum(a)) => a.eq_ignore_ascii_case(b),
            (MacroValue::Bool(a), MacroValue::Int(b)) => i64::from(*a) == *b,
            (MacroValue::Int(a), MacroValue::Bool(b)) => *a == i64::from(*b),
            (MacroValue::Int(a), MacroValue::Int(b)) => a == b,
            (a, b) if a.is_numeric() && b.is_numeric() => (a.as_f64() - b.as_f64()).abs() < 1e-9,
            (MacroValue::Empty, MacroValue::Empty) => true,
            (MacroValue::Empty, MacroValue::Str(s)) | (MacroValue::Str(s), MacroValue::Empty) => {
                s.is_empty()
            }
            (MacroValue::Empty, MacroValue::Int(0)) | (MacroValue::Int(0), MacroValue::Empty) => {
                true
            }
            _ => self.as_string().eq_ignore_ascii_case(&other.as_string()),
        }
    }

    fn compare_ord(&self, other: &MacroValue) -> std::cmp::Ordering {
        match (self, other) {
            (MacroValue::Str(a), MacroValue::Str(b)) => a.cmp(b),
            (MacroValue::Int(a), MacroValue::Int(b)) => a.cmp(b),
            _ => self
                .as_f64()
                .partial_cmp(&other.as_f64())
                .unwrap_or(std::cmp::Ordering::Equal),
        }
    }
}

/// Parsed argument in a PerfectScript command/function call.
#[derive(Debug, Clone, PartialEq)]
pub struct CallArg {
    pub name: Option<String>,
    pub expr: Expr,
}

/// Binary operators in PerfectScript expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

/// Unary operators in PerfectScript expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Pos,
    Not,
}

/// PerfectScript expression AST node.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Literal(MacroValue),
    Var(String),
    SysVar(String),
    Index { name: String, indices: Vec<Expr> },
    Call { name: String, args: Vec<CallArg> },
    Unary { op: UnOp, expr: Box<Expr> },
    Binary { op: BinOp, lhs: Box<Expr>, rhs: Box<Expr> },
}

/// PerfectScript statement AST node.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Assign { name: String, expr: Expr },
    AssignIndex { name: String, indices: Vec<Expr>, expr: Expr },
    Declare { name: String },
    Label(String),
    Go(String),
    Call(String),
    Return,
    Break,
    Continue,
    Quit,
    OnError(Option<String>),
    OnCancel(Option<String>),
    If {
        branches: Vec<(Expr, Vec<Stmt>)>,
        else_body: Vec<Stmt>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    Repeat {
        body: Vec<Stmt>,
        until: Expr,
    },
    ForNext {
        var: String,
        start: Expr,
        end: Expr,
        step: Option<Expr>,
        body: Vec<Stmt>,
    },
    Switch {
        expr: Expr,
        cases: Vec<(Vec<Expr>, Vec<Stmt>)>,
        default_body: Vec<Stmt>,
    },
    Command { name: String, args: Vec<CallArg> },
}

/// Parsed PerfectScript program.
#[derive(Debug, Clone, PartialEq)]
pub struct MacroProgram {
    pub statements: Vec<Stmt>,
}

// ---- Lexer ----

#[derive(Debug, Clone, PartialEq)]
enum TokKind {
    Ident(String),
    SysVar(String),
    Label(String),
    Enum(String),
    Str(String),
    Int(i64),
    Float(f64),
    Assign,   // :=
    Eq,       // =
    Ne,       // <> or !=
    Lt,       // <
    Le,       // <=
    Gt,       // >
    Ge,       // >=
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Semi,
    Comma,
    Colon,
    Newline,
    Eof,
}

#[derive(Debug, Clone)]
struct LexTok {
    kind: TokKind,
    line: usize,
}

fn tokenize_macro(source: &str) -> Result<Vec<LexTok>, MacroError> {
    let chars: Vec<char> = source.chars().collect();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut out = Vec::new();

    while i < chars.len() {
        let ch = chars[i];
        if ch == ' ' || ch == '\t' || ch == '\r' || ch == '\u{FEFF}' {
            i += 1;
            continue;
        }
        if ch == '\n' {
            if !matches!(out.last().map(|t: &LexTok| &t.kind), Some(TokKind::Newline) | None) {
                out.push(LexTok {
                    kind: TokKind::Newline,
                    line,
                });
            }
            line += 1;
            i += 1;
            continue;
        }
        // Line comment `// ...`
        if ch == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        // String literal `"..."` with `""` escape
        if ch == '"' {
            let start_line = line;
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '"' {
                    if chars.get(i + 1) == Some(&'"') {
                        s.push('"');
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    if chars[i] == '\n' {
                        line += 1;
                    }
                    s.push(chars[i]);
                    i += 1;
                }
            }
            if !closed {
                return Err(MacroError::SyntaxError {
                    line: start_line,
                    message: "unterminated string literal".to_string(),
                });
            }
            out.push(LexTok {
                kind: TokKind::Str(s),
                line: start_line,
            });
            continue;
        }
        // Number literal with optional measurement unit suffix (`"`, `i`, `c`, `m`, `p`, `w`)
        if ch.is_ascii_digit() || (ch == '.' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit())) {
            let start = i;
            let mut is_float = false;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if chars.get(i) == Some(&'.') {
                is_float = true;
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let num_str: String = chars[start..i].iter().collect();
            let unit = if i < chars.len() {
                match chars[i] {
                    '"' => {
                        i += 1;
                        Some('i')
                    }
                    'i' | 'I' if !chars.get(i + 1).is_some_and(|c| c.is_alphanumeric()) => {
                        i += 1;
                        Some('i')
                    }
                    'c' | 'C' if !chars.get(i + 1).is_some_and(|c| c.is_alphanumeric()) => {
                        i += 1;
                        Some('c')
                    }
                    'm' | 'M' if !chars.get(i + 1).is_some_and(|c| c.is_alphanumeric()) => {
                        i += 1;
                        Some('m')
                    }
                    'p' | 'P' if !chars.get(i + 1).is_some_and(|c| c.is_alphanumeric()) => {
                        i += 1;
                        Some('p')
                    }
                    'w' | 'W' if !chars.get(i + 1).is_some_and(|c| c.is_alphanumeric()) => {
                        i += 1;
                        Some('w')
                    }
                    _ => None,
                }
            } else {
                None
            };
            let kind = if let Some(u) = unit {
                let v = num_str.parse::<f64>().map_err(|_| MacroError::SyntaxError {
                    line,
                    message: format!("invalid numeric literal '{num_str}'"),
                })?;
                let wpu = match u {
                    'i' => (v * 1200.0).round() as i64,
                    'c' => ((v / 2.54) * 1200.0).round() as i64,
                    'm' => ((v / 25.4) * 1200.0).round() as i64,
                    'p' => ((v / 72.0) * 1200.0).round() as i64,
                    _ => v.round() as i64,
                };
                TokKind::Int(wpu)
            } else if is_float {
                TokKind::Float(num_str.parse::<f64>().map_err(|_| MacroError::SyntaxError {
                    line,
                    message: format!("invalid float literal '{num_str}'"),
                })?)
            } else {
                TokKind::Int(num_str.parse::<i64>().map_err(|_| MacroError::SyntaxError {
                    line,
                    message: format!("invalid integer literal '{num_str}'"),
                })?)
            };
            out.push(LexTok { kind, line });
            continue;
        }
        // System variable `?Name`
        if ch == '?' {
            i += 1;
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let name: String = chars[start..i].iter().collect();
            if name.is_empty() {
                return Err(MacroError::SyntaxError {
                    line,
                    message: "expected system variable name after '?'".to_string(),
                });
            }
            out.push(LexTok {
                kind: TokKind::SysVar(name),
                line,
            });
            continue;
        }
        // Identifiers, enums (`Ident!`), labels (`Ident@`)
        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.') {
                i += 1;
            }
            let name: String = chars[start..i].iter().collect();
            let kind = if chars.get(i) == Some(&'!') {
                i += 1;
                TokKind::Enum(name)
            } else if chars.get(i) == Some(&'@') {
                i += 1;
                TokKind::Label(name)
            } else {
                TokKind::Ident(name)
            };
            out.push(LexTok { kind, line });
            continue;
        }
        // Two-char & single-char punctuation
        let kind = match (ch, chars.get(i + 1).copied()) {
            (':', Some('=')) => {
                i += 2;
                TokKind::Assign
            }
            ('<', Some('>')) | ('!', Some('=')) => {
                i += 2;
                TokKind::Ne
            }
            ('<', Some('=')) => {
                i += 2;
                TokKind::Le
            }
            ('>', Some('=')) => {
                i += 2;
                TokKind::Ge
            }
            ('=', _) => {
                i += 1;
                TokKind::Eq
            }
            ('<', _) => {
                i += 1;
                TokKind::Lt
            }
            ('>', _) => {
                i += 1;
                TokKind::Gt
            }
            ('+', _) => {
                i += 1;
                TokKind::Plus
            }
            ('-', _) => {
                i += 1;
                TokKind::Minus
            }
            ('*', _) => {
                i += 1;
                TokKind::Star
            }
            ('/', _) => {
                i += 1;
                TokKind::Slash
            }
            ('%', _) => {
                i += 1;
                TokKind::Percent
            }
            ('(', _) => {
                i += 1;
                TokKind::LParen
            }
            (')', _) => {
                i += 1;
                TokKind::RParen
            }
            ('[', _) => {
                i += 1;
                TokKind::LBracket
            }
            (']', _) => {
                i += 1;
                TokKind::RBracket
            }
            ('{', _) => {
                i += 1;
                TokKind::LBrace
            }
            ('}', _) => {
                i += 1;
                TokKind::RBrace
            }
            (';', _) => {
                i += 1;
                TokKind::Semi
            }
            (',', _) => {
                i += 1;
                TokKind::Comma
            }
            (':', _) => {
                i += 1;
                TokKind::Colon
            }
            (other, _) => {
                return Err(MacroError::SyntaxError {
                    line,
                    message: format!("unexpected character '{other}'"),
                });
            }
        };
        out.push(LexTok { kind, line });
    }
    out.push(LexTok {
        kind: TokKind::Eof,
        line,
    });
    Ok(out)
}

// ---- Parser ----

struct Parser {
    toks: Vec<LexTok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &LexTok {
        self.toks.get(self.pos).unwrap_or_else(|| self.toks.last().unwrap())
    }

    fn peek_at(&self, offset: usize) -> &TokKind {
        self.toks
            .get(self.pos + offset)
            .map(|t| &t.kind)
            .unwrap_or(&TokKind::Eof)
    }

    fn bump(&mut self) -> LexTok {
        let tok = self.peek().clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        tok
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek().kind, TokKind::Newline) {
            self.bump();
        }
    }

    fn eat_ident_ci(&mut self, kw: &str) -> bool {
        if let TokKind::Ident(s) = &self.peek().kind {
            if s.eq_ignore_ascii_case(kw) {
                self.bump();
                return true;
            }
        }
        false
    }

    fn is_ident_ci(&self, kw: &str) -> bool {
        matches!(&self.peek().kind, TokKind::Ident(s) if s.eq_ignore_ascii_case(kw))
    }

    fn expect(&mut self, expected: &TokKind, desc: &str) -> Result<LexTok, MacroError> {
        if &self.peek().kind == expected {
            Ok(self.bump())
        } else {
            Err(MacroError::SyntaxError {
                line: self.peek().line,
                message: format!("expected {desc}, got {:?}", self.peek().kind),
            })
        }
    }

    fn parse_block(&mut self, stop_keywords: &[&str]) -> Result<Vec<Stmt>, MacroError> {
        let mut stmts = Vec::new();
        loop {
            self.skip_newlines();
            if matches!(self.peek().kind, TokKind::Eof) {
                break;
            }
            if let TokKind::Ident(s) = &self.peek().kind {
                if stop_keywords.iter().any(|k| s.eq_ignore_ascii_case(k)) {
                    break;
                }
            }
            stmts.push(self.parse_stmt()?);
        }
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, MacroError> {
        self.skip_newlines();
        let tok = self.peek().clone();
        let TokKind::Ident(raw_name) = tok.kind else {
            return Err(MacroError::SyntaxError {
                line: tok.line,
                message: format!("expected statement, got {:?}", tok.kind),
            });
        };
        let lower = raw_name.to_ascii_lowercase();

        match lower.as_str() {
            "if" => return self.parse_if(),
            "while" => return self.parse_while(),
            "repeat" => return self.parse_repeat(),
            "fornext" | "for" => return self.parse_for(),
            "switch" => return self.parse_switch(),
            "label" => {
                self.bump();
                self.expect(&TokKind::LParen, "'('")?;
                let lbl = self.expect_label_name()?;
                self.expect(&TokKind::RParen, "')'")?;
                return Ok(Stmt::Label(lbl));
            }
            "go" => {
                self.bump();
                self.expect(&TokKind::LParen, "'('")?;
                let lbl = self.expect_label_name()?;
                self.expect(&TokKind::RParen, "')'")?;
                return Ok(Stmt::Go(lbl));
            }
            "call" => {
                self.bump();
                self.expect(&TokKind::LParen, "'('")?;
                let lbl = self.expect_label_name()?;
                self.expect(&TokKind::RParen, "')'")?;
                return Ok(Stmt::Call(lbl));
            }
            "return" => {
                self.bump();
                if matches!(self.peek().kind, TokKind::LParen) {
                    self.bump();
                    self.expect(&TokKind::RParen, "')'")?;
                }
                return Ok(Stmt::Return);
            }
            "break" => {
                self.bump();
                if matches!(self.peek().kind, TokKind::LParen) {
                    self.bump();
                    self.expect(&TokKind::RParen, "')'")?;
                }
                return Ok(Stmt::Break);
            }
            "continue" => {
                self.bump();
                if matches!(self.peek().kind, TokKind::LParen) {
                    self.bump();
                    self.expect(&TokKind::RParen, "')'")?;
                }
                return Ok(Stmt::Continue);
            }
            "quit" => {
                self.bump();
                if matches!(self.peek().kind, TokKind::LParen) {
                    self.bump();
                    self.expect(&TokKind::RParen, "')'")?;
                }
                return Ok(Stmt::Quit);
            }
            "onerror" | "oncancel" => {
                self.bump();
                let target = if matches!(self.peek().kind, TokKind::LParen) {
                    self.bump();
                    let t = match self.peek().kind.clone() {
                        TokKind::RParen => None,
                        TokKind::Enum(e) if e.eq_ignore_ascii_case("off") => {
                            self.bump();
                            None
                        }
                        TokKind::Label(l) | TokKind::Ident(l) => {
                            self.bump();
                            Some(l)
                        }
                        other => {
                            return Err(MacroError::SyntaxError {
                                line: self.peek().line,
                                message: format!("expected label or Off! in {raw_name}, got {other:?}"),
                            });
                        }
                    };
                    self.expect(&TokKind::RParen, "')'")?;
                    t
                } else {
                    None
                };
                return if lower == "onerror" {
                    Ok(Stmt::OnError(target))
                } else {
                    Ok(Stmt::OnCancel(target))
                };
            }
            "declare" => {
                self.bump();
                self.expect(&TokKind::LParen, "'('")?;
                let mut decl_name = String::new();
                while !matches!(self.peek().kind, TokKind::RParen | TokKind::Eof) {
                    if decl_name.is_empty() {
                        if let TokKind::Ident(n) = &self.peek().kind {
                            decl_name = n.clone();
                        }
                    }
                    self.bump();
                }
                self.expect(&TokKind::RParen, "')'")?;
                return Ok(Stmt::Declare { name: decl_name });
            }
            "local" | "global" => {
                self.bump();
                if matches!(self.peek().kind, TokKind::LParen) {
                    self.bump();
                    while !matches!(self.peek().kind, TokKind::RParen | TokKind::Eof) {
                        self.bump();
                    }
                    self.expect(&TokKind::RParen, "')'")?;
                }
                return Ok(Stmt::Command {
                    name: raw_name,
                    args: Vec::new(),
                });
            }
            "assign" => {
                self.bump();
                let args = self.parse_call_args()?;
                if args.len() >= 2 {
                    if let Expr::Var(vname) = &args[0].expr {
                        return Ok(Stmt::Assign {
                            name: vname.clone(),
                            expr: args[1].expr.clone(),
                        });
                    }
                }
                return Ok(Stmt::Command {
                    name: raw_name,
                    args,
                });
            }
            _ => {}
        }

        // Assignment `Var := Expr`
        if matches!(self.peek_at(1), TokKind::Assign) {
            self.bump();
            self.bump();
            let expr = self.parse_expr()?;
            return Ok(Stmt::Assign {
                name: raw_name,
                expr,
            });
        }

        // Array element assignment `Var[i; j] := Expr`
        if matches!(self.peek_at(1), TokKind::LBracket) {
            self.bump();
            let indices = self.parse_index_args()?;
            if matches!(self.peek().kind, TokKind::Assign) {
                self.bump();
                let expr = self.parse_expr()?;
                return Ok(Stmt::AssignIndex {
                    name: raw_name,
                    indices,
                    expr,
                });
            }
            return Err(MacroError::SyntaxError {
                line: self.peek().line,
                message: "expected ':=' after indexed variable".to_string(),
            });
        }

        // Command call with parens or bare command name
        self.bump();
        let args = if matches!(self.peek().kind, TokKind::LParen) {
            self.parse_call_args()?
        } else {
            Vec::new()
        };
        Ok(Stmt::Command {
            name: raw_name,
            args,
        })
    }

    fn expect_label_name(&mut self) -> Result<String, MacroError> {
        match self.peek().kind.clone() {
            TokKind::Label(l) | TokKind::Ident(l) => {
                self.bump();
                Ok(l)
            }
            other => Err(MacroError::SyntaxError {
                line: self.peek().line,
                message: format!("expected label name, got {other:?}"),
            }),
        }
    }

    fn parse_if(&mut self) -> Result<Stmt, MacroError> {
        self.bump(); // If
        self.expect(&TokKind::LParen, "'('")?;
        let cond = self.parse_expr()?;
        self.expect(&TokKind::RParen, "')'")?;
        let body = self.parse_block(&["elseif", "else", "endif"])?;
        let mut branches = vec![(cond, body)];
        let mut else_body = Vec::new();
        loop {
            if self.eat_ident_ci("elseif") {
                self.expect(&TokKind::LParen, "'('")?;
                let c = self.parse_expr()?;
                self.expect(&TokKind::RParen, "')'")?;
                let b = self.parse_block(&["elseif", "else", "endif"])?;
                branches.push((c, b));
            } else if self.eat_ident_ci("else") {
                else_body = self.parse_block(&["endif"])?;
                break;
            } else {
                break;
            }
        }
        if !self.eat_ident_ci("endif") {
            return Err(MacroError::SyntaxError {
                line: self.peek().line,
                message: "expected EndIf".to_string(),
            });
        }
        Ok(Stmt::If {
            branches,
            else_body,
        })
    }

    fn parse_while(&mut self) -> Result<Stmt, MacroError> {
        self.bump(); // While
        self.expect(&TokKind::LParen, "'('")?;
        let cond = self.parse_expr()?;
        self.expect(&TokKind::RParen, "')'")?;
        let body = self.parse_block(&["endwhile"])?;
        if !self.eat_ident_ci("endwhile") {
            return Err(MacroError::SyntaxError {
                line: self.peek().line,
                message: "expected EndWhile".to_string(),
            });
        }
        Ok(Stmt::While { cond, body })
    }

    fn parse_repeat(&mut self) -> Result<Stmt, MacroError> {
        self.bump(); // Repeat
        let body = self.parse_block(&["until"])?;
        if !self.eat_ident_ci("until") {
            return Err(MacroError::SyntaxError {
                line: self.peek().line,
                message: "expected Until".to_string(),
            });
        }
        self.expect(&TokKind::LParen, "'('")?;
        let until = self.parse_expr()?;
        self.expect(&TokKind::RParen, "')'")?;
        Ok(Stmt::Repeat { body, until })
    }

    fn parse_for(&mut self) -> Result<Stmt, MacroError> {
        let kw = self.bump(); // ForNext / For
        self.expect(&TokKind::LParen, "'('")?;
        let args = self.parse_arg_list_inner()?;
        self.expect(&TokKind::RParen, "')'")?;
        if args.len() < 3 {
            return Err(MacroError::SyntaxError {
                line: kw.line,
                message: "ForNext requires at least (var; start; end)".to_string(),
            });
        }
        let var = match &args[0].expr {
            Expr::Var(n) => n.clone(),
            _ => {
                return Err(MacroError::SyntaxError {
                    line: kw.line,
                    message: "ForNext first argument must be a variable name".to_string(),
                });
            }
        };
        let start = args[1].expr.clone();
        let end = args[2].expr.clone();
        let step = args.get(3).map(|a| a.expr.clone());
        let body = self.parse_block(&["endfor"])?;
        if !self.eat_ident_ci("endfor") {
            return Err(MacroError::SyntaxError {
                line: self.peek().line,
                message: "expected EndFor".to_string(),
            });
        }
        Ok(Stmt::ForNext {
            var,
            start,
            end,
            step,
            body,
        })
    }

    fn parse_switch(&mut self) -> Result<Stmt, MacroError> {
        self.bump(); // Switch
        self.expect(&TokKind::LParen, "'('")?;
        let expr = self.parse_expr()?;
        self.expect(&TokKind::RParen, "')'")?;
        let mut cases = Vec::new();
        let mut default_body = Vec::new();
        loop {
            self.skip_newlines();
            if self.eat_ident_ci("endswitch") {
                break;
            }
            if self.eat_ident_ci("caseof") {
                let mut vals = Vec::new();
                loop {
                    vals.push(self.parse_expr()?);
                    if matches!(self.peek().kind, TokKind::Semi | TokKind::Comma) {
                        self.bump();
                    } else {
                        break;
                    }
                }
                if matches!(self.peek().kind, TokKind::Colon) {
                    self.bump();
                }
                let body = self.parse_block(&["caseof", "default", "endswitch"])?;
                cases.push((vals, body));
            } else if self.eat_ident_ci("default") {
                if matches!(self.peek().kind, TokKind::Colon) {
                    self.bump();
                }
                default_body = self.parse_block(&["endswitch"])?;
            } else {
                return Err(MacroError::SyntaxError {
                    line: self.peek().line,
                    message: "expected CaseOf, Default, or EndSwitch".to_string(),
                });
            }
        }
        Ok(Stmt::Switch {
            expr,
            cases,
            default_body,
        })
    }

    fn parse_call_args(&mut self) -> Result<Vec<CallArg>, MacroError> {
        self.expect(&TokKind::LParen, "'('")?;
        let args = self.parse_arg_list_inner()?;
        self.expect(&TokKind::RParen, "')'")?;
        Ok(args)
    }

    fn parse_arg_list_inner(&mut self) -> Result<Vec<CallArg>, MacroError> {
        let mut args = Vec::new();
        loop {
            self.skip_newlines();
            if matches!(self.peek().kind, TokKind::RParen | TokKind::Eof) {
                break;
            }
            // WP 8.1 recorded macros wrap named parameters in `{Text: "..."}`.
            let braced = if matches!(self.peek().kind, TokKind::LBrace) {
                self.bump();
                true
            } else {
                false
            };
            let name = if let TokKind::Ident(n) = &self.peek().kind {
                if matches!(self.peek_at(1), TokKind::Colon) {
                    let name = n.clone();
                    self.bump();
                    self.bump();
                    Some(name)
                } else {
                    None
                }
            } else {
                None
            };
            let expr = self.parse_expr()?;
            if braced {
                self.expect(&TokKind::RBrace, "'}'")?;
            }
            args.push(CallArg { name, expr });
            self.skip_newlines();
            if matches!(self.peek().kind, TokKind::Semi | TokKind::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        Ok(args)
    }

    fn parse_index_args(&mut self) -> Result<Vec<Expr>, MacroError> {
        self.expect(&TokKind::LBracket, "'['")?;
        let mut out = Vec::new();
        loop {
            if matches!(self.peek().kind, TokKind::RBracket | TokKind::Eof) {
                break;
            }
            out.push(self.parse_expr()?);
            if matches!(self.peek().kind, TokKind::Semi | TokKind::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&TokKind::RBracket, "']'")?;
        Ok(out)
    }

    fn parse_expr(&mut self) -> Result<Expr, MacroError> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expr, MacroError> {
        let mut lhs = self.parse_and()?;
        while self.is_ident_ci("or") {
            self.bump();
            let rhs = self.parse_and()?;
            lhs = Expr::Binary {
                op: BinOp::Or,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr, MacroError> {
        let mut lhs = self.parse_cmp()?;
        while self.is_ident_ci("and") {
            self.bump();
            let rhs = self.parse_cmp()?;
            lhs = Expr::Binary {
                op: BinOp::And,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_cmp(&mut self) -> Result<Expr, MacroError> {
        let mut lhs = self.parse_add()?;
        loop {
            let op = match self.peek().kind {
                TokKind::Eq => BinOp::Eq,
                TokKind::Ne => BinOp::Ne,
                TokKind::Lt => BinOp::Lt,
                TokKind::Le => BinOp::Le,
                TokKind::Gt => BinOp::Gt,
                TokKind::Ge => BinOp::Ge,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_add()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<Expr, MacroError> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = match self.peek().kind {
                TokKind::Plus => BinOp::Add,
                TokKind::Minus => BinOp::Sub,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_mul()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<Expr, MacroError> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.peek().kind {
                TokKind::Star => BinOp::Mul,
                TokKind::Slash => BinOp::Div,
                TokKind::Percent => BinOp::Mod,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_unary()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, MacroError> {
        if self.eat_ident_ci("not") {
            let inner = self.parse_unary()?;
            return Ok(Expr::Unary {
                op: UnOp::Not,
                expr: Box::new(inner),
            });
        }
        match self.peek().kind {
            TokKind::Minus => {
                self.bump();
                Ok(Expr::Unary {
                    op: UnOp::Neg,
                    expr: Box::new(self.parse_unary()?),
                })
            }
            TokKind::Plus => {
                self.bump();
                Ok(Expr::Unary {
                    op: UnOp::Pos,
                    expr: Box::new(self.parse_unary()?),
                })
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, MacroError> {
        let tok = self.bump();
        match tok.kind {
            TokKind::Int(n) => Ok(Expr::Literal(MacroValue::Int(n))),
            TokKind::Float(f) => Ok(Expr::Literal(MacroValue::Float(f))),
            TokKind::Str(s) => Ok(Expr::Literal(MacroValue::Str(s))),
            TokKind::Enum(e) => Ok(Expr::Literal(MacroValue::Enum(e))),
            TokKind::Label(l) => Ok(Expr::Literal(MacroValue::Label(l))),
            TokKind::SysVar(v) => Ok(Expr::SysVar(v)),
            TokKind::LParen => {
                let inner = self.parse_expr()?;
                self.expect(&TokKind::RParen, "')'")?;
                Ok(inner)
            }
            TokKind::Ident(name) => {
                if name.eq_ignore_ascii_case("true") {
                    Ok(Expr::Literal(MacroValue::Bool(true)))
                } else if name.eq_ignore_ascii_case("false") {
                    Ok(Expr::Literal(MacroValue::Bool(false)))
                } else if matches!(self.peek().kind, TokKind::LParen) {
                    let args = self.parse_call_args()?;
                    Ok(Expr::Call { name, args })
                } else if matches!(self.peek().kind, TokKind::LBracket) {
                    let indices = self.parse_index_args()?;
                    Ok(Expr::Index { name, indices })
                } else {
                    Ok(Expr::Var(name))
                }
            }
            other => Err(MacroError::SyntaxError {
                line: tok.line,
                message: format!("unexpected token in expression: {other:?}"),
            }),
        }
    }
}

/// Parse PerfectScript source text into a `MacroProgram` AST.
pub fn parse_macro(source: &str) -> Result<MacroProgram, MacroError> {
    let toks = tokenize_macro(source)?;
    let mut parser = Parser { toks, pos: 0 };
    let statements = parser.parse_block(&[])?;
    Ok(MacroProgram { statements })
}

// ---- Interpreter Host Trait & Headless Host ----

/// Host interface connecting the deterministic PerfectScript interpreter to a document/UI.
pub trait MacroHost {
    fn document(&self) -> &Document;
    fn document_mut(&mut self) -> &mut Document;
    fn selection_anchor(&self) -> Option<usize>;
    fn set_selection_anchor(&mut self, anchor: Option<usize>);
    fn show_reveal_codes(&self) -> bool;
    fn set_show_reveal_codes(&mut self, show: bool);
    fn preferences(&self) -> &Preferences;
    fn doc_path(&self) -> Option<&str> {
        None
    }
    fn clipboard_get(&self) -> String {
        String::new()
    }
    fn clipboard_set(&mut self, _text: &str) {}
    fn log_message(&mut self, _msg: &str) {}
    fn on_beep(&mut self) {}
}

/// Self-contained headless `MacroHost` wrapping a `&mut Document`.
pub struct HeadlessMacroHost<'a> {
    pub doc: &'a mut Document,
    pub selection_anchor: Option<usize>,
    pub show_reveal_codes: bool,
    pub prefs: Preferences,
    pub doc_path: Option<String>,
    pub clipboard: String,
    pub messages: Vec<String>,
    pub beeps: usize,
}

impl<'a> HeadlessMacroHost<'a> {
    pub fn new(doc: &'a mut Document) -> Self {
        Self {
            doc,
            selection_anchor: None,
            show_reveal_codes: false,
            prefs: Preferences::default(),
            doc_path: None,
            clipboard: String::new(),
            messages: Vec::new(),
            beeps: 0,
        }
    }
}

impl MacroHost for HeadlessMacroHost<'_> {
    fn document(&self) -> &Document {
        self.doc
    }
    fn document_mut(&mut self) -> &mut Document {
        self.doc
    }
    fn selection_anchor(&self) -> Option<usize> {
        self.selection_anchor
    }
    fn set_selection_anchor(&mut self, anchor: Option<usize>) {
        self.selection_anchor = anchor;
    }
    fn show_reveal_codes(&self) -> bool {
        self.show_reveal_codes
    }
    fn set_show_reveal_codes(&mut self, show: bool) {
        self.show_reveal_codes = show;
    }
    fn preferences(&self) -> &Preferences {
        &self.prefs
    }
    fn doc_path(&self) -> Option<&str> {
        self.doc_path.as_deref()
    }
    fn clipboard_get(&self) -> String {
        self.clipboard.clone()
    }
    fn clipboard_set(&mut self, text: &str) {
        self.clipboard = text.to_string();
    }
    fn log_message(&mut self, msg: &str) {
        self.messages.push(msg.to_string());
    }
    fn on_beep(&mut self) {
        self.beeps += 1;
    }
}

/// Summary returned after executing a macro.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroRunResult {
    pub steps_executed: usize,
    pub commands_executed: usize,
    pub messages: Vec<String>,
    pub search_matches: usize,
    pub replacements: usize,
    pub quit_early: bool,
}

enum Flow {
    None,
    Break,
    Continue,
    Return,
    Quit,
    Jump(String),
}

struct Interpreter {
    vars: BTreeMap<String, MacroValue>,
    arrays: BTreeMap<String, BTreeMap<String, MacroValue>>,
    labels: BTreeMap<String, Vec<Stmt>>,
    steps: usize,
    max_steps: usize,
    commands_executed: usize,
    call_depth: usize,
    on_error: Option<String>,
    last_selection: Option<(usize, usize)>,
    search_string: String,
    replace_string: String,
    search_matches: usize,
    replacements: usize,
    messages: Vec<String>,
}

impl Interpreter {
    fn new(program: &MacroProgram, max_steps: usize) -> Self {
        let mut labels = BTreeMap::new();
        collect_labels(&program.statements, &mut labels);
        Self {
            vars: BTreeMap::new(),
            arrays: BTreeMap::new(),
            labels,
            steps: 0,
            max_steps,
            commands_executed: 0,
            call_depth: 0,
            on_error: None,
            last_selection: None,
            search_string: String::new(),
            replace_string: String::new(),
            search_matches: 0,
            replacements: 0,
            messages: Vec::new(),
        }
    }

    fn tick(&mut self) -> Result<(), MacroError> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(MacroError::StepLimitExceeded(self.max_steps));
        }
        Ok(())
    }

    fn run_root(&mut self, stmts: &[Stmt], host: &mut dyn MacroHost) -> Result<bool, MacroError> {
        let mut slice: Vec<Stmt> = stmts.to_vec();
        let mut quit_early = false;
        loop {
            match self.exec_block(&slice, host) {
                Ok(Flow::Quit) => {
                    quit_early = true;
                    break;
                }
                Ok(Flow::Jump(target)) => {
                    let key = target.to_ascii_lowercase();
                    if let Some(tail) = self.labels.get(&key).cloned() {
                        slice = tail;
                    } else {
                        return Err(MacroError::UnknownLabel(target));
                    }
                }
                Ok(_) => break,
                Err(err) => {
                    if let Some(handler) = self.on_error.take() {
                        let key = handler.to_ascii_lowercase();
                        if let Some(tail) = self.labels.get(&key).cloned() {
                            slice = tail;
                            continue;
                        }
                    }
                    return Err(err);
                }
            }
        }
        Ok(quit_early)
    }

    fn exec_block(&mut self, stmts: &[Stmt], host: &mut dyn MacroHost) -> Result<Flow, MacroError> {
        for stmt in stmts {
            self.tick()?;
            let flow = self.exec_stmt(stmt, host)?;
            if !matches!(flow, Flow::None) {
                return Ok(flow);
            }
        }
        Ok(Flow::None)
    }

    fn exec_stmt(&mut self, stmt: &Stmt, host: &mut dyn MacroHost) -> Result<Flow, MacroError> {
        match stmt {
            Stmt::Label(_) | Stmt::Declare { .. } => Ok(Flow::None),
            Stmt::Assign { name, expr } => {
                let val = self.eval_expr(expr, host)?;
                self.vars.insert(name.to_ascii_lowercase(), val);
                Ok(Flow::None)
            }
            Stmt::AssignIndex {
                name,
                indices,
                expr,
            } => {
                let mut key_parts = Vec::with_capacity(indices.len());
                for idx_e in indices {
                    key_parts.push(self.eval_expr(idx_e, host)?.as_string());
                }
                let val = self.eval_expr(expr, host)?;
                self.arrays
                    .entry(name.to_ascii_lowercase())
                    .or_default()
                    .insert(key_parts.join(";"), val);
                Ok(Flow::None)
            }
            Stmt::Go(label) => Ok(Flow::Jump(label.clone())),
            Stmt::Call(label) => {
                if self.call_depth >= MAX_MACRO_CALL_DEPTH {
                    return Err(MacroError::CallDepthExceeded(MAX_MACRO_CALL_DEPTH));
                }
                let key = label.to_ascii_lowercase();
                let body = self
                    .labels
                    .get(&key)
                    .cloned()
                    .ok_or_else(|| MacroError::UnknownLabel(label.clone()))?;
                self.call_depth += 1;
                let res = self.exec_block(&body, host);
                self.call_depth -= 1;
                match res? {
                    Flow::Return | Flow::None => Ok(Flow::None),
                    other => Ok(other),
                }
            }
            Stmt::Return => Ok(Flow::Return),
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
            Stmt::Quit => Ok(Flow::Quit),
            Stmt::OnError(target) => {
                self.on_error = target.clone();
                Ok(Flow::None)
            }
            Stmt::OnCancel(_) => Ok(Flow::None),
            Stmt::If {
                branches,
                else_body,
            } => {
                for (cond, body) in branches {
                    if self.eval_expr(cond, host)?.as_bool() {
                        return self.exec_block(body, host);
                    }
                }
                self.exec_block(else_body, host)
            }
            Stmt::While { cond, body } => {
                while self.eval_expr(cond, host)?.as_bool() {
                    self.tick()?;
                    match self.exec_block(body, host)? {
                        Flow::None | Flow::Continue => {}
                        Flow::Break => break,
                        other => return Ok(other),
                    }
                }
                Ok(Flow::None)
            }
            Stmt::Repeat { body, until } => {
                loop {
                    self.tick()?;
                    match self.exec_block(body, host)? {
                        Flow::None | Flow::Continue => {}
                        Flow::Break => break,
                        other => return Ok(other),
                    }
                    if self.eval_expr(until, host)?.as_bool() {
                        break;
                    }
                }
                Ok(Flow::None)
            }
            Stmt::ForNext {
                var,
                start,
                end,
                step,
                body,
            } => {
                let s = self.eval_expr(start, host)?.as_f64();
                let e = self.eval_expr(end, host)?.as_f64();
                let st = match step {
                    Some(se) => self.eval_expr(se, host)?.as_f64(),
                    None => 1.0,
                };
                if st == 0.0 {
                    return Ok(Flow::None);
                }
                let vkey = var.to_ascii_lowercase();
                let mut cur = s;
                while (st > 0.0 && cur <= e + 1e-9) || (st < 0.0 && cur >= e - 1e-9) {
                    self.tick()?;
                    let v = if (cur - cur.round()).abs() < 1e-9 {
                        MacroValue::Int(cur.round() as i64)
                    } else {
                        MacroValue::Float(cur)
                    };
                    self.vars.insert(vkey.clone(), v);
                    match self.exec_block(body, host)? {
                        Flow::None | Flow::Continue => {}
                        Flow::Break => break,
                        other => return Ok(other),
                    }
                    cur += st;
                }
                Ok(Flow::None)
            }
            Stmt::Switch {
                expr,
                cases,
                default_body,
            } => {
                let val = self.eval_expr(expr, host)?;
                for (vals, body) in cases {
                    let mut matched = false;
                    for candidate in vals {
                        if val.compare_eq(&self.eval_expr(candidate, host)?) {
                            matched = true;
                            break;
                        }
                    }
                    if matched {
                        return self.exec_block(body, host);
                    }
                }
                self.exec_block(default_body, host)
            }
            Stmt::Command { name, args } => {
                self.commands_executed += 1;
                self.exec_command(name, args, host)?;
                Ok(Flow::None)
            }
        }
    }

    fn eval_args(
        &mut self,
        args: &[CallArg],
        host: &mut dyn MacroHost,
    ) -> Result<Vec<(Option<String>, MacroValue)>, MacroError> {
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            out.push((
                a.name.as_ref().map(|s| s.to_ascii_lowercase()),
                self.eval_expr(&a.expr, host)?,
            ));
        }
        Ok(out)
    }

    fn arg<'a>(
        args: &'a [(Option<String>, MacroValue)],
        names: &[&str],
        pos: usize,
    ) -> Option<&'a MacroValue> {
        for name in names {
            if let Some((_, v)) = args
                .iter()
                .find(|(k, _)| k.as_deref() == Some(*name))
            {
                return Some(v);
            }
        }
        args.get(pos).map(|(_, v)| v)
    }

    fn eval_expr(&mut self, expr: &Expr, host: &mut dyn MacroHost) -> Result<MacroValue, MacroError> {
        match expr {
            Expr::Literal(v) => Ok(v.clone()),
            Expr::Var(name) => Ok(self
                .vars
                .get(&name.to_ascii_lowercase())
                .cloned()
                .unwrap_or(MacroValue::Empty)),
            Expr::SysVar(name) => Ok(self.eval_sysvar(name, host)),
            Expr::Index { name, indices } => {
                let mut key_parts = Vec::with_capacity(indices.len());
                for idx_e in indices {
                    key_parts.push(self.eval_expr(idx_e, host)?.as_string());
                }
                Ok(self
                    .arrays
                    .get(&name.to_ascii_lowercase())
                    .and_then(|m| m.get(&key_parts.join(";")))
                    .cloned()
                    .unwrap_or(MacroValue::Empty))
            }
            Expr::Unary { op, expr } => {
                let v = self.eval_expr(expr, host)?;
                Ok(match op {
                    UnOp::Not => MacroValue::Bool(!v.as_bool()),
                    UnOp::Pos => v,
                    UnOp::Neg => match v {
                        MacroValue::Int(n) => MacroValue::Int(-n),
                        _ => MacroValue::Float(-v.as_f64()),
                    },
                })
            }
            Expr::Binary { op, lhs, rhs } => {
                let l = self.eval_expr(lhs, host)?;
                let r = self.eval_expr(rhs, host)?;
                Ok(match op {
                    BinOp::Or => MacroValue::Bool(l.as_bool() || r.as_bool()),
                    BinOp::And => MacroValue::Bool(l.as_bool() && r.as_bool()),
                    BinOp::Eq => MacroValue::Bool(l.compare_eq(&r)),
                    BinOp::Ne => MacroValue::Bool(!l.compare_eq(&r)),
                    BinOp::Lt => MacroValue::Bool(l.compare_ord(&r) == std::cmp::Ordering::Less),
                    BinOp::Le => MacroValue::Bool(l.compare_ord(&r) != std::cmp::Ordering::Greater),
                    BinOp::Gt => MacroValue::Bool(l.compare_ord(&r) == std::cmp::Ordering::Greater),
                    BinOp::Ge => MacroValue::Bool(l.compare_ord(&r) != std::cmp::Ordering::Less),
                    BinOp::Add => {
                        if matches!(l, MacroValue::Str(_)) || matches!(r, MacroValue::Str(_)) {
                            MacroValue::Str(format!("{}{}", l.as_string(), r.as_string()))
                        } else if matches!(l, MacroValue::Int(_)) && matches!(r, MacroValue::Int(_))
                        {
                            MacroValue::Int(l.as_i64().saturating_add(r.as_i64()))
                        } else {
                            MacroValue::Float(l.as_f64() + r.as_f64())
                        }
                    }
                    BinOp::Sub => {
                        if matches!(l, MacroValue::Int(_)) && matches!(r, MacroValue::Int(_)) {
                            MacroValue::Int(l.as_i64().saturating_sub(r.as_i64()))
                        } else {
                            MacroValue::Float(l.as_f64() - r.as_f64())
                        }
                    }
                    BinOp::Mul => {
                        if matches!(l, MacroValue::Int(_)) && matches!(r, MacroValue::Int(_)) {
                            MacroValue::Int(l.as_i64().saturating_mul(r.as_i64()))
                        } else {
                            MacroValue::Float(l.as_f64() * r.as_f64())
                        }
                    }
                    BinOp::Div => {
                        let d = r.as_f64();
                        if d == 0.0 {
                            return Err(MacroError::RuntimeError("division by zero".to_string()));
                        }
                        MacroValue::Float(l.as_f64() / d)
                    }
                    BinOp::Mod => {
                        let d = r.as_f64();
                        if d == 0.0 {
                            return Err(MacroError::RuntimeError("modulo by zero".to_string()));
                        }
                        if matches!(l, MacroValue::Int(_)) && matches!(r, MacroValue::Int(_)) {
                            MacroValue::Int(l.as_i64() % r.as_i64())
                        } else {
                            MacroValue::Float(l.as_f64() % d)
                        }
                    }
                })
            }
            Expr::Call { name, args } => {
                let evaled = self.eval_args(args, host)?;
                self.eval_builtin_fn(name, &evaled)
            }
        }
    }

    fn eval_builtin_fn(
        &self,
        name: &str,
        args: &[(Option<String>, MacroValue)],
    ) -> Result<MacroValue, MacroError> {
        let lower = name.to_ascii_lowercase();
        let get = |i: usize| args.get(i).map(|(_, v)| v);
        Ok(match lower.as_str() {
            "toupper" => MacroValue::Str(get(0).map(|v| v.as_string().to_uppercase()).unwrap_or_default()),
            "tolower" => MacroValue::Str(get(0).map(|v| v.as_string().to_lowercase()).unwrap_or_default()),
            "strlen" => MacroValue::Int(
                get(0).map(|v| v.as_string().chars().count() as i64).unwrap_or(0),
            ),
            "substr" => {
                let s = get(0).map(MacroValue::as_string).unwrap_or_default();
                let start = get(1).map(|v| v.as_i64().max(1) as usize - 1).unwrap_or(0);
                let len = get(2).map(|v| v.as_i64().max(0) as usize).unwrap_or(usize::MAX);
                MacroValue::Str(s.chars().skip(start).take(len).collect())
            }
            "strpos" => {
                let hay = get(0).map(MacroValue::as_string).unwrap_or_default();
                let needle = get(1).map(MacroValue::as_string).unwrap_or_default();
                let idx = hay
                    .find(&needle)
                    .map(|byte_i| hay[..byte_i].chars().count() as i64 + 1)
                    .unwrap_or(0);
                MacroValue::Int(idx)
            }
            "strnum" | "numstr" => MacroValue::Str(get(0).map(MacroValue::as_string).unwrap_or_default()),
            "int" => MacroValue::Int(get(0).map(|v| v.as_f64().trunc() as i64).unwrap_or(0)),
            "round" => MacroValue::Int(get(0).map(|v| v.as_f64().round() as i64).unwrap_or(0)),
            "abs" => {
                let v = get(0).cloned().unwrap_or(MacroValue::Int(0));
                match v {
                    MacroValue::Int(n) => MacroValue::Int(n.abs()),
                    _ => MacroValue::Float(v.as_f64().abs()),
                }
            }
            "ntoc" => {
                let code = get(0).map(MacroValue::as_i64).unwrap_or(0).max(0) as u32;
                MacroValue::Str(char::from_u32(code).map(|c| c.to_string()).unwrap_or_default())
            }
            "cton" => {
                let s = get(0).map(MacroValue::as_string).unwrap_or_default();
                MacroValue::Int(s.chars().next().map(|c| c as i64).unwrap_or(0))
            }
            _ => MacroValue::Empty,
        })
    }

    fn eval_sysvar(&self, name: &str, host: &dyn MacroHost) -> MacroValue {
        let doc = host.document();
        let cur = doc.cursor();
        let min = doc.min_cursor();
        let tokens = doc.tokens();
        match name.to_ascii_lowercase().as_str() {
            "blockactive" => {
                let active = host.selection_anchor().is_some_and(|a| a != cur);
                MacroValue::Int(i64::from(active))
            }
            "selectedtext" => {
                if let Some(a) = host.selection_anchor() {
                    if a != cur {
                        return MacroValue::Str(doc.plain_text_range(a, cur));
                    }
                }
                MacroValue::Str(String::new())
            }
            "leftchar" => {
                let ch = tokens
                    .iter_range(min..cur)
                    .rev()
                    .find_map(|t| match t {
                        Token::Char(c) => Some(c.to_string()),
                        Token::RawSingleByte(0x84) => Some("-".to_string()),
                        _ => None,
                    })
                    .unwrap_or_default();
                MacroValue::Str(ch)
            }
            "rightchar" => {
                let ch = tokens
                    .iter_range(cur..tokens.len())
                    .find_map(|t| match t {
                        Token::Char(c) => Some(c.to_string()),
                        Token::RawSingleByte(0x84) => Some("-".to_string()),
                        _ => None,
                    })
                    .unwrap_or_default();
                MacroValue::Str(ch)
            }
            "leftcode" => {
                if cur <= min {
                    return MacroValue::Int(0);
                }
                match tokens.get(cur - 1) {
                    // Empirically matched against shipped transpos.wcm:
                    // 0 = regular character, 132 = breakable hyphen (0x84).
                    Some(Token::Char(' ')) => MacroValue::Int(128),
                    Some(Token::Char(_)) => MacroValue::Int(0),
                    Some(Token::RawSingleByte(0x84)) => MacroValue::Int(132),
                    Some(Token::HardReturn) => MacroValue::Int(0xCC),
                    Some(Token::Tab) => MacroValue::Int(0xE0),
                    Some(Token::HardPage) => MacroValue::Int(0xC7),
                    _ => MacroValue::Int(1),
                }
            }
            "rightcode" => {
                if cur >= tokens.len() {
                    return MacroValue::Int(0);
                }
                match tokens.get(cur) {
                    Some(Token::Char(' ')) => MacroValue::Int(128),
                    Some(Token::Char(_)) => MacroValue::Int(1),
                    Some(Token::RawSingleByte(0x84)) => MacroValue::Int(132),
                    Some(Token::HardReturn) => MacroValue::Int(0xCC),
                    Some(Token::Tab) => MacroValue::Int(0xE0),
                    Some(Token::HardPage) => MacroValue::Int(0xC7),
                    _ => MacroValue::Int(1),
                }
            }
            "revealcodesactive" => MacroValue::Int(i64::from(host.show_reveal_codes())),
            "fontsize" => {
                // WP 8.1 PerfectScript reports ?FontSize in WPU (12pt = 200 WPU; * 0.06 = pt).
                let sz_50pt = doc
                    .tokens()
                    .iter()
                    .take(cur)
                    .rev()
                    .find_map(|t| match t {
                        Token::RawVariable(v) => v.font_size_50pt(),
                        _ => None,
                    })
                    .or_else(|| doc.wpd_prefix().and_then(|p| p.initial_font().map(|(_, s)| s)))
                    .unwrap_or(600);
                let wpu = (sz_50pt as f64 / 3.0).round() as i64;
                MacroValue::Int(wpu)
            }
            "font" => {
                let fam = doc
                    .wpd_prefix()
                    .and_then(|p| p.initial_font().map(|(f, _)| f))
                    .unwrap_or_else(|| "Roman-WP".to_string());
                MacroValue::Str(fam)
            }
            "cursorpos" => MacroValue::Int(cur as i64),
            "tokencount" => MacroValue::Int(tokens.len() as i64),
            "docblank" => MacroValue::Int(i64::from(doc.plain_text().is_empty())),
            "substructure" | "tableintable" => MacroValue::Int(0),
            "justification" => {
                let j = tokens
                    .iter_range(min..cur)
                    .rev()
                    .find_map(|t| match t {
                        Token::RawVariable(v) => v.justification_code(),
                        _ => None,
                    })
                    .unwrap_or(0);
                MacroValue::Int(j as i64)
            }
            "marginleft" => MacroValue::Int(doc.page().margin_left.0 as i64),
            "marginright" => MacroValue::Int(doc.page().margin_right.0 as i64),
            "margintop" => MacroValue::Int(doc.page().margin_top.0 as i64),
            "marginbottom" => MacroValue::Int(doc.page().margin_bottom.0 as i64),
            "path" => {
                let p = host
                    .doc_path()
                    .and_then(|s| std::path::Path::new(s).parent().map(|d| d.to_string_lossy().into_owned()))
                    .unwrap_or_default();
                MacroValue::Str(p)
            }
            "name" => {
                let n = host
                    .doc_path()
                    .and_then(|s| std::path::Path::new(s).file_name().map(|f| f.to_string_lossy().into_owned()))
                    .unwrap_or_default();
                MacroValue::Str(n)
            }
            "pathdocument" => MacroValue::Str(host.preferences().files.default_dir.clone()),
            "pathmacros" => MacroValue::Str(host.preferences().files.macros_dir.clone()),
            "pathmacrossupplemental" => {
                MacroValue::Str(host.preferences().files.supplemental_macros_dir.clone())
            }
            _ => MacroValue::Int(0),
        }
    }

    fn delete_active_selection(&mut self, host: &mut dyn MacroHost) {
        if let Some(anchor) = host.selection_anchor() {
            let cur = host.document().cursor();
            if anchor != cur {
                self.last_selection = Some((anchor.min(cur), anchor.max(cur)));
                host.document_mut().delete_range(anchor, cur);
            }
        }
        host.set_selection_anchor(None);
    }

    fn parse_attr_enum(val: &MacroValue) -> Option<Attribute> {
        let low = val.as_string().to_ascii_lowercase();
        match low.as_str() {
            "bold" => Some(Attribute::Bold),
            "italic" | "italics" => Some(Attribute::Italic),
            "underline" => Some(Attribute::Underline),
            "doubleunderline" | "double_underline" => Some(Attribute::DoubleUnderline),
            "strikeout" => Some(Attribute::Strikeout),
            "redline" => Some(Attribute::Redline),
            "smallcaps" | "small_caps" | "smallcap" => Some(Attribute::SmallCaps),
            "outline" => Some(Attribute::Outline),
            "shadow" => Some(Attribute::Shadow),
            "superscript" => Some(Attribute::Superscript),
            "subscript" => Some(Attribute::Subscript),
            "large" => Some(Attribute::Large),
            "verylarge" | "very_large" => Some(Attribute::VeryLarge),
            "extralarge" | "extra_large" => Some(Attribute::ExtraLarge),
            "smallprint" | "small" => Some(Attribute::SmallPrint),
            "fineprint" | "fine" => Some(Attribute::FinePrint),
            "blink" => Some(Attribute::Blink),
            "reversevideo" | "reverse_video" | "reverse" => Some(Attribute::ReverseVideo),
            _ => None,
        }
    }

    fn apply_attr(
        &mut self,
        attr: Attribute,
        mode: Option<bool>,
        host: &mut dyn MacroHost,
    ) {
        let sel = host
            .selection_anchor()
            .map(|a| (a.min(host.document().cursor()), a.max(host.document().cursor())))
            .filter(|(lo, hi)| lo != hi);
        if let Some((lo, hi)) = sel {
            self.last_selection = Some((lo, hi));
            host.document_mut().apply_attribute_to_range(attr, lo, hi);
            host.set_selection_anchor(None);
            return;
        }
        let active = host.document().is_attribute_active(attr);
        match mode {
            None => host.document_mut().toggle_attribute(attr),
            Some(true) if !active => host.document_mut().toggle_attribute(attr),
            Some(false) if active => host.document_mut().toggle_attribute(attr),
            _ => {}
        }
    }

    fn exec_command(
        &mut self,
        name: &str,
        raw_args: &[CallArg],
        host: &mut dyn MacroHost,
    ) -> Result<(), MacroError> {
        let lower = name.to_ascii_lowercase();
        let args = self.eval_args(raw_args, host)?;

        match lower.as_str() {
            "application" | "comment" | "macrocommandinserter" | "local" | "global" => {}
            "type" => {
                if let Some(v) = Self::arg(&args, &["text"], 0) {
                    self.delete_active_selection(host);
                    host.document_mut().insert_str(&v.as_string());
                }
            }
            "hardreturn" | "hrt" => {
                self.delete_active_selection(host);
                host.document_mut().insert_token(Token::HardReturn);
            }
            "tab" => {
                self.delete_active_selection(host);
                host.document_mut().insert_token(Token::Tab);
            }
            "hardspace" => {
                self.delete_active_selection(host);
                host.document_mut().insert_token(Token::HardSpace);
            }
            "hardpagebreak" | "hardpage" => {
                self.delete_active_selection(host);
                host.document_mut().insert_token(Token::HardPage);
            }
            "indent" => {
                self.delete_active_selection(host);
                host.document_mut()
                    .insert_token(Token::RawVariable(RawVariableFunction::hard_left_indent()));
            }
            "deletecharprevious" | "backspace" => {
                if host.selection_anchor().is_some_and(|a| a != host.document().cursor()) {
                    self.delete_active_selection(host);
                } else {
                    host.document_mut().delete_backward();
                }
            }
            "deletecharnext" | "delete" => {
                if host.selection_anchor().is_some_and(|a| a != host.document().cursor()) {
                    self.delete_active_selection(host);
                } else {
                    host.document_mut().delete_forward();
                }
            }
            "deleteword" => {
                let doc = host.document();
                let (s, e) = doc.word_bounds_at(doc.cursor());
                if s != e {
                    host.document_mut().delete_range(s, e);
                }
                host.set_selection_anchor(None);
            }
            "deletetoendofline" => {
                let cur = host.document().cursor();
                let (_, e) = host.document().line_token_bounds(cur);
                if cur < e {
                    host.document_mut().delete_range(cur, e);
                }
                host.set_selection_anchor(None);
            }
            "casetoupper" | "casetolower" => {
                let mode = if lower == "casetoupper" {
                    CaseMode::Upper
                } else {
                    CaseMode::Lower
                };
                let (lo, hi) = if let Some(a) = host.selection_anchor() {
                    let cur = host.document().cursor();
                    (a.min(cur), a.max(cur))
                } else {
                    host.document().word_bounds_at(host.document().cursor())
                };
                host.document_mut().convert_case_range(lo, hi, mode);
            }
            "attributeappearancetoggle" => {
                if let Some(a) = Self::arg(&args, &["attrib", "attribute"], 0).and_then(Self::parse_attr_enum) {
                    self.apply_attr(a, None, host);
                }
            }
            "attributeappearanceon" => {
                if let Some(a) = Self::arg(&args, &["attrib", "attribute"], 0).and_then(Self::parse_attr_enum) {
                    self.apply_attr(a, Some(true), host);
                }
            }
            "attributeappearanceoff" => {
                if let Some(a) = Self::arg(&args, &["attrib", "attribute"], 0).and_then(Self::parse_attr_enum) {
                    self.apply_attr(a, Some(false), host);
                }
            }
            "attributerelativesize"
            | "attributeposition"
            | "attributerelativesizetoggle"
            | "attributepositiontoggle" => {
                let is_toggle = lower.ends_with("toggle");
                let is_position = lower.starts_with("attributeposition");
                if let Some(v) = Self::arg(&args, &["size", "position"], 0) {
                    let low = v.as_string().to_ascii_lowercase();
                    if matches!(low.as_str(), "normal" | "normalsize" | "normalposition") {
                        for attr in [
                            Attribute::ExtraLarge,
                            Attribute::VeryLarge,
                            Attribute::Large,
                            Attribute::SmallPrint,
                            Attribute::FinePrint,
                            Attribute::Superscript,
                            Attribute::Subscript,
                        ] {
                            let is_pos_attr =
                                matches!(attr, Attribute::Superscript | Attribute::Subscript);
                            if is_pos_attr == is_position {
                                self.apply_attr(attr, Some(false), host);
                            }
                        }
                    } else if let Some(a) = Self::parse_attr_enum(v) {
                        self.apply_attr(a, if is_toggle { None } else { Some(true) }, host);
                    }
                }
            }
            "bold" | "italic" | "underline" => {
                let attr = match lower.as_str() {
                    "bold" => Attribute::Bold,
                    "italic" => Attribute::Italic,
                    _ => Attribute::Underline,
                };
                let mode = Self::arg(&args, &["state"], 0).map(MacroValue::as_bool);
                self.apply_attr(attr, mode, host);
            }
            "font" => {
                if let Some(fam) = Self::arg(&args, &["name", "fontname", "family"], 0) {
                    let sz = Self::arg(&args, &["size"], 1).map(|v| (v.as_f64() * 50.0).round() as u32);
                    host.document_mut().insert_font_face(&fam.as_string(), sz);
                }
            }
            "fontsize" => {
                if let Some(v) = Self::arg(&args, &["fontsize", "size"], 0) {
                    let val = v.as_f64();
                    // Values > 72 are likely WPU (matching WP 8.1 ?FontSize); else points.
                    let sz_50pt = if val > 72.0 {
                        (val * 3.0).round() as u32
                    } else {
                        (val * 50.0).round() as u32
                    };
                    host.document_mut().insert_font_size(sz_50pt.max(50));
                }
            }
            "textcolor" => {
                let r = Self::arg(&args, &["red", "r"], 0).map(|v| v.as_i64().clamp(0, 255) as u8).unwrap_or(0);
                let g = Self::arg(&args, &["green", "g"], 1).map(|v| v.as_i64().clamp(0, 255) as u8).unwrap_or(0);
                let b = Self::arg(&args, &["blue", "b"], 2).map(|v| v.as_i64().clamp(0, 255) as u8).unwrap_or(0);
                host.document_mut().insert_text_color(r, g, b);
            }
            "justification" => {
                if let Some(v) = Self::arg(&args, &["justification", "mode"], 0) {
                    let j = match v.as_string().to_ascii_lowercase().as_str() {
                        "full" => Justification::Full,
                        "center" | "centre" => Justification::Center,
                        "right" => Justification::Right,
                        "all" => Justification::All,
                        _ => Justification::Left,
                    };
                    host.document_mut().insert_justification(j);
                }
            }
            "linespacing" => {
                if let Some(v) = Self::arg(&args, &["spacing"], 0) {
                    host.document_mut().insert_line_spacing(v.as_f64());
                }
            }
            "hangingindent" => {
                host.document_mut().insert_hanging_indent();
            }
            "indentleftright" | "doubleindent" => {
                host.document_mut()
                    .insert_tab_action(crate::codes::TabAction::DoubleIndent);
            }
            "backtab" => {
                host.document_mut()
                    .insert_tab_action(crate::codes::TabAction::BackTab);
            }
            "center" => {
                host.document_mut()
                    .insert_tab_action(crate::codes::TabAction::CenterOnMargins {
                        dot_leader: false,
                    });
            }
            "flushright" => {
                host.document_mut()
                    .insert_tab_action(crate::codes::TabAction::FlushRight { dot_leader: false });
            }
            "tableft" | "tabcenter" | "tabright" | "tabdecimal" => {
                let dot = Self::arg(&args, &["type"], 0)
                    .map(|v| v.as_string().to_ascii_lowercase().contains("dot"))
                    .unwrap_or(false);
                let act = match lower.as_str() {
                    "tabcenter" => crate::codes::TabAction::CenterTab { dot_leader: dot },
                    "tabright" => crate::codes::TabAction::RightTab { dot_leader: dot },
                    "tabdecimal" => crate::codes::TabAction::DecimalTab { dot_leader: dot },
                    _ => crate::codes::TabAction::LeftTab { dot_leader: dot },
                };
                host.document_mut().insert_tab_action(act);
            }
            "tableftdot" => {
                host.document_mut()
                    .insert_tab_action(crate::codes::TabAction::LeftTab { dot_leader: true });
            }
            "tabcenterdot" => {
                host.document_mut()
                    .insert_tab_action(crate::codes::TabAction::CenterTab { dot_leader: true });
            }
            "tabrightdot" => {
                host.document_mut()
                    .insert_tab_action(crate::codes::TabAction::RightTab { dot_leader: true });
            }
            "tabdecimaldot" => {
                host.document_mut()
                    .insert_tab_action(crate::codes::TabAction::DecimalTab { dot_leader: true });
            }
            "decimalalignmentcharacter" => {
                if let Some(v) = Self::arg(&args, &["character"], 0) {
                    let ch = match v {
                        MacroValue::Int(n) => char::from_u32((*n).clamp(1, 0xFFFF) as u32),
                        _ => v.as_string().chars().next(),
                    }
                    .unwrap_or('.');
                    host.document_mut().insert_decimal_align_char(ch);
                }
            }
            "dotleader" => {
                let ch = Self::arg(&args, &["character"], 0)
                    .and_then(|v| match v {
                        MacroValue::Int(n) => char::from_u32((*n).clamp(1, 0xFFFF) as u32),
                        _ => v.as_string().chars().next(),
                    })
                    .unwrap_or('.');
                let sp = Self::arg(&args, &["spacecount", "spaces"], 1)
                    .map(|v| v.as_i64().clamp(0, 16) as u8)
                    .unwrap_or(1);
                host.document_mut().insert_dot_leader(ch, sp);
            }
            "hyphenation" => {
                let on = Self::arg(&args, &["state"], 0)
                    .map(|v| !matches!(v.as_string().to_ascii_lowercase().as_str(), "off" | "0" | "false"))
                    .unwrap_or(true);
                host.document_mut().insert_hyphenation(on);
            }
            "hyphenationzoneleft" => {
                if let Some(v) = Self::arg(&args, &["hzone", "percent"], 0) {
                    let pct = v.as_i64().clamp(0, 100) as u8;
                    host.document_mut().insert_token(Token::RawVariable(
                        crate::codes::RawVariableFunction::hzone_left_code(pct),
                    ));
                }
            }
            "hyphenationzoneright" => {
                if let Some(v) = Self::arg(&args, &["hzone", "percent"], 0) {
                    let pct = v.as_i64().clamp(0, 100) as u8;
                    host.document_mut().insert_token(Token::RawVariable(
                        crate::codes::RawVariableFunction::hzone_right_code(pct),
                    ));
                }
            }
            "softhyphen" => {
                host.document_mut().insert_soft_hyphen();
            }
            "hardhyphen" => {
                host.document_mut().insert_hard_hyphen();
            }
            "hyphenationsoftreturn" => {
                host.document_mut().insert_hyphenation_soft_return();
            }
            "hyphenationignore" | "cancelhyphenation" => {
                host.document_mut().insert_cancel_hyphenation();
            }
            "widoworphan" => {
                let on = Self::arg(&args, &["state"], 0)
                    .map(|v| !matches!(v.as_string().to_ascii_lowercase().as_str(), "off" | "0" | "false"))
                    .unwrap_or(true);
                host.document_mut().insert_widow_orphan(on);
            }
            "conditionalendofpage" => {
                let lines = Self::arg(&args, &["linestogether", "lines"], 0)
                    .map(|v| v.as_i64().clamp(1, 255) as u8)
                    .unwrap_or(2);
                host.document_mut().insert_cond_eop(lines);
            }
            "blockprotect" => {
                let on = Self::arg(&args, &["state"], 0)
                    .map(|v| !matches!(v.as_string().to_ascii_lowercase().as_str(), "off" | "0" | "false"))
                    .unwrap_or(true);
                host.document_mut().insert_block_protect(on);
            }
            "centercurrentpage" | "centerpage" => {
                let on = Self::arg(&args, &["state"], 0)
                    .map(|v| !matches!(v.as_string().to_ascii_lowercase().as_str(), "off" | "0" | "false"))
                    .unwrap_or(true);
                host.document_mut().insert_center_page(if on {
                    crate::codes::CenterPageMode::CurrentOn
                } else {
                    crate::codes::CenterPageMode::CurrentOff
                });
            }
            "centerpages" => {
                let on = Self::arg(&args, &["state"], 0)
                    .map(|v| !matches!(v.as_string().to_ascii_lowercase().as_str(), "off" | "0" | "false"))
                    .unwrap_or(true);
                host.document_mut().insert_center_page(if on {
                    crate::codes::CenterPageMode::PagesOn
                } else {
                    crate::codes::CenterPageMode::PagesOff
                });
            }
            "advance" => {
                let kind = Self::arg(&args, &["where"], 0)
                    .map(|v| match v.as_string().to_ascii_lowercase().as_str() {
                        "0" | "advanceleft" | "left" => crate::codes::AdvanceKind::Left,
                        "1" | "advanceright" | "right" => crate::codes::AdvanceKind::Right,
                        "2" | "advancefromleftedge" | "fromleftedge" => {
                            crate::codes::AdvanceKind::FromLeftEdge
                        }
                        "3" | "advanceup" | "up" => crate::codes::AdvanceKind::Up,
                        "5" | "advancefromtop" | "advancefromtopedge" | "fromtop" => {
                            crate::codes::AdvanceKind::FromTopEdge
                        }
                        _ => crate::codes::AdvanceKind::Down,
                    })
                    .unwrap_or(crate::codes::AdvanceKind::Down);
                let amt = Self::arg(&args, &["amount"], 1)
                    .map(|v| match v {
                        MacroValue::Int(n) if *n > 10 => *n as i32,
                        _ => Wpu::from_inches(v.as_f64()).0,
                    })
                    .unwrap_or(0);
                host.document_mut().insert_advance(kind, amt);
            }
            "marginleft" | "marginright" | "margintop" | "marginbottom" => {
                if let Some(v) = Self::arg(&args, &["margin", "size"], 0) {
                    let w = match v {
                        MacroValue::Int(n) if *n > 10 => Wpu(*n as i32),
                        _ => Wpu::from_inches(v.as_f64()),
                    };
                    let tok = match lower.as_str() {
                        "marginleft" => Token::MarginLeft(w),
                        "marginright" => Token::MarginRight(w),
                        "margintop" => Token::MarginTop(w),
                        _ => Token::MarginBottom(w),
                    };
                    host.document_mut().insert_token(tok);
                }
            }
            "papersize" => {
                let w = Self::arg(&args, &["width"], 0).map(val_to_wpu).unwrap_or(Wpu(10_200));
                let h = Self::arg(&args, &["height"], 1).map(val_to_wpu).unwrap_or(Wpu(13_200));
                host.document_mut().insert_paper_size(w, h);
            }
            "headera" | "headerb" | "footera" | "footerb" => {
                let kind = match lower.as_str() {
                    "headerb" => HeaderFooterKind::HeaderB,
                    "footera" => HeaderFooterKind::FooterA,
                    "footerb" => HeaderFooterKind::FooterB,
                    _ => HeaderFooterKind::HeaderA,
                };
                let occ = Self::arg(&args, &["occurrence"], 0)
                    .map(|v| match v.as_string().to_ascii_lowercase().as_str() {
                        "odd" => HeaderFooterOccurrence::Odd,
                        "even" => HeaderFooterOccurrence::Even,
                        "discontinue" | "off" => HeaderFooterOccurrence::Discontinue,
                        _ => HeaderFooterOccurrence::Every,
                    })
                    .unwrap_or(HeaderFooterOccurrence::Every);
                if occ == HeaderFooterOccurrence::Discontinue {
                    host.document_mut().discontinue_header_footer(kind);
                } else {
                    let txt = Self::arg(&args, &["text"], 1)
                        .map(MacroValue::as_string)
                        .unwrap_or_default();
                    let toks: Vec<Token> = txt
                        .chars()
                        .map(|c| match c {
                            '\n' => Token::HardReturn,
                            '\t' => Token::Tab,
                            other => Token::Char(other),
                        })
                        .collect();
                    host.document_mut().insert_header_footer(kind, occ, &toks);
                }
            }
            "pagenumberposition" => {
                if let Some(v) = Self::arg(&args, &["position"], 0) {
                    let pos = match v.as_string().to_ascii_lowercase().as_str() {
                        "none" | "nopagenumbers" => PageNumberPosition::None,
                        "topleft" | "top_left" => PageNumberPosition::TopLeft,
                        "topcenter" | "top_center" => PageNumberPosition::TopCenter,
                        "topright" | "top_right" => PageNumberPosition::TopRight,
                        "alternatingtop" | "alternating_top" => PageNumberPosition::AlternatingTop,
                        "bottomleft" | "bottom_left" => PageNumberPosition::BottomLeft,
                        "bottomcenter" | "bottom_center" => PageNumberPosition::BottomCenter,
                        "alternatingbottom" | "alternating_bottom" => {
                            PageNumberPosition::AlternatingBottom
                        }
                        _ => PageNumberPosition::BottomRight,
                    };
                    host.document_mut().insert_page_number_position(pos);
                }
            }
            "pagenumbermethod" => {
                if let Some(v) = Self::arg(&args, &["method"], 0) {
                    let m = match v.as_string().to_ascii_lowercase().as_str() {
                        "loweralpha" | "lower_alpha" => PageNumberMethod::LowerAlpha,
                        "upperalpha" | "upper_alpha" => PageNumberMethod::UpperAlpha,
                        "lowerroman" | "lower_roman" => PageNumberMethod::LowerRoman,
                        "upperroman" | "upper_roman" => PageNumberMethod::UpperRoman,
                        _ => PageNumberMethod::Arabic,
                    };
                    host.document_mut().insert_page_number_method(m);
                }
            }
            "pagenumberset" => {
                if let Some(v) = Self::arg(&args, &["value"], 0) {
                    host.document_mut()
                        .insert_new_page_number(v.as_i64().max(1) as u16);
                }
            }
            "pagenumberformat" => {
                if let Some(v) = Self::arg(&args, &["format"], 0) {
                    host.document_mut().insert_page_number_format(&v.as_string());
                }
            }
            "suppress" => {
                if let Some(v) = Self::arg(&args, &["mask"], 0) {
                    host.document_mut().insert_suppress(v.as_i64().clamp(0, 255) as u8);
                }
            }
            "tablecreate" => {
                let cols = Self::arg(&args, &["columns", "cols"], 0).map(|v| v.as_i64().clamp(1, 32) as usize).unwrap_or(2);
                let rows = Self::arg(&args, &["rows"], 1).map(|v| v.as_i64().clamp(1, 100) as usize).unwrap_or(2);
                let cells = vec![Vec::new(); cols * rows];
                host.document_mut().insert_table(cols, rows, None, &cells, None);
            }
            "columnsdefine" => {
                let n = Self::arg(&args, &["columns", "cols"], 0).map(|v| v.as_i64().clamp(2, 16) as u8).unwrap_or(2);
                let ctype = Self::arg(&args, &["type"], 1)
                    .map(|v| match v.as_string().to_ascii_lowercase().as_str() {
                        "balanced" | "balancednewspaper" => ColumnType::BalancedNewspaper,
                        "parallel" => ColumnType::Parallel,
                        _ => ColumnType::Newspaper,
                    })
                    .unwrap_or(ColumnType::Newspaper);
                let gutter = Self::arg(&args, &["spacing", "gutter"], 2)
                    .map(val_to_wpu)
                    .unwrap_or(Wpu(600));
                host.document_mut()
                    .insert_columns_define(ctype, n, gutter.0, None, 0x0001_0000);
            }
            "columnsoff" => host.document_mut().insert_columns_off(),
            "columnbreak" => host.document_mut().insert_column_break(),
            "heading" => {
                let lvl = Self::arg(&args, &["level"], 0).map(|v| v.as_i64().clamp(1, 5) as u8).unwrap_or(1);
                let (lo, hi) = host.document().line_token_bounds(host.document().cursor());
                let pid = host.document_mut().ensure_builtin_heading_style(lvl);
                host.document_mut().apply_style_to_range(pid, lo, hi);
            }
            "styleon" => {
                if let Some(v) = Self::arg(&args, &["style", "name"], 0) {
                    let sname = v.as_string();
                    if let Some(def) = host.document().styles().into_iter().find(|s| s.name.eq_ignore_ascii_case(&sname)) {
                        let (lo, hi) = host.document().line_token_bounds(host.document().cursor());
                        host.document_mut().apply_style_to_range(def.pid, lo, hi);
                    }
                }
            }
            "posdoctop" => {
                host.set_selection_anchor(None);
                host.document_mut().move_cursor_doc_start();
            }
            "posdocbottom" => {
                host.set_selection_anchor(None);
                host.document_mut().move_cursor_doc_end();
            }
            "poslinebeg" => {
                host.set_selection_anchor(None);
                host.document_mut().move_cursor_line_start();
            }
            "poslineend" => {
                host.set_selection_anchor(None);
                host.document_mut().move_cursor_line_end();
            }
            "poscharprevious" => {
                host.set_selection_anchor(None);
                host.document_mut().move_cursor_left();
            }
            "poscharnext" => {
                host.set_selection_anchor(None);
                host.document_mut().move_cursor_right();
            }
            "poswordprevious" => {
                host.set_selection_anchor(None);
                host.document_mut().move_cursor_word_left();
            }
            "poswordnext" => {
                host.set_selection_anchor(None);
                host.document_mut().move_cursor_word_right();
            }
            "poslineup" => {
                host.set_selection_anchor(None);
                host.document_mut().move_cursor_up();
            }
            "poslinedown" => {
                host.set_selection_anchor(None);
                host.document_mut().move_cursor_down();
            }
            "selecton" => {
                if host.selection_anchor().is_none() {
                    let c = host.document().cursor();
                    host.set_selection_anchor(Some(c));
                }
            }
            "selectoff" => {
                if let Some(a) = host.selection_anchor() {
                    host.set_selection_anchor(None);
                    let c = host.document().cursor();
                    if a != c {
                        self.last_selection = Some((a.min(c), a.max(c)));
                    }
                }
            }
            "selectmode" => {
                let on = Self::arg(&args, &["state"], 0).map(MacroValue::as_bool).unwrap_or(false);
                if on {
                    let c = host.document().cursor();
                    host.set_selection_anchor(Some(c));
                } else if let Some(a) = host.selection_anchor() {
                    host.set_selection_anchor(None);
                    let c = host.document().cursor();
                    if a != c {
                        self.last_selection = Some((a.min(c), a.max(c)));
                    }
                }
            }
            "selectall" => {
                let min = host.document().min_cursor();
                let len = host.document().tokens().len();
                host.set_selection_anchor(Some(min));
                host.document_mut().set_cursor(len);
                self.last_selection = Some((min, len));
            }
            "selectword" => {
                let (s, e) = host.document().word_bounds_at(host.document().cursor());
                host.set_selection_anchor((s != e).then_some(s));
                host.document_mut().set_cursor(e);
            }
            "selectline" => {
                let (s, e) = host.document().line_token_bounds(host.document().cursor());
                host.set_selection_anchor((s != e).then_some(s));
                host.document_mut().set_cursor(e);
            }
            "selectcharprevious" => {
                if host.selection_anchor().is_none() {
                    let c = host.document().cursor();
                    host.set_selection_anchor(Some(c));
                }
                host.document_mut().move_cursor_left();
            }
            "selectcharnext" => {
                if host.selection_anchor().is_none() {
                    let c = host.document().cursor();
                    host.set_selection_anchor(Some(c));
                }
                host.document_mut().move_cursor_right();
            }
            "posselecttop" | "posblocktop" => {
                if let Some(a) = host.selection_anchor() {
                    let lo = a.min(host.document().cursor());
                    host.document_mut().set_cursor(lo);
                }
            }
            "reselectlastselection" => {
                if let Some((lo, hi)) = self.last_selection {
                    let len = host.document().tokens().len();
                    host.set_selection_anchor(Some(lo.min(len)));
                    host.document_mut().set_cursor(hi.min(len));
                }
            }
            "editcut" => {
                if let Some(a) = host.selection_anchor() {
                    host.set_selection_anchor(None);
                    let c = host.document().cursor();
                    let lo = a.min(c);
                    let hi = a.max(c);
                    let text = host.document().plain_text_range(lo, hi);
                    host.clipboard_set(&text);
                    host.document_mut().delete_range(lo, hi);
                }
            }
            "editcopy" => {
                if let Some(a) = host.selection_anchor() {
                    let c = host.document().cursor();
                    let text = host.document().plain_text_range(a, c);
                    host.clipboard_set(&text);
                }
            }
            "editpaste" => {
                let text = host.clipboard_get();
                if !text.is_empty() {
                    self.delete_active_selection(host);
                    host.document_mut().insert_str(&text);
                }
            }
            "searchstring" => {
                if let Some(v) = Self::arg(&args, &["strgtofind", "find", "text"], 0) {
                    self.search_string = v.as_string();
                }
            }
            "replacestring" => {
                if let Some(v) = Self::arg(&args, &["strgtoreplace", "replace", "text"], 0) {
                    self.replace_string = v.as_string();
                }
            }
            "searchnext" | "searchprevious" => {
                let backward = lower == "searchprevious";
                let cur = host.document().cursor();
                let opts = FindOptions {
                    backward,
                    wrap: false,
                    ..FindOptions::default()
                };
                if let Some((lo, hi)) = host.document().find_text(&self.search_string, cur, opts) {
                    host.set_selection_anchor(Some(lo));
                    host.document_mut().set_cursor(hi);
                    self.search_matches += 1;
                } else {
                    host.set_selection_anchor(None);
                }
            }
            "replacecurrent" => {
                if let Some(a) = host.selection_anchor() {
                    host.set_selection_anchor(None);
                    let c = host.document().cursor();
                    host.document_mut()
                        .replace_range_with_text(a, c, &self.replace_string);
                    self.replacements += 1;
                }
            }
            "replaceall" => {
                let opts = FindOptions::default();
                let n = host
                    .document_mut()
                    .replace_all(&self.search_string, &self.replace_string, opts);
                self.replacements += n;
            }
            "findandreplace" => {
                let find = Self::arg(&args, &["find", "strgtofind"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_else(|| self.search_string.clone());
                let replace = Self::arg(&args, &["replace", "strgtoreplace"], 1)
                    .map(MacroValue::as_string)
                    .unwrap_or_else(|| self.replace_string.clone());
                let case_sensitive = Self::arg(&args, &["matchcase", "case_sensitive"], 2)
                    .map(MacroValue::as_bool)
                    .unwrap_or(false);
                let whole_word = Self::arg(&args, &["wholeword", "whole_word"], 3)
                    .map(MacroValue::as_bool)
                    .unwrap_or(false);
                self.search_string = find.clone();
                self.replace_string = replace.clone();
                let n = host.document_mut().replace_all(
                    &find,
                    &replace,
                    FindOptions {
                        case_sensitive,
                        whole_word,
                        backward: false,
                        wrap: false,
                    },
                );
                self.replacements += n;
            }
            "revealcodes" => {
                let on = Self::arg(&args, &["state"], 0)
                    .map(MacroValue::as_bool)
                    .unwrap_or(!host.show_reveal_codes());
                host.set_show_reveal_codes(on);
            }
            "messagebox" | "prompt" => {
                let msg = Self::arg(&args, &["message", "text"], 1)
                    .or_else(|| Self::arg(&args, &["title"], 0))
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                if !msg.is_empty() {
                    host.log_message(&msg);
                    self.messages.push(msg);
                }
            }
            "beep" => host.on_beep(),
            _ => {
                // Unknown UI-specific commands are safely ignored for forward compatibility
                // with real WP 8.1 macros (e.g. XDialog*/ButtonBar*).
            }
        }
        Ok(())
    }
}

fn val_to_wpu(v: &MacroValue) -> Wpu {
    match v {
        MacroValue::Int(n) if *n > 100 => Wpu(*n as i32),
        _ => Wpu::from_inches(v.as_f64()),
    }
}

fn collect_labels(stmts: &[Stmt], out: &mut BTreeMap<String, Vec<Stmt>>) {
    for (i, stmt) in stmts.iter().enumerate() {
        if let Stmt::Label(name) = stmt {
            out.entry(name.to_ascii_lowercase())
                .or_insert_with(|| stmts[i + 1..].to_vec());
        }
        match stmt {
            Stmt::If {
                branches,
                else_body,
            } => {
                for (_, b) in branches {
                    collect_labels(b, out);
                }
                collect_labels(else_body, out);
            }
            Stmt::While { body, .. }
            | Stmt::Repeat { body, .. }
            | Stmt::ForNext { body, .. } => collect_labels(body, out),
            Stmt::Switch {
                cases,
                default_body,
                ..
            } => {
                for (_, b) in cases {
                    collect_labels(b, out);
                }
                collect_labels(default_body, out);
            }
            _ => {}
        }
    }
}

/// Execute PerfectScript source against a `MacroHost` with deterministic step limits.
pub fn execute_macro(
    source: &str,
    host: &mut dyn MacroHost,
    max_steps: usize,
) -> Result<MacroRunResult, MacroError> {
    let program = parse_macro(source)?;
    let mut interp = Interpreter::new(&program, max_steps.max(1));
    let quit_early = interp.run_root(&program.statements, host)?;
    Ok(MacroRunResult {
        steps_executed: interp.steps,
        commands_executed: interp.commands_executed,
        messages: interp.messages,
        search_matches: interp.search_matches,
        replacements: interp.replacements,
        quit_early,
    })
}

/// High-level editor action captured by `MacroRecorder`.
#[derive(Debug, Clone, PartialEq)]
pub enum RecordedAction {
    Type(String),
    HardReturn,
    Tab,
    HardSpace,
    HardPageBreak,
    ToggleAttr(Attribute),
    Justification(Justification),
    LineSpacing(f64),
    Margin { side: char, inches: f64 },
    FontFace { family: String, size_pt: Option<f64> },
    FontSize(f64),
    TextColor { r: u8, g: u8, b: u8 },
    RevealCodes(bool),
    DeleteBackward,
    DeleteForward,
    CursorMove(&'static str),
}

/// Records editing actions into live-WP-8.1-compatible PerfectScript source / `.wcm` bytes.
#[derive(Debug, Clone, Default)]
pub struct MacroRecorder {
    recording: bool,
    paused: bool,
    actions: Vec<RecordedAction>,
}

impl MacroRecorder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_recording(&self) -> bool {
        self.recording
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn start(&mut self) {
        self.actions.clear();
        self.recording = true;
        self.paused = false;
    }

    pub fn pause(&mut self) {
        if self.recording {
            self.paused = true;
        }
    }

    pub fn resume(&mut self) {
        if self.recording {
            self.paused = false;
        }
    }

    pub fn toggle_pause(&mut self) {
        if self.recording {
            self.paused = !self.paused;
        }
    }

    pub fn stop(&mut self) -> String {
        self.recording = false;
        self.paused = false;
        self.to_source()
    }

    pub fn record(&mut self, action: RecordedAction) {
        if !self.recording || self.paused {
            return;
        }
        if let RecordedAction::Type(text) = action {
            if text.is_empty() {
                return;
            }
            if let Some(RecordedAction::Type(prev)) = self.actions.last_mut() {
                prev.push_str(&text);
                return;
            }
            self.actions.push(RecordedAction::Type(text));
        } else {
            self.actions.push(action);
        }
    }

    /// Format recorded actions as verbatim WP 8.1 PerfectScript (`LF`-only).
    pub fn to_source(&self) -> String {
        let mut out = String::from("Application (A1; \"WordPerfect\"; Default; \"US\")\n");
        for act in &self.actions {
            match act {
                RecordedAction::Type(t) => {
                    let esc = t.replace('"', "\"\"").replace('\n', "");
                    out.push_str(&format!("Type ({{Text: \"{esc}\"}})\n"));
                }
                RecordedAction::HardReturn => out.push_str("HardReturn ()\n"),
                RecordedAction::Tab => out.push_str("Tab ()\n"),
                RecordedAction::HardSpace => out.push_str("HardSpace ()\n"),
                RecordedAction::HardPageBreak => out.push_str("HardPageBreak ()\n"),
                RecordedAction::ToggleAttr(attr) => {
                    let line = match attr {
                        Attribute::Bold => "AttributeAppearanceToggle ({Attrib: Bold!})\n",
                        Attribute::Italic => "AttributeAppearanceToggle ({Attrib: Italics!})\n",
                        Attribute::Underline => "AttributeAppearanceToggle ({Attrib: Underline!})\n",
                        Attribute::DoubleUnderline => {
                            "AttributeAppearanceToggle ({Attrib: DoubleUnderline!})\n"
                        }
                        Attribute::Strikeout => "AttributeAppearanceToggle ({Attrib: Strikeout!})\n",
                        Attribute::Redline => "AttributeAppearanceToggle ({Attrib: Redline!})\n",
                        Attribute::SmallCaps => "AttributeAppearanceToggle ({Attrib: SmallCaps!})\n",
                        Attribute::Outline => "AttributeAppearanceToggle ({Attrib: Outline!})\n",
                        Attribute::Shadow => "AttributeAppearanceToggle ({Attrib: Shadow!})\n",
                        Attribute::Blink => "AttributeAppearanceToggle ({Attrib: Blink!})\n",
                        Attribute::ReverseVideo => {
                            "AttributeAppearanceToggle ({Attrib: ReverseVideo!})\n"
                        }
                        Attribute::ExtraLarge => "AttributeRelativeSizeToggle (Size: ExtraLarge!)\n",
                        Attribute::VeryLarge => "AttributeRelativeSizeToggle (Size: VeryLarge!)\n",
                        Attribute::Large => "AttributeRelativeSizeToggle (Size: Large!)\n",
                        Attribute::SmallPrint => "AttributeRelativeSizeToggle (Size: Small!)\n",
                        Attribute::FinePrint => "AttributeRelativeSizeToggle (Size: Fine!)\n",
                        Attribute::Superscript => {
                            "AttributePositionToggle (Position: Superscript!)\n"
                        }
                        Attribute::Subscript => "AttributePositionToggle (Position: Subscript!)\n",
                    };
                    out.push_str(line);
                }
                RecordedAction::Justification(j) => {
                    let name = match j {
                        Justification::Left => "Left!",
                        Justification::Full => "Full!",
                        Justification::Center => "Center!",
                        Justification::Right => "Right!",
                        Justification::All => "All!",
                    };
                    out.push_str(&format!("Justification (Justification: {name})\n"));
                }
                RecordedAction::LineSpacing(sp) => {
                    out.push_str(&format!("LineSpacing (Spacing: {sp:.2})\n"));
                }
                RecordedAction::Margin { side, inches } => {
                    let cmd = match side {
                        'r' | 'R' => "MarginRight",
                        't' | 'T' => "MarginTop",
                        'b' | 'B' => "MarginBottom",
                        _ => "MarginLeft",
                    };
                    out.push_str(&format!("{cmd} (Margin: {inches:.2}\")\n"));
                }
                RecordedAction::FontFace { family, size_pt } => {
                    let esc = family.replace('"', "\"\"");
                    if let Some(sz) = size_pt {
                        out.push_str(&format!("Font (Name: \"{esc}\"; Size: {sz:.1})\n"));
                    } else {
                        out.push_str(&format!("Font (Name: \"{esc}\")\n"));
                    }
                }
                RecordedAction::FontSize(sz) => {
                    out.push_str(&format!("FontSize (FontSize: {sz:.1})\n"));
                }
                RecordedAction::TextColor { r, g, b } => {
                    out.push_str(&format!("TextColor (Red: {r}; Green: {g}; Blue: {b})\n"));
                }
                RecordedAction::RevealCodes(on) => {
                    let state = if *on { "On!" } else { "Off!" };
                    out.push_str(&format!("RevealCodes (State: {state})\n"));
                }
                RecordedAction::DeleteBackward => out.push_str("DeleteCharPrevious ()\n"),
                RecordedAction::DeleteForward => out.push_str("DeleteCharNext ()\n"),
                RecordedAction::CursorMove(cmd) => {
                    out.push_str(&format!("{cmd} ()\n"));
                }
            }
        }
        out
    }

    /// Encode recorded actions directly into an uncompiled WP 8.1-compatible `.wcm` binary.
    pub fn to_wcm_bytes(&self) -> Vec<u8> {
        encode_wcm_bytes(&self.to_source())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_probe_syntax_and_wcm_roundtrip() {
        let src = "\
Application (A1; \"WordPerfect\"; Default; \"US\")
Type ({Text: \"Hello Macro\"})
AttributeAppearanceToggle ({Attrib: Bold!})
Type ({Text: \"Bold\"})
AttributeAppearanceToggle ({Attrib: Bold!})
HardReturn ()
Justification (Justification: Center!)
Type ({Text: \"Centered\"})
Tab ()
HardPageBreak ()
Type ({Text: \"Page 2\"})
";
        let bytes = encode_wcm_bytes(src);
        let decoded = decode_wcm_source(&bytes).expect("decode wcm");
        assert_eq!(decoded, src);
        // Ensure zero compiled bytecode packets were injected.
        let doc = Document::from_wpd_bytes(&bytes).unwrap();
        assert!(doc
            .wpd_prefix()
            .unwrap()
            .packets
            .iter()
            .all(|p| !matches!(p.packet_type, 0x0A | 0x13 | 0x15)));

        let mut target = Document::new();
        let mut host = HeadlessMacroHost::new(&mut target);
        let res = execute_macro(&decoded, &mut host, DEFAULT_MAX_MACRO_STEPS).expect("exec");
        assert_eq!(res.commands_executed, 11);
        assert_eq!(
            target.plain_text(),
            "Hello MacroBold\nCentered\t\nPage 2"
        );
        assert!(target.reveal_codes_string().contains("[Bold On]Bold[Bold Off]"));
        assert!(target.reveal_codes_string().contains("[Just:Center]"));
    }

    #[test]
    fn control_flow_expressions_labels_errors_and_step_limit() {
        let src = "\
// Variables, arithmetic, modulo, strings, loops, calls, OnError
Sum := 0
ForNext (i; 1; 5)
    If ((i % 2) = 0)
        Sum := Sum + i
    Else
        Sum := Sum + 0
    EndIf
EndFor
Call (AppendSum@)
j := 0
While (j < 2)
    Type (\"!\")
    j := j + 1
EndWhile
k := 0
Repeat
    k := k + 1
Until (k >= 2)
Type (\"k=\" + StrNum(k))
Quit ()
Type (\"NEVER\")
Label (AppendSum@)
Type (\"Sum=\" + NumStr(Sum))
Return ()
";
        let mut doc = Document::new();
        let mut host = HeadlessMacroHost::new(&mut doc);
        let res = execute_macro(src, &mut host, DEFAULT_MAX_MACRO_STEPS).expect("run");
        assert!(res.quit_early);
        assert_eq!(doc.plain_text(), "Sum=6!!k=2");

        // OnError catches runtime division by zero and jumps to handler label.
        let err_src = "\
OnError (Catch@)
X := 1 / 0
Type (\"BAD\")
Quit ()
Label (Catch@)
Type (\"CAUGHT\")
";
        let mut edoc = Document::new();
        let mut ehost = HeadlessMacroHost::new(&mut edoc);
        execute_macro(err_src, &mut ehost, DEFAULT_MAX_MACRO_STEPS).expect("caught");
        assert_eq!(edoc.plain_text(), "CAUGHT");

        // Step-limit guard stops infinite loops cleanly.
        let loop_src = "While (True)\nEndWhile\n";
        let mut ldoc = Document::new();
        let mut lhost = HeadlessMacroHost::new(&mut ldoc);
        let err = execute_macro(loop_src, &mut lhost, 50).unwrap_err();
        assert!(matches!(err, MacroError::StepLimitExceeded(50)));
    }

    #[test]
    fn transpose_capital_patterns_and_recorder_replay_match() {
        // Transpose pattern modeled on shipped transpos.wcm.
        let transpose = "\
If (?LeftCode = 0 Or ?LeftCode = 132)
    SelectCharPrevious ()
    Character := ?SelectedText
    DeleteCharPrevious ()
    PosCharPrevious ()
    Type (Character)
    PosCharNext ()
EndIf
";
        let mut tdoc = Document::new();
        tdoc.insert_str("ab");
        let mut thost = HeadlessMacroHost::new(&mut tdoc);
        execute_macro(transpose, &mut thost, DEFAULT_MAX_MACRO_STEPS).expect("transpose");
        assert_eq!(tdoc.plain_text(), "ba");

        // Capitalize first letter pattern modeled on shipped capital.wcm.
        let cap = "\
PosDocTop ()
RC := ToUpper(?RightChar)
While (((RC < \"A\") Or (RC > \"Z\")) And (?RightCode <> 0))
    PosCharNext ()
    RC := ToUpper(?RightChar)
EndWhile
If (?RightCode <> 0)
    SelectCharNext ()
    CaseToUpper ()
    SelectOff ()
EndIf
";
        let mut cdoc = Document::new();
        cdoc.insert_str("  hello");
        let mut chost = HeadlessMacroHost::new(&mut cdoc);
        execute_macro(cap, &mut chost, DEFAULT_MAX_MACRO_STEPS).expect("cap");
        assert_eq!(cdoc.plain_text(), "  Hello");

        // MacroRecorder coalesces typing, respects pause/resume, and replays identically.
        let mut rec = MacroRecorder::new();
        rec.start();
        rec.record(RecordedAction::Type("Hi ".to_string()));
        rec.record(RecordedAction::Type("there".to_string()));
        rec.pause();
        rec.record(RecordedAction::Type("SKIP".to_string()));
        rec.resume();
        rec.record(RecordedAction::ToggleAttr(Attribute::Italic));
        rec.record(RecordedAction::Type("!".to_string()));
        rec.record(RecordedAction::ToggleAttr(Attribute::Italic));
        rec.record(RecordedAction::HardReturn);
        rec.record(RecordedAction::Justification(Justification::Right));
        rec.record(RecordedAction::Type("End".to_string()));
        let wcm = rec.to_wcm_bytes();
        let src = rec.stop();
        assert!(!src.contains("SKIP"));
        assert!(src.contains("Type ({Text: \"Hi there\"})"));
        assert!(src.contains("AttributeAppearanceToggle ({Attrib: Italics!})"));

        let decoded = decode_wcm_source(&wcm).unwrap();
        let mut rdoc = Document::new();
        let mut rhost = HeadlessMacroHost::new(&mut rdoc);
        execute_macro(&decoded, &mut rhost, DEFAULT_MAX_MACRO_STEPS).expect("replay");
        assert_eq!(rdoc.plain_text(), "Hi there!\nEnd");
        assert!(rdoc.reveal_codes_string().contains("[Italic On]![Italic Off]"));
        assert!(rdoc.reveal_codes_string().contains("[Just:Right]"));

        // Verify SelectOff, EditCut/EditPaste, and ReplaceCurrent clear ?BlockActive on the host.
        let sel_src = "\
Type (\"foo bar baz\")
PosDocTop ()
SelectWord ()
If (?BlockActive <> 1)
    Type (\"ERR1\")
EndIf
SelectOff ()
If (?BlockActive <> 0)
    Type (\"ERR2\")
EndIf
SelectWord ()
EditCut ()
If (?BlockActive <> 0)
    Type (\"ERR3\")
EndIf
PosDocEnd := 1
PosDocBottom ()
Type (\" \")
EditPaste ()
PosDocTop ()
SearchString (\"bar\")
ReplaceString (\"qux\")
SearchNext ()
ReplaceCurrent ()
If (?BlockActive <> 0)
    Type (\"ERR4\")
EndIf
";
        let mut sdoc = Document::new();
        let mut shost = HeadlessMacroHost::new(&mut sdoc);
        execute_macro(sel_src, &mut shost, DEFAULT_MAX_MACRO_STEPS).expect("sel clear");
        assert_eq!(shost.selection_anchor(), None);
        assert_eq!(sdoc.plain_text(), " qux baz foo");
    }
}
