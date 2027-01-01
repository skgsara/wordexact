//! WP 8.1's equations: its language ([`parse_equation`]), where it puts each character ([`set_equation`]),
//! the formula it keeps in packet `64` of a document ([`read_formula`]) and the drawing.
//!
//! Everything is counted in whole WP units. `docs/re/38-graphics.md` says how the rules were found.

mod draw;
mod parse;
mod set;

use crate::layout::{FontMetricsProvider, FontStyle, LayoutRule, PositionedGlyph};
use serde::{Deserialize, Serialize};

pub use parse::{parse_equation, EqChar, EqError, EqNode, ACCENTS, ARROWS, COMMANDS, FUNCTIONS, GREEK, GREEK_VARIANTS, LARGE, MORE_SIGNS, SYMBOLS};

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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaidOutEquation {
    pub width_wpu: i32,
    pub height_wpu: i32,
    /// Math baseline Y offset from top of equation box (`y = 0`).
    pub baseline_y_wpu: i32,
    pub glyphs: Vec<PositionedGlyph>,
    pub rules: Vec<LayoutRule>,
    pub segments: Vec<EqLineSegment>,
}

impl LaidOutEquation {
    /// Draw everything in this color.
    pub fn set_color(&mut self, rgb: [u8; 3]) {
        self.glyphs.iter_mut().for_each(|g| g.color_rgb = rgb);
        self.rules.iter_mut().for_each(|r| r.rgb = rgb);
        self.segments.iter_mut().for_each(|s| s.rgb = rgb);
    }
}

/// A word or sign in its place, as WP keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EqItem {
    /// Of one kind: ordinary text, or characters of WP's sets.
    pub text: Vec<EqChar>,
    /// Font size across and up, in fiftieths of a point.
    pub size_x: i32,
    pub size_y: i32,
    pub bold: bool,
    pub italic: bool,
    /// How many scripts it is inside.
    pub depth: u8,
    /// Stands over the item behind it.
    pub accent: bool,
    /// Left edge, and baseline above the bottom of the equation.
    pub x: i32,
    pub y: i32,
}

impl EqItem {
    fn new(text: Vec<EqChar>, size: i32) -> Self {
        Self { text, size_x: size, size_y: size, bold: false, italic: false, depth: 0, accent: false, x: 0, y: 0 }
    }
}

/// An equation with every part in its place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetEquation {
    pub width: i32,
    pub height: i32,
    /// Of the first line, above the bottom.
    pub baseline: i32,
    pub items: Vec<EqItem>,
}

/// Set an equation in the font `style`. An equation with a mistake is an error: WP shows nothing of it.
pub fn set_equation(
    source: &str,
    style: &FontStyle,
    metrics: &dyn FontMetricsProvider,
) -> Result<SetEquation, EqError> {
    let node = parse_equation(source)?;
    let size = style.size_50pt.clamp(50, 36_000);
    let set = set::Setter::new(metrics, &FontStyle { size_50pt: size, ..style.clone() }).whole(&node);
    let set = set.ok_or(EqError::TooLarge)?;
    let margin = set::MARGIN * size as i32 / set::SIZE;
    let mut items = set.items;
    for i in &mut items {
        i.x += margin;
        i.y += set.descent + margin;
    }
    Ok(SetEquation {
        width: set.width + 2 * margin,
        height: set.ascent + set.descent + 2 * margin,
        baseline: set.descent + margin,
        items,
    })
}

/// The items of packet `64`, which WP keeps with an equation. Each is `01`, the sizes, a zero, flags
/// (`01` italic, `10` bold), the depth and a zero, `02` (`04` for a sign over a letter), its place, and its text
/// with a length byte. `None`: nothing is in it yet, or it does not read to its end.
pub fn read_formula(data: &[u8]) -> Option<Vec<EqItem>> {
    let word = |at: usize| Some(i32::from(u16::from_le_bytes([*data.get(at)?, *data.get(at + 1)?])));
    let mut items = Vec::new();
    let mut at = 4;
    while at < data.len() {
        let (kind, n) = (*data.get(at + 9)?, usize::from(*data.get(at + 14)?));
        let raw = data.get(at + 15..at + 15 + n)?;
        if data[at] != 1 || !matches!(kind, 2 | 4) || n == 0 {
            return None;
        }
        let mut text = Vec::with_capacity(n);
        let mut i = 0;
        while i < n {
            text.push(match raw.get(i + 1) {
                Some(&number) if raw[i] < 0x20 => EqChar::Wp(raw[i], number),
                _ => EqChar::Text(char::from(raw[i])),
            });
            i += if raw[i] < 0x20 { 2 } else { 1 };
        }
        let signed = |v: i32| i32::from(v as u16 as i16);
        items.push(EqItem {
            text,
            size_x: word(at + 1)?,
            size_y: word(at + 3)?,
            bold: data[at + 6] & 0x10 != 0,
            italic: data[at + 6] & 1 != 0,
            depth: data[at + 7],
            accent: kind == 4,
            x: signed(word(at + 10)?),
            y: signed(word(at + 12)?),
        });
        at += 15 + n;
    }
    (!items.is_empty()).then_some(items)
}

/// Lay out an equation to be drawn. One with a mistake is empty, as in WP.
pub fn layout_equation_wpu(source: &str, base_style: &FontStyle, metrics: &dyn FontMetricsProvider) -> LaidOutEquation {
    let set = set_equation(source, base_style, metrics).unwrap_or_default();
    draw::draw(&set, base_style, metrics)
}

/// The same for the formula WP kept with the equation: its places are used, and only the size comes from
/// `source`.
pub fn layout_formula_wpu(
    source: &str,
    items: &[EqItem],
    base_style: &FontStyle,
    metrics: &dyn FontMetricsProvider,
) -> LaidOutEquation {
    let ours = set_equation(source, base_style, metrics).unwrap_or_default();
    let margin = set::scale(set::MARGIN, base_style.size_50pt as i32, set::SIZE);
    let (right, top) = draw::extent(items, base_style, metrics);
    let baseline = items.iter().filter(|i| i.depth == 0 && !i.accent && matches!(i.text[0], EqChar::Text(_)));
    let set = SetEquation {
        width: if ours.width > 0 { ours.width } else { right + margin },
        height: if ours.height > 0 { ours.height } else { top + margin },
        baseline: baseline.map(|i| i.y).next().unwrap_or(ours.baseline),
        items: items.to_vec(),
    };
    draw::draw(&set, base_style, metrics)
}
