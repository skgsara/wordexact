//! Clean-room WordPerfect 8.1 Outline presets, bullet definitions, and multi-level counters.
//!
//! Pure integer math with zero GUI, FreeType, or OS dependencies.

use crate::codes::{CounterCode, PageNumberMethod, RawVariableFunction, Token};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Built-in WP 8.1 Outline / Bullets & Numbering preset styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutlinePreset {
    #[default]
    Paragraph,
    Outline,
    Legal,
    Legal2,
    Numbers,
    Bullets,
    Headings,
}

impl OutlinePreset {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Paragraph),
            1 => Some(Self::Outline),
            2 => Some(Self::Legal),
            3 => Some(Self::Legal2),
            4 => Some(Self::Numbers),
            5 => Some(Self::Bullets),
            6 => Some(Self::Headings),
            _ => None,
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            Self::Paragraph => 0,
            Self::Outline => 1,
            Self::Legal => 2,
            Self::Legal2 => 3,
            Self::Numbers => 4,
            Self::Bullets => 5,
            Self::Headings => 6,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "paragraph" => Some(Self::Paragraph),
            "outline" => Some(Self::Outline),
            "legal" => Some(Self::Legal),
            "legal2" | "legal_2" | "legal 2" => Some(Self::Legal2),
            "numbers" | "number" => Some(Self::Numbers),
            "bullets" | "bullet" => Some(Self::Bullets),
            "headings" | "heading" => Some(Self::Headings),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Paragraph => "Paragraph",
            Self::Outline => "Outline",
            Self::Legal => "Legal",
            Self::Legal2 => "Legal 2",
            Self::Numbers => "Numbers",
            Self::Bullets => "Bullets",
            Self::Headings => "Headings",
        }
    }

    /// WP 8.1 bullet character (Set 4 Typographic / Unicode scalar) for each nesting level `1..=8`.
    pub fn bullet_for_level(level: u8) -> char {
        match level.clamp(1, 8) {
            1 => '•',
            2 => '⚬',
            3 => '◼',
            4 => '–',
            5 => '•',
            6 => '⚬',
            7 => '◼',
            _ => '–',
        }
    }
}

/// Format an outline/paragraph marker for `preset` at 1-based `level` (`1..=8`) given `counts[0..8]`.
pub fn format_outline_marker(preset: OutlinePreset, level: u8, counts: &[u32; 8]) -> String {
    let lvl = level.clamp(1, 8) as usize;
    let n = counts[lvl - 1].max(1);
    match preset {
        OutlinePreset::Paragraph => match lvl {
            1 => format!("{}.", PageNumberMethod::Arabic.format_number(n)),
            2 => format!("{}.", PageNumberMethod::LowerAlpha.format_number(n)),
            3 => format!("{}.", PageNumberMethod::LowerRoman.format_number(n)),
            4 => format!("({})", PageNumberMethod::Arabic.format_number(n)),
            5 => format!("({})", PageNumberMethod::LowerAlpha.format_number(n)),
            6 => format!("({})", PageNumberMethod::LowerRoman.format_number(n)),
            7 => format!("{})", PageNumberMethod::Arabic.format_number(n)),
            _ => format!("{})", PageNumberMethod::LowerAlpha.format_number(n)),
        },
        OutlinePreset::Outline => match lvl {
            1 => format!("{}.", PageNumberMethod::UpperRoman.format_number(n)),
            2 => format!("{}.", PageNumberMethod::UpperAlpha.format_number(n)),
            3 => format!("{}.", PageNumberMethod::Arabic.format_number(n)),
            4 => format!("{}.", PageNumberMethod::LowerAlpha.format_number(n)),
            5 => format!("({})", PageNumberMethod::Arabic.format_number(n)),
            6 => format!("({})", PageNumberMethod::LowerAlpha.format_number(n)),
            7 => format!("{})", PageNumberMethod::LowerRoman.format_number(n)),
            _ => format!("{})", PageNumberMethod::LowerAlpha.format_number(n)),
        },
        OutlinePreset::Legal => {
            let parts: Vec<String> = (0..lvl)
                .map(|i| PageNumberMethod::Arabic.format_number(counts[i].max(1)))
                .collect();
            format!("{}.", parts.join("."))
        }
        OutlinePreset::Legal2 => {
            let parts: Vec<String> = (0..lvl)
                .map(|i| PageNumberMethod::Arabic.format_number(counts[i].max(1)))
                .collect();
            parts.join(".")
        }
        OutlinePreset::Numbers => format!("{}.", PageNumberMethod::Arabic.format_number(n)),
        OutlinePreset::Bullets => OutlinePreset::bullet_for_level(level).to_string(),
        OutlinePreset::Headings => match lvl {
            1 => format!("{}.", PageNumberMethod::UpperRoman.format_number(n)),
            2 => format!("{}.", PageNumberMethod::UpperAlpha.format_number(n)),
            3 => format!("{}.", PageNumberMethod::Arabic.format_number(n)),
            4 => format!("{}.", PageNumberMethod::LowerAlpha.format_number(n)),
            _ => format!("{}.", PageNumberMethod::LowerRoman.format_number(n)),
        },
    }
}

/// Format one outline level number using a WP 8.1 numbering-method byte
/// (`0..=4` as [`PageNumberMethod`]; `6` = two-digit Arabic, used by the built-in Legal II).
pub fn format_method_number(method: u8, n: u32) -> String {
    match PageNumberMethod::from_wpd_code(method) {
        Some(m) => m.format_number(n),
        None if method == 6 => format!("{n:02}"),
        None => PageNumberMethod::Arabic.format_number(n),
    }
}

/// Placeholder character that stands for a number of `method` inside an outline level template.
fn method_placeholder(method: u8) -> char {
    match method {
        1 => 'a',
        2 => 'A',
        3 => 'i',
        4 => 'I',
        6 => '0',
        _ => '1',
    }
}

/// One piece of an expanded outline level template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerPart {
    Literal(char),
    /// Current number of the 1-based outline level.
    Number(u8),
}

/// WP 8.1 outline definition as stored in a `0x31` prefix packet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineStylePacket {
    pub name: String,
    /// Identity carried by `[Outline]` and `[Para Num]` codes.
    pub hash: u16,
    /// Per-level numbering-method bytes (see [`format_method_number`]).
    pub methods: [u8; 8],
    /// Per-level marker text with every number shown as "one", e.g. `"(a)"` or `"1.1.1"`.
    pub templates: [String; 8],
    #[serde(default)]
    pub description: String,
    /// WP's flag byte: `0x04` numbers only, without paragraph styles; `0x01`, `0x02` one of WP's own.
    #[serde(default = "plain_numbers")]
    pub flags: u8,
    /// Packets of the paragraph styles of the levels; 0 for WP's own `Level n`.
    #[serde(default)]
    pub styles: [u16; 8],
}

fn plain_numbers() -> u8 {
    crate::codes::OUTLINE_FLAGS_PLAIN_NUMBERS
}

/// WP's small round bullet, character 3 of its set 4, in a template. The plain bullet is another
/// character of WP with the same shape in Unicode.
pub(crate) const SMALL_BULLET: char = '\u{2219}';

/// Flag bytes of definitions of the user, as WP writes them.
const USER_STYLES: u8 = 0x20;
const USER_NUMBERS_ONLY: u8 = 0x24;
/// Those of WP's own: `Numbers`, `Headings`, and a bit that `Legal` and `Legal 2` have.
const WP_NUMBERS_ONLY: u8 = crate::codes::OUTLINE_FLAGS_PLAIN_NUMBERS;
const HEADINGS: u8 = 0x03;
const LEGAL: u8 = 0x40;

impl OutlineStylePacket {
    /// Definition whose levels print exactly what [`format_outline_marker`] prints for `preset`.
    pub fn from_preset(preset: OutlinePreset, name: &str) -> Self {
        let methods = match preset {
            OutlinePreset::Paragraph => [0, 1, 3, 0, 1, 3, 0, 1],
            OutlinePreset::Outline => [4, 2, 0, 1, 0, 1, 3, 1],
            OutlinePreset::Headings => [4, 2, 0, 1, 3, 3, 3, 3],
            OutlinePreset::Legal
            | OutlinePreset::Legal2
            | OutlinePreset::Numbers
            | OutlinePreset::Bullets => [0; 8],
        };
        Self {
            name: name.to_string(),
            hash: crate::wpd::compute_style_hash(name),
            methods,
            templates: std::array::from_fn(|i| {
                format_outline_marker(preset, i as u8 + 1, &[1; 8])
            }),
            description: String::new(),
            flags: plain_numbers(),
            styles: [0; 8],
        }
    }

    /// One of WP's own definitions as live WP 8.1 writes it (docs/re/40-tools-menu.md).
    pub fn of_wp(preset: OutlinePreset) -> Self {
        use OutlinePreset as P;
        let paragraph = ["1.", "a.", "i.", "(1)", "(a)", "(i)", "1)", "a)"].map(String::from);
        let legal = |next: &str| std::array::from_fn(|i| format!("1{}", next.repeat(i)));
        let (hash, flags, methods, templates) = match preset {
            P::Paragraph => (0x6520, 0x23, [0, 1, 3, 0, 1, 3, 0, 1], paragraph),
            P::Numbers => (0x6520, WP_NUMBERS_ONLY, [0, 1, 3, 0, 1, 3, 0, 1], paragraph),
            P::Outline => (0x2395, 0x23, [4, 2, 0, 1, 0, 1, 3, 1], ["I.", "A.", "1.", "a.", "(1)", "(a)", "i)", "a)"].map(String::from)),
            P::Legal => (0x4444, 0x03 | LEGAL, [0; 8], legal(".1")),
            P::Legal2 => (0xCCCC, 0x03 | LEGAL, [0, 6, 6, 6, 6, 6, 6, 6], legal(".0")),
            P::Bullets => (0x19EF, 0x23, [0; 8], ["\u{2022}", "\u{25E6}", "-", "\u{25AA}", "*", "+", "\u{2219}", "x"].map(String::from)),
            P::Headings => (0xD7C8, HEADINGS, [0, 0, 0, 0, 0, 0, 1, 0], ["", "", "", "", "", "1.", "a.", "1)"].map(String::from)),
        };
        Self { name: preset.display_name().into(), hash, methods, templates, description: String::new(), flags, styles: [0; 8] }
    }

    /// Whether the items begin with their number at the margin, as those of Legal and Legal 2 do.
    pub fn is_legal(&self) -> bool {
        self.flags & LEGAL != 0
    }

    /// WP's definition Headings, whose first five levels are its heading styles.
    pub fn is_headings(&self) -> bool {
        self.flags == HEADINGS
    }

    /// Whether items are numbers in plain paragraphs, with nothing between number and text.
    pub(crate) fn is_numbers_only(&self) -> bool {
        self.flags == USER_NUMBERS_ONLY || (self.flags == WP_NUMBERS_ONLY && self.name == "Numbers")
    }

    /// A definition of the user: a template for each level, in which `1`, `a`, `A`, `i`, `I` and
    /// `0` (two digits) stand for the number of the level (see [`Self::method_of`]).
    pub fn custom(name: &str, description: &str, templates: &[String; 8], with_styles: bool) -> Self {
        Self {
            name: name.trim().chars().take(30).collect(),
            hash: crate::wpd::compute_style_hash(name),
            methods: std::array::from_fn(|i| Self::method_of(&templates[i])),
            templates: std::array::from_fn(|i| templates[i].chars().take(30).collect()),
            description: description.trim().chars().take(60).collect(),
            flags: if with_styles { USER_STYLES } else { USER_NUMBERS_ONLY },
            styles: [0; 8],
        }
    }

    /// The numbering method a level template asks for: that of its last number sign.
    pub fn method_of(template: &str) -> u8 {
        template
            .chars()
            .rev()
            .find_map(|c| match c {
                '1' => Some(0),
                'a' => Some(1),
                'A' => Some(2),
                'i' => Some(3),
                'I' => Some(4),
                '0' => Some(6),
                _ => None,
            })
            .unwrap_or(0)
    }

    /// Whether this is one of WP's own definitions.
    pub fn is_system(&self) -> bool {
        self.flags & 0x03 != 0
    }

    /// Whether this is one of WP's own, unchanged.
    pub(crate) fn is_wps_own(&self) -> bool {
        OutlinePreset::from_name(&self.name).is_some_and(|p| *self == Self::of_wp(p))
    }

    /// Whether items stand in paragraph styles.
    pub fn uses_level_styles(&self) -> bool {
        self.flags & 0x04 == 0
    }

    /// Split the template of 1-based `level` into literal text and level numbers. Numbers are
    /// matched right to left, so the last one always belongs to `level` itself.
    pub fn marker_parts(&self, level: u8) -> Vec<MarkerPart> {
        let lvl = level.clamp(1, 8);
        let mut next = lvl;
        let mut parts: Vec<MarkerPart> = self.templates[lvl as usize - 1]
            .chars()
            .rev()
            .map(|c| {
                if next > 0 && c == method_placeholder(self.methods[next as usize - 1]) {
                    next -= 1;
                    MarkerPart::Number(next + 1)
                } else {
                    MarkerPart::Literal(c)
                }
            })
            .collect();
        parts.reverse();
        parts
    }
}

/// Outline definition and paragraph-number counts in force at one document position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineState {
    pub pid: Option<u16>,
    pub methods: [u8; 8],
    pub counts: [u32; 8],
}

impl Default for OutlineState {
    fn default() -> Self {
        Self {
            pid: None,
            // WP 8.1 numbers paragraphs with its Paragraph outline when none is defined.
            methods: [0, 1, 3, 0, 1, 3, 0, 1],
            counts: [0; 8],
        }
    }
}

impl OutlineState {
    /// Apply an `[Outline]`, `[Para Num Set]` or `[Para Num]` code. A new definition alone
    /// continues the running numbers, as WP 8.1 does.
    pub fn apply(&mut self, code: &RawVariableFunction) -> bool {
        if let Some((pid, methods)) = code.outline_define() {
            self.pid = pid;
            self.methods = methods;
        } else if let Some((first, values)) = code.para_number_set() {
            for (c, v) in self.counts.iter_mut().skip(first).zip(values) {
                *c = u32::from(v);
            }
        } else if let Some(level) = code.outline_item_on() {
            advance_outline_counts(&mut self.counts, level);
        } else {
            return false;
        }
        true
    }

    /// Text shown by a paragraph-number display code for 1-based `level`.
    pub fn format_level(&self, level: u8) -> String {
        let i = level.clamp(1, 8) as usize - 1;
        format_method_number(self.methods[i], self.counts[i])
    }

    /// Text of a cross-reference to an item of 1-based `level`: the numbers of all levels down to
    /// it, without the punctuation of the style (`1.a.i`).
    pub fn reference_text(&self, level: u8) -> String {
        let numbers: Vec<String> = (1..=level.clamp(1, 8)).map(|l| self.format_level(l)).collect();
        numbers.join(".")
    }

    /// Visible marker of the item whose `[Para Num]` On code directly precedes `inner`.
    pub fn marker_text<'a>(&self, inner: impl Iterator<Item = &'a Token>) -> String {
        let mut out = String::new();
        let mut in_number = false;
        for tok in inner {
            if let Token::RawVariable(rv) = tok {
                if rv.is_outline_item_off() {
                    break;
                }
                if let Some(level) = rv.para_number_display_on() {
                    out.push_str(&self.format_level(level));
                    in_number = true;
                } else if rv.is_para_number_display_off() {
                    in_number = false;
                }
            } else if tok.is_line_break() {
                break;
            } else if !in_number {
                out.extend(tok.to_plain_text());
            }
        }
        out
    }
}

/// Build one complete `[Para Num]` item for 1-based `level`. `state` must already include it.
pub fn outline_item_tokens(state: &OutlineState, style: &OutlineStylePacket, level: u8) -> Vec<Token> {
    let mut out = vec![Token::RawVariable(RawVariableFunction::outline_item_on_code(
        level, style.hash,
    ))];
    for part in style.marker_parts(level) {
        match part {
            MarkerPart::Literal(SMALL_BULLET) => out.push(Token::ExtendedChar { set: 4, char_num: 3 }),
            MarkerPart::Literal(c) => out.push(Token::Char(c)),
            MarkerPart::Number(l) => {
                out.push(Token::RawVariable(RawVariableFunction::para_number_display_on_code(l)));
                out.extend(state.format_level(l).chars().map(Token::Char));
                out.push(Token::RawVariable(RawVariableFunction::para_number_display_off_code()));
            }
        }
    }
    out.push(Token::RawVariable(RawVariableFunction::outline_item_off_code()));
    out
}

/// Increment `counts` at 1-based `level` (`1..=8`) and reset all deeper child levels to `0`.
pub fn advance_outline_counts(counts: &mut [u32; 8], level: u8) {
    let lvl = level.clamp(1, 8) as usize;
    counts[lvl - 1] = counts[lvl - 1].saturating_add(1);
    for c in &mut counts[lvl..] {
        *c = 0;
    }
}

/// WP 8.1 stores counter names in a fixed 32-byte field: 15 UTF-16 units and a terminator.
pub fn counter_name(name: &str) -> String {
    let mut units = 0;
    name.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= 15
        })
        .collect()
}

/// Maximum number of levels supported by a WordPerfect named Counter.
pub const MAX_COUNTER_LEVELS: usize = 5;

/// Runtime definition and current values for a single named multi-level Counter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterValue {
    pub levels: u8,
    pub methods: [PageNumberMethod; MAX_COUNTER_LEVELS],
    pub values: [u32; MAX_COUNTER_LEVELS],
}

impl Default for CounterValue {
    fn default() -> Self {
        Self {
            levels: 1,
            methods: [PageNumberMethod::Arabic; MAX_COUNTER_LEVELS],
            // WP 8.1 counters start at 1.
            values: [1; MAX_COUNTER_LEVELS],
        }
    }
}

impl CounterValue {
    pub fn new(levels: u8, methods: [PageNumberMethod; MAX_COUNTER_LEVELS], initial: [u32; MAX_COUNTER_LEVELS]) -> Self {
        Self {
            levels: levels.clamp(1, MAX_COUNTER_LEVELS as u8),
            methods,
            values: initial,
        }
    }

    pub fn format_level(&self, level: u8) -> String {
        let idx = (level.clamp(1, self.levels.max(1)) - 1) as usize;
        self.methods[idx].format_number(self.values[idx])
    }

    pub fn set_level(&mut self, level: u8, value: u32) {
        let idx = (level.clamp(1, MAX_COUNTER_LEVELS as u8) - 1) as usize;
        self.values[idx] = value;
    }

    /// Increment `level` (1-based) and reset deeper child levels to `1`, as WP 8.1 does.
    pub fn increment_level(&mut self, level: u8) {
        let idx = (level.clamp(1, MAX_COUNTER_LEVELS as u8) - 1) as usize;
        self.values[idx] = self.values[idx].saturating_add(1);
        for v in &mut self.values[idx + 1..] {
            *v = 1;
        }
    }

    pub fn decrement_level(&mut self, level: u8) {
        let idx = (level.clamp(1, MAX_COUNTER_LEVELS as u8) - 1) as usize;
        self.values[idx] = self.values[idx].saturating_sub(1);
    }
}

/// Deterministic counter table keyed by counter name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterState {
    pub entries: BTreeMap<String, CounterValue>,
}

impl CounterState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn define(
        &mut self,
        name: &str,
        levels: u8,
        methods: [PageNumberMethod; MAX_COUNTER_LEVELS],
        initial: [u32; MAX_COUNTER_LEVELS],
    ) {
        self.entries
            .insert(name.to_string(), CounterValue::new(levels, methods, initial));
    }

    /// Apply a native Counter code to the counter defined by `def`.
    pub fn apply(&mut self, def: &crate::wpd::CounterPacketDef, op: &CounterCode) {
        let c = self.entries.entry(def.name.clone()).or_insert_with(|| {
            CounterValue::new(def.levels, def.methods, [1; MAX_COUNTER_LEVELS])
        });
        c.levels = def.levels;
        match op {
            CounterCode::Set(first, values) => {
                for (slot, v) in c.values.iter_mut().skip(*first).zip(values) {
                    *slot = u32::from(*v);
                }
            }
            CounterCode::Increase(l) => c.increment_level(*l),
            CounterCode::Decrease(l) => c.decrement_level(*l),
            CounterCode::Methods(first, methods) => {
                for (slot, m) in c.methods.iter_mut().skip(*first).zip(methods) {
                    *slot = *m;
                }
            }
            CounterCode::Display(_) => {}
        }
    }

    pub fn get_or_default_mut(&mut self, name: &str) -> &mut CounterValue {
        self.entries.entry(name.to_string()).or_default()
    }

    pub fn set(&mut self, name: &str, level: u8, value: u32) {
        self.get_or_default_mut(name).set_level(level, value);
    }

    pub fn increment(&mut self, name: &str, level: u8) {
        self.get_or_default_mut(name).increment_level(level);
    }

    pub fn decrement(&mut self, name: &str, level: u8) {
        self.get_or_default_mut(name).decrement_level(level);
    }

    pub fn display(&self, name: &str, level: u8) -> String {
        self.entries
            .get(name)
            .map(|c| c.format_level(level))
            .unwrap_or_else(|| "0".to_string())
    }

    pub fn format_snapshot(&self, name: &str, level: u8) -> Option<String> {
        self.entries.get(name).map(|c| c.format_level(level))
    }
}

/// Action performed by a Counter document-area code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CounterAction {
    Set { value: u32 },
    Increase,
    Decrease,
    Display,
    IncreaseAndDisplay,
}

impl CounterAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Set { .. } => "Set",
            Self::Increase => "Inc",
            Self::Decrease => "Dec",
            Self::Display => "Disp",
            Self::IncreaseAndDisplay => "Inc+Disp",
        }
    }
}
