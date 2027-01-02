//! The language of WP's equation editor: words and signs into a tree.
//!
//! The rules are those live WP 8.1 follows for some 900 short equations (`docs/re/38-graphics.md`). It
//! shows nothing at all of an equation with a mistake in it, so there is either a whole tree or an error.

/// A character of an equation: ordinary text, or one of WP's own character sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EqChar {
    Text(char),
    Wp(u8, u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EqNode {
    /// One after the other.
    Row(Vec<EqNode>),
    /// What braces hold.
    Group(Box<EqNode>),
    /// A word: a variable (italic), a number, sign or function name (upright).
    Word { text: Vec<EqChar>, italic: bool },
    /// One of the large signs, or a delimiter standing alone: its number in character set 7.
    Large(u8),
    Accent { sign: (u8, u8), body: Box<EqNode> },
    /// Strokes behind a letter: `'`.
    Primes { base: Box<EqNode>, count: u8 },
    Script { base: Box<EqNode>, sup: Option<Box<EqNode>>, sub: Option<Box<EqNode>> },
    Limits { base: Box<EqNode>, from: Box<EqNode>, to: Option<Box<EqNode>> },
    /// `loose`: not the only thing in its braces.
    Frac { num: Box<EqNode>, den: Box<EqNode>, small: bool, bar: bool, loose: bool },
    Root { index: Option<Box<EqNode>>, body: Box<EqNode> },
    Delim { left: Option<Delimiter>, body: Box<EqNode>, right: Option<Delimiter> },
    /// Rows of cells: `STACK`, `MATRIX`, and the lines of an equation with `#`.
    Grid { rows: Vec<Vec<Cell>>, kind: GridKind },
    Line { over: bool, body: Box<EqNode> },
    /// `BOLD`, `ITAL` and `FUNC`.
    Styled { bold: bool, italic: Option<bool>, body: Box<EqNode> },
    /// Room in percent of the text size, to the right.
    Space(i32),
    /// What follows stands higher, in percent of the text size.
    Raise(i32),
    Phantom(Box<EqNode>),
    Scaled { percent: u16, body: Box<EqNode> },
    LineSpace { percent: u16, body: Box<EqNode> },
    LongDivision { square: bool, body: Box<EqNode> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridKind {
    Stack,
    /// Two columns that meet at the `&`.
    Aligned,
    Matrix,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub body: EqNode,
    pub align: Align,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delimiter {
    Paren,
    Bracket,
    DoubleBracket,
    Brace,
    Angle,
    Floor,
    Ceiling,
    Line,
    DoubleLine,
    Slash,
    Backslash,
}

/// What is wrong with an equation, for a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EqError {
    /// Something is missing before or after a command.
    Missing,
    /// Braces, or `LEFT` and `RIGHT`, that do not pair.
    Unpaired,
    /// A sign or command that cannot stand here.
    Misplaced,
    TooDeep,
    TooLarge,
}

impl std::fmt::Display for EqError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            EqError::Missing => "Something is missing before or after a command.",
            EqError::Unpaired => "Braces, or LEFT and RIGHT, do not pair.",
            EqError::Misplaced => "A command or sign cannot stand where it is.",
            EqError::TooDeep => "The equation is nested too deeply.",
            EqError::TooLarge => "The equation is too large.",
        })
    }
}

/// Commands, in the order of WP's list.
pub const COMMANDS: &[&str] = &[
    "OVER", "SUP", "SUB", "SQRT", "NROOT", "FROM", "TO", "LEFT", "RIGHT", "STACK", "STACKALIGN", "MATRIX", "FUNC",
    "UNDERLINE", "OVERLINE", "{", "}", "HORZ", "VERT", "~", "`", "BINOM", "&", "#", "MATFORM", "ALIGNL", "ALIGNR",
    "ALIGNC", "PHANTOM", ".", "\\", "BOLD", "ITAL", "OVERSM", "BINOMSM", "LINESPACE", "LONGDIV", "LONGDIVS",
    "SCALESYM",
];

/// Names that are upright when written in small letters.
pub const FUNCTIONS: &[&str] = &[
    "cos", "sin", "tan", "arccos", "arcsin", "arctan", "cosh", "sinh", "tanh", "cot", "coth", "sec", "cosec", "exp",
    "log", "ln", "lim", "liminf", "limsup", "min", "max", "gcd", "arc", "det", "mod",
];

/// Large signs and delimiters: name, number in set 7.
pub const LARGE: &[(&str, u8)] = &[
    ("SUM", 73), ("SMALLSUM", 6), ("INT", 76), ("SMALLINT", 9), ("OINT", 77), ("SMALLOINT", 10), ("PROD", 74),
    ("SMALLPROD", 7), ("COPROD", 75), ("SMALLCOPROD", 8), ("CAP", 62), ("BIGCAP", 145), ("CUP", 61), ("BIGCUP", 144),
    ("UPLUS", 146), ("BIGUPLUS", 147), ("SQCAP", 221), ("BIGSQCAP", 222), ("SQCUP", 148), ("BIGSQCUP", 149),
    ("OR", 152), ("BIGVEE", 153), ("AND", 150), ("BIGWEDGE", 151), ("OPLUS", 156), ("BIGOPLUS", 157),
    ("OMINUS", 180), ("BIGOMINUS", 181), ("OTIMES", 154), ("BIGOTIMES", 155), ("ODIV", 182), ("BIGODIV", 183),
    ("ODOT", 158), ("BIGODOT", 159), ("LDBRACK", 184), ("RDBRACK", 191), ("LBRACE", 21), ("RBRACE", 29),
    ("LFLOOR", 37), ("RFLOOR", 43), ("LCEIL", 49), ("RCEIL", 55), ("LANGLE", 128), ("RANGLE", 132),
];

/// Signs: what is written, number in set 6.
pub const SYMBOLS: &[(&str, u8)] = &[
    ("INF", 19), ("PARTIAL", 44), ("GRAD", 43), ("TIMES", 39), ("DIV", 8), ("+-", 1), ("-+", 42), ("CDOT", 31),
    ("XOR", 87), ("<=", 2), (">=", 3), ("<<", 77), (">>", 78), ("LLL", 123), ("GGG", 124), ("!=", 99), ("NOT", 20),
    ("PREC", 117), ("SUCC", 119), ("PRECEQ", 118), ("SUCCEQ", 120), ("==", 14), ("NEQUIV", 100), ("SIM", 12),
    ("SIMEQ", 115), ("APPROX", 13), ("CONG", 116), ("PROPTO", 4), ("DOTEQ", 175), ("PARALLEL", 17), ("PERP", 89),
    ("FORALL", 122), ("EXISTS", 121), ("THEREFORE", 102), ("BECAUSE", 101), ("IDENTICAL", 103), ("DSUM", 174),
    ("QEQUAL", 217), ("IMAGE", 176), ("RIMAGE", 177), ("ISO", 178), ("NISO", 210), ("ASYMEQ", 179),
    ("NASYMEQ", 207), ("SMILE", 141), ("FROWN", 142), ("BETWEEN", 182), ("WREATH", 183), ("TOP", 88), ("ASSERT", 91),
    ("MODELS", 180), ("ANGLE", 79), ("MSANGLE", 168), ("SANGLE", 169), ("RTANGLE", 218), ("DEG", 36), ("LINE", 9),
    ("DLINE", 17), ("IMPLIES", 56), ("SETMINUS", 7), ("SUBSET", 67), ("SUPSET", 68), ("SQSUBSET", 130),
    ("SQSUPSET", 133), ("IN", 15), ("NOTIN", 209), ("OWNS", 71), ("EMPTYSET", 72), ("REAL", 52), ("IMAG", 51),
    ("MHO", 167), ("ANGSTROM", 35), ("DOTSAXIS", 220), ("DOTSLOW", 221), ("DOTSVERT", 222), ("DOTSDIAG", 223),
];

/// More words WP 8.1 knows, which its palettes do not put in: the WP character of each. Found by setting
/// every word that is in question in live WP.
pub const MORE_SIGNS: &[(&str, (u8, u8))] = &[
    ("ALEPH", (9, 0)), ("BACKSLASH", (7, 140)), ("BECOMES", (6, 21)), ("EQUIV", (6, 14)), ("ERROR", (6, 48)),
    ("GE", (6, 3)), ("GETS", (6, 22)), ("GG", (6, 78)), ("INFINITY", (6, 19)), ("INTER", (7, 62)),
    ("LBRACK", (7, 114)), ("LE", (6, 2)), ("LITER", (6, 49)), ("LL", (6, 77)), ("LPAREN", (7, 100)),
    ("MASSERT", (6, 92)), ("MINUSPLUS", (6, 42)), ("NE", (6, 99)), ("PLUSMINUS", (6, 1)), ("RBRACK", (7, 121)),
    ("RPAREN", (7, 107)), ("SLASH", (7, 136)), ("UNION", (7, 61)), ("VEE", (7, 152)), ("WEDGE", (7, 150)),
];

/// Signs without a name, which WP's palette of arrows puts in as characters: numbers in set 6.
pub const ARROWS: &[u8] = &[
    22, 21, 23, 24, 25, 26, 57, 56, 58, 59, 60, 61, 62, 63, 65, 64, 27, 28, 29, 30, 136, 137, 138, 139, 54, 55, 33, 34,
    93, 94, 95, 96, 112,
];

/// Greek letters: name, number of the small letter in set 8; the capital is one before it.
pub const GREEK: &[(&str, u8)] = &[
    ("alpha", 1), ("beta", 3), ("gamma", 7), ("delta", 9), ("epsilon", 11), ("zeta", 13), ("eta", 15), ("theta", 17),
    ("iota", 19), ("kappa", 21), ("lambda", 23), ("mu", 25), ("nu", 27), ("xi", 29), ("omicron", 31), ("pi", 33),
    ("rho", 35), ("sigma", 37), ("tau", 41), ("upsilon", 43), ("phi", 45), ("chi", 47), ("psi", 49), ("omega", 51),
];
pub const GREEK_VARIANTS: &[(&str, u8)] = &[
    ("varepsilon", 70), ("vartheta", 71), ("varpi", 73), ("varrho", 74), ("varsigma", 39), ("varphi", 77),
];

/// Signs over a letter: name, WP character.
pub const ACCENTS: &[(&str, (u8, u8))] = &[
    ("VEC", (6, 47)), ("BAR", (1, 21)), ("HAT", (1, 3)), ("ACUTE", (1, 6)), ("GRAVE", (1, 0)), ("BREVE", (1, 22)),
    ("DOT", (1, 15)), ("DDOT", (1, 7)), ("DDDOT", (6, 224)), ("CIRCLE", (1, 14)), ("TILDE", (1, 2)),
    ("DYAD", (6, 225)), ("CHECK", (1, 19)),
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Word(String),
    Number(String),
    Char(char),
    Sign(u8),
    Escaped(char),
    Primes(u8),
}

fn tokens(src: &str) -> Vec<Tok> {
    let chars: Vec<char> = src.chars().collect();
    let run = |from: usize, is: &dyn Fn(char) -> bool| -> String {
        chars[from..].iter().copied().take_while(|c| is(*c)).collect()
    };
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let pair = [Some(c), chars.get(i + 1).copied()];
        let sign = SYMBOLS.iter().find(|s| !s.0.starts_with(|c: char| c.is_ascii_alphabetic()) && s.0.chars().map(Some).eq(pair));
        i += match c {
            _ if c.is_whitespace() || c.is_control() => 1,
            '\\' => match chars.get(i + 1) {
                Some(c) if c.is_ascii_alphabetic() => {
                    let word = run(i + 1, &|c| c.is_ascii_alphanumeric());
                    let n = word.len();
                    // Not a command: a word as it stands.
                    out.push(Tok::Word(format!("\\{word}")));
                    n + 1
                }
                Some(&c) => {
                    out.push(Tok::Escaped(c));
                    2
                }
                None => 1,
            },
            _ if c.is_ascii_alphabetic() => {
                let word = run(i, &|c| c.is_ascii_alphanumeric());
                out.push(Tok::Word(word.clone()));
                word.len()
            }
            _ if c.is_ascii_digit() => {
                let number = run(i, &|c| c.is_ascii_digit());
                out.push(Tok::Number(number.clone()));
                number.len()
            }
            '\'' | '"' => {
                let strokes = run(i, &|c| matches!(c, '\'' | '"'));
                let count = strokes.chars().map(|c| if c == '"' { 2 } else { 1 }).sum::<usize>().min(9);
                out.push(Tok::Primes(count as u8));
                strokes.len()
            }
            _ if sign.is_some() => {
                out.push(Tok::Sign(sign.map_or(0, |s| s.1)));
                2
            }
            '-' if pair[1] == Some('>') => {
                out.push(Tok::Sign(21));
                2
            }
            _ => {
                out.push(Tok::Char(c));
                1
            }
        };
    }
    out
}

/// Deepest nesting read.
const MAX_DEPTH: usize = 32;
/// Longest equation read, in characters.
const MAX_CHARS: usize = 16_384;

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
}

type Parsed = Result<EqNode, EqError>;

fn sign(n: u8) -> EqNode {
    EqNode::Word { text: vec![EqChar::Wp(6, n)], italic: false }
}

fn upright(c: char) -> EqNode {
    EqNode::Word { text: vec![EqChar::Text(c)], italic: false }
}

/// A character that stands for itself.
fn character(c: char) -> EqNode {
    match c {
        '+' => sign(226),
        '-' => sign(227),
        '=' => sign(228),
        '*' => sign(229),
        _ if c.is_ascii() => upright(c),
        _ => match crate::wp_charsets::unicode_to_wp_extended_char(c) {
            Some((set @ (6 | 8), n)) => EqNode::Word { text: vec![EqChar::Wp(set, n)], italic: false },
            _ => upright(c),
        },
    }
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn is_word(&self, name: &str) -> bool {
        matches!(self.peek(), Some(Tok::Word(w)) if w.eq_ignore_ascii_case(name))
    }

    fn is_char(&self, c: char) -> bool {
        self.peek() == Some(&Tok::Char(c))
    }

    fn take_word(&mut self, name: &str) -> bool {
        let found = self.is_word(name);
        self.pos += usize::from(found);
        found
    }

    fn take_char(&mut self, c: char) -> bool {
        let found = self.is_char(c);
        self.pos += usize::from(found);
        found
    }

    fn ends_row(&self) -> bool {
        self.peek().is_none() || self.is_char('}') || self.is_char('#') || self.is_char('&') || self.is_word("RIGHT")
    }

    /// Everything up to the end of the braces, cell or line.
    fn row(&mut self) -> Result<Vec<EqNode>, EqError> {
        let mut items = Vec::new();
        while !self.ends_row() {
            items.push(self.fraction()?);
        }
        Ok(items)
    }

    /// Something with the `OVER` behind it.
    fn fraction(&mut self) -> Parsed {
        let mut node = self.operand()?;
        let mut count = 0;
        loop {
            let small = match () {
                _ if self.take_word("OVER") => false,
                _ if self.take_word("OVERSM") => true,
                _ => return Ok(node),
            };
            count += 1;
            if count + self.depth > MAX_DEPTH {
                return Err(EqError::TooDeep);
            }
            let den = Box::new(self.operand()?);
            node = EqNode::Frac { num: Box::new(node), den, small, bar: true, loose: true };
        }
    }

    /// Something with its scripts and limits.
    fn operand(&mut self) -> Parsed {
        let base = self.primary()?;
        self.scripts(base)
    }

    fn take_script(&mut self, sign: char, name: &str) -> bool {
        self.take_char(sign) || self.take_word(name)
    }

    fn scripts(&mut self, base: EqNode) -> Parsed {
        let mut base = base;
        if let Some(Tok::Primes(count)) = self.peek() {
            let count = *count;
            self.pos += 1;
            // Written with another script, the strokes are lost in WP.
            if !(self.is_char('^') || self.is_char('_') || self.is_word("SUP") || self.is_word("SUB")) {
                return Ok(EqNode::Primes { base: Box::new(base), count });
            }
        }
        let base_first = |base: EqNode, sup, sub| EqNode::Script { base: Box::new(base), sup, sub };
        if self.take_script('_', "SUB") {
            let sub = self.primary()?;
            if self.take_script('^', "SUP") {
                let sup = self.nested(Self::operand)?;
                return Ok(base_first(base, Some(Box::new(sup)), Some(Box::new(sub))));
            }
            // `a_b_c`: a script of the script.
            let sub = self.nested(|p| p.scripts(sub))?;
            return Ok(base_first(base, None, Some(Box::new(sub))));
        }
        if self.take_script('^', "SUP") {
            let sup = self.nested(Self::operand)?;
            return Ok(base_first(base, Some(Box::new(sup)), None));
        }
        if self.take_word("FROM") {
            let from = Box::new(self.nested(Self::operand)?);
            let to = if self.take_word("TO") { Some(Box::new(self.nested(Self::operand)?)) } else { None };
            base = EqNode::Limits { base: Box::new(base), from, to };
        }
        Ok(base)
    }

    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T, EqError>) -> Result<T, EqError> {
        if self.depth >= MAX_DEPTH {
            return Err(EqError::TooDeep);
        }
        self.depth += 1;
        let out = read(self);
        self.depth -= 1;
        out
    }

    fn primary(&mut self) -> Parsed {
        self.nested(Self::primary_inner)
    }

    fn boxed(&mut self, read: fn(&mut Self) -> Parsed) -> Result<Box<EqNode>, EqError> {
        self.nested(read).map(Box::new)
    }

    fn primary_inner(&mut self) -> Parsed {
        let tok = self.peek().cloned().ok_or(EqError::Missing)?;
        self.pos += 1;
        let node = match tok {
            Tok::Char('{') => return self.braces(),
            Tok::Char('}') => return Err(EqError::Unpaired),
            Tok::Char('^' | '_') | Tok::Primes(_) => return Err(EqError::Missing),
            Tok::Char('&' | '#') => return Err(EqError::Misplaced),
            Tok::Char('~') => return Ok(EqNode::Space(44)),
            Tok::Char('`') => return Ok(EqNode::Space(11)),
            Tok::Char(c) => character(c),
            Tok::Sign(n) => sign(n),
            Tok::Escaped(c) => upright(c),
            Tok::Number(n) => EqNode::Word { text: n.chars().map(EqChar::Text).collect(), italic: false },
            Tok::Word(w) => return self.word(&w),
        };
        Ok(self.accent(node))
    }

    /// The sign over a letter is written behind it.
    fn accent(&mut self, node: EqNode) -> EqNode {
        let sign = match self.peek() {
            Some(Tok::Word(w)) => ACCENTS.iter().find(|a| a.0.eq_ignore_ascii_case(w)).map(|a| a.1),
            _ => None,
        };
        match sign {
            Some(sign) => {
                self.pos += 1;
                EqNode::Accent { sign, body: Box::new(node) }
            }
            None => node,
        }
    }

    fn braces(&mut self) -> Parsed {
        let mut items = self.row()?;
        if !self.take_char('}') {
            return Err(if self.peek().is_none() { EqError::Unpaired } else { EqError::Misplaced });
        }
        Ok(EqNode::Group(Box::new(close(&mut items)?)))
    }

    fn word(&mut self, w: &str) -> Parsed {
        let word = |text: &str, italic| EqNode::Word { text: text.chars().map(EqChar::Text).collect(), italic };
        if let Some(plain) = w.strip_prefix('\\') {
            return Ok(self.accent(word(plain, true)));
        }
        let upper = w.to_ascii_uppercase();
        let node = match upper.as_str() {
            "SQRT" | "ROOT" => return Ok(EqNode::Root { index: None, body: self.boxed(Self::operand)? }),
            "NROOT" => {
                let index = Some(self.boxed(Self::primary)?);
                return Ok(EqNode::Root { index, body: self.boxed(Self::operand)? });
            }
            "LEFT" => return self.delimiters(),
            "STACK" => return self.grid(GridKind::Stack),
            "STACKALIGN" => return self.grid(GridKind::Aligned),
            "MATRIX" => return self.grid(GridKind::Matrix),
            "OVERLINE" | "UNDERLINE" => {
                let mut body = self.boxed(Self::fraction)?;
                tighten(&mut body);
                return Ok(EqNode::Line { over: upper == "OVERLINE", body });
            }
            "BOLD" | "ITAL" | "FUNC" => {
                let (bold, italic) = match upper.as_str() {
                    "BOLD" => (true, None),
                    "ITAL" => (false, Some(true)),
                    _ => (false, Some(false)),
                };
                return Ok(EqNode::Styled { bold, italic, body: self.boxed(Self::fraction)? });
            }
            "HORZ" | "VERT" => {
                let percent = self.percent()?;
                return Ok(if upper == "HORZ" { EqNode::Space(percent) } else { EqNode::Raise(percent) });
            }
            "BINOM" | "BINOMSM" => {
                let num = self.boxed(Self::primary)?;
                let den = self.boxed(Self::primary)?;
                let frac = EqNode::Frac { num, den, small: upper == "BINOMSM", bar: false, loose: false };
                let side = Some(Delimiter::Paren);
                return Ok(EqNode::Delim { left: side, body: Box::new(frac), right: side });
            }
            "PHANTOM" => return Ok(EqNode::Phantom(self.boxed(Self::primary)?)),
            "SCALESYM" => {
                let percent = self.percent()?.clamp(1, 1000) as u16;
                if self.is_char('{') {
                    return Err(EqError::Misplaced);
                }
                return Ok(EqNode::Scaled { percent, body: self.boxed(Self::primary)? });
            }
            "LINESPACE" => {
                let percent = self.percent()?.clamp(1, 1000) as u16;
                return Ok(EqNode::LineSpace { percent, body: self.boxed(Self::primary)? });
            }
            "LONGDIV" | "LONGDIVS" => {
                return Ok(EqNode::LongDivision { square: upper == "LONGDIVS", body: self.boxed(Self::primary)? });
            }
            "RIGHT" => return Err(EqError::Unpaired),
            "OVER" | "OVERSM" | "SUP" | "SUB" | "FROM" | "TO" => return Err(EqError::Missing),
            // Outside a matrix they do nothing.
            "ALIGNL" | "ALIGNR" | "ALIGNC" => return self.operand(),
            "MATFORM" => return Err(EqError::Misplaced),
            _ if ACCENTS.iter().any(|a| a.0 == upper) => return Err(EqError::Missing),
            _ => {
                let greek = GREEK.iter().find(|g| g.0.eq_ignore_ascii_case(w));
                let variant = GREEK_VARIANTS.iter().find(|g| g.0.eq_ignore_ascii_case(w));
                if let Some(s) = SYMBOLS.iter().find(|s| s.0 == upper) {
                    sign(s.1)
                } else if let Some(l) = LARGE.iter().find(|l| l.0 == upper) {
                    EqNode::Large(l.1)
                } else if let Some((_, (set, n))) = MORE_SIGNS.iter().find(|s| s.0 == upper) {
                    if *set == 7 { EqNode::Large(*n) } else { EqNode::Word { text: vec![EqChar::Wp(*set, *n)], italic: false } }
                } else if let Some((_, n)) = greek {
                    let capital = u8::from(w.starts_with(|c: char| c.is_ascii_uppercase()));
                    EqNode::Word { text: vec![EqChar::Wp(8, n - capital)], italic: false }
                } else if let Some((_, n)) = variant {
                    EqNode::Word { text: vec![EqChar::Wp(8, *n)], italic: false }
                } else if FUNCTIONS.contains(&w) {
                    return Ok(word(w, false));
                } else {
                    word(w, true)
                }
            }
        };
        Ok(self.accent(node))
    }

    fn percent(&mut self) -> Result<i32, EqError> {
        let negative = self.take_char('-');
        let Some(Tok::Number(n)) = self.peek().cloned() else { return Err(EqError::Missing) };
        self.pos += 1;
        let n = n.parse::<i32>().unwrap_or(1000).min(10_000);
        Ok(if negative { -n } else { n })
    }

    fn side(&mut self) -> Result<Option<Delimiter>, EqError> {
        use Delimiter as D;
        let tok = self.peek().cloned().ok_or(EqError::Missing)?;
        self.pos += 1;
        let d = match tok {
            Tok::Char('.') => return Ok(None),
            Tok::Char('(' | ')') => D::Paren,
            Tok::Char('[' | ']') => D::Bracket,
            Tok::Escaped('{' | '}') => D::Brace,
            Tok::Char('<' | '>') => D::Angle,
            Tok::Char('|') => D::Line,
            Tok::Char('/') => D::Slash,
            Tok::Escaped('\\') => D::Backslash,
            Tok::Word(w) => match w.to_ascii_uppercase().as_str() {
                "LPAREN" | "RPAREN" => D::Paren,
                "LBRACK" | "RBRACK" => D::Bracket,
                "SLASH" => D::Slash,
                "BACKSLASH" => D::Backslash,
                "LBRACE" | "RBRACE" => D::Brace,
                "LANGLE" | "RANGLE" => D::Angle,
                "LFLOOR" | "RFLOOR" => D::Floor,
                "LCEIL" | "RCEIL" => D::Ceiling,
                "LDBRACK" | "RDBRACK" => D::DoubleBracket,
                "LINE" => D::Line,
                "DLINE" => D::DoubleLine,
                _ => return Err(EqError::Misplaced),
            },
            _ => return Err(EqError::Misplaced),
        };
        Ok(Some(d))
    }

    fn delimiters(&mut self) -> Parsed {
        let left = self.side()?;
        let mut items = self.row()?;
        if !self.take_word("RIGHT") {
            return Err(EqError::Unpaired);
        }
        let body = Box::new(close(&mut items)?);
        Ok(EqNode::Delim { left, body, right: self.side()? })
    }

    fn alignment(&mut self) -> Option<Align> {
        for (name, align) in [("ALIGNL", Align::Left), ("ALIGNR", Align::Right), ("ALIGNC", Align::Center)] {
            if self.take_word(name) {
                return Some(align);
            }
        }
        None
    }

    fn grid(&mut self, kind: GridKind) -> Parsed {
        if !self.take_char('{') {
            return Err(EqError::Missing);
        }
        // `MATFORM {ALIGNL & ALIGNR}`: where each column stands.
        let mut columns = Vec::new();
        if kind == GridKind::Matrix && self.take_word("MATFORM") {
            if !self.take_char('{') {
                return Err(EqError::Missing);
            }
            loop {
                columns.push(self.alignment().unwrap_or(Align::Center));
                if !self.take_char('&') {
                    break;
                }
            }
            if !self.take_char('}') {
                return Err(EqError::Unpaired);
            }
        }
        let node = self.lines(kind, &columns)?;
        if !self.take_char('}') {
            return Err(EqError::Unpaired);
        }
        Ok(node)
    }

    /// Lines parted by `#`, with cells parted by `&`.
    fn lines(&mut self, kind: GridKind, columns: &[Align]) -> Parsed {
        let mut rows = vec![Vec::new()];
        loop {
            let column = rows.last().map_or(0, Vec::len);
            let usual = match (kind, column) {
                (GridKind::Aligned, 0) => Align::Right,
                (GridKind::Aligned, _) => Align::Left,
                _ => columns.get(column).copied().unwrap_or(Align::Center),
            };
            let align = self.alignment().unwrap_or(usual);
            let items = self.row()?;
            if items.is_empty() {
                return Err(EqError::Missing);
            }
            let cell = Cell { body: EqNode::Row(items), align };
            if let Some(row) = rows.last_mut() {
                row.push(cell);
            }
            if self.take_char('&') {
                if kind == GridKind::Stack || (kind == GridKind::Aligned && column > 0) {
                    return Err(EqError::Misplaced);
                }
            } else if self.take_char('#') {
                rows.push(Vec::new());
            } else {
                return Ok(EqNode::Grid { rows, kind });
            }
        }
    }
}

/// The contents of braces: a fraction that is all of it stands without the room before a loose one.
fn close(items: &mut Vec<EqNode>) -> Parsed {
    if items.is_empty() {
        return Err(EqError::Missing);
    }
    if items.len() > 1 {
        items.iter_mut().for_each(tighten);
        return Ok(EqNode::Row(std::mem::take(items)));
    }
    let mut node = items.remove(0);
    tighten(&mut node);
    Ok(node)
}

fn tighten(node: &mut EqNode) {
    match node {
        EqNode::Frac { loose, .. } => *loose = false,
        EqNode::Styled { body, .. } => tighten(body),
        _ => {}
    }
}

/// The tree of an equation.
pub fn parse_equation(source: &str) -> Parsed {
    let source: String = source.chars().take(MAX_CHARS).collect();
    let mut p = Parser { toks: tokens(&source), pos: 0, depth: 0 };
    if p.toks.is_empty() {
        return Ok(EqNode::Row(Vec::new()));
    }
    let node = p.lines(GridKind::Stack, &[])?;
    match p.peek() {
        None => Ok(node),
        Some(Tok::Char('&')) => Err(EqError::Misplaced),
        _ => Err(EqError::Unpaired),
    }
}
