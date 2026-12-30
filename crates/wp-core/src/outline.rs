//! Clean-room WordPerfect 8.1 Outline presets, bullet definitions, and multi-level counters.
//!
//! Pure integer math with zero GUI, FreeType, or OS dependencies.

use crate::codes::PageNumberMethod;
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
            2 => '◦',
            3 => '▪',
            4 => '–',
            5 => '•',
            6 => '◦',
            7 => '▪',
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

/// Increment `counts` at 1-based `level` (`1..=8`) and reset all deeper child levels to `0`.
pub fn advance_outline_counts(counts: &mut [u32; 8], level: u8) {
    let lvl = level.clamp(1, 8) as usize;
    counts[lvl - 1] = counts[lvl - 1].saturating_add(1);
    for c in &mut counts[lvl..] {
        *c = 0;
    }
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
            values: [0; MAX_COUNTER_LEVELS],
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

    /// Increment `level` (1-based) and reset deeper child levels to `0`.
    pub fn increment_level(&mut self, level: u8) {
        let idx = (level.clamp(1, MAX_COUNTER_LEVELS as u8) - 1) as usize;
        self.values[idx] = self.values[idx].saturating_add(1);
        for v in &mut self.values[idx + 1..] {
            *v = 0;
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

    pub fn increment_and_display(&mut self, name: &str, level: u8) -> String {
        let c = self.get_or_default_mut(name);
        c.increment_level(level);
        c.format_level(level)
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
    pub fn to_code_and_value(self) -> (u8, u32) {
        match self {
            Self::Set { value } => (0, value),
            Self::Increase => (1, 0),
            Self::Decrease => (2, 0),
            Self::Display => (3, 0),
            Self::IncreaseAndDisplay => (4, 0),
        }
    }

    pub fn from_code_and_value(code: u8, value: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Set { value }),
            1 => Some(Self::Increase),
            2 => Some(Self::Decrease),
            3 => Some(Self::Display),
            4 => Some(Self::IncreaseAndDisplay),
            _ => None,
        }
    }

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
