//! WordPerfect 8.1 Equation language parser and pure-integer 2D math layout engine.
//!
//! Supports grouping (`{ ... }`), fractions (`OVER`/`ATOP`), scripts (`SUP`/`^`, `SUB`/`_`),
//! limits (`FROM`/`TO`), radicals (`SQRT`, `NROOT`), big operators (`SUM`, `PROD`, `INT`,
//! `DINT`, `OINT`, `UNION`, `INTER`, `LIM`), stretchy delimiters (`LEFT`/`RIGHT`),
//! `MATRIX { a & b # c & d }`, `STACK`, accents (`BAR`, `HAT`, `VEC`, `DOT`, `DDOT`, `TILDE`,
//! `OVERLINE`, `UNDERLINE`), font overrides (`BOLD`, `ITAL`, `FUNC`), spacing (`~`, `` ` ``),
//! and WordPerfect Greek / mathematical symbol keywords.

use crate::layout::{FontMetricsProvider, FontStyle, LayoutRule, PositionedGlyph};
use serde::{Deserialize, Serialize};

/// Non-axis-aligned or thin geometric stroke inside a laid-out equation (e.g. radical diagonal,
/// stretchy delimiter curves/brackets, vector arrow heads).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EqLineSegment {
    pub x0_wpu: i32,
    pub y0_wpu: i32,
    pub x1_wpu: i32,
    pub y1_wpu: i32,
    pub thickness_wpu: i32,
    pub rgb: [u8; 3],
}

/// Complete pure-integer 2D equation box relative to local `(0, 0)` top-left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaidOutEquation {
    pub width_wpu: i32,
    pub height_wpu: i32,
    /// Math baseline Y offset from top of equation box (`y = 0`).
    pub baseline_y_wpu: i32,
    pub glyphs: Vec<PositionedGlyph>,
    pub rules: Vec<LayoutRule>,
    pub segments: Vec<EqLineSegment>,
}

/// Equation AST node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EqNode {
    Row(Vec<EqNode>),
    Symbol { ch: String, upright: bool, bold: bool, italic: bool },
    Number(String),
    Space(i32), // relative width in thousandths of em
    Frac { num: Box<EqNode>, den: Box<EqNode>, bar: bool },
    Script { base: Box<EqNode>, sup: Option<Box<EqNode>>, sub: Option<Box<EqNode>> },
    Limits { op: Box<EqNode>, from: Option<Box<EqNode>>, to: Option<Box<EqNode>>, side_limits: bool },
    Sqrt { index: Option<Box<EqNode>>, radicand: Box<EqNode> },
    Delim { left: String, body: Box<EqNode>, right: String },
    Matrix(Vec<Vec<EqNode>>),
    Stack(Vec<EqNode>),
    Accent { kind: AccentKind, body: Box<EqNode> },
    Styled { bold: bool, italic: bool, upright: bool, body: Box<EqNode> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccentKind {
    Bar,
    Hat,
    Vec,
    Dot,
    DDot,
    Tilde,
    Overline,
    Underline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EqTok {
    Word(String),
    Number(String),
    Sym(String),
    LBrace,
    RBrace,
    Sup,
    Sub,
    Amp,
    Hash,
    Tilde,
    Backtick,
    Quote(String),
}

fn tokenize_eq(src: &str) -> Vec<EqTok> {
    let mut toks = Vec::new();
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '{' => { toks.push(EqTok::LBrace); i += 1; }
            '}' => { toks.push(EqTok::RBrace); i += 1; }
            '^' => { toks.push(EqTok::Sup); i += 1; }
            '_' => { toks.push(EqTok::Sub); i += 1; }
            '&' => { toks.push(EqTok::Amp); i += 1; }
            '#' => { toks.push(EqTok::Hash); i += 1; }
            '~' => { toks.push(EqTok::Tilde); i += 1; }
            '`' => { toks.push(EqTok::Backtick); i += 1; }
            '"' => {
                i += 1;
                let mut s = String::new();
                while i < chars.len() && chars[i] != '"' {
                    s.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
                toks.push(EqTok::Quote(s));
            }
            '0'..='9' => {
                let st = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                toks.push(EqTok::Number(chars[st..i].iter().collect()));
            }
            _ if c.is_ascii_alphabetic() => {
                let st = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric()) {
                    i += 1;
                }
                toks.push(EqTok::Word(chars[st..i].iter().collect()));
            }
            _ => {
                if i + 1 < chars.len() {
                    let two = match (c, chars[i + 1]) {
                        ('+', '-') => Some("±"),
                        ('-', '+') => Some("∓"),
                        ('<', '=') => Some("≤"),
                        ('>', '=') => Some("≥"),
                        ('!', '=') => Some("≠"),
                        ('~', '=') => Some("≈"),
                        ('-', '>') => Some("→"),
                        ('<', '-') => Some("←"),
                        ('=', '>') => Some("⇒"),
                        ('=', '=') => Some("≡"),
                        _ => None,
                    };
                    if let Some(sym) = two {
                        toks.push(EqTok::Sym(sym.to_string()));
                        i += 2;
                        continue;
                    }
                }
                toks.push(EqTok::Sym(c.to_string()));
                i += 1;
            }
        }
    }
    toks
}

/// Map WordPerfect equation keywords to Unicode symbols.
fn lookup_wp_eq_keyword(upper: &str) -> Option<&'static str> {
    match upper {
        // Lowercase Greek
        "ALPHA" => Some("α"), "BETA" => Some("β"), "GAMMA" => Some("γ"), "DELTA" => Some("δ"),
        "EPSILON" | "VAREP" => Some("ε"), "ZETA" => Some("ζ"), "ETA" => Some("η"), "THETA" => Some("θ"),
        "IOTA" => Some("ι"), "KAPPA" => Some("κ"), "LAMBDA" => Some("λ"), "MU" => Some("μ"),
        "NU" => Some("ν"), "XI" => Some("ξ"), "OMICRON" => Some("ο"), "PI" => Some("π"),
        "RHO" => Some("ρ"), "SIGMA" => Some("σ"), "TAU" => Some("τ"), "UPSILON" => Some("υ"),
        "PHI" | "VARPHI" => Some("φ"), "CHI" => Some("χ"), "PSI" => Some("ψ"), "OMEGA" => Some("ω"),
        // Uppercase Greek
        "CAPALPHA" => Some("Α"), "CAPBETA" => Some("Β"), "CAPGAMMA" => Some("Γ"), "CAPDELTA" => Some("Δ"),
        "CAPTHETA" => Some("Θ"), "CAPLAMBDA" => Some("Λ"), "CAPXI" => Some("Ξ"), "CAPPI" => Some("Π"),
        "CAPSIGMA" => Some("Σ"), "CAPUPSILON" => Some("Υ"), "CAPPHI" => Some("Φ"), "CAPPSI" => Some("Ψ"),
        "CAPOMEGA" => Some("Ω"),
        // Operators & relations
        "SUM" => Some("∑"), "PROD" => Some("∏"), "INT" => Some("∫"), "DINT" => Some("∫∫"),
        "OINT" => Some("∮"), "UNION" => Some("∪"), "INTER" => Some("∩"),
        "INF" | "INFINITY" => Some("∞"), "PARTIAL" => Some("∂"), "NABLA" | "GRAD" => Some("∇"),
        "PLUSMINUS" | "PM" => Some("±"), "MINUSPLUS" | "MP" => Some("∓"),
        "TIMES" | "CDOT" => Some("×"), "DIV" => Some("÷"), "DOTP" => Some("·"),
        "LE" | "LEQ" => Some("≤"), "GE" | "GEQ" => Some("≥"), "NE" | "NEQ" => Some("≠"),
        "APPROX" => Some("≈"), "EQUIV" => Some("≡"), "PROPTO" => Some("∝"), "SIM" => Some("~"),
        "TOARROW" | "RARROW" | "ARROW" => Some("→"), "LARROW" => Some("←"), "LRARROW" => Some("↔"),
        "IMPLIES" | "DRARROW" => Some("⇒"), "IFF" => Some("⇔"),
        "IN" | "ELEMENT" => Some("∈"), "NOTIN" => Some("∉"),
        "SUBSET" => Some("⊂"), "SUPERSET" => Some("⊃"), "SUBSETEQ" => Some("⊆"),
        "EMPTYSET" => Some("∅"), "FORALL" => Some("∀"), "EXISTS" => Some("∃"),
        "THEREFORE" => Some("∴"), "PERP" => Some("⊥"), "ANGLE" => Some("∠"),
        "DEG" | "DEGREE" => Some("°"), "CDOTS" | "ELLIPSIS" => Some("…"),
        "PRIME" => Some("′"), "LBRACE" => Some("{"), "RBRACE" => Some("}"),
        "LBRACK" => Some("["), "RBRACK" => Some("]"),
        _ => None,
    }
}

fn lookup_wp_eq_keyword_cased(raw: &str, upper: &str) -> Option<&'static str> {
    let leading_upper = raw.chars().next().is_some_and(|c| c.is_ascii_uppercase());
    if leading_upper {
        match upper {
            "ALPHA" => return Some("Α"),
            "BETA" => return Some("Β"),
            "GAMMA" => return Some("Γ"),
            "DELTA" => return Some("Δ"),
            "EPSILON" => return Some("Ε"),
            "ZETA" => return Some("Ζ"),
            "ETA" => return Some("Η"),
            "THETA" => return Some("Θ"),
            "IOTA" => return Some("Ι"),
            "KAPPA" => return Some("Κ"),
            "LAMBDA" => return Some("Λ"),
            "MU" => return Some("Μ"),
            "NU" => return Some("Ν"),
            "XI" => return Some("Ξ"),
            "OMICRON" => return Some("Ο"),
            "PI" => return Some("Π"),
            "RHO" => return Some("Ρ"),
            "SIGMA" => return Some("Σ"),
            "TAU" => return Some("Τ"),
            "UPSILON" => return Some("Υ"),
            "PHI" => return Some("Φ"),
            "CHI" => return Some("Χ"),
            "PSI" => return Some("Ψ"),
            "OMEGA" => return Some("Ω"),
            _ => {}
        }
    }
    lookup_wp_eq_keyword(upper)
}

fn is_big_op(upper: &str) -> bool {
    matches!(upper, "SUM" | "PROD" | "INT" | "DINT" | "OINT" | "UNION" | "INTER" | "LIM")
}

fn is_upright_func(upper: &str) -> bool {
    matches!(
        upper,
        "SIN" | "COS" | "TAN" | "COT" | "SEC" | "CSC" | "ARCSIN" | "ARCCOS" | "ARCTAN"
            | "SINH" | "COSH" | "TANH" | "LOG" | "LN" | "EXP" | "LIM" | "DET" | "MAX"
            | "MIN" | "MOD" | "DIM" | "KER" | "DEG"
    )
}

/// Deepest operator/brace nesting kept; deeper source is dropped instead of exhausting the stack.
const MAX_EQ_DEPTH: usize = 32;
/// Longest equation source laid out, in characters.
const MAX_EQ_SOURCE_CHARS: usize = 16_384;

struct EqParser {
    toks: Vec<EqTok>,
    pos: usize,
    depth: usize,
    /// `a OVER b OVER c ...` nests to the left, so repeated operators count against the depth too.
    chained_fracs: usize,
}

impl EqParser {
    fn peek(&self) -> Option<&EqTok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<EqTok> {
        if self.pos < self.toks.len() {
            let t = self.toks[self.pos].clone();
            self.pos += 1;
            Some(t)
        } else {
            None
        }
    }

    fn peek_word_is(&self, kw: &str) -> bool {
        matches!(self.peek(), Some(EqTok::Word(w)) if w.eq_ignore_ascii_case(kw))
    }

    fn parse_row(&mut self, stop_at_right: bool, stop_at_sep: bool) -> EqNode {
        let mut items = Vec::new();
        while let Some(tok) = self.peek().cloned() {
            if matches!(tok, EqTok::RBrace) {
                break;
            }
            if stop_at_sep && matches!(tok, EqTok::Amp | EqTok::Hash) {
                break;
            }
            if stop_at_right && self.peek_word_is("RIGHT") {
                break;
            }
            if self.peek_word_is("TO") || self.peek_word_is("FROM") {
                break;
            }
            let node = self.parse_frac(stop_at_right, stop_at_sep);
            items.push(node);
        }
        if items.len() == 1 {
            items.pop().unwrap()
        } else {
            EqNode::Row(items)
        }
    }

    fn parse_frac(&mut self, stop_at_right: bool, stop_at_sep: bool) -> EqNode {
        let mut lhs = self.parse_scripts();
        let mut chained = false;
        while self.peek_word_is("OVER") || self.peek_word_is("ATOP") {
            let bar = self.peek_word_is("OVER");
            self.next();
            let rhs = self.parse_scripts();
            if chained {
                self.chained_fracs += 1;
                if self.chained_fracs > MAX_EQ_DEPTH {
                    continue;
                }
            }
            chained = true;
            lhs = EqNode::Frac {
                num: Box::new(lhs),
                den: Box::new(rhs),
                bar,
            };
        }
        let _ = (stop_at_right, stop_at_sep);
        lhs
    }

    fn parse_scripts(&mut self) -> EqNode {
        let base = self.parse_primary();
        let mut sup: Option<Box<EqNode>> = None;
        let mut sub: Option<Box<EqNode>> = None;
        let mut from: Option<Box<EqNode>> = None;
        let mut to: Option<Box<EqNode>> = None;
        let mut has_limits = false;

        loop {
            if matches!(self.peek(), Some(EqTok::Sup)) || self.peek_word_is("SUP") {
                self.next();
                sup = Some(Box::new(self.parse_primary()));
            } else if matches!(self.peek(), Some(EqTok::Sub)) || self.peek_word_is("SUB") {
                self.next();
                sub = Some(Box::new(self.parse_primary()));
            } else if self.peek_word_is("FROM") {
                has_limits = true;
                self.next();
                from = Some(Box::new(self.parse_primary()));
            } else if self.peek_word_is("TO") {
                has_limits = true;
                self.next();
                to = Some(Box::new(self.parse_primary()));
            } else {
                break;
            }
        }

        let is_int = matches!(&base, EqNode::Symbol { ch, .. } if ch == "∫" || ch == "∫∫" || ch == "∮");
        if has_limits {
            EqNode::Limits {
                op: Box::new(base),
                from: from.or(sub),
                to: to.or(sup),
                side_limits: is_int,
            }
        } else if sup.is_some() || sub.is_some() {
            let is_center_op = matches!(&base, EqNode::Symbol { ch, .. } if matches!(ch.as_str(), "∑" | "∏" | "∪" | "∩" | "lim"));
            if is_center_op {
                EqNode::Limits {
                    op: Box::new(base),
                    from: sub,
                    to: sup,
                    side_limits: false,
                }
            } else {
                EqNode::Script {
                    base: Box::new(base),
                    sup,
                    sub,
                }
            }
        } else {
            base
        }
    }

    fn parse_primary(&mut self) -> EqNode {
        if self.depth >= MAX_EQ_DEPTH {
            self.next();
            return EqNode::Row(Vec::new());
        }
        self.depth += 1;
        let node = self.parse_primary_inner();
        self.depth -= 1;
        node
    }

    fn parse_primary_inner(&mut self) -> EqNode {
        let Some(tok) = self.next() else {
            return EqNode::Row(Vec::new());
        };
        match tok {
            EqTok::LBrace => {
                let inner = self.parse_row(false, false);
                if matches!(self.peek(), Some(EqTok::RBrace)) {
                    self.next();
                }
                inner
            }
            EqTok::RBrace => EqNode::Row(Vec::new()),
            EqTok::Tilde => EqNode::Space(320),
            EqTok::Backtick => EqNode::Space(160),
            EqTok::Quote(s) => EqNode::Symbol {
                ch: s,
                upright: true,
                bold: false,
                italic: false,
            },
            EqTok::Number(n) => EqNode::Number(n),
            EqTok::Sym(s) => {
                let mapped = match s.as_str() {
                    "-" => "−".to_string(),
                    "*" => "·".to_string(),
                    _ => s,
                };
                EqNode::Symbol {
                    ch: mapped,
                    upright: true,
                    bold: false,
                    italic: false,
                }
            }
            EqTok::Amp | EqTok::Hash => EqNode::Row(Vec::new()),
            EqTok::Sup | EqTok::Sub => EqNode::Row(Vec::new()),
            EqTok::Word(w) => {
                let upper = w.to_ascii_uppercase();
                match upper.as_str() {
                    "SQRT" => {
                        let rad = self.parse_primary();
                        EqNode::Sqrt {
                            index: None,
                            radicand: Box::new(rad),
                        }
                    }
                    "NROOT" => {
                        let idx = self.parse_primary();
                        let rad = self.parse_primary();
                        EqNode::Sqrt {
                            index: Some(Box::new(idx)),
                            radicand: Box::new(rad),
                        }
                    }
                    "LEFT" => {
                        let ld = self.read_delim();
                        let body = self.parse_row(true, false);
                        let rd = if self.peek_word_is("RIGHT") {
                            self.next();
                            self.read_delim()
                        } else {
                            ".".into()
                        };
                        EqNode::Delim {
                            left: ld,
                            body: Box::new(body),
                            right: rd,
                        }
                    }
                    "MATRIX" => {
                        let rows = self.parse_grid();
                        EqNode::Matrix(rows)
                    }
                    "STACK" => {
                        let rows = self.parse_grid();
                        EqNode::Stack(
                            rows.into_iter()
                                .map(|mut r| {
                                    if r.len() == 1 {
                                        r.pop().unwrap()
                                    } else {
                                        EqNode::Row(r)
                                    }
                                })
                                .collect(),
                        )
                    }
                    "BAR" | "OVERLINE" => EqNode::Accent {
                        kind: if upper == "BAR" { AccentKind::Bar } else { AccentKind::Overline },
                        body: Box::new(self.parse_primary()),
                    },
                    "UNDERLINE" => EqNode::Accent {
                        kind: AccentKind::Underline,
                        body: Box::new(self.parse_primary()),
                    },
                    "HAT" => EqNode::Accent {
                        kind: AccentKind::Hat,
                        body: Box::new(self.parse_primary()),
                    },
                    "VEC" => EqNode::Accent {
                        kind: AccentKind::Vec,
                        body: Box::new(self.parse_primary()),
                    },
                    "DOT" => EqNode::Accent {
                        kind: AccentKind::Dot,
                        body: Box::new(self.parse_primary()),
                    },
                    "DDOT" => EqNode::Accent {
                        kind: AccentKind::DDot,
                        body: Box::new(self.parse_primary()),
                    },
                    "TILDE" => EqNode::Accent {
                        kind: AccentKind::Tilde,
                        body: Box::new(self.parse_primary()),
                    },
                    "BOLD" => EqNode::Styled {
                        bold: true,
                        italic: false,
                        upright: false,
                        body: Box::new(self.parse_primary()),
                    },
                    "ITAL" => EqNode::Styled {
                        bold: false,
                        italic: true,
                        upright: false,
                        body: Box::new(self.parse_primary()),
                    },
                    "FUNC" => EqNode::Styled {
                        bold: false,
                        italic: false,
                        upright: true,
                        body: Box::new(self.parse_primary()),
                    },
                    _ => {
                        if upper == "LIM" {
                            EqNode::Symbol {
                                ch: "lim".into(),
                                upright: true,
                                bold: false,
                                italic: false,
                            }
                        } else if let Some(sym) = lookup_wp_eq_keyword_cased(&w, &upper) {
                            let is_lower_greek = sym.chars().all(|c| ('α'..='ω').contains(&c));
                            EqNode::Symbol {
                                ch: sym.into(),
                                upright: is_big_op(&upper) || !is_lower_greek,
                                bold: false,
                                italic: is_lower_greek,
                            }
                        } else if is_upright_func(&upper) {
                            EqNode::Symbol {
                                ch: w.to_ascii_lowercase(),
                                upright: true,
                                bold: false,
                                italic: false,
                            }
                        } else {
                            // Math variable identifier (italic by convention).
                            EqNode::Symbol {
                                ch: w,
                                upright: false,
                                bold: false,
                                italic: true,
                            }
                        }
                    }
                }
            }
        }
    }

    fn read_delim(&mut self) -> String {
        match self.next() {
            Some(EqTok::Sym(s)) => s,
            Some(EqTok::Word(w)) => match w.to_ascii_uppercase().as_str() {
                "LBRACE" => "{".into(),
                "RBRACE" => "}".into(),
                "LBRACK" => "[".into(),
                "RBRACK" => "]".into(),
                "LPAREN" => "(".into(),
                "RPAREN" => ")".into(),
                "LINE" | "BAR" => "|".into(),
                _ => w,
            },
            _ => ".".into(),
        }
    }

    fn parse_grid(&mut self) -> Vec<Vec<EqNode>> {
        if !matches!(self.peek(), Some(EqTok::LBrace)) {
            return vec![vec![self.parse_primary()]];
        }
        self.next(); // consume '{'
        let mut rows = Vec::new();
        let mut cur_row = Vec::new();
        loop {
            if matches!(self.peek(), Some(EqTok::RBrace) | None) {
                break;
            }
            let cell = self.parse_row(false, true);
            cur_row.push(cell);
            match self.peek() {
                Some(EqTok::Amp) => {
                    self.next();
                }
                Some(EqTok::Hash) => {
                    self.next();
                    rows.push(std::mem::take(&mut cur_row));
                }
                _ => break,
            }
        }
        if !cur_row.is_empty() {
            rows.push(cur_row);
        }
        if matches!(self.peek(), Some(EqTok::RBrace)) {
            self.next();
        }
        rows
    }
}

/// Parse a WP 8.1 equation string into an AST.
pub fn parse_equation(source: &str) -> EqNode {
    let mut parser = EqParser {
        toks: tokenize_eq(source),
        pos: 0,
        depth: 0,
        chained_fracs: 0,
    };
    parser.parse_row(false, false)
}

/// Internal positioned math box relative to its own top-left `(0, 0)`.
struct EqBox {
    width: i32,
    ascent: i32,
    descent: i32,
    glyphs: Vec<PositionedGlyph>,
    rules: Vec<LayoutRule>,
    segments: Vec<EqLineSegment>,
}

impl EqBox {
    fn empty() -> Self {
        Self {
            width: 0,
            ascent: 0,
            descent: 0,
            glyphs: Vec::new(),
            rules: Vec::new(),
            segments: Vec::new(),
        }
    }

    fn height(&self) -> i32 {
        self.ascent + self.descent
    }

    fn shift(&mut self, dx: i32, dy: i32) {
        for g in &mut self.glyphs {
            g.x_wpu += dx;
            g.baseline_y_wpu += dy;
        }
        for r in &mut self.rules {
            r.x0_wpu += dx;
            r.y0_wpu += dy;
            r.x1_wpu += dx;
            r.y1_wpu += dy;
        }
        for s in &mut self.segments {
            s.x0_wpu += dx;
            s.y0_wpu += dy;
            s.x1_wpu += dx;
            s.y1_wpu += dy;
        }
    }

    fn merge(&mut self, mut other: EqBox, dx: i32, dy: i32) {
        other.shift(dx, dy);
        self.glyphs.extend(other.glyphs);
        self.rules.extend(other.rules);
        self.segments.extend(other.segments);
    }
}

fn scaled_size(base_50pt: u32, num: u32, den: u32) -> u32 {
    ((base_50pt as u64 * num as u64 + (den as u64 / 2)) / den as u64).clamp(150, 7200) as u32
}

fn size_to_wpu(size_50pt: u32) -> i32 {
    // 1 pt = 50/3 WPU -> size_50pt / 3 WPU.
    (size_50pt / 3).max(40) as i32
}

fn layout_text_run(
    text: &str,
    style: &FontStyle,
    metrics: &dyn FontMetricsProvider,
) -> EqBox {
    let fm = metrics.line_metrics_wpu(style);
    let em_wpu = size_to_wpu(style.size_50pt);
    let asc = fm.ascender_wpu.max((em_wpu * 78) / 100);
    let desc = fm.descender_wpu.max((em_wpu * 22) / 100);
    let mut x = 0i32;
    let mut glyphs = Vec::new();
    for ch in text.chars() {
        let adv_em = if ch == '−' {
            metrics.char_width_em(style, '-')
        } else {
            metrics.char_width_em(style, ch)
        };
        let adv_wpu = ((adv_em as i64 * em_wpu as i64 + 500) / 1000).max((em_wpu / 4) as i64) as i32;
        glyphs.push(PositionedGlyph {
            token_index: 0,
            ch: if ch == '−' { '-' } else { ch },
            x_wpu: x,
            baseline_y_wpu: asc,
            advance_wpu: adv_wpu,
            is_space: ch == ' ',
            style: style.clone(),
            underline: false,
            double_underline: false,
            strikeout: false,
            outline: false,
            shadow: false,
            redline: false,
            reverse_video: false,
            color_rgb: [0, 0, 0],
            highlight_rgb: None,
            underline_offset_wpu: 24,
            underline_thickness_wpu: 12,
            strikeout_offset_wpu: asc / 2,
        });
        x += adv_wpu;
    }
    EqBox {
        width: x,
        ascent: asc,
        descent: desc,
        glyphs,
        rules: Vec::new(),
        segments: Vec::new(),
    }
}

fn layout_node(
    node: &EqNode,
    style: &FontStyle,
    metrics: &dyn FontMetricsProvider,
    depth: usize,
) -> EqBox {
    let em = size_to_wpu(style.size_50pt);
    let axis = (em * 28) / 100; // math axis height above baseline
    let rule_t = (em / 18).clamp(10, 28);
    let black = [0u8, 0u8, 0u8];
    let script_size = if depth == 0 {
        scaled_size(style.size_50pt, 70, 100)
    } else {
        scaled_size(style.size_50pt, 55, 70)
    };
    let mut script_style = style.clone();
    script_style.size_50pt = script_size;

    match node {
        EqNode::Row(items) => {
            if items.is_empty() {
                return EqBox::empty();
            }
            let boxes: Vec<EqBox> = items
                .iter()
                .map(|n| layout_node(n, style, metrics, depth))
                .collect();
            let max_asc = boxes.iter().map(|b| b.ascent).max().unwrap_or(0);
            let max_desc = boxes.iter().map(|b| b.descent).max().unwrap_or(0);
            let mut out = EqBox::empty();
            out.ascent = max_asc;
            out.descent = max_desc;
            let mut x = 0i32;
            let gap = (em / 20).max(4);
            for (i, b) in boxes.into_iter().enumerate() {
                let bw = b.width;
                let dy = max_asc - b.ascent;
                out.merge(b, x, dy);
                x += bw;
                if i + 1 < items.len() && bw > 0 {
                    x += gap;
                }
            }
            out.width = x;
            out
        }
        EqNode::Symbol { ch, upright, bold, italic } => {
            let mut st = style.clone();
            st.bold = st.bold || *bold;
            st.italic = if *upright { false } else { st.italic || *italic };
            let is_big = matches!(ch.as_str(), "∑" | "∏" | "∫" | "∫∫" | "∮" | "∪" | "∩");
            if is_big && depth == 0 {
                st.size_50pt = scaled_size(style.size_50pt, 145, 100);
            }
            let mut b = layout_text_run(ch, &st, metrics);
            if is_big {
                // Vertically center big operator around math axis.
                let mid = b.height() / 2;
                let target_mid = b.ascent - axis;
                let shift_y = mid - target_mid;
                let _ = shift_y;
                b.ascent = b.height() / 2 + axis;
                b.descent = (b.height() - b.ascent).max(0);
            }
            b
        }
        EqNode::Number(n) => {
            let mut st = style.clone();
            st.italic = false;
            layout_text_run(n, &st, metrics)
        }
        EqNode::Space(thousandths_em) => EqBox {
            width: ((em as i64 * *thousandths_em as i64) / 1000).max(0) as i32,
            ascent: 0,
            descent: 0,
            glyphs: Vec::new(),
            rules: Vec::new(),
            segments: Vec::new(),
        },
        EqNode::Styled { bold, italic, upright, body } => {
            let mut st = style.clone();
            if *bold { st.bold = true; }
            if *italic { st.italic = true; }
            if *upright { st.italic = false; }
            layout_node(body, &st, metrics, depth)
        }
        EqNode::Frac { num, den, bar } => {
            let nb = layout_node(num, style, metrics, depth + 1);
            let db = layout_node(den, style, metrics, depth + 1);
            let pad_x = (em / 8).max(16);
            let gap_y = (em / 6).max(20);
            let inner_w = nb.width.max(db.width);
            let total_w = inner_w + pad_x * 2;
            let bar_y = nb.height() + gap_y;
            let den_y = bar_y + rule_t + gap_y;
            let total_h = den_y + db.height();
            let mut out = EqBox::empty();
            out.width = total_w;
            out.ascent = (bar_y + axis).max(nb.height() + gap_y);
            out.descent = (total_h - out.ascent).max(0);
            let nx = (total_w - nb.width) / 2;
            let dx = (total_w - db.width) / 2;
            out.merge(nb, nx, 0);
            out.merge(db, dx, den_y);
            if *bar {
                out.rules.push(LayoutRule {
                    x0_wpu: pad_x / 2,
                    y0_wpu: bar_y,
                    x1_wpu: total_w - pad_x / 2,
                    y1_wpu: bar_y,
                    thickness_wpu: rule_t,
                    rgb: black,
                });
            }
            out
        }
        EqNode::Script { base, sup, sub } => {
            let bb = layout_node(base, style, metrics, depth);
            let sup_b = sup.as_ref().map(|n| layout_node(n, &script_style, metrics, depth + 1));
            let sub_b = sub.as_ref().map(|n| layout_node(n, &script_style, metrics, depth + 1));
            let sup_raise = (bb.ascent * 55) / 100;
            let sub_drop = (bb.descent.max(em / 5) * 90) / 100 + (em / 8);
            let top_extra = sup_b
                .as_ref()
                .map(|s| (sup_raise + s.height() - bb.ascent).max(0))
                .unwrap_or(0);
            let bot_extra = sub_b
                .as_ref()
                .map(|s| (sub_drop + s.descent - bb.descent).max(0))
                .unwrap_or(0);
            let mut out = EqBox::empty();
            out.ascent = bb.ascent + top_extra;
            out.descent = bb.descent + bot_extra;
            let bx_w = bb.width;
            out.merge(bb, 0, top_extra);
            let sx = bx_w + (em / 24).max(4);
            let mut sw = 0i32;
            if let Some(sb) = sup_b {
                sw = sw.max(sb.width);
                let sy = (out.ascent - sup_raise - sb.height()).max(0);
                out.merge(sb, sx, sy);
            }
            if let Some(sb) = sub_b {
                sw = sw.max(sb.width);
                let sy = out.ascent + sub_drop - sb.ascent;
                out.merge(sb, sx, sy);
            }
            out.width = if sw > 0 { sx + sw } else { bx_w };
            out
        }
        EqNode::Limits { op, from, to, side_limits } => {
            let ob = layout_node(op, style, metrics, depth);
            let fb = from.as_ref().map(|n| layout_node(n, &script_style, metrics, depth + 1));
            let tb = to.as_ref().map(|n| layout_node(n, &script_style, metrics, depth + 1));
            if *side_limits {
                let mut out = EqBox::empty();
                let mut extra_top = 0i32;
                let mut extra_bot = 0i32;
                if let Some(t) = &tb {
                    extra_top = (t.height() / 2).max(0);
                }
                if let Some(f) = &fb {
                    extra_bot = (f.height() / 2).max(0);
                }
                out.ascent = ob.ascent + extra_top;
                out.descent = ob.descent + extra_bot;
                let ow = ob.width;
                out.merge(ob, 0, extra_top);
                let sx = ow + (em / 12).max(8);
                let mut sw = 0i32;
                if let Some(t) = tb {
                    sw = sw.max(t.width);
                    out.merge(t, sx, 0);
                }
                if let Some(f) = fb {
                    sw = sw.max(f.width);
                    let fy = out.height() - f.height();
                    out.merge(f, sx, fy);
                }
                out.width = sx + sw;
                out
            } else {
                let gap_y = (em / 14).max(10);
                let tw = tb.as_ref().map(|b| b.width).unwrap_or(0);
                let fw = fb.as_ref().map(|b| b.width).unwrap_or(0);
                let max_w = ob.width.max(tw).max(fw);
                let top_h = tb.as_ref().map(|b| b.height() + gap_y).unwrap_or(0);
                let bot_h = fb.as_ref().map(|b| b.height() + gap_y).unwrap_or(0);
                let mut out = EqBox::empty();
                out.width = max_w;
                out.ascent = top_h + ob.ascent;
                out.descent = ob.descent + bot_h;
                let ox = (max_w - ob.width) / 2;
                let oh = ob.height();
                out.merge(ob, ox, top_h);
                if let Some(t) = tb {
                    let tx = (max_w - t.width) / 2;
                    out.merge(t, tx, 0);
                }
                if let Some(f) = fb {
                    let fx = (max_w - f.width) / 2;
                    out.merge(f, fx, top_h + oh + gap_y);
                }
                out
            }
        }
        EqNode::Sqrt { index, radicand } => {
            let rb = layout_node(radicand, style, metrics, depth);
            let idx_b = index.as_ref().map(|n| layout_node(n, &script_style, metrics, depth + 1));
            let gap_top = (em / 7).max(14);
            let hook_w = (em / 2).max(60);
            let pad_r = (em / 10).max(12);
            let idx_w = idx_b.as_ref().map(|b| b.width).unwrap_or(0);
            let lead_x = idx_w.max(0);
            let total_h = gap_top + rule_t + rb.height();
            let mut out = EqBox::empty();
            out.width = lead_x + hook_w + rb.width + pad_r;
            out.ascent = gap_top + rule_t + rb.ascent;
            out.descent = rb.descent;
            let rx = lead_x + hook_w;
            let rw = rb.width;
            out.merge(rb, rx, gap_top + rule_t);
            // Radical hook + diagonal + overbar rule.
            let y_bar = gap_top;
            let y_bot = total_h - (em / 12).max(6);
            let y_kick = y_bar + (y_bot - y_bar) * 58 / 100;
            out.segments.push(EqLineSegment {
                x0_wpu: lead_x,
                y0_wpu: y_kick,
                x1_wpu: lead_x + hook_w / 3,
                y1_wpu: y_kick - (em / 16).max(6),
                thickness_wpu: rule_t,
                rgb: black,
            });
            out.segments.push(EqLineSegment {
                x0_wpu: lead_x + hook_w / 3,
                y0_wpu: y_kick - (em / 16).max(6),
                x1_wpu: lead_x + (hook_w * 2) / 3,
                y1_wpu: y_bot,
                thickness_wpu: rule_t,
                rgb: black,
            });
            out.segments.push(EqLineSegment {
                x0_wpu: lead_x + (hook_w * 2) / 3,
                y0_wpu: y_bot,
                x1_wpu: rx,
                y1_wpu: y_bar,
                thickness_wpu: rule_t,
                rgb: black,
            });
            out.rules.push(LayoutRule {
                x0_wpu: rx,
                y0_wpu: y_bar,
                x1_wpu: rx + rw + pad_r / 2,
                y1_wpu: y_bar,
                thickness_wpu: rule_t,
                rgb: black,
            });
            if let Some(ib) = idx_b {
                let iy = (y_kick - ib.height()).max(0);
                out.merge(ib, 0, iy);
            }
            out
        }
        EqNode::Delim { left, body, right } => {
            let bb = layout_node(body, style, metrics, depth);
            let h = bb.height().max(em);
            let dw = if h > (em * 3) / 2 { (em * 3) / 8 } else { (em / 3).max(40) };
            let mut out = EqBox::empty();
            out.ascent = bb.ascent;
            out.descent = bb.descent;
            let mut x = 0i32;
            if left != "." && !left.is_empty() {
                draw_stretchy_delim(&mut out, left, x, 0, dw, h, rule_t, black);
                x += dw + (em / 12).max(8);
            }
            let bw = bb.width;
            out.merge(bb, x, 0);
            x += bw;
            if right != "." && !right.is_empty() {
                x += (em / 12).max(8);
                draw_stretchy_delim(&mut out, right, x, 0, dw, h, rule_t, black);
                x += dw;
            }
            out.width = x;
            out
        }
        EqNode::Matrix(rows) => {
            if rows.is_empty() {
                return EqBox::empty();
            }
            let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(1);
            let mut laid: Vec<Vec<EqBox>> = Vec::with_capacity(rows.len());
            let mut col_w = vec![0i32; ncols];
            let mut row_h = vec![0i32; rows.len()];
            for (ri, r) in rows.iter().enumerate() {
                let mut lr = Vec::with_capacity(r.len());
                for (ci, c) in r.iter().enumerate() {
                    let b = layout_node(c, style, metrics, depth + 1);
                    col_w[ci] = col_w[ci].max(b.width);
                    row_h[ri] = row_h[ri].max(b.height());
                    lr.push(b);
                }
                laid.push(lr);
            }
            let h_gap = (em / 2).max(48);
            let v_gap = (em / 4).max(24);
            let total_w: i32 = col_w.iter().sum::<i32>() + h_gap * (ncols.saturating_sub(1) as i32);
            let total_h: i32 = row_h.iter().sum::<i32>() + v_gap * (rows.len().saturating_sub(1) as i32);
            let mut out = EqBox::empty();
            out.width = total_w;
            out.ascent = total_h / 2 + axis;
            out.descent = (total_h - out.ascent).max(0);
            let mut y = 0i32;
            for (ri, lr) in laid.into_iter().enumerate() {
                let mut x = 0i32;
                let rh = row_h[ri];
                for (ci, b) in lr.into_iter().enumerate() {
                    let cw = col_w[ci];
                    let bx = x + (cw - b.width) / 2;
                    let by = y + (rh - b.height()) / 2;
                    out.merge(b, bx, by);
                    x += cw + h_gap;
                }
                y += rh + v_gap;
            }
            out
        }
        EqNode::Stack(items) => {
            if items.is_empty() {
                return EqBox::empty();
            }
            let laid: Vec<EqBox> = items
                .iter()
                .map(|n| layout_node(n, style, metrics, depth + 1))
                .collect();
            let max_w = laid.iter().map(|b| b.width).max().unwrap_or(0);
            let v_gap = (em / 6).max(16);
            let total_h: i32 =
                laid.iter().map(|b| b.height()).sum::<i32>() + v_gap * (laid.len().saturating_sub(1) as i32);
            let mut out = EqBox::empty();
            out.width = max_w;
            out.ascent = total_h / 2 + axis;
            out.descent = (total_h - out.ascent).max(0);
            let mut y = 0i32;
            for b in laid {
                let bh = b.height();
                let bx = (max_w - b.width) / 2;
                out.merge(b, bx, y);
                y += bh + v_gap;
            }
            out
        }
        EqNode::Accent { kind, body } => {
            let bb = layout_node(body, style, metrics, depth);
            let pad_t = (em / 5).max(20);
            let mut out = EqBox::empty();
            out.width = bb.width;
            let bw = bb.width;
            if *kind == AccentKind::Underline {
                out.ascent = bb.ascent;
                out.descent = bb.descent + rule_t + 16;
                let uy = bb.height() + 10;
                out.merge(bb, 0, 0);
                out.rules.push(LayoutRule {
                    x0_wpu: 0,
                    y0_wpu: uy,
                    x1_wpu: bw,
                    y1_wpu: uy,
                    thickness_wpu: rule_t,
                    rgb: black,
                });
            } else {
                out.ascent = bb.ascent + pad_t;
                out.descent = bb.descent;
                out.merge(bb, 0, pad_t);
                let ay = pad_t / 2;
                match kind {
                    AccentKind::Bar | AccentKind::Overline => {
                        out.rules.push(LayoutRule {
                            x0_wpu: 0,
                            y0_wpu: ay,
                            x1_wpu: bw,
                            y1_wpu: ay,
                            thickness_wpu: rule_t,
                            rgb: black,
                        });
                    }
                    AccentKind::Hat => {
                        out.segments.push(EqLineSegment { x0_wpu: 0, y0_wpu: ay + 14, x1_wpu: bw / 2, y1_wpu: ay - 12, thickness_wpu: rule_t, rgb: black });
                        out.segments.push(EqLineSegment { x0_wpu: bw / 2, y0_wpu: ay - 12, x1_wpu: bw, y1_wpu: ay + 14, thickness_wpu: rule_t, rgb: black });
                    }
                    AccentKind::Vec => {
                        out.rules.push(LayoutRule { x0_wpu: 0, y0_wpu: ay, x1_wpu: bw, y1_wpu: ay, thickness_wpu: rule_t, rgb: black });
                        out.segments.push(EqLineSegment { x0_wpu: (bw - 24).max(0), y0_wpu: ay - 14, x1_wpu: bw, y1_wpu: ay, thickness_wpu: rule_t, rgb: black });
                        out.segments.push(EqLineSegment { x0_wpu: (bw - 24).max(0), y0_wpu: ay + 14, x1_wpu: bw, y1_wpu: ay, thickness_wpu: rule_t, rgb: black });
                    }
                    AccentKind::Dot => {
                        out.rules.push(LayoutRule { x0_wpu: bw / 2 - 6, y0_wpu: ay, x1_wpu: bw / 2 + 6, y1_wpu: ay, thickness_wpu: rule_t + 6, rgb: black });
                    }
                    AccentKind::DDot => {
                        out.rules.push(LayoutRule { x0_wpu: bw / 3 - 6, y0_wpu: ay, x1_wpu: bw / 3 + 6, y1_wpu: ay, thickness_wpu: rule_t + 4, rgb: black });
                        out.rules.push(LayoutRule { x0_wpu: (2 * bw) / 3 - 6, y0_wpu: ay, x1_wpu: (2 * bw) / 3 + 6, y1_wpu: ay, thickness_wpu: rule_t + 4, rgb: black });
                    }
                    AccentKind::Tilde => {
                        out.segments.push(EqLineSegment { x0_wpu: 0, y0_wpu: ay + 8, x1_wpu: bw / 3, y1_wpu: ay - 10, thickness_wpu: rule_t, rgb: black });
                        out.segments.push(EqLineSegment { x0_wpu: bw / 3, y0_wpu: ay - 10, x1_wpu: (2 * bw) / 3, y1_wpu: ay + 10, thickness_wpu: rule_t, rgb: black });
                        out.segments.push(EqLineSegment { x0_wpu: (2 * bw) / 3, y0_wpu: ay + 10, x1_wpu: bw, y1_wpu: ay - 8, thickness_wpu: rule_t, rgb: black });
                    }
                    AccentKind::Underline => {}
                }
            }
            out
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_stretchy_delim(
    out: &mut EqBox,
    d: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    t: i32,
    rgb: [u8; 3],
) {
    let tip = (w * 2) / 3;
    match d {
        "(" => {
            out.segments.push(EqLineSegment { x0_wpu: x + tip, y0_wpu: y, x1_wpu: x + w / 5, y1_wpu: y + h / 4, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: x + w / 5, y0_wpu: y + h / 4, x1_wpu: x + w / 5, y1_wpu: y + (3 * h) / 4, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: x + w / 5, y0_wpu: y + (3 * h) / 4, x1_wpu: x + tip, y1_wpu: y + h, thickness_wpu: t, rgb });
        }
        ")" => {
            out.segments.push(EqLineSegment { x0_wpu: x + w - tip, y0_wpu: y, x1_wpu: x + (4 * w) / 5, y1_wpu: y + h / 4, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: x + (4 * w) / 5, y0_wpu: y + h / 4, x1_wpu: x + (4 * w) / 5, y1_wpu: y + (3 * h) / 4, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: x + (4 * w) / 5, y0_wpu: y + (3 * h) / 4, x1_wpu: x + w - tip, y1_wpu: y + h, thickness_wpu: t, rgb });
        }
        "[" => {
            out.rules.push(LayoutRule { x0_wpu: x + w / 4, y0_wpu: y, x1_wpu: x + w / 4, y1_wpu: y + h, thickness_wpu: t, rgb });
            out.rules.push(LayoutRule { x0_wpu: x + w / 4, y0_wpu: y, x1_wpu: x + w, y1_wpu: y, thickness_wpu: t, rgb });
            out.rules.push(LayoutRule { x0_wpu: x + w / 4, y0_wpu: y + h, x1_wpu: x + w, y1_wpu: y + h, thickness_wpu: t, rgb });
        }
        "]" => {
            out.rules.push(LayoutRule { x0_wpu: x + (3 * w) / 4, y0_wpu: y, x1_wpu: x + (3 * w) / 4, y1_wpu: y + h, thickness_wpu: t, rgb });
            out.rules.push(LayoutRule { x0_wpu: x, y0_wpu: y, x1_wpu: x + (3 * w) / 4, y1_wpu: y, thickness_wpu: t, rgb });
            out.rules.push(LayoutRule { x0_wpu: x, y0_wpu: y + h, x1_wpu: x + (3 * w) / 4, y1_wpu: y + h, thickness_wpu: t, rgb });
        }
        "{" => {
            let mx = x + w / 2;
            let my = y + h / 2;
            out.segments.push(EqLineSegment { x0_wpu: x + w, y0_wpu: y, x1_wpu: mx, y1_wpu: y + h / 8, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: mx, y0_wpu: y + h / 8, x1_wpu: mx, y1_wpu: my - h / 10, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: mx, y0_wpu: my - h / 10, x1_wpu: x, y1_wpu: my, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: x, y0_wpu: my, x1_wpu: mx, y1_wpu: my + h / 10, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: mx, y0_wpu: my + h / 10, x1_wpu: mx, y1_wpu: y + h - h / 8, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: mx, y0_wpu: y + h - h / 8, x1_wpu: x + w, y1_wpu: y + h, thickness_wpu: t, rgb });
        }
        "}" => {
            let mx = x + w / 2;
            let my = y + h / 2;
            out.segments.push(EqLineSegment { x0_wpu: x, y0_wpu: y, x1_wpu: mx, y1_wpu: y + h / 8, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: mx, y0_wpu: y + h / 8, x1_wpu: mx, y1_wpu: my - h / 10, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: mx, y0_wpu: my - h / 10, x1_wpu: x + w, y1_wpu: my, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: x + w, y0_wpu: my, x1_wpu: mx, y1_wpu: my + h / 10, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: mx, y0_wpu: my + h / 10, x1_wpu: mx, y1_wpu: y + h - h / 8, thickness_wpu: t, rgb });
            out.segments.push(EqLineSegment { x0_wpu: mx, y0_wpu: y + h - h / 8, x1_wpu: x, y1_wpu: y + h, thickness_wpu: t, rgb });
        }
        _ => {
            // Single vertical bar '|' or fallback.
            let mx = x + w / 2;
            out.rules.push(LayoutRule { x0_wpu: mx, y0_wpu: y, x1_wpu: mx, y1_wpu: y + h, thickness_wpu: t, rgb });
        }
    }
}

/// Lay out a WordPerfect equation string into a deterministic pure-integer `LaidOutEquation`.
pub fn layout_equation_wpu(
    source: &str,
    base_style: &FontStyle,
    metrics: &dyn FontMetricsProvider,
) -> LaidOutEquation {
    let source = source
        .char_indices()
        .nth(MAX_EQ_SOURCE_CHARS)
        .map_or(source, |(end, _)| &source[..end]);
    let ast = parse_equation(source);
    let b = layout_node(&ast, base_style, metrics, 0);
    let pad = 20i32;
    let mut shifted = b;
    shifted.shift(pad, pad);
    LaidOutEquation {
        width_wpu: (shifted.width + pad * 2).max(120),
        height_wpu: (shifted.height() + pad * 2).max(120),
        baseline_y_wpu: shifted.ascent + pad,
        glyphs: shifted.glyphs,
        rules: shifted.rules,
        segments: shifted.segments,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::FallbackMetrics;

    #[test]
    fn parses_and_lays_out_quadratic_sum_and_matrix() {
        let m = FallbackMetrics;
        let st = FontStyle::default();
        let eq = layout_equation_wpu(
            "x = {-b +- SQRT {b^2 - 4ac}} OVER {2a}",
            &st,
            &m,
        );
        assert!(eq.width_wpu > 400 && eq.height_wpu > 300);
        assert!(!eq.rules.is_empty(), "expected fraction + radical overbar");
        assert!(!eq.segments.is_empty(), "expected radical hook");

        let eq2 = layout_equation_wpu(
            "SUM FROM {i=1} TO n x_i = LEFT [ MATRIX { a & b # c & d } RIGHT ]",
            &st,
            &m,
        );
        assert!(eq2.glyphs.iter().any(|g| g.ch == '∑'));
        assert!(eq2.rules.len() >= 4, "expected stretchy brackets");
    }
}
