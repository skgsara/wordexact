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
    Limits { op: Box<EqNode>, from: Option<Box<EqNode>>, to: Option<Box<EqNode>> },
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
        "TIMES" => Some("×"), "DIV" => Some("÷"), "DOTP" | "CDOT" => Some("·"),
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
    /// `a OVER b OVER c ...` and `a BAR BAR ...` nest to the left, so they count against the depth too.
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

    fn peek_accent(&self) -> Option<AccentKind> {
        let Some(EqTok::Word(w)) = self.peek() else { return None };
        Some(match w.to_ascii_uppercase().as_str() {
            "BAR" => AccentKind::Bar,
            "HAT" => AccentKind::Hat,
            "VEC" => AccentKind::Vec,
            "DOT" => AccentKind::Dot,
            "DDOT" => AccentKind::DDot,
            "TILDE" => AccentKind::Tilde,
            _ => return None,
        })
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
        let mut base = self.parse_primary();
        // Signs over a letter are written after it.
        while let Some(kind) = self.peek_accent() {
            self.next();
            self.chained_fracs += 1;
            if self.chained_fracs <= MAX_EQ_DEPTH {
                base = EqNode::Accent { kind, body: Box::new(base) };
            }
        }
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

        if has_limits {
            EqNode::Limits {
                op: Box::new(base),
                from: from.or(sub),
                to: to.or(sup),
            }
        } else if sup.is_some() || sub.is_some() {
            let is_center_op = matches!(&base, EqNode::Symbol { ch, .. } if matches!(ch.as_str(), "∑" | "∏" | "∪" | "∩" | "lim" | "LIM"));
            if is_center_op {
                EqNode::Limits {
                    op: Box::new(base),
                    from: sub,
                    to: sup,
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
            EqTok::Tilde => EqNode::Space(440),
            EqTok::Backtick => EqNode::Space(110),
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
                        let lower = !w.contains(|c: char| c.is_ascii_uppercase());
                        if lower && upper == "LIM" {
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
                        } else if lower && is_upright_func(&upper) {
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

/// Sizes measured in WP's PostScript for a 12-point equation, where an em is 200 WPU.
const EM: i32 = 200;

/// What stays the same in all parts of an equation.
struct EqContext<'a> {
    metrics: &'a dyn FontMetricsProvider,
    /// Em of the equation's own size; `measure` scales the measured sizes to it.
    em: i32,
}

impl EqContext<'_> {
    fn measure(&self, wpu: i32) -> i32 {
        scale(wpu, self.em)
    }

    /// Room above and below the baseline that text of one size takes up in a row.
    fn text_height(&self, em: i32) -> (i32, i32) {
        let part = |per_thousand: i32| div_round(em * per_thousand, 1000);
        (part(660) + self.measure(22), part(270) - self.measure(11))
    }
}

fn div_round(n: i32, d: i32) -> i32 {
    (n * 2 + d) / (d * 2)
}

/// A size measured at an em of 200 WPU, for another em.
fn scale(wpu: i32, em: i32) -> i32 {
    if wpu < 0 {
        -div_round(-wpu * em, EM)
    } else {
        div_round(wpu * em, EM)
    }
}

/// Text size at a nesting depth of scripts: whole, two thirds, then half.
fn size_at(base_50pt: u32, depth: usize) -> u32 {
    let size = match depth {
        0 => base_50pt,
        1 => (base_50pt * 2 + 1) / 3,
        _ => (base_50pt + 1) / 2,
    };
    size.clamp(150, 7200)
}

fn size_to_wpu(size_50pt: u32) -> i32 {
    // 1 pt = 50/3 WPU -> size_50pt / 3 WPU.
    (size_50pt / 3).max(40) as i32
}

/// Big operator drawn from its base line up: ink bottom below its glyph's baseline (per em), size
/// of the glyph, room below and above the row's baseline, and width when it stands in a row or
/// has limits. All measured but the glyph's own numbers, which are those of the Symbol font.
struct BigOp {
    ink_below: i32,
    glyph_em: i32,
    below: i32,
    above: i32,
    width: i32,
    space_after: i32,
}

fn big_op(ch: &str) -> Option<BigOp> {
    Some(match ch {
        "∑" => BigOp { ink_below: 123, glyph_em: 274, below: 55, above: 165, width: 220, space_after: 55 },
        "∏" | "∪" | "∩" => BigOp { ink_below: 123, glyph_em: 274, below: 55, above: 165, width: 225, space_after: 55 },
        "∫" | "∮" => BigOp { ink_below: 107, glyph_em: 317, below: 132, above: 198, width: 125, space_after: 0 },
        "∫∫" => BigOp { ink_below: 107, glyph_em: 317, below: 132, above: 198, width: 212, space_after: 0 },
        _ => return None,
    })
}

/// Advance of a mathematical sign in WP's own symbol font, per 200 WPU of text size.
fn sign_width(ch: char) -> Option<i32> {
    Some(match ch {
        '+' | '−' | '=' | '±' | '∓' | '≤' | '≥' | '≠' | '≡' | '≈' | '→' | '←' | '∈' | '∉' | '∞' => 120,
        '<' | '>' | '×' | '÷' => 113,
        '·' => 50,
        '∂' => 96,
        _ => return None,
    })
}

fn positioned(ch: char, style: &FontStyle, x: i32, baseline: i32, advance: i32) -> PositionedGlyph {
    PositionedGlyph {
        token_index: 0,
        ch,
        x_wpu: x,
        baseline_y_wpu: baseline,
        advance_wpu: advance,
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
        strikeout_offset_wpu: 0,
    }
}

fn layout_text_run(text: &str, style: &FontStyle, cx: &EqContext) -> EqBox {
    let em = size_to_wpu(style.size_50pt);
    let (ascent, descent) = cx.text_height(em);
    let mut out = EqBox { ascent, descent, ..EqBox::empty() };
    for ch in text.chars() {
        let advance = sign_width(ch).map_or_else(
            || div_round(cx.metrics.char_width_em(style, ch) * em, 1000),
            |w| scale(w, em),
        );
        let drawn = if ch == '−' { '-' } else { ch };
        // A hyphen stands in for the longer minus sign: center it in the sign's width.
        let dx = if ch == '−' {
            (advance - div_round(cx.metrics.char_width_em(style, '-') * em, 1000)).max(0) / 2
        } else {
            0
        };
        out.glyphs.push(positioned(drawn, style, out.width + dx, ascent, advance - dx));
        out.width += advance;
    }
    out
}

fn layout_big_op(ch: &str, op: &BigOp, style: &FontStyle, em: i32) -> EqBox {
    let mut style = style.clone();
    style.size_50pt = (style.size_50pt * op.glyph_em as u32 + 100) / 200;
    style.italic = false;
    let count = ch.chars().count() as i32;
    let width = scale(op.width, em);
    let mut out = EqBox { width, ascent: scale(op.above, em), descent: scale(op.below, em), ..EqBox::empty() };
    let baseline = out.height() - div_round(scale(op.glyph_em, em) * op.ink_below, 1000);
    for (i, c) in ch.chars().enumerate() {
        out.glyphs.push(positioned(c, &style, i as i32 * (width - scale(125, em)).max(0), baseline, width / count));
    }
    out
}

fn is_letter(node: &EqNode) -> bool {
    matches!(node, EqNode::Symbol { ch, upright: false, .. } if ch.chars().count() == 1)
}

fn is_plain_text(node: &EqNode) -> bool {
    match node {
        EqNode::Number(_) => true,
        EqNode::Symbol { ch, .. } => big_op(ch).is_none(),
        EqNode::Styled { body, .. } | EqNode::Accent { body, .. } => is_plain_text(body),
        _ => false,
    }
}

/// `depth` counts the scripts around the node; `style` always has the equation's own size.
fn layout_node(node: &EqNode, style: &FontStyle, cx: &EqContext, depth: usize) -> EqBox {
    let mut text_style = style.clone();
    text_style.size_50pt = size_at(style.size_50pt, depth);
    let em = size_to_wpu(text_style.size_50pt);
    let part = |wpu: i32| scale(wpu, em);
    let rule_t = part(7).max(5);
    let black = [0u8, 0u8, 0u8];

    match node {
        EqNode::Row(items) => {
            let boxes: Vec<EqBox> = items
                .iter()
                .map(|n| {
                    let mut b = layout_node(n, style, cx, depth);
                    if let EqNode::Symbol { ch, .. } = n {
                        b.width += big_op(ch).map_or(0, |op| part(op.space_after));
                    } else if let EqNode::Limits { op, .. } = n {
                        if let EqNode::Symbol { ch, .. } = &**op {
                            b.width += big_op(ch).map_or(0, |op| part(op.space_after));
                        }
                    }
                    b
                })
                .collect();
            let mut out = EqBox::empty();
            out.ascent = boxes.iter().map(|b| b.ascent).max().unwrap_or(0);
            out.descent = boxes.iter().map(|b| b.descent).max().unwrap_or(0);
            for b in boxes {
                let (bw, dy) = (b.width, out.ascent - b.ascent);
                out.merge(b, out.width, dy);
                out.width += bw;
            }
            out
        }
        EqNode::Symbol { ch, upright, bold, italic } => {
            text_style.bold |= *bold;
            text_style.italic = !*upright && (text_style.italic || *italic);
            match big_op(ch) {
                Some(op) => layout_big_op(ch, &op, &text_style, em),
                None => layout_text_run(ch, &text_style, cx),
            }
        }
        EqNode::Number(n) => {
            text_style.italic = false;
            layout_text_run(n, &text_style, cx)
        }
        EqNode::Space(thousandths_em) => EqBox {
            width: ((em as i64 * *thousandths_em as i64) / 1000).max(0) as i32,
            ..EqBox::empty()
        },
        EqNode::Styled { bold, italic, upright, body } => {
            let mut st = style.clone();
            st.bold |= *bold;
            st.italic = (st.italic || *italic) && !*upright;
            layout_node(body, &st, cx, depth)
        }
        EqNode::Frac { num, den, bar } => {
            let nb = layout_node(num, style, cx, depth);
            let db = layout_node(den, style, cx, depth);
            let inner_w = nb.width.max(db.width);
            let bar_y = nb.height() + part(16);
            let den_y = bar_y + part(42);
            let mut out = EqBox::empty();
            out.width = inner_w + part(64);
            // The top of the bar is 44 above the baseline.
            out.ascent = bar_y + part(44);
            out.descent = den_y + db.height() - out.ascent;
            let nx = part(40) + (inner_w - nb.width) / 2;
            let dx = part(40) + (inner_w - db.width) / 2;
            out.merge(nb, nx, 0);
            out.merge(db, dx, den_y);
            if *bar {
                let y = bar_y + rule_t / 2;
                out.rules.push(LayoutRule {
                    x0_wpu: part(16),
                    y0_wpu: y,
                    x1_wpu: part(48) + inner_w,
                    y1_wpu: y,
                    thickness_wpu: rule_t,
                    rgb: black,
                });
            }
            out
        }
        EqNode::Script { base, sup, sub } => {
            let bb = layout_node(base, style, cx, depth);
            let script = |n: &EqNode| layout_node(n, style, cx, depth + 1);
            let sup_b = sup.as_ref().map(|n| script(n));
            let sub_b = sub.as_ref().map(|n| script(n));
            // Heights above the baseline.
            let mut sup_bottom = bb.ascent - part(119);
            let mut sub_top = part(94) - bb.descent;
            if is_plain_text(base) {
                sup_bottom = part(44);
                let script_em = size_to_wpu(size_at(style.size_50pt, depth + 1));
                sub_top = cx.text_height(script_em).0 - (div_round(em * 345, 1000) - cx.measure(10));
            }
            let sub_bottom = sub_b.as_ref().map(|b| sub_top - b.height());
            if sup_b.is_some() && sub_b.is_some() && sup_bottom < sub_top + part(11) {
                sub_top += part(9);
                sup_bottom = sub_top + part(11);
            }
            let mut out = EqBox::empty();
            out.ascent = bb.ascent.max(sup_b.as_ref().map_or(0, |b| sup_bottom + b.height()));
            out.descent = bb.descent.max(sub_bottom.map_or(0, |y| -y));
            let int = matches!(&**base, EqNode::Symbol { ch, .. } if ch.starts_with(['∫', '∮']));
            let (sup_dx, mut sub_dx) = match int {
                true => (part(53), part(-11)),
                false if is_letter(base) => (part(32), 0),
                false => (0, 0),
            };
            if !int && sub.as_ref().is_some_and(|n| is_letter(n)) {
                sub_dx += part(5);
            }
            let base_w = bb.width;
            out.width = base_w;
            let dy = out.ascent - bb.ascent;
            out.merge(bb, 0, dy);
            for (script, dx, top) in [
                sup_b.map(|b| (sup_bottom + b.height(), b)).map(|(top, b)| (b, sup_dx, top)),
                sub_b.map(|b| (b, sub_dx, sub_top)),
            ]
            .into_iter()
            .flatten()
            {
                out.width = out.width.max(base_w + dx + script.width);
                let y = out.ascent - top;
                out.merge(script, base_w + dx, y);
            }
            out
        }
        EqNode::Limits { op, from, to } => {
            let ob = layout_node(op, style, cx, depth);
            let fb = from.as_ref().map(|n| layout_node(n, style, cx, depth + 1));
            let tb = to.as_ref().map(|n| layout_node(n, style, cx, depth + 1));
            let gap = part(11);
            let width = |b: &Option<EqBox>| b.as_ref().map_or(0, |b| b.width);
            let max_w = ob.width.max(width(&tb)).max(width(&fb));
            let top_h = tb.as_ref().map_or(0, |b| b.height() + gap);
            let bot_h = fb.as_ref().map_or(0, |b| b.height() + gap);
            let mut out = EqBox::empty();
            out.width = max_w;
            out.ascent = top_h + ob.ascent;
            out.descent = ob.descent + bot_h;
            let (ox, oh) = ((max_w - ob.width) / 2, ob.height());
            out.merge(ob, ox, top_h);
            if let Some(t) = tb {
                let tx = (max_w - t.width) / 2;
                out.merge(t, tx, 0);
            }
            if let Some(f) = fb {
                let fx = (max_w - f.width) / 2;
                out.merge(f, fx, top_h + oh + gap);
            }
            out
        }
        EqNode::Sqrt { index, radicand } => {
            let rb = layout_node(radicand, style, cx, depth);
            let idx_b = index.as_ref().map(|n| layout_node(n, style, cx, depth + 1));
            let hook_w = part(111);
            let lead_x = idx_b.as_ref().map_or(0, |b| (b.width - part(49)).max(0));
            let sign_h = rb.height() + part(11);
            // The index stands on the sign and may be the highest part.
            let index_top = idx_b.as_ref().map_or(0, |b| sign_h - part(58) + b.height());
            let total_h = (rb.height() + part(49)).max(index_top);
            let mut out = EqBox::empty();
            out.descent = rb.descent;
            out.ascent = total_h - rb.descent;
            out.width = lead_x + hook_w + rb.width;
            let (rx, rw) = (lead_x + hook_w, rb.width);
            out.merge(rb, rx, total_h - sign_h + part(11));
            let y_top = total_h - sign_h + rule_t / 2;
            let tall = |per_thousand: i32| total_h - div_round(sign_h * per_thousand, 1000);
            for (x0, y0, x1, y1, t) in [
                (part(7), tall(420), part(20), tall(470), rule_t),
                (part(20), tall(470), part(43), tall(20), rule_t * 2),
                (part(43), tall(20), hook_w, y_top, rule_t),
            ] {
                out.segments.push(EqLineSegment {
                    x0_wpu: lead_x + x0,
                    y0_wpu: y0,
                    x1_wpu: lead_x + x1,
                    y1_wpu: y1,
                    thickness_wpu: t,
                    rgb: black,
                });
            }
            out.rules.push(LayoutRule {
                x0_wpu: rx,
                y0_wpu: y_top,
                x1_wpu: rx + rw,
                y1_wpu: y_top,
                thickness_wpu: rule_t,
                rgb: black,
            });
            if let Some(ib) = idx_b {
                out.merge(ib, 0, total_h - index_top);
            }
            out
        }
        EqNode::Delim { left, body, right } => {
            let bb = layout_node(body, style, cx, depth);
            // One piece for a line of text; else a top, a bottom and middle pieces of 66.
            let one_piece = bb.height() <= part(208);
            let h = if one_piece {
                bb.height()
            } else {
                let middle = (bb.height() - part(418)).max(1);
                let piece = part(66).max(1);
                part(418) + piece * ((middle + piece - 1) / piece)
            };
            let mut out = EqBox::empty();
            out.descent = bb.descent;
            out.ascent = h - bb.descent;
            // Width of the sign, and the room that it takes up.
            let sizes = |d: &str| match d {
                "." | "" => (0, 0, 0),
                "(" | ")" | "{" | "}" if !one_piece => (part(64), part(111), part(119)),
                _ => (part(40), part(43), part(51)),
            };
            let (dw, room, _) = sizes(left);
            if room > 0 {
                draw_stretchy_delim(&mut out, left, 0, 0, dw, h, rule_t, black);
            }
            let bw = bb.width;
            let dy = h - bb.height();
            out.merge(bb, room, dy);
            out.width = room + bw;
            let (dw, _, room) = sizes(right);
            if room > 0 {
                let x = out.width + room - dw - part(8);
                draw_stretchy_delim(&mut out, right, x, 0, dw, h, rule_t, black);
                out.width += room;
            }
            out
        }
        EqNode::Matrix(rows) => layout_grid(
            rows.iter().map(|r| r.iter().map(|c| layout_node(c, style, cx, depth)).collect()).collect(),
            part(132),
            part(110),
            part(55),
        ),
        EqNode::Stack(items) => layout_grid(
            items.iter().map(|n| vec![layout_node(n, style, cx, depth)]).collect(),
            0,
            part(11),
            part(55),
        ),
        EqNode::Accent { kind, body } => {
            let mut out = layout_node(body, style, cx, depth);
            let (w, asc) = (out.width, out.ascent);
            let rule = |out: &mut EqBox, x0: i32, x1: i32, y: i32, t: i32| {
                out.rules.push(LayoutRule {
                    x0_wpu: x0,
                    y0_wpu: y,
                    x1_wpu: x1,
                    y1_wpu: y,
                    thickness_wpu: t,
                    rgb: black,
                });
            };
            match kind {
                AccentKind::Underline => {
                    out.descent += part(33);
                    rule(&mut out, 0, w, asc + part(13), rule_t);
                }
                AccentKind::Overline => {
                    out.shift(0, part(33));
                    out.ascent += part(33);
                    rule(&mut out, 0, w, part(22) + rule_t / 2, rule_t);
                }
                _ => {
                    // Signs stand at a fixed height over the baseline and right of the middle.
                    let mid = w / 2 + part(21);
                    let up = |v: i32| asc - part(v);
                    let mut stroke = |x0: i32, y0: i32, x1: i32, y1: i32| {
                        out.segments.push(EqLineSegment {
                            x0_wpu: mid + part(x0),
                            y0_wpu: up(y0),
                            x1_wpu: mid + part(x1),
                            y1_wpu: up(y1),
                            thickness_wpu: rule_t + part(3),
                            rgb: black,
                        });
                    };
                    match kind {
                        AccentKind::Hat => {
                            stroke(-26, 106, 0, 134);
                            stroke(0, 134, 26, 106);
                        }
                        AccentKind::Vec => {
                            stroke(-42, 116, 42, 116);
                            stroke(24, 130, 42, 116);
                            stroke(24, 102, 42, 116);
                        }
                        AccentKind::Tilde => {
                            stroke(-36, 112, -14, 126);
                            stroke(-14, 126, 14, 112);
                            stroke(14, 112, 36, 126);
                        }
                        AccentKind::Dot => rule(&mut out, mid - part(12), mid + part(12), up(124), part(24)),
                        AccentKind::DDot => {
                            rule(&mut out, mid - part(36), mid - part(12), up(124), part(24));
                            rule(&mut out, mid + part(12), mid + part(36), up(124), part(24));
                        }
                        _ => rule(&mut out, mid - part(46), mid + part(46), up(148), part(16)),
                    }
                }
            }
            out
        }
    }
}

/// Cells in columns, centered, with the middle of the whole `axis` above the baseline. All rows
/// get the height of the tallest cell in them.
fn layout_grid(rows: Vec<Vec<EqBox>>, col_gap: i32, row_gap: i32, axis: i32) -> EqBox {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<i32> = (0..cols)
        .map(|c| rows.iter().filter_map(|r| r.get(c)).map(|b| b.width).max().unwrap_or(0))
        .collect();
    let mut out = EqBox::empty();
    out.width = widths.iter().sum::<i32>() + col_gap * (cols as i32 - 1).max(0);
    let mut y = 0;
    for row in rows {
        if y > 0 {
            y += row_gap;
        }
        let ascent = row.iter().map(|b| b.ascent).max().unwrap_or(0);
        let descent = row.iter().map(|b| b.descent).max().unwrap_or(0);
        let mut x = 0;
        for (cell, width) in row.into_iter().zip(&widths) {
            let (dx, dy) = ((width - cell.width) / 2, ascent - cell.ascent);
            out.merge(cell, x + dx, y + dy);
            x += width + col_gap;
        }
        y += ascent + descent;
    }
    out.ascent = y / 2 + axis;
    out.descent = y - out.ascent;
    out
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
    let cx = EqContext { metrics, em: size_to_wpu(base_style.size_50pt) };
    let mut b = layout_node(&ast, base_style, &cx, 0);
    if b.height() == 0 {
        (b.ascent, b.descent) = cx.text_height(cx.em);
    }
    let pad = cx.measure(22);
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

    /// Sizes of WP 8.1 for the same equations (printed as PostScript), without its margins.
    #[test]
    fn sizes_agree_with_wp() {
        struct Times;
        impl FontMetricsProvider for Times {
            fn char_width_em(&self, _: &FontStyle, ch: char) -> i32 {
                match ch {
                    'x' | 'c' => 444,
                    'i' | 'f' => 278,
                    '(' | ')' | '!' => 333,
                    _ => 500,
                }
            }
            fn kern_em(&self, _: &FontStyle, _: char, _: char) -> i32 {
                0
            }
            fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32 {
                FallbackMetrics.char_advance_wpu(style, ch)
            }
            fn kern_wpu(&self, _: &FontStyle, _: char, _: char) -> i32 {
                0
            }
            fn line_metrics_wpu(&self, style: &FontStyle) -> crate::layout::FontLineMetrics {
                FallbackMetrics.line_metrics_wpu(style)
            }
        }
        let style = FontStyle { size_50pt: 600, ..FontStyle::default() };
        for (source, width, height) in [
            ("a", 100, 197),
            ("a + b", 320, 197),
            ("x^2", 188, 222),
            ("x_1", 156, 238),
            ("a_i", 142, 238),
            ("x_1^2", 188, 290),
            ("x^{a^2}", 259, 245),
            ("x_{a_1}", 206, 265),
            ("{x^2}^2", 255, 238),
            ("a OVER b", 164, 452),
            ("{a OVER b}^2", 231, 468),
            ("{a OVER b}_2", 231, 493),
            ("{a OVER b} OVER {c OVER d}", 228, 962),
            ("x = {-b +- SQRT {b^2 - 4ac}} OVER {2a}", 1333, 526),
            ("SQRT x", 200, 246),
            ("NROOT 3 {x}", 218, 286),
            ("SUM x", 364, 220),
            ("SUM FROM {i=1} TO n x_i", 406, 512),
            ("INT f(x) dx", 593, 330),
            ("INT FROM a TO b x", 214, 622),
            ("INT SUB a SUP b x", 334, 387),
            ("STACK {a # b # c}", 100, 612),
            ("MATRIX {a & b # c & d}", 332, 504),
            ("LEFT ( a RIGHT )", 193, 197),
            ("LEFT ( {a OVER b} RIGHT )", 394, 484),
            ("LEFT [ {a OVER b} RIGHT ]", 258, 484),
            ("LEFT ( {{a OVER b} OVER {c OVER d}} RIGHT )", 458, 1012),
            ("OVERLINE x", 89, 230),
            ("x BAR", 89, 197),
            ("UNDERLINE x", 89, 230),
            ("a ~ b", 288, 197),
        ] {
            let eq = layout_equation_wpu(source, &style, &Times);
            let got = (eq.width_wpu - 44, eq.height_wpu - 44);
            assert!((got.0 - width).abs() <= 3 && (got.1 - height).abs() <= 3, "{source}: {got:?} for {width} {height}");
        }
    }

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
