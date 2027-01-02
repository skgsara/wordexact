//! The border styles of WP's Border Style list and the codes Paragraph Border (`0xD3 0x0F`) and
//! Page Border (`0xD1 0x10`) that use them.
//!
//! WP stores some styles by a number and the others by their name, with every line spelled out.
//! Numbers, widths, gaps and colours below were read from a file saved by live WP 8.1 with each
//! style in turn (docs/re/37-format-commands.md).

use crate::native_graphics::Border;
use crate::native_graphics::{
    ensure_packet, line_style_packet, name_field, style_name, style_packet, LineStyle, StyleLine, PACKET_BORDER,
    PACKET_FILL,
};
use crate::codes::{RawVariableFunction, Token};
use crate::document::Document;
use crate::format_codes::ParagraphBorderCode;
use crate::wpd::prefix::WpdPrefix;

/// The lines of an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EdgeLines {
    /// One of WP's own line styles, by its number.
    System(i16),
    /// A line style with a name: width, gap to the next line and colour of each line.
    Named(&'static str, &'static [(u16, u16, [u8; 3])]),
}

/// A style of WP's Border Style list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BorderStyle {
    pub name: &'static str,
    /// WP's number for it; styles without one are stored by name.
    id: Option<i16>,
    /// Lines of the left and top edge, and of the right and bottom edge.
    lines: [EdgeLines; 2],
    /// Bits 0 to 4: left, right, top, bottom, between columns.
    edges: u8,
    color: Option<[u8; 3]>,
    shadow: Option<[u8; 3]>,
}

const BLACK: [u8; 3] = [0; 3];
const ALL: u8 = 0x0F;
const SIDES: u8 = 0x03;
const TOP_BOTTOM: u8 = 0x0C;
const SINGLE: i16 = 0;
const THICK: i16 = -4;
const HEAVY: i16 = -10;
/// Width of the shadow of the two styles that have one.
const SHADOW_WPU: u16 = 90;

const fn own(name: &'static str, id: i16, line: i16, edges: u8) -> BorderStyle {
    BorderStyle { name, id: Some(id), lines: [EdgeLines::System(line); 2], edges, color: None, shadow: None }
}

const fn named(name: &'static str, lines: EdgeLines, edges: u8) -> BorderStyle {
    BorderStyle { name, id: None, lines: [lines; 2], edges, color: None, shadow: None }
}

const fn colored(name: &'static str, rgb: [u8; 3]) -> BorderStyle {
    BorderStyle { color: Some(rgb), ..named(name, EdgeLines::System(SINGLE), ALL) }
}

const CYAN: [u8; 3] = [0, 0x80, 0x80];

/// WP's Border Style list after `<None>`, in its order.
pub const BORDER_STYLES: [BorderStyle; 30] = [
    named("Hairline", EdgeLines::Named("Hairline", &[(1, 16, BLACK)]), ALL),
    own("Single", -1, SINGLE, ALL),
    own("Heavy", -13, HEAVY, ALL),
    own("Thick", -5, THICK, ALL),
    BorderStyle { shadow: Some(BLACK), ..named("Shadow", EdgeLines::System(SINGLE), ALL) },
    BorderStyle { shadow: Some([0x7F; 3]), ..named("Heavy Shadow", EdgeLines::System(HEAVY), ALL) },
    own("Dashed", -3, -2, ALL),
    own("Dotted", -4, -3, ALL),
    named("Thin Right/Left", EdgeLines::System(SINGLE), SIDES),
    named("Thin Top/Bottom", EdgeLines::System(SINGLE), TOP_BOTTOM),
    named("Thick Right/Left", EdgeLines::System(THICK), SIDES),
    own("Thick Top/Bottom", -9, THICK, TOP_BOTTOM),
    named("Thin Bottom", EdgeLines::System(SINGLE), 0x08),
    own("Double", -2, -1, ALL),
    own("Heavy Double", -14, -11, ALL),
    own("Thick/Thin 1", -8, -7, ALL),
    named("Thick/Thin 2", EdgeLines::Named("Thick/Thin 2", &[(16, 30, BLACK), (45, 30, BLACK)]), ALL),
    own("Thin/Thick 1", -7, -6, ALL),
    named("Thin/Thick 2", EdgeLines::Named("Thin/Thick 2", &[(45, 30, BLACK), (16, 30, BLACK)]), ALL),
    named(
        "Triple",
        EdgeLines::Named("Triple 1", &[(16, 30, BLACK), (32, 30, BLACK), (16, 30, BLACK)]),
        ALL,
    ),
    BorderStyle { lines: [EdgeLines::System(-8), EdgeLines::System(-9)], ..own("Button", -10, -8, ALL) },
    colored("Single Blue", [0, 0, 255]),
    colored("Single Red", [255, 0, 0]),
    colored("Single Green", [0, 255, 0]),
    named(
        "Cyan Mat",
        EdgeLines::Named(
            "Cyan Mat",
            &[(16, 0, BLACK), (32, 0, CYAN), (32, 0, BLACK), (32, 0, CYAN), (16, 0, BLACK)],
        ),
        ALL,
    ),
    named(
        "Gray Mat",
        EdgeLines::Named(
            "Gray Mat",
            &[(16, 0, BLACK), (60, 0, [0xC0; 3]), (16, 0, BLACK), (60, 0, [0x7F; 3]), (16, 0, BLACK)],
        ),
        ALL,
    ),
    own("Extra Thick", -6, -5, ALL),
    own("Column All", -12, SINGLE, 0x1F),
    own("Spacing Only", 0, SINGLE, 0),
    own("Column Between", -11, SINGLE, 0x10),
];

impl BorderStyle {
    /// The style with this name in WP's list, whatever its capitals.
    pub fn by_name(name: &str) -> Option<&'static Self> {
        BORDER_STYLES.iter().find(|s| s.name.eq_ignore_ascii_case(name.trim()))
    }

    /// The style of a number of WP's macro command `TextBorderCreate`; 127 is none.
    pub fn by_macro_number(number: i64) -> Option<&'static Self> {
        let id = match number {
            0 => 0,
            1..=14 => -(number as i16),
            _ => return None,
        };
        BORDER_STYLES.iter().find(|s| s.id == Some(id))
    }

    fn edge_lines(&self, edge: usize) -> LineStyle {
        match self.lines[usize::from(matches!(edge, 1 | 3))] {
            EdgeLines::System(id) => LineStyle::system(id),
            EdgeLines::Named(_, lines) => {
                LineStyle { lines: lines.iter().map(|&(width, gap, rgb)| StyleLine { width, gap, rgb, dash: 0 }).collect() }
            }
        }
    }

    /// The lines and shadow of the style, for a picture of it.
    pub fn look(&self) -> Border {
        let edges = std::array::from_fn(|edge| {
            (self.edges >> edge & 1 == 1).then(|| {
                let mut lines = self.edge_lines(edge);
                if let Some(rgb) = self.color {
                    lines.lines.iter_mut().for_each(|l| l.rgb = rgb);
                }
                lines
            })
        });
        let shadow = self.shadow.map_or((0, 0, BLACK), |rgb| (3, SHADOW_WPU, rgb));
        Border { edges, shadow, ..Border::default() }
    }

    /// The prefix packet of the style, added if the document does not have it.
    pub(crate) fn packet(&self, prefix: &mut WpdPrefix) -> u16 {
        let mut kids = Vec::new();
        for edge in 0..5 {
            if self.edges >> edge & 1 == 0 {
                continue;
            }
            kids.push(match self.lines[usize::from(matches!(edge, 1 | 3))] {
                EdgeLines::System(id) => line_style_packet(prefix, &LineStyle::system(id), ""),
                EdgeLines::Named(name, lines) => {
                    let lines = lines.iter().map(|&(width, gap, rgb)| StyleLine { width, gap, rgb, dash: 0 });
                    line_style_packet(prefix, &LineStyle { lines: lines.collect() }, name)
                }
            });
        }
        let mut body = vec![self.edges, u8::from(self.color.is_some()), 0, 0];
        // Styles with a name say a spacing of 16 although WP sets it by itself.
        for side in 0..8 {
            let space: u16 = match self.id {
                None => 16,
                Some(0) if side >= 4 => 200,
                Some(_) => 0,
            };
            body.extend(space.to_le_bytes());
        }
        body.extend(self.color.unwrap_or(BLACK));
        body.push(100);
        let (kind, width, rgb) = self.shadow.map_or((0, 0x78, BLACK), |rgb| (3, SHADOW_WPU, rgb));
        body.push(kind);
        body.extend(width.to_le_bytes());
        body.extend(rgb);
        body.push(100);
        let data = style_packet(&kids, &[name_field(self.id, self.name), body]);
        ensure_packet(prefix, PACKET_BORDER, 0x09, data)
    }

    /// The style of the border packet `pid`, if it is one of WP's list.
    pub fn of_packet(prefix: &WpdPrefix, pid: u16) -> Option<&'static Self> {
        let name = style_name(prefix, pid)?;
        BORDER_STYLES.iter().find(|s| name_field(s.id, s.name)[2..] == name[2..])
    }
}

/// How a style of WP's Fill Style list is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Painted {
    /// Percent of the foreground colour on the background.
    Shade(u8),
    /// WP's pattern number.
    Pattern(u8),
    /// Shape (0 linear, 1 round, 2 rectangular) and centre of the change of colour.
    Gradient(u8, [u16; 2]),
}

/// A style of WP's Fill Style list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FillStyle {
    pub name: &'static str,
    id: Option<i16>,
    painted: Painted,
    foreground: [u8; 3],
}

const fn shade(name: &'static str, id: i16, percent: u8) -> FillStyle {
    FillStyle { name, id: Some(id), painted: Painted::Shade(percent), foreground: BLACK }
}

const fn pattern(name: &'static str, number: u8) -> FillStyle {
    FillStyle { name, id: None, painted: Painted::Pattern(number), foreground: BLACK }
}

const fn gradient(name: &'static str, shape: u8, center: [u16; 2]) -> FillStyle {
    FillStyle { name, id: None, painted: Painted::Gradient(shape, center), foreground: BLACK }
}

/// WP's Fill Style list after `<None>`, in its order.
pub const FILL_STYLES: [FillStyle; 31] = [
    shade("5% Fill", -11, 5),
    shade("10% Fill", 0, 10),
    shade("20% Fill", -1, 20),
    shade("30% Fill", -2, 30),
    shade("40% Fill", -3, 40),
    shade("50% Fill", -4, 50),
    shade("60% Fill", -5, 60),
    shade("70% Fill", -6, 70),
    shade("80% Fill", -7, 80),
    shade("90% Fill", -8, 90),
    shade("100% Fill", -9, 100),
    FillStyle { foreground: [0xC0; 3], ..shade("Button Fill", -10, 100) },
    pattern("Horizontal Lines", 0x08),
    pattern("Vertical Lines", 0x0A),
    pattern("Diagonal Lines 1", 0x0D),
    pattern("Diagonal Lines 2", 0x0F),
    pattern("Diagonal Crosshatch", 0x07),
    pattern("Checkerboard", 0x10),
    pattern("Chainlink", 0x17),
    pattern("Waves", 0x1E),
    pattern("Honeycomb", 0x15),
    pattern("Bricks 1", 0x13),
    pattern("Bricks 2", 0x12),
    pattern("Mesh", 0x1B),
    pattern("Weave", 0x18),
    gradient("Gradient 1", 0, [0x8000, 0xFFFF]),
    gradient("Gradient 2", 0, [0x8000, 0]),
    gradient("Rectangular Gradient", 2, [0x8000, 0x8000]),
    gradient("Circular Gradient", 1, [0x8000, 0x8000]),
    pattern("Fish Scale", 0x14),
    FillStyle { foreground: [0xFF, 0xFF, 0], ..pattern("Sticky Note", 0) },
];

impl FillStyle {
    /// WP's pattern number, if the style is a pattern.
    pub fn pattern_number(&self) -> Option<u8> {
        if let Painted::Pattern(n) = self.painted { Some(n) } else { None }
    }

    pub fn by_name(name: &str) -> Option<&'static Self> {
        FILL_STYLES.iter().find(|s| s.name.eq_ignore_ascii_case(name.trim()))
    }

    /// The style of a number of WP's macro commands: 0 to 9 for 10 to 100 percent, 10 for Button
    /// Fill, 127 for none.
    pub fn by_macro_number(number: i64) -> Option<&'static Self> {
        let id = (0..=10).contains(&number).then_some(-(number as i16));
        FILL_STYLES.iter().find(|s| id.is_some() && s.id == id)
    }

    /// Foreground and background the style has by itself: colour and shade in percent.
    pub fn colors(&self) -> [[u8; 4]; 2] {
        let [r, g, b] = self.foreground;
        let percent = match self.painted {
            Painted::Shade(percent) => percent,
            _ => 100,
        };
        [[r, g, b, percent], [255, 255, 255, 100]]
    }

    /// The colour of the fill seen from far away, in its own colours.
    pub fn average(&self) -> [u8; 3] {
        let mut doc = Document::new();
        let prefix = doc.wpd_prefix_for_edit();
        let pid = self.packet(prefix);
        crate::native_graphics::read_fill(prefix, pid).map_or([255; 3], |f| f.0)
    }

    /// The prefix packet of the style, added if the document does not have it.
    pub(crate) fn packet(&self, prefix: &mut WpdPrefix) -> u16 {
        let mut body = vec![0];
        body.extend(self.colors().concat());
        match self.painted {
            Painted::Shade(_) => body.extend([0, 2, 0, 0, 0]),
            Painted::Pattern(number) => body.extend([0, 2, 0, 0, number]),
            Painted::Gradient(shape, center) => {
                body.extend([1, 11, 0, shape, 0, 0, 0, 0, 0, 0]);
                center.iter().for_each(|at| body.extend(at.to_le_bytes()));
            }
        }
        let data = style_packet(&[], &[name_field(self.id, self.name), body]);
        ensure_packet(prefix, PACKET_FILL, 0x09, data)
    }

    pub fn of_packet(prefix: &WpdPrefix, pid: u16) -> Option<&'static Self> {
        let name = style_name(prefix, pid)?;
        FILL_STYLES.iter().find(|s| name_field(s.id, s.name)[2..] == name[2..])
    }
}

/// What a Border/Fill dialog chooses: styles of WP's lists, and colours instead of theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BorderFill {
    pub border: Option<&'static BorderStyle>,
    /// Colour and shade in percent of the border.
    pub border_color: Option<[u8; 4]>,
    pub fill: Option<&'static FillStyle>,
    /// Foreground and background, each a colour and a shade in percent.
    pub fill_colors: Option<[[u8; 4]; 2]>,
    /// Spacing that takes the place of that in the style.
    pub spacing: BorderSpacing,
}

/// Space inside and outside of a border: left, right, top and bottom, in WPU. Read from codes of live
/// WP 8.1 (docs/re/40-tools-menu.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BorderSpacing {
    /// WP's Automatic Spacing, if the code says something about it.
    pub automatic: Option<bool>,
    pub inside: Option<[u16; 4]>,
    pub outside: Option<[u16; 4]>,
}

const OWN_AUTOMATIC: u16 = 0x4000;
const OWN_INSIDE: u16 = 0x1000;
const OWN_OUTSIDE: u16 = 0x0800;

/// The spacing a border code has itself.
pub(crate) fn own_spacing(rv: &RawVariableFunction) -> BorderSpacing {
    let mut out = BorderSpacing::default();
    let Some(data) = rv.non_deletable_and_deletable().and_then(|d| d.0.get(BEFORE_CHANGES + 2..)) else { return out };
    let word = |at: usize| data.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    if word(0).unwrap_or(0) & OWN_BORDER == 0 {
        return out;
    }
    let flags = word(4).unwrap_or(0);
    // The parts stand in this order; others may follow, which are not read.
    let mut at = 6;
    if flags & OWN_AUTOMATIC != 0 {
        out.automatic = word(at).map(|w| w & 0x0200 != 0);
        at += 2;
    }
    let mut four = |flag: u16| {
        (flags & flag != 0).then(|| {
            let values = [0, 1, 2, 3].map(|i| word(at + 2 * i).unwrap_or(0));
            at += 8;
            values
        })
    };
    out.inside = four(OWN_INSIDE);
    out.outside = four(OWN_OUTSIDE);
    out
}

/// Colours of a Paragraph or Page Border code that take the place of those in its styles.
pub(crate) type OwnColors = (Option<[u8; 4]>, Option<[[u8; 4]; 2]>);

const OWN_BORDER: u16 = 0x8000;
const OWN_FILL: u16 = 0x4000;
const OWN_BORDER_COLOR: u16 = 0x0200;
const OWN_FILL_COLORS: u16 = 0x8000;
/// Zero bytes in front of the changes to the styles.
const BEFORE_CHANGES: usize = 14;

/// Read the colours a border code has itself. `None` for other codes.
pub(crate) fn own_colors(rv: &RawVariableFunction) -> Option<OwnColors> {
    if !matches!((rv.group, rv.subgroup), (0xD3, 0x0F) | (0xD1, 0x10) | (0xD2, 0x03)) {
        return None;
    }
    let data = rv.non_deletable_and_deletable()?.0.get(BEFORE_CHANGES + 2..)?;
    let word = |at: usize| data.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    let changed = word(0);
    let (mut at, mut border, mut fill) = (2, None, None);
    if changed & OWN_BORDER != 0 {
        let own = word(at + 2);
        // The colour stands behind the spacing.
        let before = [(OWN_AUTOMATIC, 2), (OWN_INSIDE, 8), (OWN_OUTSIDE, 8)].iter().filter(|p| own & p.0 != 0).map(|p| p.1).sum::<usize>();
        if own & !(OWN_AUTOMATIC | OWN_INSIDE | OWN_OUTSIDE) == OWN_BORDER_COLOR {
            border = data.get(at + 4 + before..).and_then(|d| d.first_chunk()).copied();
        }
        at += 2 + usize::from(word(at));
    }
    if changed & OWN_FILL != 0 && word(at + 2) & OWN_FILL_COLORS != 0 {
        let color = |at: usize| data.get(at..).and_then(|d| d.first_chunk()).copied();
        fill = color(at + 4).zip(color(at + 8)).map(|(f, b)| [f, b]);
    }
    Some((border, fill))
}

impl BorderFill {
    fn is_none(&self) -> bool {
        self.border.is_none() && self.fill.is_none()
    }

    /// The changes to the styles, with their size in front.
    fn changes(&self) -> Vec<u8> {
        let (mut flags, mut data) = (0u16, Vec::new());
        if self.border.is_some() {
            let (mut parts, mut own) = (Vec::new(), 0);
            if let Some(automatic) = self.spacing.automatic {
                own |= OWN_AUTOMATIC;
                parts.extend([2, if automatic { 2 } else { 0 }]);
            }
            for (values, flag) in [(self.spacing.inside, OWN_INSIDE), (self.spacing.outside, OWN_OUTSIDE)] {
                if let Some(values) = values {
                    own |= flag;
                    parts.extend(values.iter().flat_map(|v| v.to_le_bytes()));
                }
            }
            if let Some(color) = self.border_color {
                own |= OWN_BORDER_COLOR;
                parts.extend(color);
            }
            if own != 0 {
                flags |= OWN_BORDER;
                data.extend((parts.len() as u16 + 2).to_le_bytes());
                data.extend(own.to_le_bytes());
                data.extend(parts);
            }
        }
        if let Some(colors) = self.fill_colors.filter(|c| self.fill.is_some_and(|f| f.colors() != *c)) {
            flags |= OWN_FILL;
            data.extend(10u16.to_le_bytes());
            data.extend(OWN_FILL_COLORS.to_le_bytes());
            data.extend(colors.concat());
        }
        let mut out = (data.len() as u16 + 2).to_le_bytes().to_vec();
        out.extend(flags.to_le_bytes());
        out.extend(data);
        out
    }

    /// Prefix packets of the styles.
    fn pids(&self, doc: &mut Document) -> [u16; 2] {
        let prefix = doc.wpd_prefix_for_edit();
        [self.border.map_or(0, |b| b.packet(prefix)), self.fill.map_or(0, |f| f.packet(prefix))]
    }

    pub(crate) fn code(&self, doc: &mut Document, group: u8, form: ParagraphBorderCode) -> RawVariableFunction {
        let [border, fill] = self.pids(doc);
        border_code(group, [border, fill], &self.changes(), form)
    }

    /// Packets for the border and fill of a drop cap.
    pub fn packets(&self, doc: &mut Document) -> (u16, u16) {
        let [border, fill] = self.pids(doc);
        (border, fill)
    }

    /// What a border code or a drop cap uses, as far as it is from WP's lists.
    pub fn of_pids(doc: &Document, pids: [u16; 2], own: Option<&RawVariableFunction>) -> Self {
        let prefix = doc.wpd_prefix();
        let (border_color, fill_colors) = own.and_then(own_colors).unwrap_or_default();
        Self {
            border: prefix.and_then(|p| BorderStyle::of_packet(p, pids[0])),
            border_color,
            fill: prefix.and_then(|p| FillStyle::of_packet(p, pids[1])),
            fill_colors,
            spacing: own.map(own_spacing).unwrap_or_default(),
        }
    }
}

/// A Paragraph Border (`group` `0xD3`), Column Border (`0xD2`) or Page Border (`0xD1`) code. `changes` are the size and
/// bytes of the changes to the styles.
///
/// In front of `changes` WP keeps 14 zero bytes, and behind them what its formatter notes for
/// itself (the top of the paragraph and the height of its first line; in an `EndOfOne` code the
/// size of the frame). wordexact writes zeros there, which WP fills in.
pub(crate) fn border_code(
    group: u8,
    pids: [u16; 2],
    changes: &[u8],
    form: ParagraphBorderCode,
) -> RawVariableFunction {
    use ParagraphBorderCode::*;
    let (flags, pids, own, noted) = match form {
        On => (0x80, pids, 0, 20),
        OnForOne => (0x87, pids, 0, 20),
        EndOfOne => (0x86, [0, 0], 7, 24),
        Off => (0x80, [0, 0], 0, 20),
    };
    let changes = if pids == [0, 0] { &[2, 0, 0, 0] } else { changes };
    let mut body = vec![flags, 2];
    body.extend(pids.iter().flat_map(|p| p.to_le_bytes()));
    body.extend(((BEFORE_CHANGES + changes.len()) as u16 + own).to_le_bytes());
    body.extend([0; BEFORE_CHANGES]);
    body.extend(changes);
    body.extend(std::iter::repeat_n(0, usize::from(own) + noted));
    let subgroup = match group {
        0xD3 => 0x0F,
        0xD2 => 0x03,
        _ => 0x10,
    };
    RawVariableFunction::new(group, subgroup, body)
}

impl Document {
    fn border_at_cursor(&self, group: u8) -> BorderFill {
        let end = self.cursor().min(self.tokens().len());
        let code = (0..end).rev().find_map(|i| match &self.tokens()[i] {
            Token::RawVariable(rv) if rv.group == group && own_colors(rv).is_some() => Some(rv),
            _ => None,
        });
        let Some(code) = code else { return BorderFill::default() };
        let pids = code.prefix_ids();
        BorderFill::of_pids(self, [0, 1].map(|i| pids.get(i).copied().unwrap_or(0)), Some(code))
    }

    /// The border and fill in force for the paragraph of the cursor.
    pub fn paragraph_border_at_cursor(&self) -> BorderFill {
        self.border_at_cursor(0xD3)
    }

    pub fn page_border_at_cursor(&self) -> BorderFill {
        self.border_at_cursor(0xD1)
    }

    pub fn column_border_at_cursor(&self) -> BorderFill {
        self.border_at_cursor(0xD2)
    }

    /// Border/Fill of the Define Columns dialog: in front of the code of the columns that the cursor is
    /// in, where WP puts it. `this_group_only` ends it where these columns end.
    pub fn set_column_border(&mut self, choice: &BorderFill, this_group_only: bool) {
        use ParagraphBorderCode::{Off, On};
        let code = choice.code(self, 0xD2, if choice.is_none() { Off } else { On });
        let defines = |t: &Token| matches!(t, Token::RawVariable(rv) if rv.column_def_info().is_some());
        let border = |t: &Token| matches!(t, Token::RawVariable(rv) if (rv.group, rv.subgroup) == (0xD2, 0x03));
        let Some(mut at) = (0..self.cursor()).rev().find(|&i| defines(&self.tokens()[i])) else { return };
        let mut cursor = self.cursor();
        if this_group_only && !choice.is_none() {
            let next = (at + 1..self.tokens().len()).find(|&i| defines(&self.tokens()[i]));
            if let Some(end) = next.filter(|&i| !border(&self.tokens()[i - 1])) {
                self.set_cursor(end);
                self.insert_token(Token::RawVariable(border_code(0xD2, [0, 0], &[], Off)));
                cursor += usize::from(cursor >= end);
            }
        }
        if at > 0 && border(&self.tokens()[at - 1]) {
            self.delete_range_quietly(at - 1, at);
            at -= 1;
            cursor -= 1;
        }
        self.set_cursor(at);
        self.insert_token(Token::RawVariable(code));
        self.set_cursor(cursor + 1);
    }

    /// Format > Page > Border/Fill, for the page that starts at token `page_start` alone or from
    /// it on. Neither border nor fill switches the border off.
    ///
    /// For one page WP puts the code that ends it into a Delay code, which comes due on the next.
    pub fn set_page_border(&mut self, choice: &BorderFill, page_start: usize, this_page_only: bool) {
        use ParagraphBorderCode::{Off, On};
        // The first packet of a new document brings its initial style with it.
        let before = self.min_cursor();
        self.wpd_prefix_for_edit();
        let page_start = page_start + self.min_cursor() - before;
        let code = choice.code(self, 0xD1, if choice.is_none() { Off } else { On });
        let mut codes = vec![Token::RawVariable(code)];
        if this_page_only && !choice.is_none() {
            let end = border_code(0xD1, [0, 0], &[], Off);
            let pid = self.wpd_prefix_for_edit().add_subdocument_packet(&[Token::RawVariable(end)]);
            codes.push(Token::RawVariable(RawVariableFunction::delay_codes_code(pid, 1)));
        }
        let at = page_start.clamp(self.min_cursor(), self.tokens().len());
        // In place of the one this page has, with the Delay code that ended it. Two would leave
        // the older one in force.
        let is_border = |rv: &RawVariableFunction| (rv.group, rv.subgroup) == (0xD1, 0x10);
        self.remove_page_codes(at, |doc, rv| {
            let delayed = rv.delay_codes_spec().and_then(|d| doc.subdocument_tokens(d.subdoc_pid));
            let ends_one = |t: &Token| matches!(t, Token::RawVariable(rv) if is_border(rv));
            is_border(rv) || delayed.is_some_and(|codes| !codes.is_empty() && codes.iter().all(ends_one))
        });
        let cursor = self.cursor();
        let count = codes.len();
        self.set_cursor(at);
        self.insert_tokens(&codes);
        self.set_cursor(if cursor >= at { cursor + count } else { cursor });
    }

    /// Where the page of the cursor starts, as far as hard page breaks say so.
    pub fn hard_page_start(&self) -> usize {
        let end = self.cursor().min(self.tokens().len());
        let breaks = |t: &Token| {
            matches!(&*t.typed(), Token::HardPage) || matches!(t, Token::RawVariable(rv) if rv.is_hard_page())
        };
        (0..end).rev().find(|&i| breaks(&self.tokens()[i])).map_or(0, |i| i + 1).max(self.min_cursor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02X} ")).collect()
    }

    /// Packets of a file WP 8.1 saved. The second byte of a name field is not always the same.
    #[test]
    fn styles_are_written_as_wp_writes_them() {
        let mut doc = crate::document::Document::new();
        let prefix = doc.wpd_prefix_for_edit();
        let mut packets = |name: &str| {
            let pid = BorderStyle::by_name(name).unwrap().packet(prefix);
            let data = prefix.packet_by_id(pid).unwrap().data.clone();
            let kids = usize::from(data[0]);
            let first = (kids > 0).then(|| prefix.packet_by_id(u16::from_le_bytes([data[2], data[3]])).unwrap());
            (hex(&data[2 + 2 * kids..]), first.map(|p| hex(&p.data)).unwrap_or_default())
        };
        let (border, line) = packets("Triple");
        assert_eq!(
            border,
            "33 00 10 00 00 00 0C 00 54 00 72 00 69 00 70 00 6C 00 65 00 1F 00 0F 00 00 00 10 00 10 00 10 00 \
             10 00 10 00 10 00 10 00 10 00 00 00 00 64 00 78 00 00 00 00 64 "
        );
        assert_eq!(
            line,
            "00 00 43 00 14 00 00 00 10 00 54 00 72 00 69 00 70 00 6C 00 65 00 20 00 31 00 2B 00 00 7C 00 03 \
             0B 00 00 10 00 1E 00 00 00 00 64 00 00 0B 00 00 20 00 1E 00 00 00 00 64 00 00 0B 00 00 10 00 1E \
             00 00 00 00 64 00 00 "
        );
        let (border, line) = packets("Heavy Double");
        assert_eq!(
            border,
            "27 00 04 00 00 00 F2 FF 1F 00 0F 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
             00 64 00 78 00 00 00 00 64 "
        );
        assert_eq!(
            line,
            "00 00 26 00 04 00 00 00 F5 FF 1E 00 00 50 00 02 0B 00 00 20 00 10 00 00 00 00 64 00 00 0B 00 00 \
             20 00 10 00 00 00 00 64 00 00 "
        );
        assert!(packets("Heavy Shadow").0.ends_with("64 03 5A 00 7F 7F 7F 64 "));
        assert!(packets("Single Blue").0.contains("1F 00 0F 01 00 00 10 00"));
        assert!(packets("Spacing Only").0.ends_with(
            "00 00 1F 00 00 00 00 00 00 00 00 00 00 00 00 00 C8 00 C8 00 C8 00 C8 00 00 00 00 64 00 78 00 00 00 \
             00 64 "
        ));
    }

    #[test]
    fn every_style_is_found_again_by_its_packet() {
        let mut doc = crate::document::Document::new();
        let prefix = doc.wpd_prefix_for_edit();
        for style in &BORDER_STYLES {
            let pid = style.packet(prefix);
            assert_eq!(BorderStyle::of_packet(prefix, pid), Some(style));
            assert_eq!(style.packet(prefix), pid, "the packet is used again");
            let border = crate::native_graphics::read_border(prefix, pid).unwrap();
            let edges = (0..4).filter(|&i| border.edges[i].is_some()).fold(0u8, |m, i| m | 1 << i);
            assert_eq!(edges, style.edges & ALL, "{}", style.name);
        }
        for style in &FILL_STYLES {
            let pid = style.packet(prefix);
            assert_eq!(FillStyle::of_packet(prefix, pid), Some(style));
        }
        let average = |name| FillStyle::by_name(name).unwrap().average();
        assert_eq!([average("10% Fill"), average("50% Fill"), average("100% Fill")], [[229; 3], [127; 3], [0; 3]]);
        assert_eq!(BorderStyle::by_macro_number(13).unwrap().name, "Heavy");
        assert_eq!(BorderStyle::by_macro_number(127), None);
    }
    /// Codes and packets of files WP 8.1 saved after `FillColors` and `BorderColor`.
    #[test]
    fn own_colours_are_written_as_wp_writes_them() {
        let mut doc = Document::new();
        doc.insert_str("text");
        let choice = BorderFill {
            border: BorderStyle::by_name("single"),
            border_color: Some([255, 0, 0, 100]),
            fill: FillStyle::by_name("20% Fill"),
            fill_colors: Some([[0, 0, 255, 100], [0, 255, 0, 40]]),
            ..BorderFill::default()
        };
        let code = choice.code(&mut doc, 0xD3, ParagraphBorderCode::On);
        assert_eq!(code.body.len() + 7, 0x49);
        assert_eq!(
            hex(&code.body[6..]),
            "26 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 16 00 00 C0 06 00 00 02 FF 00 00 64 0A 00 00 80 00 \
             00 FF 64 00 FF 00 28 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 "
        );
        doc.set_page_border(&choice, 0, false);
        assert_eq!(doc.page_border_at_cursor(), choice);
        // The colours a style has by itself are not written.
        let plain = BorderFill { border_color: None, fill_colors: choice.fill.map(|f| f.colors()), ..choice };
        assert_eq!(plain.code(&mut doc, 0xD1, ParagraphBorderCode::On).body.len() + 7, 0x35);
        let prefix = doc.wpd_prefix_for_edit();
        let fill = |prefix: &mut WpdPrefix, name: &str| {
            let pid = FillStyle::by_name(name).unwrap().packet(prefix);
            hex(&prefix.packet_by_id(pid).unwrap().data)
        };
        assert_eq!(
            fill(prefix, "5% Fill"),
            "00 00 16 00 04 00 00 00 F5 FF 0E 00 00 00 00 00 05 FF FF FF 64 00 02 00 00 00 "
        );
        assert_eq!(
            fill(prefix, "Waves"),
            "00 00 20 00 0E 00 00 00 0A 00 57 00 61 00 76 00 65 00 73 00 0E 00 00 00 00 00 64 FF FF FF 64 00 02 \
             00 00 1E "
        );
        assert!(fill(prefix, "Circular Gradient")
            .ends_with("17 00 00 00 00 00 64 FF FF FF 64 01 0B 00 01 00 00 00 00 00 00 00 80 00 80 "));
    }

    #[test]
    fn a_page_border_for_one_page_ends_on_the_next() {
        use crate::layout::{layout_document_pages, FallbackMetrics, LayoutOptions};
        let mut doc = Document::new();
        doc.insert_str("first");
        doc.insert_token(Token::HardPage);
        doc.insert_str("second");
        doc.insert_token(Token::HardPage);
        doc.insert_str("third");
        doc.set_cursor(doc.tokens().len() - 8);
        let choice = BorderFill { border: BorderStyle::by_name("Double"), ..BorderFill::default() };
        let start = doc.hard_page_start();
        doc.set_page_border(&choice, start, true);
        assert_eq!(doc.reveal_codes_string(), "[Open Style: InitialStyle]first[HPg][Pg Border][Delay:1]second[HPg]third");
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        let frames: Vec<usize> = layout.pages.iter().map(|p| p.graphics_boxes.len()).collect();
        assert_eq!(frames, [0, 1, 0]);
        // Three quarters of the margin, less the lines.
        let frame = &layout.pages[1].graphics_boxes[0];
        assert_eq!((frame.x_wpu, frame.y_wpu, frame.width_wpu), (852, 852, 10200 - 2 * 852));
        assert!(frame.is_page_frame() && frame.border_rules.len() == 8);
    }
}
