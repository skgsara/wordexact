//! Clean-room WordPerfect 8.1 PerfectScript macro engine, `.wcm` codec, and recorder.
//!
//! Empirically verified against live WP 8.1 (`xwp`): `.wcm` files are standard WP 6/7/8 `.wpd`
//! containers (`file_type = 10`, `2.1`, `index_area_ptr = 0x0200`) carrying PerfectScript source
//! in the document area. Writing uncompiled `.wcm` files (no `0x0A`/`0x13`/`0x15` packets) allows
//! live `xwp -macro` to auto-compile and execute them in place with zero proprietary bytecode.

use crate::macro_layout::{LineMove, MacroLayout};
use crate::macro_measure::{calculate, MeasureUnit, Sum};
use crate::atomic_file::{atomic_write, backup_original};
use crate::chart::{ChartSeries, ChartSpec, ChartType};
use crate::codes::{
    InlineNumberKind, PartNumber, PartNumberOp,
    Attribute, BorderEdgeStyle, BorderLineStyle, ColumnType, CrossRefKind, DefToa, DefToc,
    GraphicsBoxDef, HeaderFooterKind, HeaderFooterOccurrence, HyperlinkDef, NoteKind,
    PageNumberMethod, PageNumberPosition, RawVariableFunction, TabAlign, TabSetDef, TabStop,
    TocPageFormat, Token, WatermarkKind,
};
use crate::compare::{compare_documents, remove_compare_markings, CompareOptions, RemoveMarkingsMode};
use crate::convert::{detect_format, export_document, import_document, DocumentFormat};
use crate::document::{CaseMode, Document, FindOptions};
use crate::find_format::{ReplaceFrom, TextFormat};
use crate::generate::{condense_master_document_with, CondenseOptions, expand_master_document};
use crate::layout::{layout_document_pages, FallbackMetrics, Justification, LayoutOptions};
use crate::dates::{date_format_from_text, DateTime};
use crate::merge_codes::{
    cmd as merge_cmd, merge_command, merge_command_by_name, merge_command_name,
    merge_params_from_text, MergeDisplay,
};
use crate::merge_engine::FolderMergeHost;
use crate::merge::{
    build_envelope_document, build_labels_document, execute_mail_merge, execute_mail_merge_with_host,
    sort_document,
    EnvelopeSize, EnvelopeSpec, LabelPreset, MergeDataSource, MergeOptions, SortKey, SortKeyType,
    SortOptions, SortOrder, SortRecordType,
};
use crate::outline::{CounterAction, OutlinePreset};
use crate::prefs::Preferences;
use crate::print::PrintJobOptions;
use crate::proofing::{QuickCorrectEngine, SpellDictionary, Thesaurus};
use crate::table_formula::CellNumberFormat;
use crate::units::Wpu;
use crate::wpd::{CounterPacketDef, WpdError, WPD_MAGIC};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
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
        crate::find_codes::source_text(&Document::from_wpd_bytes(bytes)?)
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
    if crate::find_codes::has_codes(&normalized) {
        doc.insert_tokens(&crate::find_codes::source_tokens(&normalized));
    } else {
        doc.insert_str(&normalized);
    }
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
    /// A number with its unit, see [`crate::macro_measure`].
    Measure(f64, MeasureUnit),
}

/// A text and a number in one calculation (live WP 8.1): a text that is a number counts as one, `+` joins any
/// other to the number, and the other signs end the macro, as they do with two texts.
fn numbers_in_texts(op: BinOp, l: MacroValue, r: MacroValue) -> Result<(MacroValue, MacroValue), MacroError> {
    let number = |v: &MacroValue| matches!(v, MacroValue::Int(_) | MacroValue::Float(_) | MacroValue::Measure(..));
    let convert = |text: &str, other: &MacroValue| {
        let value = crate::macro_measure::number_in_text(text)?;
        Some(match value {
            (v, Some(unit)) if matches!(other, MacroValue::Measure(..)) => MacroValue::Measure(v, unit),
            (v, _) if v.fract() == 0.0 && v.abs() < 1e9 => MacroValue::Int(v as i64),
            (v, _) => MacroValue::Float(v),
        })
    };
    Ok(match (l, r) {
        (MacroValue::Str(a), r) if number(&r) => match convert(&a, &r) {
            Some(l) => (l, r),
            None if op == BinOp::Add => (MacroValue::Str(a), r),
            None => return Err(no_number(&a)),
        },
        (l, MacroValue::Str(b)) if number(&l) => match convert(&b, &l) {
            Some(r) => (l, r),
            None if op == BinOp::Add => (l, MacroValue::Str(b)),
            None => return Err(no_number(&b)),
        },
        (MacroValue::Str(a), MacroValue::Str(_)) if op != BinOp::Add => return Err(no_number(&a)),
        both => both,
    })
}

fn no_number(text: &str) -> MacroError {
    MacroError::RuntimeError(format!("\"{text}\" is not a number"))
}

impl MacroValue {
    pub fn as_bool(&self) -> bool {
        match self {
            MacroValue::Bool(b) => *b,
            MacroValue::Int(n) => *n != 0,
            MacroValue::Float(f) | MacroValue::Measure(f, _) => *f != 0.0,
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
            MacroValue::Measure(f, unit) => unit.to_wpu(*f).round() as i64,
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
            MacroValue::Measure(f, unit) => unit.to_wpu(*f),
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
            MacroValue::Float(f) => crate::macro_measure::number_text(*f),
            MacroValue::Measure(f, unit) => crate::macro_measure::measure_text(*f, *unit),
            MacroValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
            MacroValue::Str(s) => s.clone(),
            MacroValue::Enum(e) => e.clone(),
            MacroValue::Label(l) => l.clone(),
            MacroValue::Empty => String::new(),
        }
    }

    /// The number as it stands, without regard to its unit.
    pub(crate) fn as_number(&self) -> f64 {
        match self {
            MacroValue::Measure(f, _) => *f,
            v => v.as_f64(),
        }
    }

    fn is_numeric(&self) -> bool {
        matches!(self, MacroValue::Int(_) | MacroValue::Float(_) | MacroValue::Bool(_) | MacroValue::Measure(..))
    }

    /// Commands take a measurement in WP units.
    fn in_wpu(self) -> Self {
        match self {
            MacroValue::Measure(..) => MacroValue::Int(self.as_i64()),
            v => v,
        }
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
    /// `a DIV b`: the whole number of times `b` goes into `a`.
    IntDiv,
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
    /// `{a; b; c}`: the values `ForEach` goes through.
    List(Vec<Expr>),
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
    /// Where to go when a search finds nothing. `true`: call the label and come back.
    OnNotFound(Option<String>, bool),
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
    /// `Case` and `Case Call`: go to, or call, the label of the first value equal to `test`.
    CaseOf {
        test: Expr,
        cases: Vec<(Expr, String)>,
        default: Option<String>,
        call: bool,
    },
    /// `ForEach (var; {a; b; c})` .. `EndFor`: the body once for each value.
    ForEach {
        var: String,
        items: Vec<Expr>,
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
    Measure(f64, MeasureUnit),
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
                kind: TokKind::Str(if crate::find_codes::has_codes(&s) { crate::find_codes::without_names(&s) } else { s }),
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
                TokKind::Measure(v, MeasureUnit::from_letter(u).unwrap_or(MeasureUnit::WpUnits))
            } else if is_float {
                TokKind::Float(num_str.parse::<f64>().map_err(|_| MacroError::SyntaxError {
                    line,
                    message: format!("invalid float literal '{num_str}'"),
                })?)
            } else {
                // WP has whole numbers of 32 bits; a larger one in the source is the largest of them.
                TokKind::Int(num_str.parse::<i64>().map_or(i64::from(i32::MAX), |n| n.min(i32::MAX.into())))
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
            // A label may hold a question mark (`EveryThingOK?@` in WP's own calfill.wcm).
            let in_name = |i: usize| {
                let c = chars[i];
                c.is_alphanumeric()
                    || c == '_'
                    || c == '.'
                    || (c == '?' && chars.get(i + 1).is_some_and(|n| n.is_alphanumeric() || *n == '_' || *n == '@'))
            };
            while i < chars.len() && in_name(i) {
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
            "foreach" => return self.parse_for_each(),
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
            // WP's word is `Next`: go on with the following turn of the loop.
            "next" | "continue" if !matches!(self.peek_at(1), TokKind::Assign) => {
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
            "onerror" | "oncancel" | "onnotfound" => {
                self.bump();
                // `OnNotFound Call (Label@)`.
                let calls = matches!(&self.peek().kind, TokKind::Ident(w) if w.eq_ignore_ascii_case("call"));
                if calls {
                    self.bump();
                }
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
                return if lower == "onnotfound" {
                    Ok(Stmt::OnNotFound(target, calls))
                } else if lower == "onerror" {
                    Ok(Stmt::OnError(target))
                } else {
                    Ok(Stmt::OnCancel(target))
                };
            }
            "declare" if !matches!(self.peek_at(1), TokKind::LParen) => {
                // `Declare Month[1,3]`: the name, and sizes that an array here does not need.
                self.bump();
                let mut decl_name = String::new();
                while !matches!(self.peek().kind, TokKind::Newline | TokKind::Eof) {
                    if let (true, TokKind::Ident(n)) = (decl_name.is_empty(), &self.peek().kind) {
                        decl_name = n.clone();
                    }
                    self.bump();
                }
                return Ok(Stmt::Declare { name: decl_name });
            }
            "case" => return self.parse_case(),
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

    /// `Case (test; {value; Label@; ...}; Default@)` goes to the label of the first value equal
    /// to `test`; `Case Call (...)` calls it and comes back.
    fn parse_case(&mut self) -> Result<Stmt, MacroError> {
        let kw = self.bump();
        let call = self.eat_ident_ci("call");
        self.expect(&TokKind::LParen, "'('")?;
        let mut args = self.parse_arg_list_inner()?.into_iter().map(|a| a.expr);
        self.expect(&TokKind::RParen, "')'")?;
        let (Some(test), Some(list)) = (args.next(), args.next()) else {
            return Err(MacroError::SyntaxError {
                line: kw.line,
                message: "Case requires (test; {value; label; ...})".to_string(),
            });
        };
        let label = |e: &Expr| match e {
            Expr::Literal(MacroValue::Label(l)) | Expr::Var(l) => Some(l.clone()),
            _ => None,
        };
        let items = match list {
            Expr::List(items) => items,
            other => vec![other],
        };
        let mut cases = Vec::new();
        for pair in items.chunks(2) {
            let [value, target] = pair else { break };
            let Some(target) = label(target) else {
                return Err(MacroError::SyntaxError {
                    line: kw.line,
                    message: "Case: a label must follow each value".to_string(),
                });
            };
            cases.push((value.clone(), target));
        }
        let default = args.next().as_ref().and_then(label);
        Ok(Stmt::CaseOf { test, cases, default, call })
    }

    fn parse_for_each(&mut self) -> Result<Stmt, MacroError> {
        let kw = self.bump();
        self.expect(&TokKind::LParen, "'('")?;
        let args = self.parse_arg_list_inner()?;
        self.expect(&TokKind::RParen, "')'")?;
        let mut args = args.into_iter().map(|a| a.expr);
        let Some(Expr::Var(var)) = args.next() else {
            return Err(MacroError::SyntaxError {
                line: kw.line,
                message: "ForEach first argument must be a variable name".to_string(),
            });
        };
        let mut items = Vec::new();
        for arg in args {
            match arg {
                Expr::List(list) => items.extend(list),
                other => items.push(other),
            }
        }
        let body = self.parse_block(&["endfor"])?;
        if !self.eat_ident_ci("endfor") {
            return Err(MacroError::SyntaxError {
                line: self.peek().line,
                message: "expected EndFor".to_string(),
            });
        }
        Ok(Stmt::ForEach { var, items, body })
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
            // A parameter may be left out: `FileSave(; ; Prompt!)`.
            if matches!(self.peek().kind, TokKind::Semi | TokKind::Comma) {
                self.bump();
                args.push(CallArg { name: None, expr: Expr::Literal(MacroValue::Empty) });
                continue;
            }
            // WP 8.1 recorded macros wrap named parameters in `{Text: "..."}`.
            let braced = if matches!(self.peek().kind, TokKind::LBrace) {
                self.bump();
                self.skip_newlines();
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
            let mut expr = self.parse_expr()?;
            if braced {
                // More values behind the first make a list; it may run over several lines.
                self.skip_newlines();
                if matches!(self.peek().kind, TokKind::Semi | TokKind::Comma) {
                    let mut items = vec![expr];
                    while matches!(self.peek().kind, TokKind::Semi | TokKind::Comma) {
                        self.bump();
                        self.skip_newlines();
                        if matches!(self.peek().kind, TokKind::RBrace) {
                            break;
                        }
                        // `{Spacing: 1.0; SpacingDef: Fixed!}`: values with their names.
                        if matches!((&self.peek().kind, self.peek_at(1)), (TokKind::Ident(_), TokKind::Colon)) {
                            self.bump();
                            self.bump();
                        }
                        items.push(self.parse_expr()?);
                        self.skip_newlines();
                    }
                    expr = Expr::List(items);
                }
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
                _ if self.is_ident_ci("div") => BinOp::IntDiv,
                _ if self.is_ident_ci("mod") && !matches!(self.peek_at(1), TokKind::LParen) => BinOp::Mod,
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
            TokKind::Measure(v, unit) => Ok(Expr::Literal(MacroValue::Measure(v, unit))),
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
    /// The current document as it is laid out, for commands that depend on its lines. `None` if
    /// this host has no fonts; a paragraph then counts as one line.
    fn laid_out(&self) -> Option<std::sync::Arc<crate::layout::DocumentLayout>> {
        None
    }
    /// The current document as it is printed; `None` if this host has no fonts.
    fn laid_out_for_print(&self) -> Option<crate::layout::DocumentLayout> {
        None
    }
    fn log_message(&mut self, _msg: &str) {}
    /// The number of the current document for `SwitchDoc`.
    fn document_number(&self) -> i64 {
        1
    }
    /// Whether the document differs from its file, or from an empty one.
    fn document_changed(&self) -> bool {
        self.document().tokens().len() > self.document().min_cursor()
    }
    fn on_beep(&mut self) {}
    fn spell_dictionary_mut(&mut self) -> Option<&mut SpellDictionary> {
        None
    }
    fn quick_correct_mut(&mut self) -> Option<&mut QuickCorrectEngine> {
        None
    }
    fn thesaurus(&self) -> Option<&Thesaurus> {
        None
    }
    fn show_spell_as_you_go(&self) -> bool {
        false
    }
    fn set_spell_as_you_go(&mut self, _on: bool) {}
    fn fixed_date(&self) -> Option<&str> {
        None
    }
    fn set_document(&mut self, doc: Document) {
        *self.document_mut() = doc;
    }
    /// The current document now is exactly the file at `path` (opened or saved), or a new
    /// document when `None`.
    fn set_doc_path(&mut self, _path: Option<String>) {}
    /// Password of that file, reported just before `set_doc_path`.
    fn set_doc_password(&mut self, _password: Option<String>) {}
    /// Password the file at `doc_path` is protected with.
    fn doc_password(&self) -> Option<&str> {
        None
    }
    /// Whether the file at `path` is open in another window or program, so that the current
    /// document may not be saved over it.
    fn file_in_use(&self, _path: &str) -> bool {
        false
    }
    /// Write the saved form of the current document; `set_doc_path` follows if that went well.
    fn write_document(&mut self, path: &str, bytes: &[u8]) -> std::io::Result<()> {
        atomic_write(path, bytes)
    }
    /// A document was saved, but not everything went as asked.
    fn on_save_warning(&mut self, msg: &str) {
        self.log_message(msg);
    }
    /// `FileNew` or `FileOpen` is about to give the host another document with `set_document`;
    /// the current one stays open behind it, as in WP. A host that keeps the documents it is
    /// handed in `set_document` (a window with several documents) has nothing to do here.
    fn put_document_aside(&mut self) {}
    /// `Close`: drop the current document and go back to the one used before it. `Some(false)`
    /// if there is no other document, `None` if this host cannot close documents.
    fn close_document(&mut self) -> Option<bool> {
        None
    }
    /// `XDialogDisplay`: show a dialog the macro has made and fill in what the person chose. Returns
    /// the name of the button. `None` if nobody can answer; it then counts as cancelled.
    fn show_dialog(&mut self, _dialog: &mut crate::macro_dialogs::MacroDialog) -> Option<String> {
        None
    }
    /// `GetString`: text from the person.
    fn get_string(&mut self, _prompt: &str, _title: &str) -> Option<String> {
        None
    }
    /// Show the document in another view or size. A host without a window has none.
    fn show_view(&mut self, _view: MacroView) {}
    /// Print the document, or `other`, for a macro that asks for it. `Ok(false)` if this host does not print: the
    /// command then makes a trial run.
    fn print(&mut self, _other: Option<&Document>, _options: &PrintJobOptions) -> Result<bool, String> {
        Ok(false)
    }
    /// One of the commands that open a dialog of the program, such as `fontdlg`. `false` if it
    /// cannot be opened.
    fn open_dialog(&mut self, _name: &str) -> bool {
        false
    }
    /// `SwitchDoc`: make the document with this number the current one, as WP counts its
    /// windows. `Some(false)` if there is none, `None` if this host cannot switch.
    fn switch_document(&mut self, _number: i64) -> Option<bool> {
        None
    }
}

/// A document a macro has open but is not working on.
struct OtherDocument {
    number: usize,
    doc: Document,
    path: Option<String>,
    password: Option<String>,
}

/// Self-contained headless `MacroHost` wrapping a `&mut Document`.
/// See [`MacroHost::print`].
pub type MacroPrinter<'a> = dyn FnMut(&Document, &PrintJobOptions) -> Result<bool, String> + 'a;

pub struct HeadlessMacroHost<'a> {
    pub doc: &'a mut Document,
    pub selection_anchor: Option<usize>,
    pub show_reveal_codes: bool,
    pub prefs: Preferences,
    pub doc_path: Option<String>,
    pub doc_password: Option<String>,
    pub clipboard: String,
    pub messages: Vec<String>,
    pub beeps: usize,
    pub spell_dict: SpellDictionary,
    pub quick_correct: QuickCorrectEngine,
    pub thesaurus: Thesaurus,
    pub spell_as_you_go: bool,
    pub fixed_date: Option<String>,
    pub layout: Option<MacroLayout<'a>>,
    /// Answers for the dialogs of the macro, in their order.
    pub answers: std::collections::VecDeque<crate::macro_dialogs::DialogAnswer>,
    /// Sends what the macro prints to a printer.
    pub printer: Option<&'a mut MacroPrinter<'a>>,
    /// Documents that are open behind the current one, the last one used at the end.
    other_documents: Vec<OtherDocument>,
    /// Number of the current document's window, as `SwitchDoc` counts.
    document_number: usize,
}

impl<'a> HeadlessMacroHost<'a> {
    pub fn new(doc: &'a mut Document) -> Self {
        Self {
            doc,
            selection_anchor: None,
            show_reveal_codes: false,
            prefs: Preferences::default(),
            doc_path: None,
            doc_password: None,
            clipboard: String::new(),
            messages: Vec::new(),
            beeps: 0,
            spell_dict: SpellDictionary::new(),
            quick_correct: QuickCorrectEngine::new(),
            thesaurus: Thesaurus::new(),
            spell_as_you_go: false,
            fixed_date: None,
            printer: None,
            layout: None,
            answers: Default::default(),
            other_documents: Vec::new(),
            document_number: 1,
        }
    }

    fn show(&mut self, other: OtherDocument) {
        self.document_number = other.number;
        *self.doc = other.doc;
        self.doc_password = other.password;
        self.doc_path = other.path;
        self.selection_anchor = None;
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
    fn laid_out(&self) -> Option<std::sync::Arc<crate::layout::DocumentLayout>> {
        Some(self.layout.as_ref()?.of(self.doc))
    }
    fn laid_out_for_print(&self) -> Option<crate::layout::DocumentLayout> {
        Some(self.layout.as_ref()?.printed(self.doc))
    }
    fn log_message(&mut self, msg: &str) {
        self.messages.push(msg.to_string());
    }
    fn print(&mut self, other: Option<&Document>, options: &PrintJobOptions) -> Result<bool, String> {
        let doc = other.unwrap_or(self.doc);
        self.printer.as_mut().map_or(Ok(false), |print| print(doc, options))
    }
    fn on_beep(&mut self) {
        self.beeps += 1;
    }
    fn show_dialog(&mut self, dialog: &mut crate::macro_dialogs::MacroDialog) -> Option<String> {
        self.answers.pop_front().map(|answer| dialog.apply(&answer))
    }
    fn get_string(&mut self, _prompt: &str, _title: &str) -> Option<String> {
        self.answers.pop_front().map(|answer| answer.button)
    }
    fn spell_dictionary_mut(&mut self) -> Option<&mut SpellDictionary> {
        Some(&mut self.spell_dict)
    }
    fn quick_correct_mut(&mut self) -> Option<&mut QuickCorrectEngine> {
        Some(&mut self.quick_correct)
    }
    fn thesaurus(&self) -> Option<&Thesaurus> {
        Some(&self.thesaurus)
    }
    fn show_spell_as_you_go(&self) -> bool {
        self.spell_as_you_go
    }
    fn set_spell_as_you_go(&mut self, on: bool) {
        self.spell_as_you_go = on;
    }
    fn fixed_date(&self) -> Option<&str> {
        self.fixed_date.as_deref()
    }
    fn set_doc_path(&mut self, path: Option<String>) {
        self.doc_path = path;
    }
    fn set_doc_password(&mut self, password: Option<String>) {
        self.doc_password = password;
    }
    fn doc_password(&self) -> Option<&str> {
        self.doc_password.as_deref()
    }
    fn put_document_aside(&mut self) {
        let doc = std::mem::replace(&mut *self.doc, Document::new());
        self.other_documents.push(OtherDocument {
            number: self.document_number,
            doc,
            path: self.doc_path.take(),
            password: self.doc_password.take(),
        });
        // WP gives a new window the lowest free number.
        let taken = |n: &usize| self.other_documents.iter().any(|d| d.number == *n);
        self.document_number = (1..).find(|n| !taken(n)).unwrap_or(1);
    }
    fn close_document(&mut self) -> Option<bool> {
        match self.other_documents.pop() {
            Some(previous) => {
                self.show(previous);
                Some(true)
            }
            None => Some(false),
        }
    }
    fn document_number(&self) -> i64 {
        self.document_number as i64
    }
    fn switch_document(&mut self, number: i64) -> Option<bool> {
        if number == self.document_number as i64 {
            return Some(true);
        }
        let Some(k) = self.other_documents.iter().position(|d| d.number as i64 == number) else {
            return Some(false);
        };
        let other = self.other_documents.remove(k);
        self.put_document_aside();
        self.show(other);
        Some(true)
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
    /// Commands of the macro that the engine does not know and skipped, each once, in the order
    /// they came up. A run with any of them did not do all the macro asked for.
    #[serde(default)]
    pub unknown_commands: Vec<String>,
}

/// A view that a macro asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroView {
    Draft,
    Page,
    WholePage,
    Percent(u16),
}

enum Flow {
    None,
    Break,
    Continue,
    Return,
    Quit,
    Jump(String),
}

pub(crate) struct Interpreter {
    vars: BTreeMap<String, MacroValue>,
    arrays: BTreeMap<String, BTreeMap<String, MacroValue>>,
    labels: BTreeMap<String, Vec<Stmt>>,
    pub(crate) steps: usize,
    pub(crate) max_steps: usize,
    pub(crate) commands_executed: usize,
    pub(crate) call_depth: usize,
    on_error: Option<String>,
    last_selection: Option<(usize, usize)>,
    /// Cells, rectangles and tabular columns.
    selection: crate::macro_select::Selection,
    /// `SelectMode (On!)`: cursor commands extend the block until it is switched off.
    pub(crate) select_mode: bool,
    /// Where the cursor was before the last command that moved it.
    pub(crate) cursor_before: Option<usize>,
    /// What the block was made of, as `?BlockActive` tells it: 1 for characters, 2 for words and so on.
    select_unit: i64,
    /// `Typeover (On!)`: typed letters take the place of those behind the cursor.
    typeover: bool,
    /// Something was typed since the cursor came into the cell.
    typed: bool,
    /// Color and shading of `HighlightToggle`.
    highlight: ([u8; 3], u8),
    /// The unit of numbers that have none (`DefaultUnits`).
    usual_unit: MeasureUnit,
    /// The arguments of a command that gives variables their first value are being read.
    unset_allowed: bool,
    search_string: String,
    replace_string: String,
    search_matches: usize,
    replacements: usize,
    /// What `EditCopy` or `EditCut` took, with the packets its codes name. It is pasted while the
    /// clipboard still holds its text.
    pub(crate) copied: Option<(String, crate::CopiedText, Option<crate::wpd::WpdPrefix>)>,
    /// The clipboard was put together by `Append`.
    pub(crate) appended: bool,
    /// For `PosLineUp` and `PosLineDown`, see `macro_layout::move_by_line`.
    line_goal: Option<(usize, i32)>,
    graphics: Option<crate::macro_graphics::Draft>,
    import: crate::macro_files::Import,
    format: Option<crate::macro_format::Draft>,
    outline: Option<crate::macro_refs::OutlineDraft>,
    pub(crate) messages: Vec<String>,
    pub(crate) unknown_commands: Vec<String>,
    keep_blank_merge_lines: bool,
    merge_selection: crate::merge_select::RecordSelection,
    merge_copies: usize,
    merge_joined: bool,
    dialogs: Vec<crate::macro_dialogs::Draft>,
    /// Notes, headers and styles the macro is inside of.
    pub(crate) parts: Vec<crate::macro_parts::Part>,
    /// The style between `StyleEditBegin` and `StyleEditEnd`, with what it was before.
    pub(crate) edited_style: Option<crate::macro_styles::Edited>,
    pub(crate) box_text: Option<crate::macro_parts::BoxText>,
    /// `RepeatValue`: how often the next command is done.
    pub(crate) repeat: usize,
    /// The last blocks that were deleted, for `Undelete`.
    pub(crate) deleted: Vec<(crate::CopiedText, Option<crate::wpd::WpdPrefix>)>,
    /// What `SortType`, `SortKeys` and the like have set.
    pub(crate) sort: Option<crate::merge::SortOptions>,
    pub(crate) envelope: MergeEnvelope,
    /// What `PrintCopies` has set.
    copies: u16,
    /// What `FileChangeDir` has set.
    pub(crate) folder: Option<std::path::PathBuf>,
    /// How many macros play this one, and whether one of them is inside of a note or the like.
    pub(crate) nested: usize,
    pub(crate) inside_part: bool,
    /// The macro that `Chain` plays at the end.
    pub(crate) chained: Option<String>,
    search: SearchSettings,
    /// The label for a search that finds nothing, and whether it is called.
    on_not_found: Option<(String, bool)>,
    /// `NotFound (Off!)`: such a search does not end the macro.
    not_found_off: bool,
    /// Where a command sends the macro.
    jump: Option<(String, bool)>,
    /// States before changes, kept only for a macro that has an `Undo` command.
    undo: Option<crate::macro_undo::MacroUndo>,
}

/// What the `MergeEnvelope` commands have set.
#[derive(Default)]
pub(crate) struct MergeEnvelope {
    pub on: bool,
    pub form: Option<Document>,
    /// The document that waits between `MergeEnvelopeDefinitionBegin` and `...End`.
    pub outer: Option<Document>,
}

/// What `SearchCaseSensitive`, `MatchPositionAfter` and the like have set.
#[derive(Default)]
struct SearchSettings {
    case_sensitive: bool,
    whole_word: bool,
    in_selection: bool,
    /// `SearchWrap (Yes!)`: go on at the other end of the document.
    wrap: bool,
    /// The format the text must have, and the one the new text gets.
    like: TextFormat,
    new: TextFormat,
    /// How many `ReplaceAll` replaces.
    limit: Option<usize>,
    place: MatchPlace,
}

/// What a search leaves behind.
#[derive(Default, Clone, Copy, PartialEq)]
enum MatchPlace {
    #[default]
    Select,
    Extend,
    Before,
    After,
}

/// Whether the macro has a command of this name anywhere.
fn uses_command(stmts: &[Stmt], wanted: &str) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Command { name, .. } => name.eq_ignore_ascii_case(wanted),
        Stmt::If { branches, else_body } => branches.iter().any(|b| uses_command(&b.1, wanted)) || uses_command(else_body, wanted),
        Stmt::While { body, .. } | Stmt::Repeat { body, .. } | Stmt::ForNext { body, .. } | Stmt::ForEach { body, .. } => uses_command(body, wanted),
        Stmt::Switch { cases, default_body, .. } => cases.iter().any(|c| uses_command(&c.1, wanted)) || uses_command(default_body, wanted),
        _ => false,
    })
}

impl Interpreter {
    pub(crate) fn new(program: &MacroProgram, max_steps: usize) -> Self {
        let mut labels = BTreeMap::new();
        collect_labels(&program.statements, &[], &mut labels);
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
            selection: Default::default(),
            edited_style: None,
            sort: None,
            envelope: MergeEnvelope::default(),
            repeat: 1,
            deleted: Vec::new(),
            cursor_before: None,
            appended: false,
            select_mode: false,
            select_unit: 1,
            typeover: false,
            typed: false,
            highlight: crate::DEFAULT_HIGHLIGHT,
            usual_unit: MeasureUnit::WpUnits,
            unset_allowed: false,
            search_string: String::new(),
            replace_string: String::new(),
            search_matches: 0,
            replacements: 0,
            copied: None,
            line_goal: None,
            graphics: None,
            import: Default::default(),
            format: None,
            outline: None,
            messages: Vec::new(),
            unknown_commands: Vec::new(),
            keep_blank_merge_lines: false,
            merge_selection: Default::default(),
            merge_copies: 1,
            merge_joined: false,
            dialogs: Vec::new(),
            parts: Vec::new(),
            box_text: None,
            copies: 1,
            folder: None,
            nested: 0,
            inside_part: false,
            chained: None,
            search: SearchSettings::default(),
            on_not_found: None,
            not_found_off: false,
            jump: None,
            undo: uses_command(&program.statements, "Undo").then(Default::default),
        }
    }

    fn tick(&mut self) -> Result<(), MacroError> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(MacroError::StepLimitExceeded(self.max_steps));
        }
        Ok(())
    }

    pub(crate) fn run_root(&mut self, stmts: &[Stmt], host: &mut dyn MacroHost) -> Result<bool, MacroError> {
        let done = self.run_statements(stmts, host);
        self.finish_cell(host);
        // A macro that ends inside a note leaves it, with what it has written there.
        while crate::macro_parts::leave(&mut self.parts, host, true, &mut self.box_text) {}
        // The same for an envelope whose definition has no end: the document of the macro comes back.
        if let Some(outer) = self.envelope.outer.take() {
            host.set_selection_anchor(None);
            self.envelope.form = Some(std::mem::replace(host.document_mut(), outer));
        }
        done
    }

    fn run_statements(&mut self, stmts: &[Stmt], host: &mut dyn MacroHost) -> Result<bool, MacroError> {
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
                let mut res = self.exec_block(&body, host);
                // `Go` stays inside the routine: a `Return` behind the label goes back to the caller.
                while let Ok(Flow::Jump(to)) = &res {
                    let Some(body) = self.labels.get(&to.to_ascii_lowercase()).cloned() else { break };
                    if let Err(over) = self.tick() {
                        res = Err(over);
                        break;
                    }
                    res = self.exec_block(&body, host);
                }
                self.call_depth -= 1;
                match res? {
                    Flow::Return => Ok(Flow::None),
                    // The end of the source is the end of the macro, in a routine too (live WP 8.1).
                    Flow::None => Ok(Flow::Quit),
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
            Stmt::OnNotFound(target, calls) => {
                self.on_not_found = target.clone().map(|t| (t, *calls));
                Ok(Flow::None)
            }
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
                // As live WP 8.1 runs them (docs/re/35-help.md): both set the variable first, and both
                // work out their last two values anew for every turn. `For (i; 1; i <= 3; i + 1)`
                // has a condition and the next value, `ForNext (i; 1; 3; 1)` an end and a step.
                let key = var.to_ascii_lowercase();
                let first = self.eval_expr(start, host)?;
                self.vars.insert(key.clone(), first.clone());
                let mut limit = self.eval_expr(end, host)?;
                let conditional = matches!(limit, MacroValue::Bool(_));
                // Without a step WP counts up when the end is higher, and down otherwise.
                let usual = if first.as_f64() < limit.as_f64() { 1 } else { -1 };
                loop {
                    let by = match step {
                        Some(next) if !conditional => self.eval_expr(next, host)?,
                        _ => MacroValue::Int(usual),
                    };
                    let now = self.vars.get(&key).map_or(0.0, MacroValue::as_f64);
                    let goes_on = if conditional {
                        limit.as_bool()
                    } else if by.as_f64() > 0.0 {
                        now <= limit.as_f64() + 1e-9
                    } else {
                        by.as_f64() < 0.0 && now >= limit.as_f64() - 1e-9
                    };
                    if !goes_on {
                        break;
                    }
                    self.tick()?;
                    match self.exec_block(body, host)? {
                        Flow::None | Flow::Continue => {}
                        Flow::Break => break,
                        other => return Ok(other),
                    }
                    let value = match step {
                        Some(next) if conditional => self.eval_expr(next, host)?,
                        other => {
                            let by = match other {
                                Some(step) => self.eval_expr(step, host)?,
                                None => MacroValue::Int(if conditional { 1 } else { usual }),
                            };
                            match (self.vars.get(&key).cloned().unwrap_or(MacroValue::Empty), by) {
                                (MacroValue::Int(a), MacroValue::Int(b)) => MacroValue::Int(a.saturating_add(b)),
                                (a, b) => MacroValue::Float(a.as_f64() + b.as_f64()),
                            }
                        }
                    };
                    self.vars.insert(key.clone(), value);
                    limit = self.eval_expr(end, host)?;
                }
                Ok(Flow::None)
            }
            Stmt::CaseOf { test, cases, default, call } => {
                let value = self.eval_expr(test, host)?;
                let mut target = default.clone();
                for (case, label) in cases {
                    if self.eval_expr(case, host)?.compare_eq(&value) {
                        target = Some(label.clone());
                        break;
                    }
                }
                match target {
                    Some(label) if *call => self.exec_stmt(&Stmt::Call(label), host),
                    Some(label) => Ok(Flow::Jump(label)),
                    None => Ok(Flow::None),
                }
            }
            Stmt::ForEach { var, items, body } => {
                let vkey = var.to_ascii_lowercase();
                for item in items {
                    self.tick()?;
                    let value = self.eval_expr(item, host)?;
                    self.vars.insert(vkey.clone(), value);
                    match self.exec_block(body, host)? {
                        Flow::None | Flow::Continue => {}
                        Flow::Break => break,
                        other => return Ok(other),
                    }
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
                let kept = self.undo.as_mut().map(|u| u.keep(name, host));
                let setting = crate::code_place::code_of_command(&name.to_ascii_lowercase());
                let was = (host.document().doc_id(), host.document().revision());
                let codes = setting.map(|kind| host.document().codes_of_kind(kind)).unwrap_or_default();
                let from = host.document().cursor();
                let block = host.selection_anchor().is_some_and(|a| a != host.document().cursor());
                let times = std::mem::replace(&mut self.repeat, 1);
                let moves = name.get(..3).is_some_and(|n| n.eq_ignore_ascii_case("pos"));
                let cell = (self.typed && moves).then(|| host.document().cell_start_at_cursor()).flatten();
                if self.typed && name.get(..4).is_some_and(|n| n.eq_ignore_ascii_case("file")) {
                    self.finish_cell(host);
                }
                for _ in 0..times {
                    self.exec_command(name, args, host)?;
                }
                if moves {
                    self.cursor_before = Some(from);
                }
                if let Some(start) = cell.filter(|s| host.document().cell_start_at_cursor() != Some(*s)) {
                    host.document_mut().finish_typed_number(start);
                }
                self.typed = if moves { self.typed && cell.is_some() && host.document().cell_start_at_cursor() == cell } else { name.eq_ignore_ascii_case("type") || self.typed };
                if let Some((group, subgroup)) = setting.filter(|_| !block && was != (host.document().doc_id(), host.document().revision())) {
                    let first = host.laid_out().and_then(|l| crate::code_place::first_on_page(&l));
                    host.document_mut().settle_new_code(group, subgroup, &codes, first);
                }
                if let (Some(mark), Some(undo)) = (kept, &mut self.undo) {
                    undo.settle(mark, host);
                }
                match self.jump.take() {
                    Some((label, true)) => self.exec_stmt(&Stmt::Call(label), host),
                    Some((label, false)) => Ok(Flow::Jump(label)),
                    None => Ok(Flow::None),
                }
            }
        }
    }

    /// A number that the macro has typed into the cell of the cursor gets the form of the cell.
    fn finish_cell(&mut self, host: &mut dyn MacroHost) {
        if let Some(start) = std::mem::take(&mut self.typed).then(|| host.document().cell_start_at_cursor()).flatten() {
            host.document_mut().finish_typed_number(start);
        }
    }

    /// The path `name` means after `FileChangeDir`.
    pub(crate) fn in_folder(&self, name: &str) -> String {
        match &self.folder {
            Some(folder) if !name.is_empty() && Path::new(name).is_relative() => folder.join(name).to_string_lossy().into_owned(),
            _ => name.to_string(),
        }
    }

    fn complete_paths(&self, command: &str, args: &mut [(Option<String>, MacroValue)]) {
        if self.folder.is_none() {
            return;
        }
        // The places of file names among the arguments.
        let places: &[usize] = match command {
            "filecopy" | "filemove" | "mergerun" => &[0, 1],
            "fileexists" | "directoryexists" => &[1],
            "fileopen" | "fileopendoc" | "filesave" | "fileinsert" | "fileretrieve" | "filedelete" | "directorycreate" | "fileremovedirectory" | "blocksave"
            | "selectsave" | "appendtofile" | "printdocondisk" | "stylesave" | "styleretrieve" | "boximageretrieve" | "subdocumentinclude" => &[0],
            _ => &[],
        };
        for at in places {
            if let Some((_, MacroValue::Str(name))) = args.get_mut(*at) {
                *name = self.in_folder(name);
            }
        }
    }

    /// A search or a command found nothing.
    pub(crate) fn not_found(&mut self, what: &str) -> Result<(), MacroError> {
        match &self.on_not_found {
            Some(target) => self.jump = Some(target.clone()),
            None if self.not_found_off => {}
            None => return Err(MacroError::RuntimeError(format!("{what} found nothing, and the macro has no OnNotFound"))),
        }
        Ok(())
    }

    /// Size of the letters at the end of the block, or at the cursor, in 1/50 point.
    fn font_size_here(&mut self, host: &mut dyn MacroHost) -> u32 {
        let cursor = host.document().cursor();
        let end = host.selection_anchor().map_or(cursor, |a| a.max(cursor));
        host.document_mut().set_cursor(end);
        // `?FontSize` has units of 1/1200 inch; a code in front of the cursor has the size itself.
        let doc = host.document();
        let code = doc.tokens().iter_range(0..doc.cursor()).rev().find_map(|t| match t {
            Token::RawVariable(v) => v.font_size_50pt(),
            _ => None,
        });
        let rough = (self.eval_sysvar("fontsize", host).as_i64() * 3).clamp(50, 1_000_000) as u32;
        let size = code.unwrap_or((rough + 2) / 5 * 5);
        host.document_mut().set_cursor(cursor);
        size
    }

    /// Put in a code at the cursor; with selected text in front of it, and behind it the code
    /// `back`, so that what follows stays as it was.
    fn format_block(&mut self, host: &mut dyn MacroHost, put: impl FnOnce(&mut Document), back: impl FnOnce(&mut Document)) {
        let cursor = host.document().cursor();
        let Some((lo, hi)) = host.selection_anchor().map(|a| (a.min(cursor), a.max(cursor))).filter(|b| b.0 < b.1) else {
            return put(host.document_mut());
        };
        host.set_selection_anchor(None);
        let doc = host.document_mut();
        // Counted from the end: the first font of a document puts codes in front of the text.
        let behind = doc.tokens().len() - hi;
        let (before, front) = (doc.tokens().len(), doc.min_cursor());
        doc.set_cursor(lo);
        put(doc);
        let codes = (doc.tokens().len() - before).saturating_sub(doc.min_cursor().saturating_sub(front));
        let end = doc.tokens().len() - behind;
        doc.set_cursor(end);
        back(doc);
        // The block stays, now with the two codes: what is typed next takes its place, as in WP.
        let start = end - (hi - lo) - codes;
        let end = doc.tokens().len() - behind;
        doc.set_cursor(end);
        host.set_selection_anchor(Some(start));
    }

    /// The variables among the arguments, with the indices of arrays worked out.
    fn targets(&mut self, args: &[CallArg], host: &mut dyn MacroHost) -> Result<Vec<Option<crate::macro_dialogs::Target>>, MacroError> {
        let mut out = Vec::with_capacity(args.len());
        for arg in args {
            out.push(match &arg.expr {
                Expr::Var(name) => Some(crate::macro_dialogs::Target { name: name.to_ascii_lowercase(), key: None }),
                Expr::Index { name, indices } => {
                    let mut key = Vec::with_capacity(indices.len());
                    for i in indices {
                        key.push(self.eval_expr(i, host)?.as_string());
                    }
                    Some(crate::macro_dialogs::Target { name: name.to_ascii_lowercase(), key: Some(key.join(";")) })
                }
                _ => None,
            });
        }
        Ok(out)
    }

    /// Note something the engine does not know, each once.
    pub(crate) fn say_unknown(&mut self, what: String) {
        if !self.unknown_commands.contains(&what) {
            self.messages.push(format!("unknown command {what}: skipped"));
            self.unknown_commands.push(what);
        }
    }

    pub(crate) fn set_variable(&mut self, name: &str, value: MacroValue) {
        self.vars.insert(name.to_ascii_lowercase(), value);
    }

    pub(crate) fn drop_variable(&mut self, name: &str) {
        self.vars.remove(&name.to_ascii_lowercase());
    }

    fn assign(&mut self, target: crate::macro_dialogs::Target, value: MacroValue) {
        match target.key {
            Some(key) => drop(self.arrays.entry(target.name).or_default().insert(key, value)),
            None => drop(self.vars.insert(target.name, value)),
        }
    }

    /// Commands that need the variables among their arguments. `false` if `name` is none of them.
    fn run_with_variables(&mut self, name: &str, raw: &[CallArg], args: &[(Option<String>, MacroValue)], host: &mut dyn MacroHost) -> Result<bool, MacroError> {
        use crate::macro_dialogs as d;
        if !(name.starts_with("xdialog") || matches!(name, "getstring" | "fileexists" | "directoryexists" | "environmentget" | "discard" | "numstr")) {
            return Ok(false);
        }
        let given = d::Given { variables: self.targets(raw, host)?, values: args };
        match name {
            "getstring" => {
                let prompt = given.text(&["prompt"], 1).replace('\u{F90A}', "\n");
                let typed = host.get_string(&prompt, &given.text(&["title"], 2));
                if typed.is_none() {
                    self.messages.push(format!("GetString: nobody answered \"{prompt}\""));
                }
                if let (Some(target), Some(typed)) = (given.target(&["macrovar"], 0), typed) {
                    self.assign(target, MacroValue::Str(typed));
                }
            }
            "fileexists" => {
                let there = Path::new(&given.text(&["filename"], 1)).exists();
                if let Some(target) = given.target(&["variable"], 0) {
                    self.assign(target, MacroValue::Bool(there));
                }
            }
            "directoryexists" => {
                let there = Path::new(&given.text(&["directory"], 1)).is_dir();
                if let Some(target) = given.target(&["variable"], 0) {
                    self.assign(target, MacroValue::Bool(there));
                }
            }
            "environmentget" => {
                let value = std::env::var(given.text(&["envvariable"], 1)).unwrap_or_default();
                if let Some(target) = given.target(&["macrovariable"], 0) {
                    self.assign(target, MacroValue::Str(value));
                }
            }
            // The old form of the function: the variable, the decimals, the number.
            "numstr" => {
                if let (Some(target), [_, decimals, number, ..]) = (given.target(&[], 0), args) {
                    let value = self.eval_builtin_fn("numstr", &[number.clone(), decimals.clone()], host)?;
                    self.assign(target, value);
                }
            }
            "discard" => {
                for target in given.variables.into_iter().flatten() {
                    match target.key {
                        Some(key) => drop(self.arrays.get_mut(&target.name).and_then(|a| a.remove(&key))),
                        None => {
                            self.vars.remove(&target.name);
                            self.arrays.remove(&target.name);
                        }
                    }
                }
            }
            "xdialogdefine" => {
                let draft = d::Draft::define(&given);
                self.dialogs.retain(|x| !x.dialog.name.eq_ignore_ascii_case(&draft.dialog.name));
                self.dialogs.push(draft);
            }
            "xdialogdestroy" => {
                let wanted = given.text(&["dialog"], 0);
                self.dialogs.retain(|x| !x.dialog.name.eq_ignore_ascii_case(&wanted));
            }
            "xdialogdisplay" => {
                let wanted = given.text(&["dialog"], 0);
                let Some(at) = self.dialogs.iter().position(|x| x.dialog.name.eq_ignore_ascii_case(&wanted)) else {
                    return Err(MacroError::RuntimeError(format!("XDialogDisplay: no dialog {wanted}")));
                };
                let draft = &mut self.dialogs[at];
                draft.dialog.first = given.text(&["control"], 1);
                let answer = host.show_dialog(&mut draft.dialog);
                let results = draft.results();
                if answer.is_none() {
                    self.messages.push(format!("the dialog \"{}\" was not answered; it counts as cancelled", draft.dialog.title));
                }
                let button = answer.unwrap_or_else(|| d::CANCEL.into());
                if button != d::CANCEL {
                    for (target, value) in results {
                        self.assign(target, value);
                    }
                }
                let value = button.parse().map_or_else(|_| MacroValue::Str(button.clone()), MacroValue::Int);
                self.vars.insert("macrodialogresult".into(), value);
            }
            _ => {
                let Some(what) = name.strip_prefix("xdialogadd") else { return Ok(false) };
                let wanted = given.text(&["dialog"], 0);
                let Some(draft) = self.dialogs.iter_mut().rev().find(|x| x.is(&wanted)) else {
                    return Err(MacroError::RuntimeError(format!("{name}: no dialog {wanted}")));
                };
                return Ok(draft.add(what, &given));
            }
        }
        Ok(true)
    }

    /// `SearchNext` and `SearchPrevious` with what the Search and Match commands have set.
    fn search(&mut self, backward: bool, host: &mut dyn MacroHost) -> Result<(), MacroError> {
        let doc = host.document();
        let cursor = doc.cursor();
        let options = FindOptions { backward, wrap: self.search.wrap, case_sensitive: self.search.case_sensitive, whole_word: self.search.whole_word };
        let block = host.selection_anchor().map(|a| (a.min(cursor), a.max(cursor))).filter(|_| self.search.in_selection);
        let from = match block {
            Some((lo, hi)) => if backward { hi } else { lo },
            None => cursor,
        };
        let found = doc.find_formatted(&self.search_string, &self.search.like, from, options);
        let Some((lo, hi)) = found.filter(|f| block.is_none_or(|b| f.0 >= b.0 && f.1 <= b.1)) else {
            host.set_selection_anchor(None);
            return self.not_found("the search");
        };
        self.search_matches += 1;
        let (anchor, at) = match self.search.place {
            MatchPlace::Select => (Some(lo), hi),
            // A block that is there grows.
            MatchPlace::Extend => (Some(host.selection_anchor().unwrap_or(cursor)), if backward { lo } else { hi }),
            MatchPlace::Before => (None, lo),
            MatchPlace::After => (None, hi),
        };
        host.set_selection_anchor(anchor);
        host.document_mut().set_cursor(at);
        Ok(())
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

    /// Section of a table of authorities: its name, or a number as older macros have it.
    fn toa_section(args: &[(Option<String>, MacroValue)]) -> String {
        let name = Self::arg(args, &["section"], 0).map(MacroValue::as_string).unwrap_or_default();
        match name.trim().parse::<u8>() {
            Ok(n) => DefToa::section_name(n),
            Err(_) if name.trim().is_empty() => DefToa::section_name(1),
            Err(_) => name,
        }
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
        // A parameter left out between two semicolons was not given.
        args.get(pos).map(|(_, v)| v).filter(|v| !matches!(v, MacroValue::Empty))
    }

    fn eval_expr(&mut self, expr: &Expr, host: &mut dyn MacroHost) -> Result<MacroValue, MacroError> {
        match expr {
            Expr::Literal(v) => Ok(v.clone()),
            Expr::Var(name) => match self.vars.get(&name.to_ascii_lowercase()) {
                Some(value) => Ok(value.clone()),
                None if self.unset_allowed || self.arrays.contains_key(&name.to_ascii_lowercase()) => Ok(MacroValue::Empty),
                // Live WP 8.1 ends the macro with a message.
                None => Err(MacroError::RuntimeError(format!("the variable {name} has no value yet"))),
            },
            Expr::SysVar(name) => Ok(self.eval_sysvar(name, host)),
            Expr::Index { name, indices } => {
                let mut key_parts = Vec::with_capacity(indices.len());
                for idx_e in indices {
                    key_parts.push(self.eval_expr(idx_e, host)?.as_string());
                }
                let key = key_parts.join(";");
                match self.arrays.get(&name.to_ascii_lowercase()).and_then(|m| m.get(&key)) {
                    Some(value) => Ok(value.clone()),
                    None if self.unset_allowed => Ok(MacroValue::Empty),
                    None => Err(MacroError::RuntimeError(format!("the variable {name}[{key}] has no value yet"))),
                }
            }
            Expr::Unary { op, expr } => {
                let v = self.eval_expr(expr, host)?;
                Ok(match op {
                    UnOp::Not if matches!(v, MacroValue::Int(_) | MacroValue::Float(_)) => MacroValue::Int(i64::from(!v.as_bool())),
                    UnOp::Not => MacroValue::Bool(!v.as_bool()),
                    UnOp::Pos => v,
                    UnOp::Neg => match v {
                        MacroValue::Int(n) => MacroValue::Int(-n),
                        MacroValue::Measure(f, unit) => MacroValue::Measure(-f, unit),
                        MacroValue::Str(s) => return Err(no_number(&s)),
                        _ => MacroValue::Float(-v.as_f64()),
                    },
                })
            }
            Expr::Binary { op, lhs, rhs } => {
                let mut l = self.eval_expr(lhs, host)?;
                let mut r = self.eval_expr(rhs, host)?;
                if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::IntDiv | BinOp::Mod) {
                    (l, r) = numbers_in_texts(*op, l, r)?;
                }
                if let Some(value) = self.measured(*op, &l, &r)? {
                    return Ok(value);
                }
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
                            whole(l.as_i64().wrapping_add(r.as_i64()))
                        } else {
                            MacroValue::Float(l.as_f64() + r.as_f64())
                        }
                    }
                    BinOp::Sub => {
                        if matches!(l, MacroValue::Int(_)) && matches!(r, MacroValue::Int(_)) {
                            whole(l.as_i64().wrapping_sub(r.as_i64()))
                        } else {
                            MacroValue::Float(l.as_f64() - r.as_f64())
                        }
                    }
                    BinOp::Mul => {
                        if matches!(l, MacroValue::Int(_)) && matches!(r, MacroValue::Int(_)) {
                            whole(l.as_i64().wrapping_mul(r.as_i64()))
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
                    BinOp::IntDiv => {
                        let d = r.as_f64();
                        if d == 0.0 {
                            return Err(MacroError::RuntimeError("division by zero".to_string()));
                        }
                        MacroValue::Int((l.as_f64() / d).trunc() as i64)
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
            Expr::List(items) => match items.first() {
                Some(first) => self.eval_expr(first, host),
                None => Ok(MacroValue::Empty),
            },
            Expr::Call { name, args } if name.eq_ignore_ascii_case("exists") => {
                // Whether a variable has been given a value.
                let target = self.targets(args, host)?.into_iter().next().flatten();
                let there = target.is_some_and(|t| match t.key {
                    Some(key) => self.arrays.get(&t.name).is_some_and(|a| a.contains_key(&key)),
                    None => self.vars.contains_key(&t.name),
                });
                Ok(MacroValue::Int(i64::from(there)))
            }
            Expr::Call { name, args } => {
                let evaled = self.eval_args(args, host)?;
                self.eval_builtin_fn(name, &evaled, host)
            }
        }
    }

    /// The value of a calculation with a measurement in it, `None` for any other.
    fn measured(&self, op: BinOp, l: &MacroValue, r: &MacroValue) -> Result<Option<MacroValue>, MacroError> {
        let sum = match op {
            BinOp::Add => Sum::Add,
            BinOp::Sub => Sum::Sub,
            BinOp::Mul => Sum::Mul,
            BinOp::Div => Sum::Div,
            _ => return Ok(None),
        };
        let measured = |v: &MacroValue| matches!(v, MacroValue::Measure(..));
        if !(measured(l) || measured(r)) || matches!(l, MacroValue::Str(_)) || matches!(r, MacroValue::Str(_)) {
            return Ok(None);
        }
        if sum == Sum::Div && r.as_f64() == 0.0 {
            return Err(MacroError::RuntimeError("division by zero".to_string()));
        }
        Ok(Some(calculate(sum, l, r, MeasureUnit::WpUnits)))
    }

    fn eval_builtin_fn(
        &self,
        name: &str,
        args: &[(Option<String>, MacroValue)],
        host: &mut dyn MacroHost,
    ) -> Result<MacroValue, MacroError> {
        let lower = name.to_ascii_lowercase();
        let get = |i: usize| args.get(i).map(|(_, v)| v);
        Ok(match lower.as_str() {
            "toupper" => MacroValue::Str(get(0).map(|v| v.as_string().to_uppercase()).unwrap_or_default()),
            "tolower" => MacroValue::Str(get(0).map(|v| v.as_string().to_lowercase()).unwrap_or_default()),
            "strlen" | "charlen" => MacroValue::Int(
                get(0).map(|v| v.as_string().chars().count() as i64).unwrap_or(0),
            ),
            "substr" | "subchar" => {
                let s = get(0).map(MacroValue::as_string).unwrap_or_default();
                let start = get(1).map(|v| v.as_i64().max(1) as usize - 1).unwrap_or(0);
                let len = get(2).map(|v| v.as_i64().max(0) as usize).unwrap_or(usize::MAX);
                MacroValue::Str(s.chars().skip(start).take(len).collect())
            }
            "strleft" => {
                let s = get(0).map(MacroValue::as_string).unwrap_or_default();
                let n = get(1).map(|v| v.as_i64().max(0) as usize).unwrap_or(0);
                MacroValue::Str(s.chars().take(n).collect())
            }
            "strright" => {
                let s = get(0).map(MacroValue::as_string).unwrap_or_default();
                let n = get(1).map(|v| v.as_i64().max(0) as usize).unwrap_or(0);
                let chars: Vec<char> = s.chars().collect();
                let start = chars.len().saturating_sub(n);
                MacroValue::Str(chars[start..].iter().collect())
            }
            "trim" | "strtrim" => {
                let s = get(0).map(MacroValue::as_string).unwrap_or_default();
                MacroValue::Str(s.trim().to_string())
            }
            "strreplace" => {
                let hay = get(0).map(MacroValue::as_string).unwrap_or_default();
                let needle = get(1).map(MacroValue::as_string).unwrap_or_default();
                let repl = get(2).map(MacroValue::as_string).unwrap_or_default();
                if needle.is_empty() {
                    MacroValue::Str(hay)
                } else {
                    MacroValue::Str(hay.replace(&needle, &repl))
                }
            }
            "strpos" | "charpos" => {
                let hay = get(0).map(MacroValue::as_string).unwrap_or_default();
                let needle = get(1).map(MacroValue::as_string).unwrap_or_default();
                let idx = hay
                    .find(&needle)
                    .map(|byte_i| hay[..byte_i].chars().count() as i64 + 1)
                    .unwrap_or(0);
                MacroValue::Int(idx)
            }
            // Our own functions, such as SpellCheckWord, give yes or no, which stays a word.
            "strnum" if matches!(get(0), Some(MacroValue::Bool(_))) => MacroValue::Str(if get(0).is_some_and(MacroValue::as_bool) { "True" } else { "False" }.into()),
            "strnum" => {
                let s = get(0).map(MacroValue::as_string).unwrap_or_default();
                match (s.trim().parse::<i64>(), s.trim().parse::<f64>()) {
                    (Ok(n), _) => MacroValue::Int(n),
                    (_, Ok(f)) if f.is_finite() => MacroValue::Float(f),
                    // WP stops with a message here.
                    _ => return Err(MacroError::RuntimeError(format!("StrNum: \"{s}\" is not a number"))),
                }
            }
            // As in live WP: a whole number is written as it is, any other with the number of
            // decimals asked for, or six.
            "numstr" => MacroValue::Str(match get(0) {
                Some(MacroValue::Float(f)) => {
                    let decimals = get(1).map_or(6, MacroValue::as_i64).clamp(0, 15) as usize;
                    format!("{f:.decimals$}")
                }
                v => v.map(MacroValue::as_string).unwrap_or_default(),
            }),
            "integer" => MacroValue::Int(get(0).map(|v| v.as_number().floor() as i64).unwrap_or(0)),
            "fraction" => MacroValue::Float(get(0).map(|v| v.as_number().fract()).unwrap_or(0.0)),
            "strunit" => crate::macro_measure::str_unit(&get(0).map(MacroValue::as_string).unwrap_or_default(), self.usual_unit),
            "unitstr" => {
                let value = get(0).cloned().unwrap_or(MacroValue::Int(0));
                let wpu = if matches!(value, MacroValue::Measure(..)) { value.as_f64() } else { self.usual_unit.to_wpu(value.as_f64()) };
                let unit = get(1).and_then(|u| MeasureUnit::from_name(&u.as_string())).unwrap_or(MeasureUnit::WpUnits);
                MacroValue::Str(crate::macro_measure::unit_str(wpu, unit))
            }
            "int" => MacroValue::Int(get(0).map(|v| v.as_f64().trunc() as i64).unwrap_or(0)),
            "round" => MacroValue::Int(get(0).map(|v| v.as_f64().round() as i64).unwrap_or(0)),
            "min" => {
                let a = get(0).cloned().unwrap_or(MacroValue::Int(0));
                let b = get(1).cloned().unwrap_or(MacroValue::Int(0));
                if a.compare_ord(&b) != std::cmp::Ordering::Greater {
                    a
                } else {
                    b
                }
            }
            "max" => {
                let a = get(0).cloned().unwrap_or(MacroValue::Int(0));
                let b = get(1).cloned().unwrap_or(MacroValue::Int(0));
                if a.compare_ord(&b) != std::cmp::Ordering::Less {
                    a
                } else {
                    b
                }
            }
            "mod" => {
                let a = get(0).map(MacroValue::as_i64).unwrap_or(0);
                let b = get(1).map(MacroValue::as_i64).unwrap_or(0);
                if b == 0 {
                    return Err(MacroError::RuntimeError("modulo by zero".to_string()));
                }
                MacroValue::Int(a % b)
            }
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
            "datestring" => {
                let d = host.fixed_date().map(str::to_string);
                MacroValue::Str(d.unwrap_or_else(|| {
                    let now = crate::dates::DateTime::now();
                    format!("{:04}-{:02}-{:02}", now.year, now.month, now.day)
                }))
            }
            "timestring" => MacroValue::Str(if host.fixed_date().is_some() {
                "00:00:00".to_string()
            } else {
                let now = crate::dates::DateTime::now();
                format!("{:02}:{:02}:{:02}", now.hour, now.minute, now.second)
            }),
            "spellcheckword" => {
                let w = get(0).map(MacroValue::as_string).unwrap_or_default();
                let ok = host
                    .spell_dictionary_mut()
                    .map(|d| d.check_word(&w))
                    .unwrap_or_else(|| SpellDictionary::new().check_word(&w));
                MacroValue::Bool(ok)
            }
            "thesaurusfirst" => {
                let w = get(0).map(MacroValue::as_string).unwrap_or_default();
                let syn = host
                    .thesaurus()
                    .and_then(|t| t.lookup(&w).into_iter().next())
                    .and_then(|e| e.synonyms.into_iter().next())
                    .unwrap_or_default();
                MacroValue::Str(syn)
            }
            _ => MacroValue::Empty,
        })
    }

    /// The value of a system variable. One that WP has and this program has not is named once in
    /// `messages`, and counts as 0.
    fn eval_sysvar(&mut self, name: &str, host: &dyn MacroHost) -> MacroValue {
        let name = name.to_ascii_lowercase();
        let around = crate::macro_variables::Around {
            in_part: !self.parts.is_empty(),
            note: self.parts.last().and_then(crate::macro_parts::Part::note),
            typeover: self.typeover,
            search: &self.search_string,
            replace: &self.replace_string,
            edited_box: crate::macro_graphics::edited_box(&self.graphics),
        };
        if let Some(value) = crate::macro_variables::value(&name, host, &around).or_else(|| self.own_variable(&name, host)) {
            return value;
        }
        let what = format!("?{name}");
        if !self.unknown_commands.contains(&what) {
            self.messages.push(format!("unknown system variable {what}: counted as 0"));
            self.unknown_commands.push(what);
        }
        MacroValue::Int(0)
    }

    fn own_variable(&self, name: &str, host: &dyn MacroHost) -> Option<MacroValue> {
        let doc = host.document();
        let cur = doc.cursor();
        let min = doc.min_cursor();
        let tokens = doc.tokens();
        Some(match name {
            "version" => MacroValue::Str("8.1".to_string()),
            "blockactive" | "selectionactive" => {
                let active = host.selection_anchor().is_some_and(|a| a != cur);
                MacroValue::Int(if active { self.select_unit } else { 0 })
            }
            "selectedtext" => {
                if let Some(a) = host.selection_anchor() {
                    if a != cur {
                        return Some(MacroValue::Str(doc.plain_text_range(a, cur)));
                    }
                }
                MacroValue::Str(String::new())
            }
            "revealcodesactive" => MacroValue::Int(i64::from(host.show_reveal_codes())),
            "cursorpos" => MacroValue::Int(cur as i64),
            "tokencount" => MacroValue::Int(tokens.len() as i64),
            "wordcount" => MacroValue::Int(crate::proofing::scan_document_words(doc).len() as i64),
            "docsize" => MacroValue::Int(doc.plain_text().len() as i64),
            "tablecell" => {
                let s = doc
                    .table_context_at_cursor()
                    .map(|ctx| format!("{}{}", col_idx_to_letters(ctx.col), ctx.row + 1))
                    .unwrap_or_default();
                MacroValue::Str(s)
            }
            "tablerow" => MacroValue::Int(
                doc.table_context_at_cursor()
                    .map(|c| c.row as i64 + 1)
                    .unwrap_or(0),
            ),
            "tablecolumn" => MacroValue::Int(
                doc.table_context_at_cursor()
                    .map(|c| c.col as i64 + 1)
                    .unwrap_or(0),
            ),
            "tablecolumns" => MacroValue::Int(
                doc.table_context_at_cursor()
                    .map(|c| c.num_cols as i64)
                    .unwrap_or(0),
            ),
            "tablerows" => MacroValue::Int(
                doc.table_context_at_cursor()
                    .map(|c| c.num_rows as i64)
                    .unwrap_or(0),
            ),
            "bold" => MacroValue::Int(i64::from(doc.is_attribute_active(Attribute::Bold))),
            "italics" | "italic" => {
                MacroValue::Int(i64::from(doc.is_attribute_active(Attribute::Italic)))
            }
            "underline" => {
                MacroValue::Int(i64::from(doc.is_attribute_active(Attribute::Underline)))
            }
            "footnotecount" => {
                let n = tokens
                    .iter_range(min..tokens.len())
                    .filter(|t| matches!(t, Token::RawVariable(rv) if matches!(rv.note_on(), Some((NoteKind::Footnote, _)))))
                    .count();
                MacroValue::Int(n as i64)
            }
            "endnotecount" => {
                let n = tokens
                    .iter_range(min..tokens.len())
                    .filter(|t| matches!(t, Token::RawVariable(rv) if matches!(rv.note_on(), Some((NoteKind::Endnote, _)))))
                    .count();
                MacroValue::Int(n as i64)
            }
            "bookmarkcount" => MacroValue::Int(doc.bookmarks().iter().filter(|b| !b.2.generated).count() as i64),
            "graphicsboxcount" => {
                let n = tokens
                    .iter_range(min..tokens.len())
                    .filter(|t| matches!(t, Token::RawVariable(rv) if rv.graphics_box_full().is_some()
                        || rv.group == 0xDF && rv.subgroup <= 2))
                    .count();
                MacroValue::Int(n as i64)
            }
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
            _ => return None,
        })
    }

    fn delete_active_selection(&mut self, host: &mut dyn MacroHost) {
        if self.selection.delete(host) {
            self.select_mode = false;
            return;
        }
        if let Some(anchor) = host.selection_anchor() {
            let cur = host.document().cursor();
            if anchor != cur {
                self.last_selection = Some((anchor.min(cur), anchor.max(cur)));
                let (lo, hi) = (anchor.min(cur), anchor.max(cur));
                let gone = host.document().copied_range(lo, hi);
                let prefix = if gone.is_plain() { None } else { host.document().wpd_prefix().cloned() };
                self.deleted.push((gone, prefix));
                let over = self.deleted.len().saturating_sub(3);
                self.deleted.drain(..over);
                host.document_mut().delete_range(anchor, cur);
            }
        }
        host.set_selection_anchor(None);
        self.select_mode = false;
    }

    /// Delete the block. With whole words live WP 8.1 takes the space in front along, or where there
    /// is none, as at the start of a line, the one behind.
    fn delete_block(&mut self, host: &mut dyn MacroHost) {
        let doc = host.document();
        let (cursor, min) = (doc.cursor(), doc.min_cursor());
        let Some((lo, hi)) = host.selection_anchor().map(|a| (a.min(cursor), a.max(cursor))).filter(|b| b.0 < b.1) else {
            return self.delete_active_selection(host);
        };
        let shown = |i: usize| doc.tokens().get(i).and_then(|t| t.to_plain_text());
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let (front, behind) = (lo.checked_sub(1).filter(|i| *i >= min).and_then(shown), shown(hi));
        let whole = word(shown(lo)) && word(shown(hi - 1)) && !word(front) && !word(behind);
        let space = match (front, behind) {
            _ if !whole => None,
            (Some(' '), _) => Some(lo - 1),
            (_, Some(' ')) => Some(lo), // where it stands then
            _ => None,
        };
        self.delete_active_selection(host);
        if let Some(at) = space {
            host.document_mut().delete_range(at, at + 1);
        }
    }

    /// A cursor command ends a block unless `SelectMode (On!)` holds it: then the block grows
    /// or shrinks with the cursor, as in WP 8.1.
    pub(crate) fn before_cursor_command(&mut self, host: &mut dyn MacroHost) {
        if !self.select_mode {
            host.set_selection_anchor(None);
        }
    }

    fn move_by_character(&mut self, host: &mut dyn MacroHost, forward: bool) {
        self.before_cursor_command(host);
        if !host.show_reveal_codes() {
            crate::macro_layout::move_by_character(host.document_mut(), forward);
        } else if forward {
            host.document_mut().move_cursor_right();
        } else {
            host.document_mut().move_cursor_left();
        }
    }

    /// Whether an indent at the cursor has a tab stop to go to; without one WP 8.1 inserts none.
    fn indent_has_stop(host: &mut dyn MacroHost) -> bool {
        let layout = host.laid_out();
        crate::macro_layout::tab_key_place(host.document(), layout.as_deref()).stop.is_some()
    }

    fn move_by_line(&mut self, host: &mut dyn MacroHost, by: LineMove) {
        self.before_cursor_command(host);
        let layout = host.laid_out();
        crate::macro_layout::move_by_line(host.document_mut(), layout.as_deref(), by, &mut self.line_goal);
    }

    /// `EditCopy` and `EditCut`: the codes stay with the text.
    pub(crate) fn copy(&mut self, host: &mut dyn MacroHost, lo: usize, hi: usize) {
        let doc = host.document();
        let (text, copied) = (doc.plain_text_range(lo, hi), doc.copied_range(lo, hi));
        let prefix = if copied.is_plain() { None } else { doc.wpd_prefix().cloned() };
        host.clipboard_set(&text);
        self.appended = false;
        self.copied = Some((text, copied, prefix));
    }

    fn typed_tokens(text: &str) -> impl Iterator<Item = Token> + '_ {
        text.chars().map(|c| match c {
            '\n' => Token::HardReturn,
            '\t' => Token::Tab,
            other => Token::Char(other),
        })
    }

    /// `PosDocTop ()` and `PosLineBegin ()` stand behind the codes that begin the document or
    /// the line and in front of its first letter, tab or alignment code; `PosDocVeryTop ()` and
    /// `PosLineVeryBegin ()` stand in front of the codes (seen in live WP 8.1: `[Bold On]` and
    /// the begin codes of a heading are passed, `[Hd Center on Marg]` is not).
    fn step_over_leading_codes(host: &mut dyn MacroHost) {
        let doc = host.document();
        let tokens = doc.tokens();
        let mut pos = doc.cursor();
        // Between the On and Off codes of a style everything belongs to the style.
        let mut in_style = false;
        // Text WP keeps for its own undo is not there for the cursor, nor are its marks.
        let mut undo = crate::native_table::UndoText::default();
        while let Some(tok) = tokens.get(pos) {
            let code = match tok {
                _ if undo.hides(tok) => true,
                Token::RawFixed { code: 0xF1, .. } => true,
                Token::RawVariable(v) if v.group == 0xDD => {
                    in_style = v.subgroup & 1 == 0;
                    true
                }
                _ if in_style => !tok.is_line_break(),
                Token::AttrOn(_) | Token::AttrOff(_) => true,
                Token::RawVariable(v) => {
                    matches!(v.group, 0xD1..=0xD5 | 0xD8 | 0xD9) && !tok.is_line_break() && v.note_on().is_none()
                }
                tok => tok.is_unseen_mark(),
            };
            if !code {
                break;
            }
            pos += 1;
        }
        host.document_mut().set_cursor(pos);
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
        // In a heading whose style is automatic WP changes the style, block or not.
        let wanted = mode.is_none_or(|on| on != host.document().is_attribute_active(attr));
        let (lo, hi) = sel.unwrap_or((host.document().cursor(), host.document().cursor()));
        if wanted && host.document_mut().switch_in_automatic_style(attr, lo, hi) {
            host.set_selection_anchor(None);
            return;
        }
        if let Some((lo, hi)) = sel {
            self.last_selection = Some((lo, hi));
            let anchor_first = host.selection_anchor() == Some(lo);
            let before = host.document().tokens().len();
            match mode {
                None => host.document_mut().toggle_attribute_over(attr, lo, hi),
                Some(_) => host.document_mut().apply_attribute_to_range(attr, lo, hi),
            }
            // The block stays, with the new codes inside it: WP's next toggle or cursor
            // command goes on with the same block.
            let after = host.document().tokens().len();
            let hi = (hi + after).saturating_sub(before).max(lo);
            let (anchor, cursor) = if anchor_first { (lo, hi) } else { (hi, lo) };
            host.document_mut().set_cursor(cursor);
            host.set_selection_anchor(Some(anchor));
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

    pub(crate) fn exec_command(
        &mut self,
        name: &str,
        raw_args: &[CallArg],
        host: &mut dyn MacroHost,
    ) -> Result<(), MacroError> {
        let lower = name.to_ascii_lowercase();
        // These have the variable of a control or an answer among their arguments, and `Application` has
        // words that are no variables.
        self.unset_allowed = lower.starts_with("xdialog") || matches!(&lower[..], "getstring" | "fileexists" | "directoryexists" | "environmentget" | "discard" | "numstr" | "application");
        let args = self.eval_args(raw_args, host);
        self.unset_allowed = false;
        let mut args = crate::macro_params::in_order(&lower, args?);
        // Where a measurement becomes text it is written with its unit.
        if !matches!(&lower[..], "type" | "typechar" | "macrostatusprompt" | "searchstring" | "replacestring" | "fontsize") && !lower.starts_with("xdialog") {
            args = args.into_iter().map(|(name, value)| (name, value.in_wpu())).collect();
        }
        if let Some(unit) = lower.strip_prefix("select") {
            self.select_unit = match unit {
                "word" => 2,
                "sentence" => 4,
                "paragraph" => 8,
                "page" => 16,
                "rectangle" => 32,
                "tabularcolumn" => 64,
                "all" => 128,
                _ => 1,
            };
        }
        self.complete_paths(&lower, &mut args);
        if self.run_with_variables(&lower, raw_args, &args, host)? {
            return Ok(());
        }
        if lower == "stylecreate" && args.iter().any(|(_, v)| matches!(v, MacroValue::Enum(e) if e.to_ascii_lowercase().starts_with("createfromcurrent"))) {
            // The style begins with the font, the color and the attributes at the cursor.
            let (font, size) = (self.eval_sysvar("font", host).as_string(), self.font_size_here(host));
            crate::macro_more::create_style(&args, host.document_mut(), Some((&font, size)));
            return Ok(());
        }
        // Inside of a note, a header or a style WP 8.1 has no commands for files: the macro ends with a message. What
        // would be saved here is the note and not the document.
        if (self.inside_part || !self.parts.is_empty()) && NOT_IN_PARTS.contains(&&lower[..]) {
            return Err(MacroError::RuntimeError(format!("{name} is not possible inside of a note, a header, a box or a style")));
        }
        // `FootnoteCreate ()` and the like, unless a box or a border is being made.
        let leaves_box = matches!(&lower[..], "boxend" | "boxtexteditend" | "boxcaptioneditend" | "boxcontenteditend" | "boxcaptionedit" | "boxtextedit" | "boxcontentedit");
        if leaves_box && crate::macro_parts::in_box(&self.parts) {
            crate::macro_parts::leave(&mut self.parts, host, true, &mut self.box_text);
            crate::macro_graphics::take_text(&mut self.graphics, self.box_text.take());
        }
        // `Close ()` in a note, a header or the text of a box leaves it, as `SubstructureExit ()` does.
        let named = if matches!(&lower[..], "close" | "closenosave") && !self.parts.is_empty() { "substructureexit" } else { &lower[..] };
        let done = crate::macro_parts::run(&mut self.parts, named, &args, host, &mut self.box_text);
        crate::macro_graphics::take_text(&mut self.graphics, self.box_text.take());
        if done == Some(true) && named == "substructureexit" && crate::macro_graphics::box_is_whole(&self.graphics) && !crate::macro_parts::in_box(&self.parts) {
            crate::macro_graphics::run(&mut self.graphics, "boxend", &[], host.document_mut());
        }
        match done {
            Some(true) => return Ok(()),
            Some(false) => return self.not_found(name),
            None if lower == "substructureexit" && self.graphics.is_none() => return self.not_found(name),
            None => {}
        }
        if let Some((caption, text)) = crate::macro_graphics::text_to_edit(&mut self.graphics, &lower, host.document_mut()) {
            crate::macro_parts::enter_box(&mut self.parts, host, caption, text);
            return Ok(());
        }
        // While a box is edited, the clipboard commands mean the box.
        if matches!(&lower[..], "editcut" | "editcopy" | "selectdelete" | "deletecharnext" | "deletecharprevious") {
            if let Some(at) = crate::macro_graphics::edited_box(&self.graphics) {
                if lower.starts_with("edit") {
                    self.copy(host, at, at + 1);
                }
                if lower != "editcopy" {
                    self.graphics = None;
                    host.document_mut().remove_code(at);
                }
                return Ok(());
            }
        }
        if lower == "columnsdefinition" {
            let list = raw_args.iter().find_map(|a| match &a.expr {
                Expr::List(items) => Some(items),
                _ => None,
            });
            let values = list.into_iter().flatten().map(|e| Ok(self.eval_expr(e, host)?.in_wpu())).collect::<Result<Vec<_>, MacroError>>()?;
            crate::macro_more::define_columns(&args, &values, host);
            return Ok(());
        }
        if crate::macro_tables::run(&lower, &args, host.document_mut(), Self::parse_attr_enum) {
            return Ok(());
        }
        if crate::macro_format::run(&mut self.format, &lower, &args, host, Self::parse_attr_enum) {
            return Ok(());
        }
        if self.selection.run(&lower, &args, host) {
            return Ok(());
        }
        if crate::macro_tables::run_grid(&lower, &args, host) {
            return Ok(());
        }
        if crate::macro_files::run(&mut self.import, &lower, &args, host)? {
            return Ok(());
        }
        if lower == "tocdefine" {
            let list = raw_args.iter().find_map(|a| match &a.expr {
                Expr::List(items) => Some(items),
                _ => None,
            });
            let levels = list.into_iter().flatten().map(|e| self.eval_expr(e, host)).collect::<Result<Vec<_>, _>>()?;
            crate::macro_refs::define_contents(&args, &levels, host);
            return Ok(());
        }
        if crate::macro_refs::run(&mut self.outline, &lower, &args, host) {
            // What is typed next changes the full form, until `SubstructureExit`.
            if lower == "toamark" {
                crate::macro_parts::enter_full_form(&mut self.parts, host);
            }
            return Ok(());
        }

        if !creates_box_from_file(&args) {
            let mut args = args.clone();
            crate::macro_params::in_words(&lower, &mut args);
            if crate::macro_graphics::run(&mut self.graphics, &lower, &args, host.document_mut()) {
                if matches!(&lower[..], "textboxcreate" | "equationcreate") {
                    if let Some((caption, text)) = crate::macro_graphics::text_to_edit(&mut self.graphics, "boxcontentedit", host.document_mut()) {
                        crate::macro_parts::enter_box(&mut self.parts, host, caption, text);
                    }
                }
                return Ok(());
            }
        }
        if self.style_command(&lower, &args, host)? || self.wider(&lower, raw_args, &args, host)? {
            return Ok(());
        }
        match lower.as_str() {
            "application" | "comment" | "macrocommandinserter" | "local" | "global" => {}
            "type" => {
                if let Some(v) = Self::arg(&args, &["text"], 0) {
                    self.delete_active_selection(host);
                    let text = v.as_string();
                    if self.typeover {
                        // A letter takes the place of the next one; a line end is never typed over.
                        for _ in text.chars() {
                            let doc = host.document_mut();
                            let next = doc.tokens().get(doc.cursor()).cloned();
                            if next.is_some_and(|t| matches!(t, Token::Char(_) | Token::ExtendedChar { .. })) {
                                doc.delete_forward();
                            }
                        }
                    }
                    // The hyphen key writes WP's Hyphen code, and so does this command.
                    for (i, part) in text.split('-').enumerate() {
                        if i > 0 {
                            let hyphen = Token::RawSingleByte(crate::codes::HYPH_HARD);
                            host.document_mut().insert_token(hyphen);
                        }
                        host.document_mut().insert_str(part);
                    }
                }
            }
            "defaultunits" => {
                let unit = Self::arg(&args, &["units"], 0).and_then(|u| MeasureUnit::from_name(&u.as_string()));
                self.usual_unit = unit.unwrap_or(MeasureUnit::WpUnits);
            }
            "typeover" => {
                self.typeover = Self::arg(&args, &["state"], 0).map(MacroValue::as_bool).unwrap_or(!self.typeover);
            }
            "selectdelete" => self.delete_block(host),
            "linecenterend" | "endcenteroralignment" => {
                self.delete_active_selection(host);
                host.document_mut().end_aligned_text();
            }
            "stylesystemon" | "styleon" => {
                let sname = Self::arg(&args, &["style", "name"], 0).map(MacroValue::as_string).unwrap_or_default();
                let cursor = host.document().cursor();
                let block = host.selection_anchor().map(|a| (a.min(cursor), a.max(cursor))).filter(|b| b.0 < b.1);
                let named = host.document().styles().into_iter().find(|s| s.name.eq_ignore_ascii_case(&sname));
                let doc = host.document_mut();
                let done = match (named, crate::system_styles::number_of(&sname)) {
                    (Some(def), _) => doc.turn_style_on(def.pid, block),
                    (None, Some(number)) => doc.turn_system_style_on(number, block),
                    (None, None) => false,
                };
                if !done {
                    let what = format!("{} ({sname})", if lower == "styleon" { "StyleOn" } else { "StyleSystemOn" });
                    if !self.unknown_commands.contains(&what) {
                        self.messages.push(format!("unknown command {what}: skipped"));
                        self.unknown_commands.push(what);
                    }
                }
            }
            "insertfilename" | "insertfilenamewithpath" => {
                self.delete_active_selection(host);
                host.document_mut().insert_filename(lower.ends_with("withpath"), None);
            }
            // `SelectDocBottom ()`, `SelectLineBegin ()` and the like: the cursor command of
            // the same name with the block on.
            _ if lower.starts_with("select")
                && matches!(
                    &lower[6..],
                    "doctop" | "docverytop" | "docbottom" | "linebegin" | "lineverybegin" | "lineend" | "lineveryend"
                        | "wordnext" | "wordprevious" | "lineup" | "linedown" | "paragraphnext" | "paragraphprevious"
                ) =>
            {
                if host.selection_anchor().is_none() {
                    let c = host.document().cursor();
                    host.set_selection_anchor(Some(c));
                }
                let held = std::mem::replace(&mut self.select_mode, true);
                let moved = self.exec_command(&format!("Pos{}", &lower[6..]), &[], host);
                self.select_mode = held;
                moved?;
            }
            "posselectbottom" | "posblockbottom" => {
                if let Some(a) = host.selection_anchor() {
                    let c = host.document().cursor();
                    host.set_selection_anchor(Some(a.min(c)));
                    host.document_mut().set_cursor(a.max(c));
                }
            }
            "hardreturn" | "hrt" => {
                self.delete_active_selection(host);
                host.document_mut().press_enter_key();
            }
            "tabkey" if host.document().table_context_at_cursor().is_some() => {
                host.document_mut().table_move_next_cell(true);
            }
            "tab" | "tabinsert" | "tabkey" => {
                self.delete_active_selection(host);
                let layout = host.laid_out();
                let place = crate::macro_layout::tab_key_place(host.document(), layout.as_deref());
                host.document_mut().press_tab_key(place);
            }
            "shifttabkey" => {
                host.document_mut().insert_tab_action(crate::codes::TabAction::BackTab);
            }
            "hardspace" => {
                self.delete_active_selection(host);
                host.document_mut().insert_token(Token::HardSpace);
            }
            "hardpagebreak" | "hardpage" | "hardpagebreakkey" => {
                self.delete_active_selection(host);
                let token = host.document().break_token_at_cursor();
                host.document_mut().insert_token(token);
            }
            "hardpagebreakinsert" => {
                self.delete_active_selection(host);
                host.document_mut().insert_token(Token::HardPage);
            }
            "indent" | "paragraphindent" => {
                self.delete_active_selection(host);
                if Self::indent_has_stop(host) {
                    host.document_mut()
                        .insert_token(Token::RawVariable(RawVariableFunction::hard_left_indent()));
                }
            }
            "deletecharprevious" | "backspace" => {
                if host.selection_anchor().is_some_and(|a| a != host.document().cursor()) {
                    self.delete_block(host);
                } else if host.show_reveal_codes() || crate::macro_layout::step_to_letter(host.document_mut(), false) {
                    host.document_mut().delete_backward();
                }
            }
            "deletecharnext" | "delete" => {
                if host.selection_anchor().is_some_and(|a| a != host.document().cursor()) {
                    self.delete_block(host);
                } else if host.show_reveal_codes() || crate::macro_layout::step_to_letter(host.document_mut(), true) {
                    host.document_mut().delete_forward();
                }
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
                    // WP's command has no size; ours takes one by its name, in points.
                    let sz = args.iter().find(|a| a.0.as_deref() == Some("size")).map(|a| (a.1.as_f64() * 50.0).round() as u32);
                    let old = (self.eval_sysvar("font", host).as_string(), self.font_size_here(host));
                    self.format_block(host, |doc| { doc.insert_font_face(&fam.as_string(), sz); }, |doc| { doc.insert_font_face(&old.0, sz.map(|_| old.1)); });
                }
            }
            "fontsize" => {
                if let Some(v) = Self::arg(&args, &["fontsize", "size"], 0) {
                    // WP 8.1 cuts a measurement to whole WP units and then takes the next tenth of a point:
                    // `14p` is 14 points, `334w` is 20.1. A number without a unit is in WP units.
                    let units = v.as_f64().trunc().clamp(0.0, 1e6) as u32;
                    let sz_50pt = (units * 3).div_ceil(5) * 5;
                    let old = self.font_size_here(host);
                    if sz_50pt == old && host.selection_anchor().is_none() {
                        return Ok(()); // WP writes no code for the size that is there
                    }
                    self.format_block(host, |doc| doc.insert_font_size(sz_50pt.max(50)), |doc| doc.insert_font_size(old));
                }
            }
            "highlightcolor" => {
                let (rgb, shade) = self.highlight;
                let part = |names: &[&str], at: usize, old: u8, max: i64| {
                    Self::arg(&args, names, at).map_or(old, |v| v.as_i64().clamp(0, max) as u8)
                };
                self.highlight = (
                    [
                        part(&["red", "r"], 0, rgb[0], 255),
                        part(&["green", "g"], 1, rgb[1], 255),
                        part(&["blue", "b"], 2, rgb[2], 255),
                    ],
                    part(&["shade"], 3, shade, 100),
                );
            }
            "highlighttoggle" | "highlightremove" => {
                let color = (lower == "highlighttoggle").then_some(self.highlight);
                let cursor = host.document().cursor();
                let selected = host.selection_anchor().map(|a| (a.min(cursor), a.max(cursor)));
                let selected = selected.filter(|(lo, hi)| lo != hi);
                if let Some((lo, hi)) = selected {
                    self.last_selection = selected;
                    host.set_selection_anchor(None);
                    host.document_mut().set_highlight(lo, hi, color);
                } else if color.is_none() {
                    if let Some(r) = host.document().highlight_at(cursor) {
                        host.document_mut().set_highlight(r.start, r.end, None);
                    }
                }
            }
            "textcolor" => {
                // WP's first parameter is the name of the color, which can be left empty; three numbers
                // alone are the older form of this engine.
                let first = usize::from(args.len() > 3 || matches!(args.first(), Some((None, v)) if !matches!(v, MacroValue::Int(_) | MacroValue::Float(_))));
                let part = |names: &[&str], at: usize| Self::arg(&args, names, first + at).map_or(0, |v| v.as_i64().clamp(0, 255) as u8);
                let [r, g, b] = [part(&["red", "r"], 0), part(&["green", "g"], 1), part(&["blue", "b"], 2)];
                let doc = host.document();
                let end = host.selection_anchor().map_or(doc.cursor(), |a| a.max(doc.cursor()));
                let old = (0..end).rev().find_map(|i| match doc.tokens().get(i) {
                    Some(Token::RawVariable(v)) => v.text_color_rgb(),
                    _ => None,
                });
                let [or, og, ob] = old.unwrap_or_default();
                self.format_block(host, |doc| doc.insert_text_color(r, g, b), |doc| doc.insert_text_color(or, og, ob));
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
            "justifyleft" | "justifycenter" | "justifyright" | "justifyfull" | "justifyall" => {
                let j = match &lower[7..] {
                    "center" => Justification::Center,
                    "right" => Justification::Right,
                    "full" => Justification::Full,
                    "all" => Justification::All,
                    _ => Justification::Left,
                };
                // WP 8.1 puts the code at the start of the paragraph, wherever the cursor is in
                // it (docs/re/10).
                let doc = host.document_mut();
                let (at, len) = (doc.cursor(), doc.tokens().len());
                doc.move_cursor_line_start();
                doc.insert_justification(j);
                let added = doc.tokens().len() - len;
                doc.set_cursor(at + added);
            }
            "linespacing" => {
                if let Some(v) = Self::arg(&args, &["spacing"], 0) {
                    // WP puts the code at the start of the paragraph.
                    let spacing = (v.as_f64().clamp(0.5, 8.0) * 65_536.0).round() as u32;
                    host.document_mut().insert_paragraph_code(crate::codes::RawVariableFunction::line_spacing(spacing));
                }
            }
            "hangingindent" | "paragraphhangingindent" => {
                match Self::indent_has_stop(host) {
                    true => host.document_mut().insert_hanging_indent(),
                    false => host.document_mut().insert_tab_action(crate::codes::TabAction::BackTab),
                }
            }
            "indentleftright" | "doubleindent" => {
                if Self::indent_has_stop(host) {
                    host.document_mut()
                        .insert_tab_action(crate::codes::TabAction::DoubleIndent);
                }
            }
            "backtab" => {
                host.document_mut()
                    .insert_tab_action(crate::codes::TabAction::BackTab);
            }
            // Under centre justification WP writes no code for Center, and under right
            // justification none for Flush Right (live: `JustifyRight ()`, `one`,
            // `LineFlushRight ()`, `two` gave `[Just]onetwo`).
            "center" | "linecenter" if host.document().justification_code_at(host.document().cursor()) == Some(2) => {}
            "flushright" | "lineflushright" if host.document().justification_code_at(host.document().cursor()) == Some(3) => {}
            "center" | "linecenter" => {
                host.document_mut()
                    .insert_tab_action(crate::codes::TabAction::CenterOnMargins {
                        dot_leader: false,
                    });
            }
            "flushright" | "lineflushright" => {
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
                    // A hard tab, as from the dialog Other Codes.
                    _ if !dot => return Ok(host.document_mut().insert_hard_left_tab()),
                    _ => crate::codes::TabAction::LeftTab { dot_leader: true },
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
            "underlinespaces" | "underlinetabs" | "kerning" => {
                if let Some(on) = Self::arg(&args, &["state"], 0).map(MacroValue::as_bool) {
                    match lower.as_str() {
                        "kerning" => host.document_mut().insert_kerning(on),
                        name => host.document_mut().insert_underline_gaps(name == "underlinetabs", on),
                    }
                }
            }
            "thousandsseparator" => {
                let arg = Self::arg(&args, &["character"], 0).map(MacroValue::as_string);
                if let Some(ch) = arg.and_then(|s| s.chars().next()) {
                    host.document_mut().insert_thousands_separator(ch);
                }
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
            "softhyphen" | "hyphensoft" => {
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
                        "2" | "advancefromleftedge" | "fromleftedge" | "advancetoposition" => {
                            crate::codes::AdvanceKind::FromLeftEdge
                        }
                        "3" | "advanceup" | "up" => crate::codes::AdvanceKind::Up,
                        "5" | "advancefromtop" | "advancefromtopedge" | "fromtop" | "advancetoline" => {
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
                    host.document_mut().insert_margin(tok);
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
                    host.document_mut().header_off(kind);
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
                    host.document_mut().insert_page_number_method(number_method(&v.as_string()));
                }
            }
            "secondarypagenumbermethod" | "chapternumbermethod" | "volumenumbermethod"
            | "pagenumbertotalpagesmethod" => {
                if let Some(v) = Self::arg(&args, &["numberingmethod", "method"], 0) {
                    let method = number_method(&v.as_string());
                    let doc = host.document_mut();
                    match part_number_command(&lower) {
                        Some((Some(part), _)) => doc.insert_part_number_code(Some(part), PartNumberOp::Method(method)),
                        _ => doc.insert_token(Token::RawVariable(
                            RawVariableFunction::total_pages_method_code(method),
                        )),
                    }
                }
            }
            "pagenumber" | "secondarypagenumber" | "chapternumber" | "volumenumber" => {
                if let (Some((part, _)), Some(v)) = (
                    part_number_command(&lower),
                    Self::arg(&args, &["page", "chapter", "volume"], 0),
                ) {
                    let value = v.as_i64().clamp(i64::from(part.is_none()), i64::from(u16::MAX)) as u16;
                    host.document_mut().insert_part_number_code(part, PartNumberOp::Set(value));
                }
            }
            "pagenumberincrement" | "secondarypagenumberincrement" | "chapternumberincrement"
            | "volumenumberincrement" | "pagenumberdecrement" | "secondarypagenumberdecrement"
            | "chapternumberdecrement" | "volumenumberdecrement" => {
                if let Some((part, action)) = part_number_command(&lower) {
                    let op = if action == "increment" { PartNumberOp::Increase } else { PartNumberOp::Decrease };
                    host.document_mut().insert_part_number_code(part, op);
                }
            }
            "pagenumberdisplay" | "secondarypagenumberdisplay" | "chapternumberdisplay"
            | "volumenumberdisplay" | "pagenumbertotalpagesdisplay" => {
                let kind = match part_number_command(&lower) {
                    Some((Some(part), _)) => InlineNumberKind::Part(part),
                    Some((None, "display")) => InlineNumberKind::PageNumber,
                    _ => InlineNumberKind::TotalPages,
                };
                host.document_mut().insert_inline_number(kind);
            }
            "pagenumberset" => {
                if let Some(v) = Self::arg(&args, &["value"], 0) {
                    host.document_mut()
                        .insert_new_page_number(v.as_i64().max(1) as u16);
                }
            }
            "pagenumberformat" => {
                if let Some(v) = Self::arg(&args, &["format"], 0) {
                    // The code for the page number in a macro's text, and its place in the format.
                    let text = (0xF920..=0xF926).fold(v.as_string(), |text, n| {
                        text.replace(crate::find_codes::code_char(n), &char::from_u32(n.into()).map(String::from).unwrap_or_default())
                    });
                    host.document_mut().insert_page_number_format(&text);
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
                let doc = host.document_mut();
                let created = doc.insert_table(cols, rows, None, &cells, None);
                if created {
                    doc.enter_new_table();
                }
            }
            "columnsdefine" => {
                let n = Self::arg(&args, &["columns", "cols"], 0).map(|v| v.as_i64().clamp(2, 16) as u8).unwrap_or(2);
                let ctype = Self::arg(&args, &["type"], 1)
                    .map(|v| match v.as_string().to_ascii_lowercase().as_str() {
                        "balanced" | "balancednewspaper" => ColumnType::BalancedNewspaper,
                        "parallel" => ColumnType::Parallel,
                        "parallelblockprotect" => ColumnType::ParallelBlockProtect,
                        _ => ColumnType::Newspaper,
                    })
                    .unwrap_or(ColumnType::Newspaper);
                let gutter = Self::arg(&args, &["spacing", "gutter"], 2)
                    .map(val_to_wpu)
                    .unwrap_or(Wpu(600));
                host.document_mut()
                    .insert_columns_define(ctype, n, gutter.0, None, 0x0001_0000);
            }
            "subdividepage" => {
                let count = |names, at| {
                    Self::arg(&args, names, at).map_or(1, |v| v.as_i64().clamp(1, 255) as u8)
                };
                let (cols, rows) = (count(&["columns"], 0), count(&["rows"], 1));
                host.document_mut().insert_subdivided_page(cols, rows);
            }
            "subdividepageoff" => host.document_mut().insert_subdivided_page(1, 1),
            "labelsselect" => {
                let name = Self::arg(&args, &["labelname", "name"], 1).map(MacroValue::as_string);
                let form = LabelPreset::from_name(&name.unwrap_or_default()).spec().form();
                host.document_mut().insert_labels(Some(&form));
            }
            "labelsoff" => host.document_mut().insert_labels(None),
            "columnsoff" => host.document_mut().insert_columns_off(),
            "hardcolumnbreak" | "columnbreak" => host.document_mut().insert_column_break(),
            "heading" => {
                let lvl = Self::arg(&args, &["level"], 0).map(|v| v.as_i64().clamp(1, 5) as u8).unwrap_or(1);
                let pid = host.document_mut().ensure_builtin_heading_style(lvl);
                let (lo, hi) = host.document().line_token_bounds(host.document().cursor());
                host.document_mut().apply_style_to_range(pid, lo, hi);
            }
            // What WP shows on the screen while a macro plays does not change the document.
            "display" | "macrostatusprompt" => {}
            "posdoctop" | "posdocverytop" => {
                self.before_cursor_command(host);
                host.document_mut().move_cursor_doc_start();
                if lower == "posdoctop" {
                    Self::step_over_leading_codes(host);
                }
            }
            "posdocbottom" => {
                self.before_cursor_command(host);
                host.document_mut().move_cursor_doc_end();
            }
            "poslinebeg" | "poslinebegin" | "poslineverybegin" | "poslineverybeg" => {
                self.move_by_line(host, LineMove::Start);
                if !lower.starts_with("poslinevery") {
                    Self::step_over_leading_codes(host);
                }
            }
            "poslineend" | "poslineveryend" => {
                self.move_by_line(host, LineMove::End);
            }
            "poscharprevious" => {
                self.move_by_character(host, false);
            }
            "poscharnext" => {
                self.move_by_character(host, true);
            }
            "poswordprevious" => {
                self.before_cursor_command(host);
                host.document_mut().move_cursor_word_left();
            }
            "poswordnext" => {
                self.before_cursor_command(host);
                host.document_mut().move_cursor_word_right();
            }
            "poslineup" => {
                self.move_by_line(host, LineMove::Up);
            }
            "poslinedown" => {
                self.move_by_line(host, LineMove::Down);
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
                self.select_mode = on;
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
            // The cursor goes to that end of the block; the block stays as it is.
            "posselecttop" | "posblocktop" => {
                if let Some(a) = host.selection_anchor() {
                    let c = host.document().cursor();
                    host.set_selection_anchor(Some(a.max(c)));
                    host.document_mut().set_cursor(a.min(c));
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
                if self.selection.copy(host, true) {
                    self.select_mode = false;
                } else if let Some(a) = host.selection_anchor() {
                    let c = host.document().cursor();
                    self.copy(host, a.min(c), a.max(c));
                    self.delete_block(host);
                }
            }
            "editcopy" => {
                let text = !self.selection.copy(host, false);
                if let Some(a) = host.selection_anchor().filter(|_| text) {
                    let c = host.document().cursor();
                    self.copy(host, a.min(c), a.max(c));
                }
            }
            "editpaste" | "editpastesimple" | "pastespecial" => {
                // `PasteSpecial` pastes everything, the text alone or the codes alone.
                let kind = args.first().map(|(_, v)| v.as_string().trim_end_matches('!').to_ascii_lowercase());
                let only = match kind.as_deref() {
                    Some("onlytext" | "1") => Some(true),
                    Some("onlyfunctions" | "2") => Some(false),
                    _ => (lower == "editpastesimple").then_some(true),
                };
                let text = host.clipboard_get();
                // A box alone has no text, but there is something to paste.
                let codes = matches!(&self.copied, Some((of, copied, _)) if *of == text && !copied.is_plain());
                if !text.is_empty() || codes {
                    self.delete_active_selection(host);
                    if only.is_none() && self.selection.paste(host) {
                        return Ok(());
                    }
                    // A word gets a space where it would touch another, but not what `Append` has put together.
                    let start = (!self.appended).then(|| host.document().cursor());
                    match &self.copied {
                        Some((of, copied, prefix)) if *of == text && only == Some(false) => {
                            let codes: crate::CopiedText =
                                copied.iter().filter(|t| t.to_plain_text().is_none() && !matches!(t, Token::AttrOn(_) | Token::AttrOff(_))).collect();
                            host.document_mut().insert_copied_from(prefix.as_ref(), &codes);
                        }
                        _ if only == Some(false) => {}
                        _ if only == Some(true) => {
                            let text: crate::CopiedText = Self::typed_tokens(&text).collect();
                            host.document_mut().insert_copied_from(None, &text);
                        }
                        Some((of, copied, prefix)) if *of == text => {
                            host.document_mut().insert_copied_from(prefix.as_ref(), copied);
                        }
                        _ => {
                            let text: crate::CopiedText = Self::typed_tokens(&text).collect();
                            host.document_mut().insert_copied_from(None, &text);
                        }
                    }
                    if let Some(start) = start {
                        crate::space_pasted_words(host.document_mut(), start);
                    }
                }
            }
            "searchstring" => {
                if let Some(v) = Self::arg(&args, &["strgtolookfor", "strgtofind", "find", "text"], 0) {
                    self.search_string = v.as_string();
                }
            }
            "replacestring" => {
                if let Some(v) = Self::arg(&args, &["rplcstrg", "strgtoreplace", "replace", "text"], 0) {
                    self.replace_string = v.as_string();
                }
            }
            "searchnext" | "searchprevious" => self.search(lower == "searchprevious", host)?,
            "searchcasesensitive" | "searchfindwholewordsonly" | "searchinselection" => {
                let on = Self::arg(&args, &["state"], 0).is_none_or(MacroValue::as_bool);
                let set = &mut self.search;
                *match lower.as_str() {
                    "searchcasesensitive" => &mut set.case_sensitive,
                    "searchfindwholewordsonly" => &mut set.whole_word,
                    _ => &mut set.in_selection,
                } = on;
            }
            "matchselection" => self.search.place = MatchPlace::Select,
            "matchextendselection" => self.search.place = MatchPlace::Extend,
            "matchpositionbefore" => self.search.place = MatchPlace::Before,
            "matchpositionafter" => self.search.place = MatchPlace::After,
            "searchwrap" => self.search.wrap = Self::arg(&args, &["state"], 0).is_none_or(MacroValue::as_bool),
            // Yes or No; then the attributes, the name of the font and its family, or the size.
            "matchwithattributes" | "matchwithfont" | "matchwithfontsize" | "replacewithattributes" | "replacewithfont" | "replacewithfontsize" => {
                let on = Self::arg(&args, &["state"], 0).is_none_or(MacroValue::as_bool);
                let format = if lower.starts_with("match") { &mut self.search.like } else { &mut self.search.new };
                let value = args.get(1).map(|a| &a.1).filter(|_| on);
                if lower.ends_with("attributes") {
                    let given = args.iter().skip(1).filter(|_| on);
                    format.attributes = given.filter_map(|a| Self::parse_attr_enum(&a.1)).collect();
                } else if lower.ends_with("size") {
                    format.size = value.map(|v| (v.as_f64() * 3.0).round() as u32);
                } else {
                    format.font = value.map(MacroValue::as_string).filter(|f| !f.is_empty());
                }
            }
            "matchlimit" => {
                let on = Self::arg(&args, &["state"], 0).is_none_or(MacroValue::as_bool);
                self.search.limit = args.get(1).filter(|_| on).map(|a| a.1.as_i64().max(0) as usize);
            }
            "notfound" => {
                self.not_found_off = Self::arg(&args, &["state"], 0).is_some_and(|v| v.as_string().to_ascii_lowercase().starts_with("off"));
            }
            "undo" | "redo" => {
                // WP stops with a message when there is nothing left to take back.
                if !self.undo.as_mut().is_some_and(|u| u.step(lower == "undo", host)) {
                    host.log_message(&format!("{name}: there is nothing to {}", if lower == "undo" { "take back" } else { "do again" }));
                }
            }
            "blockoff" => host.set_selection_anchor(None),
            // Only the person starts programs.
            "appexecute" => self.messages.push(format!("AppExecute: {} was not started", Self::arg(&args, &["commandline"], 0).map(MacroValue::as_string).unwrap_or_default())),
            "replacecurrent" => {
                // Without a block the text comes in at the cursor.
                let c = host.document().cursor();
                let a = host.selection_anchor().unwrap_or(c);
                host.set_selection_anchor(None);
                let (like, new) = (&self.search.like, &self.search.new);
                host.document_mut().replace_formatted(a.min(c), a.max(c), &self.replace_string, like, new);
                self.replacements += 1;
            }
            "replaceall" | "replaceforward" | "replacebackward" => {
                let from = match &lower[7..] {
                    "all" => ReplaceFrom::Start,
                    "forward" => ReplaceFrom::CursorOn,
                    _ => ReplaceFrom::CursorBack,
                };
                let set = &self.search;
                let opts = FindOptions { case_sensitive: set.case_sensitive, whole_word: set.whole_word, ..Default::default() };
                let texts = (&self.search_string[..], &self.replace_string[..]);
                let n = host.document_mut().replace_matches(texts, (&set.like, &set.new), from, opts, set.limit);
                host.set_selection_anchor(None);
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
            // ---- Phase 9 M1: Typography, Layout, Navigation, Editing ----
            "wpchar" | "typechar" => {
                let set = Self::arg(&args, &["set", "charset"], 0)
                    .map(|v| v.as_i64().clamp(0, 14) as u8)
                    .unwrap_or(0);
                let ch = Self::arg(&args, &["char", "character", "code"], 1)
                    .map(|v| v.as_i64().clamp(0, 255) as u8)
                    .unwrap_or(0);
                host.document_mut().insert_wp_char(set, ch);
            }
            "pospagenext" | "pospagetop" => {
                let dl = layout_document_pages(host.document(), &FallbackMetrics, &LayoutOptions::default());
                let cur_p = dl.cursor.map(|c| c.page_index).unwrap_or(0);
                let target_p = if lower == "pospagenext" { cur_p + 1 } else { cur_p };
                if let Some(p) = dl.pages.get(target_p) {
                    if let Some(l) = p.lines.first() {
                        if let Some(g) = l.glyphs.first() {
                            host.set_selection_anchor(None);
                            host.document_mut().set_cursor(g.token_index);
                        }
                    }
                }
            }
            "pospageprevious" => {
                let dl = layout_document_pages(host.document(), &FallbackMetrics, &LayoutOptions::default());
                let cur_p = dl.cursor.map(|c| c.page_index).unwrap_or(0);
                if cur_p > 0 {
                    if let Some(p) = dl.pages.get(cur_p - 1) {
                        if let Some(l) = p.lines.first() {
                            if let Some(g) = l.glyphs.first() {
                                host.set_selection_anchor(None);
                                host.document_mut().set_cursor(g.token_index);
                            }
                        }
                    }
                }
            }
            "posgoto" => {
                let target = Self::arg(&args, &["page", "target", "value"], 0)
                    .map(|v| v.as_i64().max(1) as usize)
                    .unwrap_or(1);
                let dl = layout_document_pages(host.document(), &FallbackMetrics, &LayoutOptions::default());
                if let Some(p) = dl.pages.get(target - 1) {
                    if let Some(l) = p.lines.first() {
                        if let Some(g) = l.glyphs.first() {
                            host.set_selection_anchor(None);
                            host.document_mut().set_cursor(g.token_index);
                        }
                    }
                }
            }
            "posparagraphprevious" => {
                self.before_cursor_command(host);
                let doc = host.document_mut();
                let min = doc.min_cursor();
                let mut i = doc.cursor();
                if i > min {
                    i -= 1;
                }
                while i > min && !matches!(doc.tokens().get(i - 1).map(Token::typed).as_deref(), Some(Token::HardReturn | Token::HardPage)) {
                    i -= 1;
                }
                doc.set_cursor(i);
            }
            "posparagraphnext" => {
                self.before_cursor_command(host);
                let doc = host.document_mut();
                let len = doc.tokens().len();
                let mut i = doc.cursor();
                while i < len {
                    let is_brk = matches!(doc.tokens().get(i).map(Token::typed).as_deref(), Some(Token::HardReturn | Token::HardPage));
                    i += 1;
                    if is_brk {
                        break;
                    }
                }
                doc.set_cursor(i);
            }
            "deletewordprevious" => {
                let cur = host.document().cursor();
                let min = host.document().min_cursor();
                let mut s = cur;
                while s > min && matches!(host.document().tokens().get(s - 1), Some(Token::Char(' '))) {
                    s -= 1;
                }
                while s > min && matches!(host.document().tokens().get(s - 1), Some(Token::Char(c)) if !c.is_whitespace()) {
                    s -= 1;
                }
                if s < cur {
                    host.document_mut().delete_range(s, cur);
                }
            }
            "deleteline" => {
                let (s, e) = host.document().line_token_bounds(host.document().cursor());
                if s < e {
                    host.document_mut().delete_range(s, e);
                }
            }
            "selectparagraph" => {
                // With its hard return.
                let doc = host.document();
                let (s, mut e) = doc.line_token_bounds(doc.cursor());
                e += usize::from(doc.tokens().get(e).is_some_and(|t| t.is_paragraph_end()));
                host.set_selection_anchor((s != e).then_some(s));
                host.document_mut().set_cursor(e);
            }
            "selectpage" => {
                let dl = layout_document_pages(host.document(), &FallbackMetrics, &LayoutOptions::default());
                let cur_p = dl.cursor.map(|c| c.page_index).unwrap_or(0);
                if let Some(p) = dl.pages.get(cur_p) {
                    let s = p.lines.first().and_then(|l| l.glyphs.first()).map(|g| g.token_index);
                    let e = p.lines.last().and_then(|l| l.glyphs.last()).map(|g| g.token_index + 1);
                    if let (Some(lo), Some(hi)) = (s, e) {
                        host.set_selection_anchor(Some(lo));
                        host.document_mut().set_cursor(hi);
                    }
                }
            }
            "datetext" => {
                let format = host.document().date_format_at_cursor();
                let d = match host.fixed_date() {
                    Some(d) => d.to_string(),
                    None => DateTime::now().format(&format),
                };
                host.document_mut().insert_str(&d);
            }
            "datecode" => {
                let now = host.fixed_date().and_then(DateTime::parse).unwrap_or_else(DateTime::now);
                host.document_mut().insert_date_code(&now);
            }
            "dateformat" => {
                let format = Self::arg(&args, &["format", "dateformat"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let items = date_format_from_text(&format);
                if !items.is_empty() {
                    host.document_mut().insert_date_format(&items);
                }
            }
            "documentsummaryset" => {
                let mut sum = host.document().document_summary().unwrap_or_default();
                if let Some(v) = Self::arg(&args, &["title", "name", "descriptivename"], 0) {
                    sum.descriptive_name = v.as_string();
                }
                if let Some(v) = Self::arg(&args, &["subject"], 1) {
                    sum.subject = v.as_string();
                }
                if let Some(v) = Self::arg(&args, &["author"], 2) {
                    sum.author = v.as_string();
                }
                if let Some(v) = Self::arg(&args, &["typist"], 3) {
                    sum.typist = v.as_string();
                }
                if let Some(v) = Self::arg(&args, &["account"], 4) {
                    sum.account = v.as_string();
                }
                if let Some(v) = Self::arg(&args, &["keywords"], 5) {
                    sum.keywords = v.as_string();
                }
                if let Some(v) = Self::arg(&args, &["abstract"], 6) {
                    sum.abstract_text = v.as_string();
                }
                host.document_mut().set_document_summary(&sum);
            }
            "tabset" => {
                let mut def = TabSetDef {
                    relative: true,
                    origin_wpu: 0,
                    stops: Vec::new(),
                };
                if let Some(Expr::List(items)) = raw_args.get(1).map(|a| &a.expr) {
                    // WP's own form: `TabSet (Relative!; {2i; TabCenter!; 3i; TabRightDot!})`. The
                    // places count from the left edge of the paper, also for Relative!.
                    let values = items.iter().map(|e| self.eval_expr(e, host)).collect::<Result<Vec<_>, _>>()?;
                    for pair in values.chunks(2) {
                        let kind = pair.get(1).map(|k| k.as_string().to_ascii_lowercase()).unwrap_or_default();
                        def.stops.push(TabStop {
                            pos_wpu: val_to_wpu(&pair[0]).0.clamp(0, i32::from(u16::MAX)) as u16,
                            align: match kind.trim_end_matches("dot") {
                                "tabcenter" => TabAlign::Center,
                                "tabright" => TabAlign::Right,
                                "tabdecimal" => TabAlign::Decimal,
                                _ => TabAlign::Left,
                            },
                            dot_leader: kind.ends_with("dot"),
                        });
                    }
                    def.relative = !args.first().is_some_and(|(_, v)| v.as_string().eq_ignore_ascii_case("absolute"));
                    if def.relative {
                        def.origin_wpu = host.document().page().margin_left.0.clamp(0, i32::from(u16::MAX)) as u16;
                    }
                } else if let Some(v) = Self::arg(&args, &["position", "pos"], 0) {
                    let pos = val_to_wpu(v).0.clamp(0, u16::MAX as i32) as u16;
                    let align = Self::arg(&args, &["type", "align"], 1)
                        .map(|a| match a.as_string().to_ascii_lowercase().as_str() {
                            "center" => TabAlign::Center,
                            "right" => TabAlign::Right,
                            "decimal" => TabAlign::Decimal,
                            _ => TabAlign::Left,
                        })
                        .unwrap_or(TabAlign::Left);
                    let dot_leader = Self::arg(&args, &["dotleader", "dots"], 2)
                        .map(MacroValue::as_bool)
                        .unwrap_or(false);
                    def.stops.push(TabStop {
                        pos_wpu: pos,
                        align,
                        dot_leader,
                    });
                } else {
                    def = TabSetDef::default();
                }
                host.document_mut().insert_tab_set(&def);
            }
            "keeptogether" => {
                let lines = Self::arg(&args, &["lines"], 0)
                    .map(|v| v.as_i64().clamp(0, 255) as u8)
                    .unwrap_or(0);
                if lines > 0 {
                    host.document_mut().insert_cond_eop(lines);
                } else {
                    let on = Self::arg(&args, &["state"], 0)
                        .map(MacroValue::as_bool)
                        .unwrap_or(true);
                    host.document_mut().insert_block_protect(on);
                }
            }
            "delaycodes" => {
                let pages = Self::arg(&args, &["pages"], 0)
                    .map(|v| v.as_i64().clamp(1, 999) as u16)
                    .unwrap_or(1);
                let txt = Self::arg(&args, &["text"], 1)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let toks: Vec<Token> = txt.chars().map(Token::Char).collect();
                host.document_mut().insert_delay_codes(pages, &toks);
            }
            // ---- Phase 9 M2: Notes, Watermarks, Comments, Bookmarks, Links, Outlines, Lists, Compare ----
            "footnotecreate" => {
                let text = Self::arg(&args, &["text"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let toks: Vec<Token> = text.chars().map(Token::Char).collect();
                host.document_mut().insert_footnote(&toks);
            }
            "footnotenumberset" => {
                let n = Self::arg(&args, &["number", "value"], 0)
                    .map(|v| v.as_i64().clamp(1, 65535) as u16)
                    .unwrap_or(1);
                host.document_mut().set_note_number(NoteKind::Footnote, n);
            }
            "endnotecreate" => {
                let text = Self::arg(&args, &["text"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let toks: Vec<Token> = text.chars().map(Token::Char).collect();
                host.document_mut().insert_endnote(&toks);
            }
            "endnotenumberset" => {
                let n = Self::arg(&args, &["number", "value"], 0)
                    .map(|v| v.as_i64().clamp(1, 65535) as u16)
                    .unwrap_or(1);
                host.document_mut().set_note_number(NoteKind::Endnote, n);
            }
            "endnoteplacement" => {
                let restart = Self::arg(&args, &["restart"], 0)
                    .map(MacroValue::as_bool)
                    .unwrap_or(false);
                host.document_mut().insert_endnote_placement(restart);
            }
            "watermarka" | "watermarkb" => {
                let kind = if lower == "watermarkb" {
                    WatermarkKind::WatermarkB
                } else {
                    WatermarkKind::WatermarkA
                };
                let text = Self::arg(&args, &["text"], 0).map(MacroValue::as_string).unwrap_or_default();
                if text.trim_end_matches('!').eq_ignore_ascii_case("off") {
                    host.document_mut().watermark_off(kind);
                    return Ok(());
                }
                let shading = Self::arg(&args, &["shading", "percent"], 1)
                    .map(|v| v.as_i64().clamp(1, 100) as u8);
                let toks: Vec<Token> = text.chars().map(Token::Char).collect();
                host.document_mut()
                    .insert_watermark(kind, HeaderFooterOccurrence::Every, &toks, shading.or(Some(25)));
            }
            "commentcreate" => {
                let text = Self::arg(&args, &["text"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let toks: Vec<Token> = text.chars().map(Token::Char).collect();
                host.document_mut().insert_comment(&toks);
            }
            "bookmarkcreate" => {
                let name = Self::arg(&args, &["name"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_else(|| "Bookmark".to_string());
                host.document_mut().insert_bookmark(&name);
            }
            "bookmarkfind" => {
                if let Some(v) = Self::arg(&args, &["name"], 0) {
                    if let Some(pos) = host.document().find_bookmark(&v.as_string()) {
                        host.set_selection_anchor(None);
                        host.document_mut().set_cursor(pos);
                    }
                }
            }
            "bookmarkdelete" => {
                if let Some(v) = Self::arg(&args, &["name"], 0) {
                    host.document_mut().delete_bookmark(&v.as_string());
                }
            }
            "quickmarkset" => {
                host.document_mut().set_quickmark();
            }
            "quickmarkfind" => {
                if let Some(pos) = host.document().find_quickmark() {
                    host.set_selection_anchor(None);
                    host.document_mut().set_cursor(pos);
                }
            }
            "hyperlinkcreate" => {
                let target = Self::arg(&args, &["url", "target", "document"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let label = Self::arg(&args, &["label", "text"], 1)
                    .map(MacroValue::as_string)
                    .unwrap_or_else(|| target.clone());
                let bookmark = Self::arg(&args, &["bookmark"], 2)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                host.document_mut().insert_hyperlink(
                    &HyperlinkDef {
                        target,
                        bookmark,
                    },
                    &label,
                );
            }
            "outlinedefine" => {
                let preset = Self::arg(&args, &["style", "preset", "name"], 0)
                    .and_then(|v| OutlinePreset::from_name(&v.as_string()))
                    .unwrap_or(OutlinePreset::Outline);
                host.document_mut().insert_outline_define(preset, None);
            }
            "outlineitem" => {
                let lvl = Self::arg(&args, &["level"], 0)
                    .map(|v| v.as_i64().clamp(1, 8) as u8)
                    .unwrap_or(1);
                let marker = Self::arg(&args, &["marker", "text"], 1)
                    .map(MacroValue::as_string)
                    .unwrap_or_else(|| format!("{lvl}."));
                host.document_mut().insert_outline_item(lvl, false, &marker);
            }
            "bulletinsert" => {
                let lvl = Self::arg(&args, &["level"], 0)
                    .map(|v| v.as_i64().clamp(1, 8) as u8)
                    .unwrap_or(1);
                host.document_mut().insert_bullet_item(lvl);
            }
            "outlinefamilyhide" => {
                host.document_mut().hide_outline_family();
            }
            "outlinefamilyshow" => {
                host.document_mut().show_outline_family();
            }
            "outlinehideshowingbodytext" => {
                host.document_mut().toggle_outline_body_text();
            }
            "outlinepromote" => {
                host.document_mut().promote_outline_at_cursor();
            }
            "outlinedemote" => {
                host.document_mut().demote_outline_at_cursor();
            }
            "counterdefine" => {
                let name = Self::arg(&args, &["name"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_else(|| "Counter".to_string());
                let levels = Self::arg(&args, &["levels"], 1)
                    .map(|v| v.as_i64().clamp(1, 5) as u8)
                    .unwrap_or(1);
                host.document_mut().define_counter(&CounterPacketDef {
                    name,
                    levels,
                    methods: [PageNumberMethod::Arabic; 5],
                    initial_values: [1; 5],
                });
            }
            "counterincrement" | "counterdecrement" | "counterset" | "counterdisplay" => {
                let name = Self::arg(&args, &["name"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_else(|| "Counter".to_string());
                let level = Self::arg(&args, &["level"], 1)
                    .map(|v| v.as_i64().clamp(1, 5) as u8)
                    .unwrap_or(1);
                let action = match lower.as_str() {
                    "counterdecrement" => CounterAction::Decrease,
                    "counterset" => CounterAction::Set {
                        value: Self::arg(&args, &["value"], 2)
                            .map(|v| v.as_i64().max(0) as u32)
                            .unwrap_or(1),
                    },
                    "counterdisplay" => CounterAction::Display,
                    _ => CounterAction::Increase,
                };
                host.document_mut().insert_counter_op(&name, level, action);
            }
            "tocmark" | "marktexttoc" => {
                let level = Self::arg(&args, &["level"], 0)
                    .map(|v| v.as_i64().clamp(1, 5) as u8)
                    .unwrap_or(1);
                if let Some(a) = host.selection_anchor() {
                    let c = host.document().cursor();
                    host.document_mut().mark_toc_range(level, a.min(c), a.max(c));
                    host.set_selection_anchor(None);
                } else {
                    let (lo, hi) = host.document().line_token_bounds(host.document().cursor());
                    host.document_mut().mark_toc_range(level, lo, hi);
                }
            }
            "listmark" => {
                let name = Self::arg(&args, &["listname", "name"], 0).map(MacroValue::as_string).unwrap_or_default();
                let cursor = host.document().cursor();
                let (lo, hi) = match host.selection_anchor() {
                    Some(a) => (a, cursor),
                    None => host.document().line_token_bounds(cursor),
                };
                host.document_mut().mark_list_range(&name, lo, hi);
                host.set_selection_anchor(None);
            }
            "indexmark" | "marktextindex" => {
                let heading = Self::arg(&args, &["heading"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let sub = Self::arg(&args, &["subheading"], 1)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                host.document_mut().insert_index_mark(&heading, &sub);
            }
            "marktexttoa" => {
                let sec = Self::toa_section(&args);
                let short = Self::arg(&args, &["shortform", "short"], 1)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let full = Self::arg(&args, &["fullform", "full"], 2)
                    .map(MacroValue::as_string)
                    .unwrap_or_else(|| short.clone());
                let toks: Vec<Token> = full.chars().map(Token::Char).collect();
                host.document_mut().insert_toa_full(&sec, &short, &toks);
            }
            "toamarkshortform" => {
                let short = Self::arg(&args, &["shortform"], 0).map(MacroValue::as_string);
                host.document_mut().insert_toa_short(&short.unwrap_or_default());
            }
            "definetoc" => {
                let levels = Self::arg(&args, &["levels"], 0)
                    .map(|v| v.as_i64().clamp(1, 5) as u8)
                    .unwrap_or(3);
                host.document_mut().insert_def_toc(&DefToc {
                    num_levels: levels,
                    ..DefToc::default()
                });
            }
            "defineindex" => {
                let fmt = Self::arg(&args, &["format"], 0)
                    .and_then(|v| TocPageFormat::from_name(&v.as_string()))
                    .unwrap_or(TocPageFormat::FlushRightDotLeader);
                host.document_mut().insert_def_index(fmt);
            }
            "definetoa" => {
                let sec = Self::toa_section(&args);
                host.document_mut().insert_def_toa(&DefToa {
                    section: sec,
                    ..DefToa::default()
                });
            }
            "crossrefmarktarget" | "crossreftarget" => {
                let name = Self::arg(&args, &["name", "target"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                host.document_mut().insert_cross_ref_target(&name);
            }
            "crossrefreference" => {
                let kind_s = Self::arg(&args, &["kind", "type"], 0)
                    .map(|v| v.as_string().to_ascii_lowercase())
                    .unwrap_or_else(|| "page".to_string());
                let target = Self::arg(&args, &["name", "target"], 1)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let kind = match kind_s.as_str() {
                    "secondary" | "secondarypage" => CrossRefKind::SecondaryPage,
                    "chapter" => CrossRefKind::Chapter,
                    "volume" => CrossRefKind::Volume,
                    "paragraph" | "paragraphnumber" => CrossRefKind::ParagraphNumber,
                    "footnote" | "footnotenumber" => CrossRefKind::FootnoteNumber,
                    "endnote" | "endnotenumber" => CrossRefKind::EndnoteNumber,
                    _ => CrossRefKind::Page,
                };
                host.document_mut().insert_cross_ref(&kind, &target);
            }
            "generatedoc" | "generate" => {
                let base = host.doc_path().and_then(|p| Path::new(p).parent()).map(Path::to_path_buf);
                let word = |names: &[&str], at| Self::arg(&args, names, at).map(MacroValue::as_string).unwrap_or_default();
                let on = |v: String, yes: &str| v.trim_end_matches('!').eq_ignore_ascii_case(yes) || v == "1";
                let options = crate::generate::GenerateOptions {
                    save_subdocuments: on(word(&["savesubdocs"], 0), "Save"),
                    links: on(word(&["hypertext"], 2), "Yes"),
                };
                let mut work = crate::generate::Generator::start_as(host.document_mut(), base.as_deref(), options);
                while !work.is_done() {
                    let laid_out = host.laid_out();
                    work.pass(host.document_mut(), |doc| {
                        laid_out.unwrap_or_else(|| {
                            std::sync::Arc::new(layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default()))
                        })
                    });
                }
                for file in &work.missing {
                    host.log_message(&format!("{name}: the file {file} was not found"));
                }
            }
            "subdocumentinclude" => {
                if let Some(v) = Self::arg(&args, &["filename", "path"], 0) {
                    host.document_mut().insert_subdoc_link(&v.as_string());
                }
            }
            "masterdocumentexpand" => {
                let dir = Self::arg(&args, &["basedir", "dir"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_else(|| ".".to_string());
                expand_master_document(host.document_mut(), Path::new(&dir))?;
            }
            "masterdocumentcondense" => {
                let dir = Self::arg(&args, &["basedir", "dir"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_else(|| ".".to_string());
                let save = Self::arg(&args, &["save"], 1)
                    .map(MacroValue::as_bool)
                    .unwrap_or(false);
                let overwrite = Self::arg(&args, &["overwrite"], 2)
                    .map(MacroValue::as_bool)
                    .unwrap_or(false);
                let discard = Self::arg(&args, &["discard"], 3)
                    .map(MacroValue::as_bool)
                    .unwrap_or(false);
                let options = CondenseOptions {
                    save_subdocs: save,
                    overwrite_changed: overwrite,
                    discard_unsaved: discard,
                    ..CondenseOptions::default()
                };
                let rep = condense_master_document_with(host.document_mut(), Path::new(&dir), options)?;
                if !rep.missing_paths.is_empty() {
                    return Err(MacroError::RuntimeError(format!(
                        "MasterDocumentCondense: left expanded: {}",
                        rep.problems.join("; ")
                    )));
                }
            }
            "documentcompare" => {
                if let Some(v) = Self::arg(&args, &["filename", "path"], 0) {
                    let p_str = v.as_string();
                    let p = Path::new(&p_str);
                    let bytes = read_macro_file("DocumentCompare", &p_str)?;
                    let (orig, _) = import_document(&bytes, None, Some(p), None)
                        .map_err(|e| file_error("DocumentCompare", &p_str, e))?;
                    let (marked, _sum) =
                        compare_documents(&orig, host.document(), CompareOptions::default());
                    // Same document with markings added, not a new one (keeps path and undo).
                    let prefix = marked.wpd_prefix().cloned();
                    let body = marked.tokens().to_vec();
                    match prefix {
                        Some(pref) => host.document_mut().replace_wpd_prefix_and_body(pref, body),
                        None => host
                            .document_mut()
                            .replace_body_tokens_preserving_prefix(body),
                    }
                }
            }
            "documentcompareremove" => {
                let mode = Self::arg(&args, &["mode"], 0)
                    .map(|v| match v.as_string().to_ascii_lowercase().as_str() {
                        "reject" | "original" => RemoveMarkingsMode::RejectChanges,
                        "strikeoutonly" | "strikeout_only" => RemoveMarkingsMode::RemoveStrikeoutOnly,
                        _ => RemoveMarkingsMode::RemoveRedlineAndStrikeout,
                    })
                    .unwrap_or(RemoveMarkingsMode::RemoveRedlineAndStrikeout);
                remove_compare_markings(host.document_mut(), mode);
            }
            // ---- Phase 9 M3: Table Pro, Floating Cells, Graphics Boxes, Equations, Charts ----
            "tableposnextcell" | "postablecellnext" => {
                let auto_row = Self::arg(&args, &["autoappend"], 0)
                    .map(MacroValue::as_bool)
                    .unwrap_or(false);
                host.document_mut().table_move_next_cell(auto_row);
            }
            "tableposprevcell" | "postablecellprevious" => {
                host.document_mut().table_move_prev_cell();
            }
            "tableinsertrow" => {
                let above = Self::arg(&args, &["above"], 0)
                    .map(MacroValue::as_bool)
                    .unwrap_or(false);
                host.document_mut().insert_table_row(above);
            }
            "tabledeleterow" => {
                host.document_mut().delete_table_row();
            }
            "tableinsertcolumn" => {
                let left = Self::arg(&args, &["left"], 0)
                    .map(MacroValue::as_bool)
                    .unwrap_or(false);
                host.document_mut().insert_table_col(left);
            }
            "tabledeletecolumn" => {
                host.document_mut().delete_table_col();
            }
            "tablejoincells" | "tablemergecells" => {
                let r0 = Self::arg(&args, &["r0", "row0"], 0).map(|v| v.as_i64().max(0) as usize).unwrap_or(0);
                let c0 = Self::arg(&args, &["c0", "col0"], 1).map(|v| v.as_i64().max(0) as usize).unwrap_or(0);
                let r1 = Self::arg(&args, &["r1", "row1"], 2).map(|v| v.as_i64().max(0) as usize).unwrap_or(r0);
                let c1 = Self::arg(&args, &["c1", "col1"], 3).map(|v| v.as_i64().max(0) as usize).unwrap_or(c0 + 1);
                host.document_mut().merge_table_cells(r0, c0, r1, c1);
            }
            "tablesplitcell" => {
                let cols = Self::arg(&args, &["columns", "cols"], 0).map(|v| v.as_i64().clamp(1, 16) as usize).unwrap_or(2);
                let rows = Self::arg(&args, &["rows"], 1).map(|v| v.as_i64().clamp(1, 16) as usize).unwrap_or(1);
                host.document_mut().split_table_cell(cols, rows);
            }
            "tableheaderrow" => {
                let on = Self::arg(&args, &["state"], 0)
                    .map(MacroValue::as_bool)
                    .unwrap_or(true);
                host.document_mut().set_table_row_header(on);
            }
            "tablecellformula" => {
                let formula = Self::arg(&args, &["formula"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let fmt = Self::arg(&args, &["format"], 1)
                    .map(|v| parse_cell_format(&v.as_string()))
                    .unwrap_or(CellNumberFormat::General);
                host.document_mut()
                    .set_table_cell_formula(None, None, &formula, fmt);
            }
            "tablecellformat" => {
                let fmt = Self::arg(&args, &["format"], 0)
                    .map(|v| parse_cell_format(&v.as_string()))
                    .unwrap_or(CellNumberFormat::General);
                let mut style = host.document().table_cell_style(None, None).unwrap_or_default();
                style.num_format = fmt;
                host.document_mut().set_table_cell_style(None, None, style);
            }
            "tablerecalculate" | "tablecalculateall" => {
                let _ = host.document_mut().recalculate_tables();
            }
            "floatingcellcreate" => {
                let fc_name = Self::arg(&args, &["name"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let formula = Self::arg(&args, &["formula"], 1)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let num_format = Self::arg(&args, &["format"], 2)
                    .map(|v| parse_cell_format(&v.as_string()))
                    .unwrap_or(CellNumberFormat::General);
                host.document_mut()
                    .insert_floating_cell(&fc_name, &formula, num_format);
            }
            // Older wordexact macros: a file name instead of a box style.
            "boxcreate" if creates_box_from_file(&args) => {
                if let Some(v) = Self::arg(&args, &["filename", "path"], 0) {
                    let p_str = v.as_string();
                    let p = Path::new(&p_str);
                    if let Ok(bytes) = std::fs::read(p) {
                        let mut def = GraphicsBoxDef::default();
                        if let Some(w) = Self::arg(&args, &["width"], 1) {
                            def.width_wpu = val_to_wpu(w).0.max(120);
                        }
                        if let Some(h) = Self::arg(&args, &["height"], 2) {
                            def.height_wpu = val_to_wpu(h).0.max(120);
                        }
                        let _ = host.document_mut().insert_image_box(&bytes, def, None);
                    }
                }
            }
            "textboxcreate" => {
                let text = Self::arg(&args, &["text"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let mut def = GraphicsBoxDef::default();
                def.border = BorderEdgeStyle {
                    style: BorderLineStyle::Single,
                    ..BorderEdgeStyle::default()
                };
                let toks: Vec<Token> = text.chars().map(Token::Char).collect();
                host.document_mut().insert_text_box(&toks, def, None);
            }
            "equationcreate" => {
                let src = Self::arg(&args, &["source", "equation", "text"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let inline = Self::arg(&args, &["inline"], 1)
                    .map(MacroValue::as_bool)
                    .unwrap_or(false);
                host.document_mut()
                    .insert_equation_box(&src, GraphicsBoxDef::default(), inline, None);
            }
            "chartcreate" => {
                let title = Self::arg(&args, &["title"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_else(|| "Chart".to_string());
                let ctype = Self::arg(&args, &["type"], 1)
                    .map(|v| match v.as_string().to_ascii_lowercase().as_str() {
                        "line" => ChartType::Line,
                        "pie" => ChartType::Pie,
                        "area" => ChartType::Area,
                        "scatter" => ChartType::Scatter,
                        "stackedbar" | "stacked_bar" => ChartType::StackedBar,
                        _ => ChartType::Bar,
                    })
                    .unwrap_or(ChartType::Bar);
                let chart = ChartSpec {
                    chart_type: ctype,
                    title,
                    x_label: String::new(),
                    y_label: String::new(),
                    categories: vec!["Q1".into(), "Q2".into(), "Q3".into()],
                    series: vec![ChartSeries {
                        name: "Values".into(),
                        values_milli: vec![10_000, 20_000, 15_000],
                        rgb: [0x33, 0x66, 0x99],
                    }],
                    width_wpu: 4800,
                    height_wpu: 2800,
                    look: Default::default(),
                    wp_settings: Vec::new(),
                };
                host.document_mut()
                    .insert_chart_box(&chart, GraphicsBoxDef::default(), None);
            }
            // ---- Phase 9 M4: Proofing, QuickCorrect, Mail Merge, Envelopes, Labels, Sort, File I/O, Print ----
            "spellcheck" => {
                let dict = host
                    .spell_dictionary_mut()
                    .cloned()
                    .unwrap_or_else(SpellDictionary::new);
                let issues = dict.check_document(host.document());
                let msg = format!("SpellCheck: {} issue(s)", issues.len());
                host.log_message(&msg);
                self.messages.push(msg);
            }
            "spellasyougo" => {
                let on = Self::arg(&args, &["state"], 0)
                    .map(MacroValue::as_bool)
                    .unwrap_or(!host.show_spell_as_you_go());
                host.set_spell_as_you_go(on);
            }
            "spelladdword" => {
                if let Some(v) = Self::arg(&args, &["word"], 0) {
                    if let Some(d) = host.spell_dictionary_mut() {
                        d.add_user_word(&v.as_string());
                    }
                }
            }
            "quickcorrect" => {
                let on = Self::arg(&args, &["state"], 0)
                    .map(MacroValue::as_bool)
                    .unwrap_or(true);
                if let Some(qc) = host.quick_correct_mut() {
                    qc.options.enabled = on;
                }
            }
            "quickcorrectadd" => {
                if let (Some(f), Some(t)) = (
                    Self::arg(&args, &["from", "abbreviation"], 0),
                    Self::arg(&args, &["to", "replacement"], 1),
                ) {
                    if let Some(qc) = host.quick_correct_mut() {
                        qc.add_entry(&f.as_string(), &t.as_string());
                    }
                }
            }
            "quickcorrectdelete" => {
                if let Some(f) = Self::arg(&args, &["from", "abbreviation"], 0) {
                    if let Some(qc) = host.quick_correct_mut() {
                        qc.remove_entry(&f.as_string());
                    }
                }
            }
            "quickcorrectrun" => {
                let qc_opt = host.quick_correct_mut().cloned();
                let qc = qc_opt.unwrap_or_else(QuickCorrectEngine::new);
                let n = qc.apply_to_document(host.document_mut());
                self.replacements += n;
            }
            "mergefield" => {
                let field = Self::arg(&args, &["field", "name"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                host.document_mut().insert_merge_field(&field);
            }
            "mergeendfield" => host.document_mut().insert_merge_end_field(),
            "mergeendrecord" => host.document_mut().insert_merge_end_record(),
            "mergefieldnames" => {
                let names: Vec<String> = args
                    .iter()
                    .map(|(_, v)| v.as_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                host.document_mut().insert_merge_field_names(&refs);
            }
            "mergedate" => host.document_mut().insert_merge_command(merge_cmd::DATE, ""),
            "mergeif" | "mergeelse" | "mergeendif" | "mergeifblank" | "mergeifnotblank" => {
                let params = Self::arg(&args, &["expr", "condition", "field", "name"], 0)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                if let Some(command) = merge_command_by_name(&lower["merge".len()..]) {
                    host.document_mut().insert_merge_command(command, &params);
                }
            }
            // WP: MergeCode (Code: enumeration; Parameters: string)
            "mergecode" => {
                let code = Self::arg(&args, &["code", "mergecode"], 0);
                let command = match code {
                    Some(MacroValue::Int(n)) => u8::try_from(*n).ok(),
                    Some(v) => merge_command_by_name(&v.as_string()),
                    None => None,
                }
                .filter(|c| merge_command_name(*c).is_some())
                .ok_or_else(|| MacroError::RuntimeError("MergeCode: unknown merge command".into()))?;
                let params = Self::arg(&args, &["parameters", "parameter", "string"], 1)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let doc = host.document_mut();
                match command {
                    merge_cmd::ENDFIELD => doc.insert_merge_end_field(),
                    merge_cmd::ENDRECORD => doc.insert_merge_end_record(),
                    merge_cmd::FIELDNAMES => doc.insert_merge_field_names(&[&params]),
                    _ => doc.insert_tokens(&merge_command(command, merge_params_from_text(&params))),
                }
            }
            "mergecodesdisplayedit" | "mergecodesdisplay" => {
                let mode = Self::arg(&args, &["state", "display"], 0)
                    .map(|v| v.as_string().to_ascii_lowercase())
                    .unwrap_or_default();
                host.document_mut().set_merge_display(match mode.trim_end_matches('!') {
                    "hide" | "hidecodes" => MergeDisplay::Hide,
                    "marker" | "markers" | "showasmarkers" => MergeDisplay::Marker,
                    _ => MergeDisplay::Show,
                });
            }
            "mergeblankfield" => {
                let leave = Self::arg(&args, &["state", "action"], 0)
                    .is_some_and(|v| v.as_string().to_ascii_lowercase().starts_with("leave"));
                self.keep_blank_merge_lines = leave;
            }
            "language" | "writingtoolsdisable" => {
                let doc = host.document();
                let selected = host.selection_anchor().map(|a| (a.min(doc.cursor()), a.max(doc.cursor()))).filter(|s| s.0 < s.1);
                let mut new = doc.writing_at(selected.map_or(doc.cursor(), |s| s.0));
                if lower == "language" {
                    let code = Self::arg(&args, &["language"], 0).map(MacroValue::as_string).unwrap_or_default();
                    new.language = crate::language::code_from_text(&code)
                        .ok_or_else(|| MacroError::RuntimeError(format!("Language: no language \"{code}\"")))?;
                } else {
                    new.tools_off = true;
                }
                let behind = host.document().tokens().len() - selected.map_or(0, |s| s.1);
                host.document_mut().set_writing(new, selected);
                if let Some((lo, _)) = selected {
                    host.set_selection_anchor(Some(lo));
                    let end = host.document().tokens().len() - behind;
                    host.document_mut().set_cursor(end);
                }
            }
            "setdocumentmapping" => {
                use crate::language::CharacterMap;
                let name = Self::arg(&args, &["mapname"], 0).map(MacroValue::as_string).unwrap_or_default();
                let map = CharacterMap::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(name.trim()));
                let map = map.ok_or_else(|| MacroError::RuntimeError(format!("SetDocumentMapping: no map \"{name}\"")))?;
                host.document_mut().set_character_map(map);
            }
            "mergeselect" => {
                let kind = Self::arg(&args, &["selecttype"], 0).map(|v| v.as_string().to_ascii_lowercase()).unwrap_or_default();
                let number = |name: &str, at: usize| Self::arg(&args, &[name], at).map(|v| v.as_i64().max(1) as usize);
                let conditions = (self.merge_selection.fields.clone(), self.merge_selection.conditions.clone());
                self.merge_selection = crate::merge_select::RecordSelection::default();
                match kind.trim_end_matches('!') {
                    "range" | "2" => self.merge_selection.range = number("begin", 1).zip(number("end", 2)),
                    "marked" | "1" => self.merge_selection.marked = Some(Vec::new()),
                    _ => {}
                }
                (self.merge_selection.fields, self.merge_selection.conditions) = conditions;
            }
            "mergemark" => {
                if let Some(n) = Self::arg(&args, &["recordnum"], 0) {
                    self.merge_selection.marked.get_or_insert_with(Vec::new).push(n.as_i64().max(1) as usize);
                }
            }
            "mergecondition" => {
                let all: Vec<String> = (0..15)
                    .map(|i| Self::arg(&args, &[&format!("condition{}", i + 1)], i).map(MacroValue::as_string).unwrap_or_default())
                    .collect();
                let three = |c: &[String]| [c[0].clone(), c[1].clone(), c[2].clone()];
                self.merge_selection.fields = three(&all[..3]);
                self.merge_selection.conditions = all[3..].chunks(3).map(three).collect();
            }
            "mergerepeat" => {
                self.merge_copies = Self::arg(&args, &["numbertorepeat"], 0).map_or(1, |v| v.as_i64().clamp(1, 999) as usize);
            }
            "mergepagebreak" => {
                self.merge_joined = !Self::arg(&args, &["state"], 0).is_none_or(MacroValue::as_bool);
            }
            "mergefiletype" => {
                use crate::merge_codes::MergeFileKind as Kind;
                let kind = Self::arg(&args, &["filetype"], 0).map(|v| v.as_string().to_ascii_lowercase()).unwrap_or_default();
                let kind = match kind.trim_end_matches('!') {
                    "form" | "1" => Some(Kind::Form),
                    "tabledata" | "2" => Some(Kind::TableData),
                    "textdata" | "4" => Some(Kind::TextData),
                    _ => None,
                };
                host.document_mut().set_merge_file(kind, None);
            }
            // WP: MergeRun (FormFile!; "form"; DataFile!; "data"; ToNewDoc!). What the commands
            // above have set holds for every merge after them, as in WP.
            "mergerun" => {
                let native = matches!(args.first(), Some((_, MacroValue::Enum(_))));
                let path = |v: Option<&MacroValue>| v.map(MacroValue::as_string).filter(|p| !p.is_empty());
                let (form_path, data_path, out_path) = if native {
                    (path(args.get(1).map(|a| &a.1)), path(args.get(3).map(|a| &a.1)), None)
                } else {
                    let data = Self::arg(&args, &["data", "datafile"], 0);
                    let out = Self::arg(&args, &["out", "output"], 1);
                    (path(Self::arg(&args, &["form", "formfile"], 2)), path(data), path(out))
                };
                let data_path = data_path.unwrap_or_default();
                let bytes = read_macro_file("MergeRun", &data_path)?;
                let data = MergeDataSource::from_file_bytes(
                    &bytes,
                    Some(Path::new(&data_path)),
                    &host.preferences().convert,
                );
                let form = match &form_path {
                    Some(p) => {
                        let bytes = read_macro_file("MergeRun", p)?;
                        let (doc, _) = import_document(&bytes, None, Some(Path::new(p)), None)
                            .map_err(|e| MacroError::RuntimeError(format!("MergeRun: {e}")))?;
                        Some(doc)
                    }
                    None => None,
                };
                let opts = MergeOptions {
                    fixed_date: host.fixed_date().map(str::to_string),
                    remove_blank_lines_from_empty_fields: !self.keep_blank_merge_lines,
                    selection: Some(self.merge_selection.clone()),
                    copies_per_record: self.merge_copies.max(1),
                    separate_pages: !self.merge_joined,
                    ..MergeOptions::default()
                };
                let folder = form_path
                    .as_deref()
                    .and_then(|p| Path::new(p).parent())
                    .map(Path::to_path_buf)
                    .unwrap_or_default();
                // Who plays this macro has agreed to the macros of its form.
                let mut files = crate::merge_engine::MacroMergeHost(FolderMergeHost(folder));
                let form = form.as_ref().unwrap_or(host.document());
                let result = if form_path.is_some() {
                    execute_mail_merge_with_host(form, &data, &opts, &mut files)
                } else {
                    execute_mail_merge(form, &data, &opts)
                };
                let (mut merged, _rep) =
                    result.map_err(|e| MacroError::RuntimeError(format!("MergeRun: {e}")))?;
                // `MergeEnvelope (On!)`: the envelopes come behind all letters, each on a page of its own.
                if let Some(envelope) = self.envelope.form.as_ref().filter(|_| self.envelope.on) {
                    let (envelopes, _) = execute_mail_merge(envelope, &data, &MergeOptions { separate_pages: true, ..opts.clone() })
                        .map_err(|e| MacroError::RuntimeError(format!("MergeRun: {e}")))?;
                    merged.set_cursor(merged.tokens().len());
                    merged.insert_token(Token::HardPage);
                    let text = envelopes.copied_range(envelopes.min_cursor(), envelopes.tokens().len());
                    merged.insert_copied_from(envelopes.wpd_prefix(), &text);
                    merged.move_cursor_doc_start();
                }
                if let Some(op) = out_path {
                    if host.file_in_use(&op) {
                        return Err(file_error("MergeRun", &op, "the file is open in another window or program"));
                    }
                    atomic_write(&op, &merged.to_wpd_bytes())
                        .map_err(|e| file_error("MergeRun", &op, e))?;
                } else {
                    host.set_document(merged);
                }
            }
            "envelopecreate" => {
                let size = Self::arg(&args, &["size"], 0)
                    .map(|v| EnvelopeSize::from_name(&v.as_string()))
                    .unwrap_or(EnvelopeSize::Com10);
                let return_address = Self::arg(&args, &["returnaddress", "from"], 1)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let mailing_address = Self::arg(&args, &["mailingaddress", "to"], 2)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let include_postnet = Self::arg(&args, &["postnet", "barcode"], 3)
                    .map(MacroValue::as_bool)
                    .unwrap_or(true);
                let env_doc = build_envelope_document(&EnvelopeSpec {
                    size,
                    return_address,
                    mailing_address,
                    include_postnet,
                    ..EnvelopeSpec::default()
                });
                host.set_document(env_doc);
            }
            "labelscreate" => {
                let preset = Self::arg(&args, &["preset"], 0)
                    .map(|v| LabelPreset::from_name(&v.as_string()))
                    .unwrap_or(LabelPreset::Avery5160);
                let text = Self::arg(&args, &["text"], 1)
                    .map(MacroValue::as_string)
                    .unwrap_or_default();
                let entries: Vec<String> = text.split('|').map(|s| s.to_string()).collect();
                let lbl_doc = build_labels_document(&preset.spec(), &entries)
                    .map_err(|e| MacroError::RuntimeError(format!("LabelsCreate: {e}")))?;
                host.set_document(lbl_doc);
            }
            "sort" if self.sort.is_some() => {
                let opts = self.sort.clone().unwrap_or_default();
                let _ = sort_document(host.document_mut(), &opts);
            }
            "sort" => {
                let record_type = Self::arg(&args, &["type", "recordtype"], 0)
                    .map(|v| match v.as_string().to_ascii_lowercase().as_str() {
                        "paragraph" | "para" => SortRecordType::Paragraph,
                        "merge" | "mergerecord" => SortRecordType::MergeRecord,
                        "table" | "tablerow" => SortRecordType::TableRow,
                        _ => SortRecordType::Line,
                    })
                    .unwrap_or(SortRecordType::Line);
                let order = Self::arg(&args, &["order"], 1)
                    .map(|v| match v.as_string().to_ascii_lowercase().as_str() {
                        "desc" | "descending" => SortOrder::Descending,
                        _ => SortOrder::Ascending,
                    })
                    .unwrap_or(SortOrder::Ascending);
                let key_type = Self::arg(&args, &["keytype"], 2)
                    .map(|v| match v.as_string().to_ascii_lowercase().as_str() {
                        "numeric" | "num" => SortKeyType::Numeric,
                        _ => SortKeyType::Alpha,
                    })
                    .unwrap_or(SortKeyType::Alpha);
                let opts = SortOptions {
                    record_type,
                    keys: vec![SortKey {
                        key_type,
                        order,
                        field: 1,
                        word: 1,
                        ..SortKey::default()
                    }],
                    ..SortOptions::default()
                };
                let _ = sort_document(host.document_mut(), &opts);
            }
            "filenew" => {
                host.put_document_aside();
                host.set_selection_anchor(None);
                host.set_document(Document::new());
                host.set_doc_password(None);
                host.set_doc_path(None);
            }
            "close" | "closenosave" => {
                // WP 8.1 goes back to the document that was open before. Changes are not saved
                // here: a macro saves with FileSave.
                host.set_selection_anchor(None);
                match host.close_document() {
                    Some(true) => {}
                    Some(false) => {
                        self.messages.push(format!(
                            "{name}: the last document was closed; WP 8.1 has no document window then"
                        ));
                        host.set_document(Document::new());
                        host.set_doc_password(None);
                        host.set_doc_path(None);
                    }
                    None => self.messages.push(format!("{name}: closing a document is not possible here; skipped")),
                }
            }
            "switchdoc" => {
                let wanted = Self::arg(&args, &["docnum", "document", "number"], 0).map_or(0, MacroValue::as_i64);
                host.set_selection_anchor(None);
                match host.switch_document(wanted) {
                    Some(true) => {}
                    Some(false) => return self.not_found(&format!("SwitchDoc ({wanted})")),
                    None => self.messages.push("SwitchDoc: switching documents is not possible here; skipped".to_string()),
                }
            }
            "fileopen" => {
                let p = Self::arg(&args, &["filename", "path"], 0)
                    .map(MacroValue::as_string)
                    .ok_or_else(|| {
                        MacroError::RuntimeError("FileOpen: no file name given".to_string())
                    })?;
                // As in FileSave the second parameter of WP is the format.
                let pw = Self::arg(&args, &["password"], 1)
                    .filter(|v| !matches!(v, MacroValue::Enum(_) | MacroValue::Empty))
                    .map(MacroValue::as_string);
                let named = match Self::arg(&args, &["importtype", "format"], 1) {
                    Some(MacroValue::Enum(e)) => DocumentFormat::from_macro_name(e)
                        .filter(|f| !matches!(f, DocumentFormat::Wpd68)),
                    _ => None,
                };
                let bytes = read_macro_file("FileOpen", &p)?;
                let (opened, fmt) =
                    import_document(&bytes, named, Some(Path::new(&p)), pw.as_deref())
                        .map_err(|e| file_error("FileOpen", &p, e))?;
                // WP opens a file in a window of its own, unless the current one is unused.
                let unused = host.doc_path().is_none() && host.document().plain_text().is_empty();
                if !unused {
                    host.put_document_aside();
                }
                host.set_selection_anchor(None);
                host.set_document(opened);
                host.set_doc_password(pw.filter(|_| fmt == DocumentFormat::WpdEncrypted));
                host.set_doc_path(Some(p));
            }
            "filesave" => {
                let target = Self::arg(&args, &["filename", "path"], 0)
                    .map(MacroValue::as_string)
                    .or_else(|| host.doc_path().map(str::to_string));
                // Without a password argument the document keeps the one it has; an empty one
                // asks for an unprotected file.
                // The second parameter of WP's FileSave is the format (`WordPerfect_60!`), not a
                // password; only a string there is taken for one.
                let pw = Self::arg(&args, &["password"], 1)
                    .filter(|v| !matches!(v, MacroValue::Enum(_) | MacroValue::Empty))
                    .map(MacroValue::as_string)
                    .or_else(|| host.doc_password().map(str::to_string))
                    .filter(|s| !s.is_empty());
                let p = target.ok_or_else(|| {
                    MacroError::RuntimeError("FileSave: the document has no file name".to_string())
                })?;
                let fmt = match Self::arg(&args, &["exporttype", "format"], 1) {
                    // WP's format names end in "!". `WordPerfect_60!` may have a password.
                    Some(MacroValue::Enum(e)) if !e.eq_ignore_ascii_case("WordPerfect_60!") => {
                        let named = DocumentFormat::from_macro_name(e).filter(|f| f.is_written());
                        let fmt = named.ok_or_else(|| {
                            file_error("FileSave", &p, format!("the format {e} cannot be written"))
                        })?;
                        if pw.is_some() {
                            return Err(file_error("FileSave", &p, "only WordPerfect 6/7/8 files can have a password"));
                        }
                        fmt
                    }
                    _ => macro_save_format(&p, host.doc_path(), pw.is_some())?,
                };
                let bytes = export_document(host.document(), fmt, pw.as_deref())
                    .map_err(|e| file_error("FileSave", &p, e))?;
                if host.file_in_use(&p) {
                    return Err(file_error(
                        "FileSave",
                        &p,
                        "the file is open in another window or program; save under a new name",
                    ));
                }
                if host.preferences().files.original_doc_backup {
                    if let Err(e) = backup_original(Path::new(&p)) {
                        host.on_save_warning(&format!(
                            "{p} was saved, but no backup of the original could be made: {e}"
                        ));
                    }
                }
                host.write_document(&p, &bytes).map_err(|e| file_error("FileSave", &p, e))?;
                host.set_doc_password(pw);
                host.set_doc_path(Some(p));
            }
            "exportpdf" | "exportpostscript" => {
                if let Some(v) = Self::arg(&args, &["filename", "path", "out"], 0) {
                    let p = v.as_string();
                    let dl = printed_by(host);
                    let bytes = if lower == "exportpdf" {
                        crate::export::export_pdf_document(&dl)
                    } else {
                        crate::export::export_postscript_document(&dl)
                    };
                    atomic_write(&p, &bytes).map_err(|e| file_error(name, &p, e))?;
                }
            }
            "print" | "printfulldoc" | "printpage" | "printselection" | "printmultiplepages" | "printdocondisk" | "printcopies" => {
                if !crate::macro_print::run(&lower, &args, &mut self.copies, host)? {
                    return self.not_found(name);
                }
            }
            _ if (lower.ends_with("dlg") || crate::macro_wider::OPENS_EDITOR.contains(&&lower[..])) && host.open_dialog(&lower) => {}
            _ => {
                match crate::macro_more::run(&lower, &args, host) {
                    crate::macro_more::Done::Yes => return Ok(()),
                    crate::macro_more::Done::NotFound => return self.not_found(name),
                    crate::macro_more::Done::No => {}
                }
                // A command this engine does not have is skipped, and the run says so: the
                // document may now differ from what WP 8.1 would have made of the macro.
                if !self.unknown_commands.iter().any(|known| known.eq_ignore_ascii_case(name)) {
                    self.messages.push(format!("unknown command {name}: skipped"));
                    self.unknown_commands.push(name.to_string());
                }
            }
        }
        Ok(())
    }
}

/// The document of `host` as it is printed with its own fonts, or with rough widths if it has none.
pub(crate) fn printed_by(host: &dyn MacroHost) -> crate::layout::DocumentLayout {
    host.laid_out_for_print().unwrap_or_else(|| {
        let options = LayoutOptions { device: crate::OutputDevice::PostScriptPrinter, ..LayoutOptions::default() };
        layout_document_pages(host.document(), &FallbackMetrics, &options)
    })
}

/// Commands for the whole document, which a part of it does not have.
const NOT_IN_PARTS: &[&str] = &[
    "filesave", "filesaveas", "savefile", "saveas", "fileopen", "fileopendoc", "filenew", "newdoc", "fileretrieve", "closedoc", "switchdoc", "mergerun",
    "labelscreate", "envelopecreate", "generate", "generatedoc", "masterexpand", "mastercondense", "mergeenvelopedefinitionbegin",
    "mergeenvelopedefinitionend", "filesavedlg", "filesaveasdlg", "fileopendlg", "print", "printfulldoc", "printpage", "printmultiplepages", "printdlg",
];

/// What a calculation with whole numbers leaves in WP's 32 bits.
fn whole(n: i64) -> MacroValue {
    MacroValue::Int(i64::from(n as i32))
}

fn file_error(command: &str, path: &str, err: impl std::fmt::Display) -> MacroError {
    MacroError::RuntimeError(format!("{command}: {path}: {err}"))
}

fn read_macro_file(command: &str, path: &str) -> Result<Vec<u8>, MacroError> {
    std::fs::read(path).map_err(|e| file_error(command, path, e))
}

/// Pick the format `FileSave` writes. Saving a document back over its own file keeps that
/// file's format, and is refused when the format can only be read or would lose its password.
/// Any other name selects the format by extension. A password is never dropped silently.
fn macro_save_format(
    path: &str,
    doc_path: Option<&str>,
    has_password: bool,
) -> Result<DocumentFormat, MacroError> {
    let named = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .and_then(DocumentFormat::from_name);
    let has_name = named.is_some();
    let by_name = named.unwrap_or(DocumentFormat::Wpd68);
    let on_disk = if doc_path == Some(path) {
        std::fs::read(path)
            .ok()
            .map(|b| detect_format(&b, Some(Path::new(path))))
    } else {
        None
    };
    let fmt = match (on_disk, has_name) {
        // Plain text is also the answer for "nothing recognised", so a known extension wins.
        (None, _) | (Some(DocumentFormat::PlainText), true) => by_name,
        (Some(f), _) => f,
    };
    match fmt {
        DocumentFormat::Wp51 | DocumentFormat::Wp50 | DocumentFormat::Wp42 => {
            Err(MacroError::RuntimeError(format!(
                "FileSave: {path} is in {} format, which cannot be written; save it under a new name",
                fmt.display_name()
            )))
        }
        DocumentFormat::WpdEncrypted if !has_password => Err(MacroError::RuntimeError(format!(
            "FileSave: {path} is password-protected; give its password or a new name"
        ))),
        DocumentFormat::Wpd68 if has_password => Ok(DocumentFormat::WpdEncrypted),
        other if has_password && other != DocumentFormat::WpdEncrypted => {
            Err(MacroError::RuntimeError(format!(
                "FileSave: {path}: {} files cannot be password-protected; use a .wpd name, or \
                 Password: \"\" to save without protection",
                other.display_name()
            )))
        }
        other => Ok(other),
    }
}

pub(crate) fn col_idx_to_letters(mut col: usize) -> String {
    let mut chars = Vec::new();
    loop {
        chars.push((b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

fn parse_cell_format(s: &str) -> CellNumberFormat {
    match s.trim().to_ascii_lowercase().as_str() {
        "currency" | "currency2" => CellNumberFormat::Currency(2),
        "percent" | "percent1" => CellNumberFormat::Percent(1),
        "percent2" => CellNumberFormat::Percent(2),
        "fixed" | "fixed2" => CellNumberFormat::Fixed(2),
        "commas" | "commas2" => CellNumberFormat::Commas(2),
        "int" => CellNumberFormat::Integer,
        other => crate::macro_tables::number_format(other).unwrap_or_default(),
    }
}

fn creates_box_from_file(args: &[(Option<String>, MacroValue)]) -> bool {
    matches!(args.first(), Some((_, MacroValue::Str(s))) if Path::new(s).extension().is_some())
}

fn val_to_wpu(v: &MacroValue) -> Wpu {
    match v {
        MacroValue::Int(n) if *n > 100 => Wpu(*n as i32),
        _ => Wpu::from_inches(v.as_f64()),
    }
}

fn holds_label(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Label(_) => true,
        Stmt::If { branches, else_body } => branches.iter().any(|b| holds_label(&b.1)) || holds_label(else_body),
        Stmt::While { body, .. } | Stmt::Repeat { body, .. } | Stmt::ForNext { body, .. } | Stmt::ForEach { body, .. } => holds_label(body),
        Stmt::Switch { cases, default_body, .. } => cases.iter().any(|c| holds_label(&c.1)) || holds_label(default_body),
        _ => false,
    })
}

/// What follows each label up to the end of the macro. `after`: what follows `stmts`.
fn collect_labels(stmts: &[Stmt], after: &[Stmt], out: &mut BTreeMap<String, Vec<Stmt>>) {
    for (i, stmt) in stmts.iter().enumerate() {
        let (blocks, again): (Vec<&[Stmt]>, bool) = match stmt {
            Stmt::Label(name) => {
                out.entry(name.to_ascii_lowercase()).or_insert_with(|| [&stmts[i + 1..], after].concat());
                continue;
            }
            Stmt::If { branches, else_body } => (branches.iter().map(|b| &b.1[..]).chain([&else_body[..]]).collect(), false),
            // A loop goes on from its condition.
            Stmt::While { body, .. } | Stmt::Repeat { body, .. } => (vec![&body[..]], true),
            Stmt::ForNext { body, .. } | Stmt::ForEach { body, .. } => (vec![&body[..]], false),
            Stmt::Switch { cases, default_body, .. } => (cases.iter().map(|c| &c.1[..]).chain([&default_body[..]]).collect(), false),
            _ => continue,
        };
        for block in blocks.into_iter().filter(|b| holds_label(b)) {
            let behind = [&stmts[if again { i } else { i + 1 }..], after].concat();
            collect_labels(block, &behind, out);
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
    interp.play_chained(host)?;
    Ok(MacroRunResult {
        steps_executed: interp.steps,
        commands_executed: interp.commands_executed,
        messages: interp.messages,
        search_matches: interp.search_matches,
        replacements: interp.replacements,
        quit_early,
        unknown_commands: interp.unknown_commands,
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
    Highlight { rgb: [u8; 3], shade: u8 },
    RemoveHighlight,
    RevealCodes(bool),
    DeleteBackward,
    DeleteForward,
    CursorMove(&'static str),
    WpChar { set: u8, ch: u8 },
    Footnote(String),
    Endnote(String),
    Bookmark(String),
    Hyperlink { url: String, label: String },
    TableCellFormula { formula: String },
    TableRecalculate,
    MergeField(String),
    QuickCorrectAdd { from: String, to: String },
    SpellAddWord(String),
    Sort { record_type: String, order: String },
    /// A whole command as it stands in the macro.
    Command(String),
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

    /// Take the last action back.
    pub fn take_last(&mut self) {
        self.actions.pop();
    }

    /// The last whole command that was recorded, if nothing else came after it.
    pub fn last_command(&self) -> Option<&str> {
        match self.actions.last() {
            Some(RecordedAction::Command(c)) => Some(c),
            _ => None,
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
                RecordedAction::Command(line) => {
                    out.push_str(line);
                    out.push('\n');
                }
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
                    out.push_str(&format!("{cmd} (MarginWidth: {inches:.2}\")\n"));
                }
                RecordedAction::FontFace { family, size_pt } => {
                    let esc = family.replace('"', "\"\"");
                    if let Some(sz) = size_pt {
                        out.push_str(&format!("Font (Name: \"{esc}\")\nFontSize (FontSize: {sz:.1}p)\n"));
                    } else {
                        out.push_str(&format!("Font (Name: \"{esc}\")\n"));
                    }
                }
                RecordedAction::FontSize(sz) => {
                    out.push_str(&format!("FontSize (FontSize: {sz:.1}p)\n"));
                }
                RecordedAction::Highlight { rgb: [r, g, b], shade } => {
                    out.push_str(&format!(
                        "HighlightColor (Red: {r}; Green: {g}; Blue: {b}; Shade: {shade})\nHighlightToggle ()\n"
                    ));
                }
                RecordedAction::RemoveHighlight => out.push_str("HighlightRemove ()\n"),
                RecordedAction::TextColor { r, g, b } => {
                    out.push_str(&format!("TextColor (ColorName: \"\"; Red: {r}; Green: {g}; Blue: {b})\n"));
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
                RecordedAction::WpChar { set, ch } => {
                    out.push_str(&format!("TypeChar (CharacterSet: {set}; Offset: {ch})\n"));
                }
                RecordedAction::Footnote(text) => {
                    let esc = text.replace('"', "\"\"");
                    out.push_str(&format!("FootnoteCreate (Text: \"{esc}\")\n"));
                }
                RecordedAction::Endnote(text) => {
                    let esc = text.replace('"', "\"\"");
                    out.push_str(&format!("EndnoteCreate (Text: \"{esc}\")\n"));
                }
                RecordedAction::Bookmark(name) => {
                    let esc = name.replace('"', "\"\"");
                    out.push_str(&format!("BookmarkCreate (Name: \"{esc}\")\n"));
                }
                RecordedAction::Hyperlink { url, label } => {
                    let eu = url.replace('"', "\"\"");
                    let el = label.replace('"', "\"\"");
                    out.push_str(&format!("HyperlinkCreate (Url: \"{eu}\"; Label: \"{el}\")\n"));
                }
                RecordedAction::TableCellFormula { formula } => {
                    let ef = formula.replace('"', "\"\"");
                    out.push_str(&format!("TableFormula (Formula: \"{ef}\")\n"));
                }
                RecordedAction::TableRecalculate => {
                    out.push_str("TableCalculate ()\n");
                }
                RecordedAction::MergeField(name) => {
                    let en = name.replace('"', "\"\"");
                    out.push_str(&format!("MergeCode (Field!; \"{en}\")\n"));
                }
                RecordedAction::QuickCorrectAdd { from, to } => {
                    let ef = from.replace('"', "\"\"");
                    let et = to.replace('"', "\"\"");
                    out.push_str(&format!("QuickCorrectAdd (From: \"{ef}\"; To: \"{et}\")\n"));
                }
                RecordedAction::SpellAddWord(word) => {
                    let ew = word.replace('"', "\"\"");
                    out.push_str(&format!("SpellAddWord (Word: \"{ew}\")\n"));
                }
                RecordedAction::Sort { record_type, order } => {
                    out.push_str(&format!("Sort (Type: \"{record_type}\"; Order: \"{order}\")\n"));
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

/// The number that a macro command such as `ChapterNumberIncrement` is about, and what follows its
/// name.
fn part_number_command(lower: &str) -> Option<(Option<PartNumber>, &str)> {
    [
        ("secondarypagenumber", Some(PartNumber::SecondaryPage)),
        ("chapternumber", Some(PartNumber::Chapter)),
        ("volumenumber", Some(PartNumber::Volume)),
        ("pagenumber", None),
    ]
    .into_iter()
    .find_map(|(name, part)| Some((part, lower.strip_prefix(name)?)))
}

fn number_method(name: &str) -> PageNumberMethod {
    match name.trim_end_matches('!').to_ascii_lowercase().as_str() {
        "lowerletters" | "loweralpha" | "lower_alpha" => PageNumberMethod::LowerAlpha,
        "upperletters" | "upperalpha" | "upper_alpha" => PageNumberMethod::UpperAlpha,
        "lowerroman" | "lower_roman" => PageNumberMethod::LowerRoman,
        "upperroman" | "upper_roman" => PageNumberMethod::UpperRoman,
        _ => PageNumberMethod::Arabic,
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
            "Hello MacroBold\nCentered\nPage 2"
        );
        assert!(target.reveal_codes_string().contains("Centered[Hd Left Ind]"));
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
While (((RC < \"A\") Or (RC > \"Z\")) And (?RightChar <> \"\"))
    PosCharNext ()
    RC := ToUpper(?RightChar)
EndWhile
If (?RightChar <> \"\")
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
If (?BlockActive <> 2)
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
        // With a whole word at the start WP cuts the space behind it too.
        assert_eq!(sdoc.plain_text(), "qux baz foo");
    }

    #[test]
    fn phase9_full_perfectscript_coverage() {
        let src = "\
Application (A1; \"WordPerfect\"; Default; \"US\")
Type (\"Title \")
WPChar (Set: 4; Char: 19)
HardReturn ()
TabSet (Position: 1.5\"; Type: Right!; DotLeader: True)
FootnoteCreate (Text: \"Note one\")
BookmarkCreate (Name: \"sec1\")
HyperlinkCreate (Url: \"https://example.org\"; Label: \"Site\")
HardReturn ()
OutlineDefine (Style: \"Outline\")
OutlineItem (Level: 1; Marker: \"I.\")
Type (\"Alpha\")
HardReturn ()
CounterDefine (Name: \"Fig\"; Levels: 1)
CounterIncrement (Name: \"Fig\"; Level: 1)
HardReturn ()
TableCreate (Columns: 2; Rows: 2)
TablePosNextCell ()
Type (\"10\")
TablePosNextCell ()
Type (\"20\")
TablePosNextCell ()
TableCellFormula (Formula: \"B1+A2\"; Format: \"Currency\")
TableRecalculate ()
InT := ?InTable
Cell := ?TableCell
PosDocBottom ()
HardReturn ()
EquationCreate (Source: \"a OVER b\"; Inline: True)
HardReturn ()
FloatingCellCreate (Name: \"F\"; Formula: \"2+3\"; Format: \"General\")
HardReturn ()
QuickCorrectAdd (From: \"wpx\"; To: \"wordexact\")
Type (\"wpx\")
QuickCorrectRun ()
HardReturn ()
MergeField (Field: \"Name\")
HardReturn ()
Type (\"v=\" + ?Version + \" fn=\" + NumStr(?FootnoteCount) + \" bm=\" + NumStr(?BookmarkCount) + \" gb=\" + NumStr(?GraphicsBoxCount) + \" t=\" + NumStr(InT) + \" c=\" + Cell)
Type (\" wc=\" + NumStr(?WordCount) + \" tr=\" + Trim(\" ok \") + \" sr=\" + StrReplace(\"ab\",\"b\",\"c\") + \" d=\" + DateString())
Type (\" sp=\" + SpellCheckWord(\"hello\") + \" th=\" + ThesaurusFirst(\"quick\"))
Type (\" l=\" + StrLeft(\"abcd\"; 2) + \" r=\" + StrRight(\"abcd\"; 2) + \" mn=\" + NumStr(Min(7; 3)) + \" mx=\" + NumStr(Max(7; 3)) + \" md=\" + NumStr(Mod(7; 4)))
";
        let mut doc = Document::new();
        let mut host = HeadlessMacroHost::new(&mut doc);
        host.fixed_date = Some("2026-01-15".to_string());
        let res = execute_macro(src, &mut host, DEFAULT_MAX_MACRO_STEPS).expect("exec p9 macro");
        assert!(res.commands_executed >= 20);
        let text = doc.plain_text();
        let codes = doc.reveal_codes_string();
        assert!(text.contains("wordexact"), "text={text}");
        assert!(text.contains("v=8.1"), "text={text}");
        assert!(text.contains("fn=1 bm=1 gb=1 t=1 c=B2"), "text={text}");
        assert!(text.contains("tr=ok sr=ac d=2026-01-15"), "text={text}");
        assert!(text.contains("l=ab r=cd mn=3 mx=7 md=3"), "text={text}");
        assert!(codes.contains("[Footnote"), "codes={codes}");
        assert!(codes.contains("[Bookmark"), "codes={codes}");
        assert!(codes.contains("[Hypertext"), "codes={codes}");
        assert!(codes.contains("[MRG: FIELD]Name[MRG: FIELD]"), "codes={codes}");
        assert!(doc.table_context_at_cursor().is_none());

        // Verify SpellAsYouGo + SpellAddWord + Sort commands work cleanly.
        let src2 = "\
SpellAsYouGo (State: True)
SpellAddWord (Word: \"zxqword\")
Type (\"cherry\")
HardReturn ()
Type (\"apple\")
HardReturn ()
Type (\"banana\")
Sort (Type: \"line\"; Order: \"asc\"; KeyType: \"alpha\")
";
        let mut doc2 = Document::new();
        let mut host2 = HeadlessMacroHost::new(&mut doc2);
        execute_macro(src2, &mut host2, DEFAULT_MAX_MACRO_STEPS).expect("exec p9 m4");
        assert!(host2.show_spell_as_you_go());
        assert!(host2.spell_dict.check_word("zxqword"));
        assert_eq!(doc2.plain_text(), "apple\nbanana\ncherry");
    }

    #[test]
    fn file_command_failures_are_errors() {
        let dir = std::env::temp_dir().join(format!("wx_macro_files_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.display().to_string().replace('\\', "/");
        let run = |src: &str, doc_path: Option<String>| {
            let mut doc = Document::new();
            doc.insert_str("text");
            let mut host = HeadlessMacroHost::new(&mut doc);
            host.doc_path = doc_path;
            execute_macro(src, &mut host, DEFAULT_MAX_MACRO_STEPS)
        };
        for src in [
            format!("FileSave (Filename: \"{d}/none/x.wpd\")"),
            "FileSave ()".to_string(),
            format!("FileOpen (Filename: \"{d}/none.wpd\")"),
            format!("ExportPdf (Filename: \"{d}/none/x.pdf\")"),
            format!("ExportPostScript (Filename: \"{d}/none/x.ps\")"),
            format!("MergeRun (Data: \"{d}/none.csv\")"),
            format!("DocumentCompare (Filename: \"{d}/none.wpd\")"),
            format!("Print (OutFile: \"{d}/none/x.ps\")"),
        ] {
            let res = run(&src, None);
            assert!(matches!(res, Err(MacroError::RuntimeError(_))), "{src}: {res:?}");
        }
        // OnError can still handle them.
        let ok = run(
            &format!(
                "OnError (Failed@)\nFileSave (Filename: \"{d}/none/x.wpd\")\nQuit\nLabel (Failed@)\nType (\"handled\")\n"
            ),
            None,
        );
        assert!(ok.is_ok(), "{ok:?}");

        // Saving over a WP 5.1 original without naming a new file is refused.
        let old = dir.join("old.wp");
        let legacy = [
            &[0xFF, b'W', b'P', b'C', 16, 0, 0, 0, 1, 10, 0, 1, 0, 0, 0, 0][..],
            b"legacy",
        ]
        .concat();
        std::fs::write(&old, &legacy).unwrap();
        assert!(run("FileSave ()", Some(format!("{d}/old.wp"))).is_err());
        assert_eq!(std::fs::read(&old).unwrap(), legacy);
        run(&format!("FileSave (Filename: \"{d}/new.wpd\")"), Some(format!("{d}/old.wp")))
            .unwrap();
        // Original Document Backup is honoured, as it is for Save.
        let new = dir.join("new.wpd");
        let v1 = std::fs::read(&new).unwrap();
        let mut doc = Document::new();
        doc.insert_str("second version");
        let mut host = HeadlessMacroHost::new(&mut doc);
        host.prefs.files.original_doc_backup = true;
        let save_new = format!("FileSave (Filename: \"{d}/new.wpd\")");
        execute_macro(&save_new, &mut host, DEFAULT_MAX_MACRO_STEPS).unwrap();
        assert_ne!(std::fs::read(&new).unwrap(), v1);
        assert_eq!(std::fs::read(dir.join("new.wpdBK!")).unwrap(), v1);

        // A password is honoured, not dropped.
        run(&format!("FileSave (Filename: \"{d}/enc.wpd\"; Password: \"pw\")"), None).unwrap();
        let enc = std::fs::read(dir.join("enc.wpd")).unwrap();
        assert_eq!(detect_format(&enc, None), DocumentFormat::WpdEncrypted);
        // Nor is the one a document was opened with, whatever the new name is.
        let open = format!("FileOpen (Filename: \"{d}/enc.wpd\"; Password: \"pw\")\n");
        let format_of = |name: &str| {
            std::fs::read(dir.join(name))
                .ok()
                .map(|b| detect_format(&b, Some(Path::new(name))))
        };
        run(&format!("{open}FileSave (Filename: \"{d}/copy.wpd\")\nFileSave ()"), None).unwrap();
        assert_eq!(format_of("copy.wpd"), Some(DocumentFormat::WpdEncrypted));
        assert!(run(&format!("{open}FileSave (Filename: \"{d}/copy.rtf\")"), None).is_err());
        assert_eq!(format_of("copy.rtf"), None);
        // Dropping it takes an explicit empty password.
        run(
            &format!("{open}FileSave (Filename: \"{d}/clear.wpd\"; Password: \"\")"),
            None,
        )
        .unwrap();
        assert_eq!(format_of("clear.wpd"), Some(DocumentFormat::Wpd68));
        // It belongs to that document only.
        run(&format!("{open}FileNew ()\nFileSave (Filename: \"{d}/other.wpd\")"), None).unwrap();
        assert_eq!(format_of("other.wpd"), Some(DocumentFormat::Wpd68));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
