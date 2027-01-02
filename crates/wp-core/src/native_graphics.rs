//! WP 8.1's own graphics codes: `0xDF 0x00..=0x02` (boxes anchored to a character, a paragraph or
//! a page), `0xDF 0x03` (graphics lines) and the style, border, line and fill packets they use.
//!
//! The byte layouts are described in `docs/re/23-native-graphics.md`. All of them were read from
//! files that WP 8.1 wrote.

use crate::draw_object::{DrawObject, LAYER_BEHIND, LAYER_IN_FRONT};
use crate::picture_change::{PictureChange, DEFAULT_THRESHOLD};
use crate::fill::{FillKind, FillPattern, GradientShape};
use crate::codes::{
    BorderEdgeStyle, BorderLineStyle, BoxAnchor, BoxHorizAlign, BoxVertAlign, BoxWrapType,
    CaptionPosition, GraphicsBoxDef, GraphicsBoxKind, RawVariableFunction, Token,
};
use crate::wpd::prefix::{
    PrefixPacket, StyleKind, WpdPrefix, PACKET_COUNTERS_DATA, PACKET_DESIRED_FONT, PACKET_GRAPHICS_BOX_STYLE,
    PACKET_GRAPHICS_DATA, PACKET_STYLE_DATA, PACKET_SUBDOCUMENT,
};

pub(crate) const PACKET_BOX_STYLE: u8 = 0x41;
pub(crate) const PACKET_LINE_STYLE: u8 = 0x42;
pub(crate) const PACKET_FILL: u8 = 0x43;
pub(crate) const PACKET_BORDER: u8 = 0x44;
const PACKET_LINE_COMPANION: u8 = 0x45;
const PACKET_EQUATION_CACHE: u8 = 0x64;

/// Box content types.
pub const CONTENT_TEXT: u8 = 1;
pub const CONTENT_LINKED_TEXT: u8 = 2;
pub const CONTENT_IMAGE: u8 = 3;
pub const CONTENT_EQUATION: u8 = 4;

/// Numbers of WP's own box styles.
pub const STYLE_FIGURE: i16 = 0;
pub const STYLE_TABLE: i16 = -1;
pub const STYLE_TEXT: i16 = -2;
pub const STYLE_USER: i16 = -3;
pub const STYLE_EQUATION: i16 = -4;
pub const STYLE_BUTTON: i16 = -5;
pub const STYLE_WATERMARK: i16 = -6;
pub const STYLE_INLINE_EQUATION: i16 = -7;
/// The box styles that WP 8 stores by name. The numbers are wordexact's own.
pub const STYLE_IMAGE: i16 = 101;
pub const STYLE_SYSTEM_BOX: i16 = 102;
pub const STYLE_INLINE_TEXT: i16 = 103;
pub const STYLE_DRAW_OBJECT: i16 = 104;
pub const STYLE_DRAW_TEXT: i16 = 105;
pub const STYLE_STICKY_NOTE: i16 = 106;
/// A style of the document's own.
pub const STYLE_CUSTOM: i16 = i16::MIN;

/// WP's own box styles with their names, in the order of its lists.
pub const BOX_STYLES: [(i16, &str); 14] = [
    (STYLE_IMAGE, "Image"),
    (STYLE_TEXT, "Text Box"),
    (STYLE_EQUATION, "Equation"),
    (STYLE_FIGURE, "Figure"),
    (STYLE_TABLE, "Table"),
    (STYLE_USER, "User"),
    (STYLE_BUTTON, "Button"),
    (STYLE_WATERMARK, "Watermark"),
    (STYLE_INLINE_EQUATION, "Inline Equation"),
    (STYLE_SYSTEM_BOX, "System Box"),
    (STYLE_INLINE_TEXT, "Inline Text"),
    (STYLE_DRAW_OBJECT, "Draw Object"),
    (STYLE_DRAW_TEXT, "Draw Object Text"),
    (STYLE_STICKY_NOTE, "Sticky Note Text"),
];

/// The name of one of WP's box styles.
pub fn box_style_name(style: i16) -> Option<&'static str> {
    BOX_STYLES.iter().find(|s| s.0 == style).map(|s| s.1)
}

/// One line of a line style: thickness, gap to the next line, color and dash pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleLine {
    pub width: u16,
    pub gap: u16,
    pub rgb: [u8; 3],
    /// WP's predefined pattern: 0 solid, 4 dashed, 5 dotted.
    pub dash: u8,
}

/// A graphics line style (`0x42` packet).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineStyle {
    pub lines: Vec<StyleLine>,
}

impl LineStyle {
    pub fn thickness(&self) -> i32 {
        let n = self.lines.len();
        self.lines
            .iter()
            .enumerate()
            .map(|(i, l)| i32::from(l.width) + if i + 1 < n { i32::from(l.gap) } else { 0 })
            .sum()
    }

    fn color(&self) -> [u8; 3] {
        self.lines.first().map_or([0; 3], |l| l.rgb)
    }

    /// WP's own styles 0 to -11.
    pub(crate) fn system(id: i16) -> Self {
        let line = |width, gap| StyleLine { width, gap, rgb: [0; 3], dash: 0 };
        let shade = |c| StyleLine { width: 0x10, gap: 0, rgb: [c; 3], dash: 0 };
        let lines = match id {
            -1 => vec![line(0x10, 0x10), line(0x10, 0x10)],
            -2 | -3 => vec![StyleLine { dash: if id == -2 { 4 } else { 5 }, ..line(0x10, 0x10) }],
            -4 => vec![line(0x50, 0x10)],
            -5 => vec![line(0xA0, 0x10)],
            -6 => vec![line(0x50, 0x10), line(0x10, 0x10)],
            -7 => vec![line(0x10, 0x10), line(0x50, 0x10)],
            -8 => vec![shade(0xFF), shade(0xFF), shade(0)],
            -9 => vec![shade(0x7F), shade(0x7F), shade(0)],
            -10 => vec![line(0x20, 0x10)],
            -11 => vec![line(0x20, 0x10), line(0x20, 0x10)],
            _ => vec![line(0x10, 0x10)],
        };
        Self { lines }
    }

    fn system_id(&self) -> Option<i16> {
        (-11..=0).rev().find(|&id| *self == Self::system(id))
    }
}

/// Border of a box (`0x44` packet). Edges and spacing are in WP's order: left, right, top, bottom.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Border {
    pub edges: [Option<LineStyle>; 4],
    pub inside: [u16; 4],
    pub outside: [u16; 4],
    /// Zero spacing means none, not WP's automatic spacing.
    pub exact_spacing: bool,
    /// Shadow type (0 none, else a corner), width and color.
    pub shadow: (u8, u16, [u8; 3]),
    /// Radius of rounded corners, 0 for square ones.
    pub radius: u16,
}

impl Border {
    pub fn has_lines(&self) -> bool {
        self.edges.iter().any(Option::is_some)
    }

    fn system(id: i16) -> Self {
        let same = |line: i16| std::array::from_fn(|_| Some(LineStyle::system(line)));
        let edges = match id {
            0 => return Self { outside: [200; 4], ..Self::default() },
            -10 => [-8, -9, -8, -9].map(|l| Some(LineStyle::system(l))),
            _ => same(match id {
                -8..=-2 => id + 1,
                -13 => -10,
                -14 => -11,
                _ => 0,
            }),
        };
        Self { edges, ..Self::default() }
    }
}

/// A graphics box: its style with the changes stored in the code itself.
///
/// Position, alignment and size bytes keep WP's coding, so that they can be written back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoxSpec {
    pub style: i16,
    /// The packet of the style, 0 if the document does not have it yet.
    pub style_pid: u16,
    /// Bits 0-2: 0 page, 1 paragraph, 2 character.
    pub general: u8,
    /// Bits 0-1: 0 absolute, 1 margins, 2 columns; bits 2-3: 0 left, 1 right, 2 center, 3 full.
    pub h_flags: u8,
    pub h_offset: i16,
    pub columns: [u8; 2],
    /// Like `h_flags`, with top, bottom, center, full (or baseline); bit 5 keeps the line height.
    pub v_flags: u8,
    pub v_offset: i16,
    /// Size type (0 set, 1 automatic) and size.
    pub width: (u8, u16),
    pub height: (u8, u16),
    pub content: u8,
    pub content_align: u8,
    /// Size of the picture before scaling, 0 if not stored.
    pub native_size: (u16, u16),
    /// Bits 0-1 fill, 2 invert, 3 monochrome, 6 and 7 mirrored.
    pub image_flags: u8,
    /// Scale and offset of the picture inside the box, 16.16.
    pub scale: (i32, i32),
    pub shift: (i32, i32),
    /// Quarter turns of the text, counterclockwise.
    pub text_turns: u8,
    pub image_pid: u16,
    pub text_pid: u16,
    pub equation_pid: u16,
    pub caption_pid: u16,
    pub counter_pid: u16,
    /// First byte of the counter packet: `0x81` figure ... `0x85` equation, 0 none.
    pub counter: u8,
    pub caption_flags: u8,
    pub caption_offset: i16,
    pub caption_width: (u8, u16),
    pub border: Option<Border>,
    /// Packets of the border and fill styles in force, or to be used; 0 for none. A change of `border`
    /// or `fill` alone makes a new style.
    pub border_pid: u16,
    pub fill_pid: u16,
    /// Colors in place of those of the fill style: foreground and background, with shade in percent.
    pub fill_colors: Option<[[u8; 4]; 2]>,
    pub fill: Option<[u8; 3]>,
    /// How `fill` is painted if it is not one color; `fill` is then the average.
    pub fill_pattern: Option<FillPattern>,
    /// Bits 0-3: 0 larger side, 1 left, 2 right, 3 neither side, 4 columnar, 5 both sides, 6 through; bit 4: contour.
    pub wrap: u8,
    /// Which boxes lie over which, as WP stores it: `LAYER_BEHIND` or `LAYER_IN_FRONT` of the text, or 0 if
    /// not stored, and the number of the layer, the highest in front.
    pub layer: (u8, u16),
    /// The shape of a draw object, of which the picture is a copy.
    pub shape: Option<Box<DrawObject>>,
    /// Turn of the picture counterclockwise in degrees, 16.16.
    pub turn: i32,
    /// Brightness and contrast of the picture from -1 to 1, 16.16.
    pub brightness: i32,
    pub contrast: i32,
    /// What is darker is black if the picture is shown in black and white.
    pub threshold: u8,
    /// Changes of the picture that wordexact keeps but does not understand: their flags and data.
    pub image_rest: (u16, Vec<u8>),
    /// Quarter turns of the caption, counterclockwise.
    pub caption_turns: u8,
    /// Font packet, size in fiftieths of a point (0: that of the document) and color of an equation.
    pub equation_font: u16,
    pub equation_size: u16,
    pub equation_color: Option<[u8; 4]>,
}

impl Default for BoxSpec {
    fn default() -> Self {
        Self::system(STYLE_FIGURE)
    }
}

/// A graphics line (`0xDF 0x03`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineSpec {
    pub vertical: bool,
    pub h_flags: u8,
    pub h_offset: i16,
    /// The column before a line between columns.
    pub column: u8,
    /// Bits 0-1: 0 set, 1 margins, 2 the text line; bits 2-3: 0 top, 1 bottom, 2 center, 3 full.
    pub v_flags: u8,
    pub v_offset: i16,
    pub thickness: u16,
    pub length: u16,
    /// Space above and below, or left and right of a vertical line.
    pub space: [u16; 2],
    pub rgb: [u8; 3],
    /// The line has the color of its style, and not `rgb`.
    pub style_color: bool,
    pub style: LineStyle,
    /// The name of the style in WP's list, if it is one of them.
    pub style_name: Option<&'static str>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

fn i16_at(b: &[u8], at: usize) -> Option<i16> {
    u16_at(b, at).map(|v| v as i16)
}

fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(*b.get(at..)?.first_chunk()?))
}

/// Mix a color with white. `shade` is its percentage; the fraction is dropped as in WP 8.1.
pub(crate) fn tint(rgb: [u8; 3], shade: u8) -> [u8; 3] {
    let p = u32::from(shade.min(100));
    rgb.map(|c| ((u32::from(c) * p + 255 * (100 - p)) / 100) as u8)
}

/// Reads fields that are each preceded by their size.
pub(crate) struct Sections<'a>(&'a [u8]);

impl<'a> Iterator for Sections<'a> {
    type Item = &'a [u8];
    fn next(&mut self) -> Option<&'a [u8]> {
        let len = usize::from(u16_at(self.0, 0)?);
        let field = self.0.get(2..2 + len)?;
        self.0 = &self.0[2 + len..];
        Some(field)
    }
}

/// The part of a style packet after its child IDs and total size.
pub(crate) fn style_sections(pkt: &PrefixPacket) -> Option<(Vec<u16>, Sections<'_>)> {
    let kids = pkt.child_ids()?;
    let at = 2 + kids.len() * 2;
    Some((kids, Sections(pkt.data.get(at + 2..)?)))
}

/// The name field of a line, fill or border style: see [`name_field`].
pub(crate) fn style_name(prefix: &WpdPrefix, pid: u16) -> Option<&[u8]> {
    style_sections(prefix.packet_by_id(pid)?)?.1.next().filter(|name| name.len() >= 4)
}

pub(crate) fn read_line_style(prefix: &WpdPrefix, pid: u16) -> Option<LineStyle> {
    let pkt = prefix.packet_by_id(pid).filter(|p| p.packet_type == PACKET_LINE_STYLE)?;
    let body = style_sections(pkt)?.1.nth(1)?;
    let mut records = Sections(body.get(4..)?);
    let mut lines = Vec::new();
    for _ in 0..*body.get(3)? {
        let r = records.next()?;
        let segments = *r.get(9)?;
        let mut dash = r.get(10).copied().unwrap_or(0);
        if segments != 0 {
            dash = 4;
        }
        lines.push(StyleLine {
            width: u16_at(r, 1)?,
            gap: u16_at(r, 3)?,
            rgb: tint([r[5], r[6], r[7]], r[8]),
            dash,
        });
    }
    Some(LineStyle { lines })
}

pub(crate) fn read_border(prefix: &WpdPrefix, pid: u16) -> Option<Border> {
    let pkt = prefix.packet_by_id(pid).filter(|p| p.packet_type == PACKET_BORDER)?;
    let (kids, mut sections) = style_sections(pkt)?;
    let b = sections.nth(1)?;
    let (mask, flags) = (*b.first()?, *b.get(1)?);
    let mut kids = kids.into_iter();
    let color = tint([*b.get(20)?, *b.get(21)?, *b.get(22)?], *b.get(23)?);
    let edges = std::array::from_fn(|i| {
        let line = (mask >> i & 1 != 0).then(|| kids.next()).flatten()?;
        let mut style = read_line_style(prefix, line)?;
        if flags & 1 != 0 {
            style.lines.iter_mut().for_each(|l| l.rgb = color);
        }
        Some(style)
    });
    let space = |at: usize| std::array::from_fn(|i| u16_at(b, at + i * 2).unwrap_or(0));
    let shadow = match b.get(24..31) {
        Some(s) if s[0] != 0 => (s[0], u16::from_le_bytes([s[1], s[2]]), tint([s[3], s[4], s[5]], s[6])),
        // WP stores a width and a color without a shadow as well.
        _ => (0, 0, [0; 3]),
    };
    let radius = u16_at(b, 2)?;
    Some(Border { edges, inside: space(4), outside: space(12), exact_spacing: flags & 2 != 0, shadow, radius })
}

/// The line between columns in the border `pid`. It is the fifth edge, after the four of a box.
pub(crate) fn line_between_columns(prefix: &WpdPrefix, pid: u16) -> Option<LineStyle> {
    const BETWEEN: u8 = 0x10;
    let pkt = prefix.packet_by_id(pid).filter(|p| p.packet_type == PACKET_BORDER)?;
    let (kids, mut sections) = style_sections(pkt)?;
    let mask = *sections.nth(1)?.first()?;
    if mask & BETWEEN == 0 {
        return None;
    }
    let edge = (mask & (BETWEEN - 1)).count_ones() as usize;
    read_line_style(prefix, *kids.get(edge)?)
}

/// A fill style: its color, or its average color and how it is painted.
pub(crate) fn read_fill(prefix: &WpdPrefix, pid: u16) -> Option<([u8; 3], Option<FillPattern>)> {
    read_fill_in(prefix, pid, None)
}

/// [`read_fill`] with other colors: foreground and background, each with its shade in percent.
pub(crate) fn read_fill_in(
    prefix: &WpdPrefix,
    pid: u16,
    colors: Option<[[u8; 4]; 2]>,
) -> Option<([u8; 3], Option<FillPattern>)> {
    let pkt = prefix.packet_by_id(pid).filter(|p| p.packet_type == PACKET_FILL)?;
    let b = style_sections(pkt)?.1.nth(1)?;
    let [f, g] = match colors {
        Some(colors) => colors,
        None => [*b.get(1..)?.first_chunk()?, *b.get(5..)?.first_chunk()?],
    };
    let bg = tint([g[0], g[1], g[2]], g[3]);
    let shade = u32::from(f[3].min(100));
    let mix = |f: u8, g: u8| ((u32::from(f) * shade + u32::from(g) * (100 - shade)) / 100) as u8;
    let fg = std::array::from_fn(|i| mix(f[i], bg[i]));
    let data = b.get(12..).unwrap_or_default();
    let kind = match (b.get(9), data) {
        (Some(0), [_, number @ 1..=31, ..]) => FillKind::Pattern(*number),
        (Some(1), d) if d.len() >= 11 => FillKind::Gradient {
            shape: match d[0] {
                1 => GradientShape::Radial,
                2 => GradientShape::Rectangular,
                _ => GradientShape::Linear,
            },
            steps: u16_at(d, 1)?,
            // The fraction of the angle comes first.
            degrees: i16_at(d, 5)?,
            center: (u16_at(d, 7)?, u16_at(d, 9)?),
        },
        _ => return Some((fg, None)),
    };
    let pattern = FillPattern { kind, fg, bg };
    Some((pattern.average(), Some(pattern)))
}

impl BoxSpec {
    /// The defaults of WP's own box styles.
    pub fn system(style: i16) -> Self {
        let mut s = Self {
            style,
            style_pid: 0,
            general: 1,
            h_flags: 5,
            h_offset: 0,
            columns: [1, 2],
            v_flags: 1,
            v_offset: 0,
            width: (0, 3900),
            height: (1, 3900),
            content: 0,
            content_align: 0x0A,
            native_size: (0, 0),
            image_flags: 0x10,
            scale: (0x10000, 0x10000),
            shift: (0, 0),
            text_turns: 0,
            image_pid: 0,
            text_pid: 0,
            equation_pid: 0,
            caption_pid: 0,
            counter_pid: 0,
            counter: 0,
            caption_flags: 0x43,
            caption_offset: 0,
            caption_width: (2, 0xFFFF),
            border: None,
            border_pid: 0,
            fill_pid: 0,
            fill_colors: None,
            fill: None,
            fill_pattern: None,
            wrap: 0,
            layer: (0, 0),
            shape: None,
            turn: 0,
            brightness: 0,
            contrast: 0,
            threshold: DEFAULT_THRESHOLD,
            image_rest: (0, Vec::new()),
            caption_turns: 0,
            equation_font: 0,
            equation_size: 0,
            equation_color: None,
        };
        // What the styles of WP 8 have in common.
        if (STYLE_IMAGE..=STYLE_STICKY_NOTE).contains(&style) {
            let text = matches!(style, STYLE_INLINE_TEXT | STYLE_DRAW_TEXT | STYLE_STICKY_NOTE);
            (s.general, s.counter) = (0x20, if text || style == STYLE_DRAW_OBJECT { 0x80 } else { 0x81 });
            s.content = if text { CONTENT_TEXT } else { CONTENT_IMAGE };
            (s.content_align, s.width) = (0x1A, (0, 1800));
            s.border = Some(Border { outside: [75; 4], exact_spacing: true, ..Border::default() });
        }
        match style {
            STYLE_IMAGE => s.wrap = 5,
            STYLE_INLINE_TEXT => {
                (s.general, s.v_flags, s.width, s.wrap) = (0x22, 0x0D, (1, 3900), 5);
                s.border = None;
            }
            STYLE_DRAW_OBJECT => (s.width, s.wrap) = ((1, 3900), 0x16),
            STYLE_DRAW_TEXT => s.wrap = 0x16,
            STYLE_STICKY_NOTE => (s.fill, s.wrap) = (Some([0xFF, 0xFF, 0]), 0x16),
            STYLE_FIGURE => {
                s.counter = 0x81;
                s.border = Some(Border::system(-1));
            }
            STYLE_TABLE => {
                (s.counter, s.general, s.content_align, s.caption_flags) = (0x82, 0, 2, 0x42);
            }
            STYLE_TEXT => {
                (s.counter, s.content, s.content_align) = (0x83, CONTENT_TEXT, 2);
                s.border = Some(Border::system(-1));
            }
            STYLE_USER => {
                s.counter = 0x84;
                s.border = Some(Border::system(0));
            }
            STYLE_EQUATION => {
                (s.counter, s.content, s.h_flags, s.caption_flags) = (0x85, CONTENT_EQUATION, 0x0D, 0x65);
                (s.caption_width, s.border) = ((2, 0x5555), Some(Border::system(0)));
            }
            STYLE_BUTTON => {
                (s.general, s.v_flags, s.width, s.height) = (2, 0x0D, (0, 1200), (1, 600));
                (s.border, s.fill) = (Some(Border::system(-10)), Some([0xC0; 3]));
            }
            STYLE_WATERMARK => {
                (s.general, s.content, s.h_flags, s.v_flags, s.wrap) = (0, CONTENT_IMAGE, 0x0D, 0x0D, 6);
                s.height = (0, 3900);
            }
            STYLE_INLINE_EQUATION => {
                (s.general, s.content, s.h_flags, s.v_flags) = (2, CONTENT_EQUATION, 9, 0x2D);
                (s.width, s.height, s.caption_flags) = ((1, 1200), (1, 300), 0x63);
            }
            _ => {}
        }
        s
    }

    pub(crate) fn from_style(prefix: &WpdPrefix, pid: u16) -> Option<Self> {
        let pkt = prefix.packet_by_id(pid).filter(|p| p.packet_type == PACKET_BOX_STYLE)?;
        let (kids, mut f) = style_sections(pkt)?;
        let kid = |ty: u8| {
            kids.iter().copied().find(|&k| prefix.packet_by_id(k).is_some_and(|p| p.packet_type == ty))
        };
        let name = f.next()?;
        let mut s = Self { style_pid: pid, ..Self::system(STYLE_CUSTOM) };
        if name.len() == 4 && name[0] == 0 {
            s.style = i16_at(name, 2)?;
        } else if let Some(stored) = name.get(4..) {
            let same = |own: &str| own.encode_utf16().flat_map(u16::to_le_bytes).eq(stored.iter().copied());
            s.style = BOX_STYLES.iter().find(|b| b.0 > 0 && same(b.1)).map_or(STYLE_CUSTOM, |b| b.0);
        }
        f.next()?;
        s.set_counter(prefix, kid(PACKET_COUNTERS_DATA).unwrap_or(0));
        let p = f.next().filter(|p| p.len() >= 16)?;
        s.general = p[1];
        (s.h_flags, s.h_offset, s.columns) = (p[2], i16_at(p, 3)?, [p[5], p[6]]);
        (s.v_flags, s.v_offset) = (p[7], i16_at(p, 8)?);
        (s.width, s.height) = ((p[10], u16_at(p, 11)?), (p[13], u16_at(p, 14)?));
        let c = f.next().filter(|c| c.len() >= 3)?;
        (s.content, s.content_align) = (c[1], c[2]);
        let c = f.next().filter(|c| c.len() >= 7)?;
        (s.caption_flags, s.caption_width, s.caption_offset) = (c[1], (c[2] & 3, u16_at(c, 3)?), i16_at(c, 5)?);
        s.caption_turns = c[2] >> 2 & 3;
        s.border_pid = kid(PACKET_BORDER).unwrap_or(0);
        s.border = read_border(prefix, s.border_pid);
        s.set_fill_style(prefix, kid(PACKET_FILL).unwrap_or(0));
        if let Some(own) = f.next().filter(|b| b.len() > 5) {
            // The spacing of the style replaces that of its border.
            s.apply_border_changes(&own[3..], &mut std::iter::empty(), prefix);
        }
        s.wrap = f.nth(1).and_then(|w| w.get(1).copied()).unwrap_or(0);
        Some(s)
    }

    fn set_counter(&mut self, prefix: &WpdPrefix, pid: u16) {
        self.counter_pid = pid;
        self.counter = prefix.packet_by_id(pid).and_then(|p| p.data.first().copied()).unwrap_or(0);
    }

    /// Read a `0xDF 0x00..=0x02` box code.
    pub fn read(rv: &RawVariableFunction, prefix: &WpdPrefix) -> Option<Self> {
        if rv.group != 0xDF || rv.subgroup > 2 {
            return None;
        }
        let pids = rv.prefix_ids();
        let mut s = pids
            .first()
            .and_then(|&p| Self::from_style(prefix, p))
            .unwrap_or_else(|| Self::system(STYLE_USER));
        s.general = s.general & !7 | [2, 1, 0][usize::from(rv.subgroup)];
        let (nd, _) = rv.non_deletable_and_deletable()?;
        let mut pids = pids.into_iter().skip(1);
        if let Some(block) = u16_at(nd, 16).and_then(|n| nd.get(18..18 + usize::from(n))) {
            // A damaged change leaves the rest of the style in force.
            let _ = s.apply_changes(block, &mut pids, prefix);
        }
        Some(s)
    }

    fn apply_changes(&mut self, b: &[u8], pids: &mut dyn Iterator<Item = u16>, prefix: &WpdPrefix) -> Option<()> {
        let flags = u16_at(b, 0)?;
        let mut sections = Sections(&b[2..]);
        let mut section = |bit: u16| if flags & bit != 0 { sections.next() } else { None };
        if let Some(pid) = section(0x8000).and_then(|d| changed_packet(d, pids)) {
            self.set_counter(prefix, pid);
        }
        if let Some(p) = section(0x4000) {
            self.apply_position(p);
        }
        if let Some(c) = section(0x2000) {
            self.apply_content(c, pids, prefix);
        }
        if let Some(c) = section(0x1000) {
            if let Some(pid) = changed_packet(c, pids) {
                self.caption_pid = pid;
            }
            self.apply_caption(c);
        }
        if let Some(b) = section(0x0800) {
            if let Some(pid) = changed_packet(b, pids) {
                (self.border_pid, self.border) = (pid, read_border(prefix, pid));
            }
            self.apply_border(b, pids, prefix);
        }
        if let Some(d) = section(0x0400) {
            if let Some(pid) = changed_packet(d, pids) {
                self.set_fill_style(prefix, pid);
            }
            self.apply_fill(d);
        }
        if let Some(w) = section(0x0200).filter(|w| w.len() >= 4 && w[1] & 0x40 != 0) {
            self.wrap = self.wrap & !w[2] | w[3] & w[2];
        }
        if let Some(d) = section(0x0020) {
            self.shape = DrawObject::from_description(d).map(Box::new);
        }
        Some(())
    }

    fn apply_position(&mut self, p: &[u8]) -> Option<()> {
        let mut f = Changes::new(p)?;
        if let Some(d) = f.take(0x4000, 2) {
            // The kind of anchor is the subgroup of the code.
            let mask = d[0] & !7;
            self.general = self.general & !mask | d[1] & mask;
        }
        if let Some(d) = f.take(0x2000, 5) {
            (self.h_flags, self.h_offset, self.columns) = (d[0], i16_at(d, 1)?, [d[3], d[4]]);
        }
        if let Some(d) = f.take(0x1000, 3) {
            (self.v_flags, self.v_offset) = (d[0], i16_at(d, 1)?);
        }
        if let Some(d) = f.take(0x0800, 3) {
            self.width = (d[0], u16_at(d, 1)?);
        }
        if let Some(d) = f.take(0x0400, 3) {
            self.height = (d[0], u16_at(d, 1)?);
        }
        if let Some(d) = f.take(0x0200, 3) {
            self.layer = (d[0], u16_at(d, 1)?);
        }
        Some(())
    }

    fn apply_content(&mut self, c: &[u8], pids: &mut dyn Iterator<Item = u16>, prefix: &WpdPrefix) -> Option<()> {
        let mut f = Changes::new(c)?;
        if let Some(d) = f.take(0x4000, 1) {
            self.content = d[0];
        }
        if f.flags & 0x2000 != 0 {
            let size = usize::from(u16_at(f.data, 0)?);
            let mut r = Changes::new(f.data.get(2..2 + size)?)?;
            f.data = &f.data[2 + size..];
            if let Some(d) = r.take(0x8000, 2) {
                for _ in 0..(d[0] & d[1]).count_ones() {
                    let pid = pids.next()?;
                    match prefix.packet_by_id(pid).map(|p| p.packet_type) {
                        Some(PACKET_SUBDOCUMENT) => self.text_pid = pid,
                        Some(PACKET_EQUATION_CACHE) => self.equation_pid = pid,
                        Some(PACKET_DESIRED_FONT) => self.equation_font = pid,
                        _ => self.image_pid = pid,
                    }
                }
            }
            if matches!(self.content, CONTENT_TEXT | CONTENT_LINKED_TEXT) {
                if let Some(d) = r.take(0x4000, 2) {
                    self.text_turns = d[1] >> 2 & 3;
                }
            } else if self.content == CONTENT_EQUATION {
                if let Some(d) = r.take(0x2000, 2) {
                    self.equation_size = u16_at(d, 0)?;
                }
                if let Some(d) = r.take(0x1000, 4) {
                    self.equation_color = d.try_into().ok();
                }
            } else {
                if let Some(d) = r.take(0x4000, 4) {
                    self.native_size = (u16_at(d, 0)?, u16_at(d, 2)?);
                }
                if let Some(d) = r.take(0x2000, 2) {
                    self.image_flags = self.image_flags & !d[0] | d[1] & d[0];
                }
                if let Some(d) = r.take(0x1000, 8) {
                    self.scale = (i32_at(d, 0)?, i32_at(d, 4)?);
                }
                if let Some(d) = r.take(0x0800, 8) {
                    self.shift = (i32_at(d, 0)?, i32_at(d, 4)?);
                }
                if let Some(d) = r.take(0x0400, 4) {
                    self.turn = i32_at(d, 0)?;
                }
                if let Some(d) = r.take(0x0200, 1) {
                    self.threshold = d[0];
                }
                if let Some(d) = r.take(0x0100, 4) {
                    self.brightness = i32_at(d, 0)?;
                }
                if let Some(d) = r.take(0x0080, 4) {
                    self.contrast = i32_at(d, 0)?;
                }
                self.image_rest = (r.flags & 0x007F, r.data.to_vec());
            }
        }
        if let Some(d) = f.take(0x1000, 2) {
            self.content_align = self.content_align & !d[0] | d[1] & d[0];
        }
        Some(())
    }

    fn apply_caption(&mut self, c: &[u8]) -> Option<()> {
        let mut f = Changes::new(c)?;
        f.take(0x8000, 2);
        if let Some(d) = f.take(0x4000, 3) {
            (self.caption_flags, self.caption_offset) = (d[0], i16_at(d, 1)?);
        }
        if let Some(d) = f.take(0x2000, 3) {
            self.caption_width = (d[0] & 3, u16_at(d, 1)?);
            self.caption_turns = d[0] >> 2 & 3;
        }
        Some(())
    }

    fn set_fill_style(&mut self, prefix: &WpdPrefix, pid: u16) {
        let fill = read_fill(prefix, pid);
        (self.fill_pid, self.fill_colors) = (pid, None);
        self.fill = fill.map(|f| f.0);
        self.fill_pattern = fill.and_then(|f| f.1);
    }

    /// Colors stored in the code replace those of the fill style.
    fn apply_fill(&mut self, d: &[u8]) -> Option<()> {
        let mut f = Changes::new(d)?;
        f.take(0x8000, 2);
        if f.flags & 0x4000 != 0 {
            let c = Changes::new(f.data.get(2..)?)?.take(0x8000, 8)?;
            self.fill_colors = Some([*c.first_chunk()?, *c[4..].first_chunk()?]);
            let bg = tint([c[4], c[5], c[6]], c[7]);
            let share = u32::from(c[3].min(100));
            let fg = std::array::from_fn(|i| {
                ((u32::from(c[i]) * share + u32::from(bg[i]) * (100 - share) + 50) / 100) as u8
            });
            self.fill_pattern = self.fill_pattern.map(|p| FillPattern { fg, bg, ..p });
            self.fill = Some(self.fill_pattern.map_or(fg, |p| p.average()));
        }
        Some(())
    }

    fn apply_border(&mut self, b: &[u8], pids: &mut dyn Iterator<Item = u16>, prefix: &WpdPrefix) -> Option<()> {
        let mut f = Changes::new(b)?;
        f.take(0x8000, 2);
        if f.flags & 0x4000 == 0 {
            return Some(());
        }
        self.apply_border_changes(f.data.get(2..)?, pids, prefix)
    }

    fn apply_border_changes(&mut self, b: &[u8], pids: &mut dyn Iterator<Item = u16>, prefix: &WpdPrefix) -> Option<()> {
        let mut f = Changes::new(b)?;
        let border = self.border.get_or_insert_with(Border::default);
        if let Some(d) = f.take(0x8000, 2) {
            for (i, edge) in border.edges.iter_mut().enumerate() {
                // The line style of an edge that is on is the next packet of the code.
                if d[0] & d[1] & 1 << i != 0 {
                    *edge = read_line_style(prefix, pids.next()?);
                } else if d[0] & 1 << i != 0 {
                    *edge = None;
                }
            }
        }
        if let Some(d) = f.take(0x4000, 2) {
            if d[0] & 2 != 0 {
                border.exact_spacing = d[1] & 2 != 0;
            }
        }
        let space = |d: &[u8]| std::array::from_fn(|i| u16::from_le_bytes([d[i * 2], d[i * 2 + 1]]));
        if let Some(d) = f.take(0x1000, 8) {
            border.inside = space(d);
        }
        if let Some(d) = f.take(0x0800, 8) {
            border.outside = space(d);
        }
        if let Some(d) = f.take(0x0400, 7) {
            border.shadow = (d[0], u16_at(d, 1)?, tint([d[3], d[4], d[5]], d[6]));
        }
        Some(())
    }

    /// What the box does to its picture.
    pub fn picture_change(&self) -> PictureChange {
        let has = |bit: u8| self.image_flags & bit != 0;
        PictureChange {
            scale: self.scale,
            shift: self.shift,
            turn: self.turn,
            flip: (has(0x80), has(0x40)),
            invert: has(4),
            monochrome: has(8).then_some(self.threshold),
            brightness: self.brightness,
            contrast: self.contrast,
            fill: self.image_flags & 3,
            background: has(0x10),
        }
    }

    pub fn kind(&self) -> GraphicsBoxKind {
        match (self.content, self.style) {
            (CONTENT_EQUATION, _) if self.general & 7 == 2 => GraphicsBoxKind::InlineEquation,
            (CONTENT_EQUATION, _) => GraphicsBoxKind::Equation,
            (CONTENT_TEXT | CONTENT_LINKED_TEXT, _) => GraphicsBoxKind::TextBox,
            (_, STYLE_USER) => GraphicsBoxKind::UserBox,
            (_, STYLE_BUTTON) => GraphicsBoxKind::ButtonBox,
            _ => GraphicsBoxKind::Image,
        }
    }

    pub fn anchor(&self) -> BoxAnchor {
        match self.general & 7 {
            0 => BoxAnchor::Page,
            1 => BoxAnchor::Paragraph,
            _ => BoxAnchor::Character,
        }
    }

    pub fn wrap_type(&self) -> BoxWrapType {
        match self.wrap & 0x0F {
            0 => BoxWrapType::SquareLargest,
            1 => BoxWrapType::SquareLeft,
            2 => BoxWrapType::SquareRight,
            3 | 4 => BoxWrapType::NeitherSide,
            6 if self.layer.0 == LAYER_IN_FRONT => BoxWrapType::NoWrapInFront,
            6 => BoxWrapType::NoWrapBehind,
            _ if self.wrap & 0x10 != 0 => BoxWrapType::ContourBoth,
            _ => BoxWrapType::SquareBoth,
        }
    }

}

/// A list of changed fields: flags from the highest bit down, then their data.
struct Changes<'a> {
    flags: u16,
    data: &'a [u8],
}

impl<'a> Changes<'a> {
    fn new(b: &'a [u8]) -> Option<Self> {
        Some(Self { flags: u16_at(b, 0)?, data: &b[2..] })
    }

    fn take(&mut self, bit: u16, len: usize) -> Option<&'a [u8]> {
        if self.flags & bit == 0 {
            return None;
        }
        let d = self.data.get(..len);
        self.data = self.data.get(len..).unwrap_or_default();
        d
    }
}

/// The packet that replaces the one of the style: `None` if it is unchanged, 0 if removed.
fn changed_packet(d: &[u8], pids: &mut dyn Iterator<Item = u16>) -> Option<u16> {
    if u16_at(d, 0)? & 0x8000 == 0 || d.get(2)? & 1 == 0 {
        return None;
    }
    Some(if d.get(3)? & 1 != 0 { pids.next().unwrap_or(0) } else { 0 })
}

impl LineSpec {
    /// Read a `0xDF 0x03` graphics line code.
    pub fn read(rv: &RawVariableFunction, prefix: &WpdPrefix) -> Option<Self> {
        if rv.group != 0xDF || rv.subgroup != 3 {
            return None;
        }
        let (nd, _) = rv.non_deletable_and_deletable()?;
        let b = nd.get(16..)?;
        let style = rv.prefix_ids().first().and_then(|&p| read_line_style(prefix, p));
        let style = style.unwrap_or_else(|| LineStyle::system(0));
        // The stored thickness counts only if it was set.
        let set = *b.first()? & 2 != 0;
        let own = style.thickness().clamp(0, 0xFFFF) as u16;
        // As does the stored color; otherwise the line has that of its style.
        let use_color = b.get(18).is_some_and(|f| f & 1 != 0);
        Some(Self {
            vertical: *b.first()? & 1 != 0,
            h_flags: *b.get(1)?,
            h_offset: i16_at(b, 2)?,
            column: *b.get(4)?,
            v_flags: *b.get(5)?,
            v_offset: i16_at(b, 6)?,
            thickness: if set { u16_at(b, 8)? } else { own },
            length: u16_at(b, 10)?,
            space: [u16_at(b, 12)?, u16_at(b, 14)?],
            rgb: match b.get(19..23) {
                Some(c) if use_color => tint([c[0], c[1], c[2]], c[3]),
                _ => style.color(),
            },
            style_color: !use_color,
            style_name: rv.prefix_ids().first().and_then(|&p| crate::line_styles::name_of(prefix, p)),
            style,
        })
    }

    pub fn horizontal() -> Self {
        Self {
            vertical: false,
            h_flags: 0x0D,
            h_offset: 1200,
            column: 1,
            v_flags: 2,
            v_offset: 1200,
            thickness: 16,
            length: 7800,
            space: [0; 2],
            rgb: [0; 3],
            style_color: true,
            style: LineStyle::system(0),
            style_name: Some("Single"),
        }
    }

    pub fn vertical() -> Self {
        Self { vertical: true, h_flags: 1, v_flags: 0x0D, length: 10_800, ..Self::horizontal() }
    }

    /// A line at a set position, or between the margins where none is given.
    pub fn new(
        vertical: bool,
        (x, y): (Option<i16>, Option<i16>),
        length: Option<u16>,
        thickness: Option<u16>,
        rgb: [u8; 3],
    ) -> Self {
        let mut l = if vertical { Self::vertical() } else { Self::horizontal() };
        if let Some(x) = x {
            (l.h_flags, l.h_offset) = (0, x);
        } else if !vertical && length.is_some() {
            l.h_flags = 1;
        }
        if let Some(y) = y {
            (l.v_flags, l.v_offset) = (0, y);
        } else if vertical && length.is_some() {
            l.v_flags = 1;
        }
        (l.length, l.thickness) = (length.unwrap_or(l.length), thickness.unwrap_or(l.thickness));
        (l.rgb, l.style_color) = (rgb, rgb == [0; 3]);
        l
    }

    /// Use a style of WP's list, with its thickness and color.
    pub fn set_style(&mut self, name: &str) -> bool {
        let Some((name, style)) = crate::line_styles::by_name(name).and_then(|n| Some((n, crate::line_styles::look(n)?))) else {
            return false;
        };
        self.thickness = style.thickness().clamp(0, 0xFFFF) as u16;
        self.rgb = style.color();
        (self.style, self.style_name, self.style_color) = (style, Some(name), true);
        true
    }

    /// Use a style that is not in WP's list.
    pub fn set_own_style(&mut self, style: LineStyle) {
        self.thickness = style.thickness().clamp(0, 0xFFFF) as u16;
        self.rgb = style.color();
        (self.style, self.style_name, self.style_color) = (style, None, true);
    }

    /// Build the code and add the packets it needs.
    pub fn write(&self, prefix: &mut WpdPrefix) -> RawVariableFunction {
        let is_named = |name: &&str| crate::line_styles::look(name).is_some_and(|s| s == self.style);
        let named = self.style_name.filter(is_named).and_then(|name| crate::line_styles::packet(prefix, name));
        let style = named.unwrap_or_else(|| ensure_line_style(prefix, &self.style));
        let companion = ensure_packet(prefix, PACKET_LINE_COMPANION, 0, vec![0, 0]);
        let changed = i32::from(self.thickness) != self.style.thickness();
        let mut nd = vec![0; 14];
        nd.extend([0x10, 0, u8::from(self.vertical) | u8::from(changed) << 1, self.h_flags]);
        nd.extend(self.h_offset.to_le_bytes());
        nd.extend([self.column, self.v_flags]);
        nd.extend(self.v_offset.to_le_bytes());
        // A thickness that is not in use is that of a new line in files of live WP 8.1.
        for v in [if changed { self.thickness } else { 16 }, self.length, self.space[0], self.space[1]] {
            nd.extend(v.to_le_bytes());
        }
        nd.extend([5, 0, u8::from(!self.style_color)]);
        nd.extend(self.rgb);
        nd.extend([100, 0, 0]);
        code(3, &[style, companion], &nd)
    }
}

fn code(subgroup: u8, pids: &[u16], nd: &[u8]) -> RawVariableFunction {
    let mut body = vec![0x80, pids.len() as u8];
    pids.iter().for_each(|p| body.extend(p.to_le_bytes()));
    body.extend((nd.len() as u16).to_le_bytes());
    body.extend_from_slice(nd);
    RawVariableFunction::new(0xDF, subgroup, body)
}

fn sized(out: &mut Vec<u8>, field: &[u8]) {
    out.extend((field.len() as u16).to_le_bytes());
    out.extend_from_slice(field);
}

/// Name field of a style packet: WP's own number, or the length of a name and the name. WP takes
/// styles with the same name field for one style.
pub(crate) fn name_field(id: Option<i16>, name: &str) -> Vec<u8> {
    match id {
        Some(id) => [vec![0, 0], id.to_le_bytes().to_vec()].concat(),
        None => {
            let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            [vec![0, 0], (name.len() as u16).to_le_bytes().to_vec(), name].concat()
        }
    }
}

pub(crate) fn style_packet(kids: &[u16], fields: &[Vec<u8>]) -> Vec<u8> {
    let mut body = Vec::new();
    fields.iter().for_each(|f| sized(&mut body, f));
    let mut out = (kids.len() as u16).to_le_bytes().to_vec();
    kids.iter().for_each(|k| out.extend(k.to_le_bytes()));
    sized(&mut out, &body);
    out
}

/// Find a packet with the same data, or add it.
pub(crate) fn ensure_packet(prefix: &mut WpdPrefix, ty: u8, flags: u8, data: Vec<u8>) -> u16 {
    match prefix.packets.iter().find(|p| p.packet_type == ty && p.data == data) {
        Some(p) => p.id,
        None => prefix.append_packet(flags, ty, 1, data),
    }
}

fn ensure_line_style(prefix: &mut WpdPrefix, style: &LineStyle) -> u16 {
    let name = match style.lines.first() {
        Some(_) if style.system_id().is_none() => format!("Line {:08X}", look_number(&format!("{style:?}"))),
        _ => "Line".into(),
    };
    line_style_packet(prefix, style, &name)
}

/// The packet of a line style, added if it is not there. WP's own styles are stored by their
/// number and not by `name`.
pub(crate) fn line_style_packet(prefix: &mut WpdPrefix, style: &LineStyle, name: &str) -> u16 {
    let data = line_style_data(style, name_field(style.system_id(), name));
    ensure_packet(prefix, PACKET_LINE_STYLE, 0x09, data)
}

pub(crate) fn line_style_data(style: &LineStyle, name: Vec<u8>) -> Vec<u8> {
    let mut body = vec![0];
    body.extend((style.thickness().clamp(0, 0xFFFF) as u16).to_le_bytes());
    body.push(style.lines.len() as u8);
    for l in &style.lines {
        let mut r = vec![0];
        r.extend(l.width.to_le_bytes());
        r.extend(l.gap.to_le_bytes());
        r.extend(l.rgb);
        r.extend([100, 0, l.dash]);
        sized(&mut body, &r);
    }
    style_packet(&[], &[name, body])
}

/// A number for a name: WP takes two styles of one name for the same style.
fn look_number(look: &str) -> u32 {
    look.bytes().fold(0x811C_9DC5, |n, b| (n ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

pub(crate) fn ensure_border(prefix: &mut WpdPrefix, border: &Border) -> u16 {
    let id = [0, -1, -2, -3, -4, -5, -6, -7, -8, -10, -13, -14]
        .into_iter()
        .find(|&id| *border == Border::system(id));
    let name = format!("Border {:08X}", look_number(&format!("{border:?}")));
    let data = border_data(prefix, border, name_field(id, &name));
    ensure_packet(prefix, PACKET_BORDER, 0x09, data)
}

pub(crate) fn border_data(prefix: &mut WpdPrefix, border: &Border, name: Vec<u8>) -> Vec<u8> {
    let mut kids = Vec::new();
    let mut mask = 0u8;
    for (i, edge) in border.edges.iter().enumerate() {
        if let Some(style) = edge {
            mask |= 1 << i;
            kids.push(ensure_line_style(prefix, style));
        }
    }
    let mut body = vec![mask, u8::from(border.exact_spacing) << 1];
    body.extend(border.radius.to_le_bytes());
    for v in border.inside.into_iter().chain(border.outside) {
        body.extend(v.to_le_bytes());
    }
    body.extend([0, 0, 0, 100, border.shadow.0]);
    body.extend(if border.shadow.0 == 0 { 0x78 } else { border.shadow.1 }.to_le_bytes());
    body.extend(border.shadow.2);
    body.push(100);
    style_packet(&kids, &[name, body])
}

fn ensure_named_fill(prefix: &mut WpdPrefix, rgb: [u8; 3], name: &str) -> u16 {
    let mut body = vec![0];
    body.extend(rgb);
    body.extend([100, 0xFF, 0xFF, 0xFF, 100, 0, 2, 0, 0, 0]);
    let data = style_packet(&[], &[name_field(None, name), body]);
    ensure_packet(prefix, PACKET_FILL, 0x09, data)
}

fn ensure_fill(prefix: &mut WpdPrefix, rgb: [u8; 3]) -> u16 {
    let id = (rgb == [0xC0; 3]).then_some(-10);
    let mut body = vec![0];
    body.extend(rgb);
    body.extend([100, 0xFF, 0xFF, 0xFF, 100, 0, 2, 0, 0, 0]);
    let name = format!("Fill {:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
    let data = style_packet(&[], &[name_field(id, &name), body]);
    ensure_packet(prefix, PACKET_FILL, 0x09, data)
}

fn open_style_on(pid: u16, hash: u16, number: u8) -> Token {
    let ([p0, p1], [h0, h1]) = (pid.to_le_bytes(), hash.to_le_bytes());
    Token::RawVariable(RawVariableFunction::new(
        0xDD,
        0x0A,
        vec![0x83, 1, p0, p1, 3, 0, h0, h1, number],
    ))
}

/// End of the codes of an open style, or of the whole style.
fn open_style_off(whole: bool) -> Token {
    let body = if whole { vec![3, 0, 0, 4] } else { vec![3, 0, 0, 0] };
    Token::RawVariable(RawVariableFunction::new(0xDD, 0x0B, body))
}

const TEXT_STYLE_HASH: u16 = 0x19AF;

/// Hash and word of WP's caption number style for a counter.
fn number_style(counter: u8) -> (u16, &'static str, &'static str) {
    match counter {
        0x81 => (0xFEB1, "Figure ", ""),
        0x82 => (0x50FC, "Table ", ""),
        0x85 => (0x906E, "(", ")"),
        _ => (0x2401, "", ""),
    }
}

fn number_tokens(counter: u8, number: u32) -> Vec<Token> {
    let (_, before, after) = number_style(counter);
    let show = |subgroup, body: Vec<u8>| {
        Token::RawVariable(RawVariableFunction::new(0xDA, subgroup, body))
    };
    let mut out = vec![Token::AttrOn(crate::codes::Attribute::Bold)];
    out.extend(before.chars().map(Token::Char));
    out.push(show(2, vec![3, 1, 0, 0]));
    out.extend(number.to_string().chars().map(Token::Char));
    out.push(show(3, vec![3, 0, 0]));
    out.extend(after.chars().map(Token::Char));
    out.push(Token::AttrOff(crate::codes::Attribute::Bold));
    out
}

/// Find or add one of WP's own open styles.
fn ensure_system_style(prefix: &mut WpdPrefix, number: u32, flags: u8, hash: u16, codes: [Vec<Token>; 2]) -> u16 {
    let found = prefix.packets.iter().find(|p| {
        p.packet_type == PACKET_STYLE_DATA
            && p.data.get(26) == Some(&(StyleKind::Open as u8))
            && u16_at(&p.data, 30) == Some(0x24)
            && i32_at(&p.data, 32) == Some(number as i32)
    });
    if let Some(p) = found {
        return p.id;
    }
    let [on1, on2] = codes.map(|t| crate::wpd::encode_document_area(&t));
    let mut data = vec![1, 0, 0, 0, 4, 0];
    for v in [40, on1.len() as u32, on2.len() as u32, 0, 0] {
        data.extend(v.to_le_bytes());
    }
    data.extend([StyleKind::Open as u8, flags]);
    data.extend(hash.to_le_bytes());
    data.extend([0x24, 0]);
    data.extend(number.to_le_bytes());
    data.extend(number.to_le_bytes());
    data.extend(on1);
    data.extend(on2);
    prefix.append_packet(0x0B, PACKET_STYLE_DATA, 1, data)
}

/// The style that opens box text (`0xA2`) or a caption (`0xA3`): it calls the document's
/// initial style, so that fonts set for the whole document apply in boxes too.
fn ensure_text_style(prefix: &mut WpdPrefix, number: u32) -> u16 {
    let initial = prefix
        .packets
        .iter()
        .find(|p| p.parse_style_data().is_some_and(|d| d.system_id == Some(0xA1)))
        .map(|p| (p.id, u16_at(&p.data, 28).unwrap_or(2)));
    let codes = match initial {
        Some((pid, hash)) => vec![open_style_on(pid, hash, 0x21), open_style_off(true)],
        None => Vec::new(),
    };
    ensure_system_style(prefix, number, 0x33, TEXT_STYLE_HASH, [codes, Vec::new()])
}

fn ensure_number_style(prefix: &mut WpdPrefix, counter: u8) -> u16 {
    let number = 0x92 + u32::from(counter.clamp(0x81, 0x85) - 0x81);
    let mut codes = number_tokens(counter, 1);
    let rest = codes.split_off(1);
    ensure_system_style(prefix, number, 0x13, number_style(counter).0, [codes, rest])
}

/// WP's counter for the captions of a kind of box, `0x81` figure to `0x85` equation.
pub(crate) fn counter_packet(prefix: &mut WpdPrefix, counter: u8) -> u16 {
    let found = prefix
        .packets
        .iter()
        .find(|p| p.packet_type == PACKET_COUNTERS_DATA && p.data.first() == Some(&counter));
    if let Some(p) = found {
        return p.id;
    }
    let mut data = vec![0; 198];
    (data[0], data[32]) = (counter, 1);
    for level in 0..5 {
        for (i, u) in format!("Level {}", level + 1).encode_utf16().enumerate() {
            let at = 42 + level * 32 + i * 2;
            if let Some(d) = data.get_mut(at..at + 2) {
                d.copy_from_slice(&u.to_le_bytes());
            }
        }
    }
    prefix.append_packet(0x08, PACKET_COUNTERS_DATA, 1, data)
}

/// How a style shows a picture that is not changed.
const PICTURE: [u8; 56] = [
    0, 0, 0, 0, 0, 0x10, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x7F, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF,
];

/// The packet of a box style that WP 8 stores by name, as WP writes it.
fn named_box_style(prefix: &mut WpdPrefix, s: &BoxSpec, name: Vec<u8>) -> u16 {
    let text = s.content == CONTENT_TEXT;
    let numbered = s.counter != 0x80;
    let mut kids = vec![counter_packet(prefix, s.counter)];
    kids.push(if s.style == STYLE_DRAW_OBJECT { 0 } else { ensure_text_style(prefix, 0xA3) });
    kids.push(if numbered { ensure_number_style(prefix, s.counter) } else { 0 });
    let plain = Border { outside: [200; 4], ..Border::default() };
    kids.push(if s.border.is_some() { ensure_border(prefix, &plain) } else { 0 });
    kids.push(s.fill.map_or(0, |f| ensure_named_fill(prefix, f, "Sticky Note")));
    let mut position = vec![0, s.general, s.h_flags, 0, 0, 1, 2, s.v_flags, 0, 0];
    for (kind, size) in [s.width, s.height] {
        position.push(kind);
        position.extend(size.to_le_bytes());
    }
    let mut content = vec![0, s.content, s.content_align];
    if text {
        sized(&mut content, &[0, 0]);
    } else {
        sized(&mut content, &PICTURE);
    }
    let mut caption = vec![6, s.caption_flags, s.caption_width.0];
    caption.extend(s.caption_width.1.to_le_bytes());
    caption.extend([0, 0]);
    let border = match &s.border {
        Some(b) => {
            let mut d = vec![1, 0x0C, 0, 0, 0x48, 2, 2];
            b.outside.iter().for_each(|v| d.extend(v.to_le_bytes()));
            d
        }
        None => vec![1, 2, 0, 0, 0],
    };
    let fields =
        [name, vec![1], position, content, caption, border, vec![1, 2, 0, 0, 0], vec![0, s.wrap], vec![0, 0]];
    let data = style_packet(&kids, &fields);
    prefix.append_packet(0x09, PACKET_BOX_STYLE, 1, data)
}

/// Find or add the packet of one of WP's own box styles.
pub(crate) fn ensure_box_style(prefix: &mut WpdPrefix, style: i16) -> u16 {
    let name = match box_style_name(style) {
        Some(name) if style > 0 => name_field(None, name),
        _ => vec![0, 1, style.to_le_bytes()[0], style.to_le_bytes()[1]],
    };
    let found = prefix.packets.iter().find(|p| {
        p.packet_type == PACKET_BOX_STYLE
            && style_sections(p).and_then(|(_, mut f)| f.next()).is_some_and(|n| n.len() == name.len() && n[2..] == name[2..])
    });
    if let Some(p) = found {
        return p.id;
    }
    let s = BoxSpec::system(style);
    if style > 0 {
        return named_box_style(prefix, &s, name);
    }
    let mut kids = Vec::new();
    if s.counter != 0 {
        kids.push(counter_packet(prefix, s.counter));
    }
    if s.content == CONTENT_TEXT {
        kids.push(ensure_text_style(prefix, 0xA2));
    }
    kids.push(ensure_text_style(prefix, 0xA3));
    if s.counter != 0 {
        kids.push(ensure_number_style(prefix, s.counter));
    }
    if let Some(b) = &s.border {
        kids.push(ensure_border(prefix, b));
    }
    if let Some(f) = s.fill {
        kids.push(ensure_fill(prefix, f));
    }
    let word = |v: u16| v.to_le_bytes();
    let mut position = vec![0, s.general, s.h_flags, 0, 0, 1, 2, s.v_flags, 0, 0];
    for (kind, size) in [s.width, s.height] {
        position.push(kind);
        position.extend(word(size));
    }
    let mut watermark = PICTURE;
    watermark[29] = 0xC0;
    let rendering: &[u8] = match style {
        STYLE_TEXT => &[2, 0],
        STYLE_EQUATION | STYLE_INLINE_EQUATION => &[0, 0, 0, 0, 0, 0, 0, 100, 0, 0, 0, 0],
        STYLE_WATERMARK => &watermark,
        _ => &[],
    };
    let mut content = vec![0, s.content, s.content_align];
    sized(&mut content, rendering);
    let mut caption = vec![if s.counter != 0 { 6 } else { 2 }, s.caption_flags, s.caption_width.0];
    caption.extend(word(s.caption_width.1));
    caption.extend([0, 0]);
    let border = vec![u8::from(s.border.is_some()), 2, 0, 0, 0];
    let fill = vec![u8::from(s.fill.is_some()), 2, 0, 0, 0];
    let fields = [
        name,
        vec![u8::from(s.counter != 0)],
        position,
        content,
        caption,
        border,
        fill,
        vec![0, s.wrap],
        vec![0, 0],
    ];
    let data = style_packet(&kids, &fields);
    prefix.append_packet(0x09, PACKET_BOX_STYLE, 1, data)
}

/// Text packet of a box or caption, opened the way WP opens it. It replaces packet `reuse`.
fn add_text(prefix: &mut WpdPrefix, tokens: &[Token], number: Option<(u8, u32)>, caption: bool, reuse: u16) -> u16 {
    let system = if caption { 0xA3u8 } else { 0xA2 };
    let style = ensure_text_style(prefix, u32::from(system));
    let mut out = vec![open_style_on(style, TEXT_STYLE_HASH, system - 0x80), open_style_off(true)];
    if let Some((counter, number)) = number {
        let pid = ensure_number_style(prefix, counter);
        let sys = 0x12 + (counter.clamp(0x81, 0x85) - 0x81);
        out.push(open_style_on(pid, number_style(counter).0, sys));
        out.extend(number_tokens(counter, number));
        out.push(open_style_off(false));
    }
    out.extend_from_slice(tokens);
    store_text(prefix, &out, reuse)
}

fn store_text(prefix: &mut WpdPrefix, tokens: &[Token], reuse: u16) -> u16 {
    if let Some(p) = prefix.packets.iter_mut().find(|p| p.id == reuse && reuse != 0) {
        (p.packet_type, p.flags) = (PACKET_SUBDOCUMENT, 0x02);
        prefix.update_subdocument_packet(reuse, tokens);
        return reuse;
    }
    prefix.add_subdocument_packet(tokens)
}

impl BoxSpec {
    /// What differs in the content from the box style `base`: only flags if nothing does.
    fn content_section(&self, base: &Self, pids: &mut Vec<u16>) -> Vec<u8> {
        let with = |flags: u16, data: Vec<u8>| [flags.to_le_bytes().to_vec(), data].concat();
        let mut rendering = None;
        if self.content == CONTENT_TEXT && self.text_pid != 0 {
            pids.push(self.text_pid);
            rendering = Some(match self.text_turns {
                0 => with(0x8000, vec![1, 1]),
                n => with(0xC000, vec![1, 1, 0x0C, n << 2]),
            });
        } else if self.content == CONTENT_EQUATION && self.text_pid != 0 {
            pids.push(self.text_pid);
            pids.extend([self.equation_font, self.equation_pid].into_iter().filter(|pid| *pid != 0));
            let used = 1 | u8::from(self.equation_pid != 0) << 1 | u8::from(self.equation_font != 0) << 2;
            let (mut flags, mut d) = (0x8000, vec![3 | used, used]);
            if self.equation_size != 0 {
                flags |= 0x2000;
                d.extend(self.equation_size.to_le_bytes());
            }
            if let Some(color) = self.equation_color {
                flags |= 0x1000;
                d.extend(color);
            }
            rendering = Some(with(flags, d));
        } else if self.image_pid != 0 {
            pids.push(self.image_pid);
            let mut f = 0xC000;
            let mut d = vec![1, 1];
            d.extend(self.native_size.0.to_le_bytes());
            d.extend(self.native_size.1.to_le_bytes());
            if self.image_flags != 0x10 {
                f |= 0x2000;
                d.extend([0xFF, self.image_flags]);
            }
            for (bit, pair, plain) in [(0x1000, self.scale, 0x10000), (0x0800, self.shift, 0)] {
                if pair != (plain, plain) {
                    f |= bit;
                    d.extend(pair.0.to_le_bytes());
                    d.extend(pair.1.to_le_bytes());
                }
            }
            if self.turn != 0 {
                f |= 0x0400;
                d.extend(self.turn.to_le_bytes());
            }
            if self.threshold != DEFAULT_THRESHOLD {
                f |= 0x0200;
                d.push(self.threshold);
            }
            for (bit, v) in [(0x0100, self.brightness), (0x0080, self.contrast)] {
                if v != 0 {
                    f |= bit;
                    d.extend(v.to_le_bytes());
                }
            }
            f |= self.image_rest.0;
            d.extend(&self.image_rest.1);
            rendering = Some(with(f, d));
        }
        let mut content = 0u16;
        let mut d = Vec::new();
        if rendering.is_some() || self.content != base.content {
            content |= 0x4000;
            d.push(self.content);
        }
        if let Some(r) = rendering {
            content |= 0x2000;
            sized(&mut d, &r);
        }
        if self.content_align != base.content_align {
            content |= 0x1000;
            d.extend([0x1F, self.content_align]);
        }
        with(content, d)
    }

    /// Make the picture of the shape in the box, which is stored beside its description.
    fn store_shape(&mut self, prefix: &mut WpdPrefix) {
        if let Some(shape) = &self.shape {
            let data = ensure_packet(prefix, PACKET_GRAPHICS_DATA, 0, shape.to_wpg());
            self.image_pid = picture_packet(prefix, data, "DrawObject");
        }
    }

    /// The section of the fill: whether there is a style, and the colors in place of its own.
    fn fill_section(&self, one: u8) -> Vec<u8> {
        let mut d = vec![0, if self.fill_colors.is_some() { 0xC0 } else { 0x80 }, 1, one];
        if let Some(colors) = self.fill_colors {
            d.extend([0x0A, 0, 0, 0x80]);
            d.extend(colors.into_iter().flatten());
        }
        d
    }

    /// Build the code, writing what differs from the box style, and add the packets it needs.
    pub fn write(&self, prefix: &mut WpdPrefix) -> RawVariableFunction {
        if self.shape.is_some() && self.image_pid == 0 {
            let mut with_picture = self.clone();
            with_picture.store_shape(prefix);
            return with_picture.write(prefix);
        }
        // What the style of the document says, which may be changed.
        let style = if self.style_pid != 0 { self.style_pid } else { ensure_box_style(prefix, self.style) };
        let base = Self::from_style(prefix, style).unwrap_or_else(|| Self::system(self.style));
        let mut pids = vec![style];
        let mut flags = 0u16;
        let mut fields = Vec::new();
        let mut add = |bit: u16, data: Vec<u8>| {
            flags |= bit;
            sized(&mut fields, &data);
        };
        let with = |flags: u16, data: Vec<u8>| [flags.to_le_bytes().to_vec(), data].concat();

        let mut pos = 0x3000u16;
        let mut d = Vec::new();
        if self.general != base.general {
            pos |= 0x4000;
            d.extend([0xFF, self.general]);
        }
        d.push(self.h_flags);
        d.extend(self.h_offset.to_le_bytes());
        d.extend(self.columns);
        d.push(self.v_flags);
        d.extend(self.v_offset.to_le_bytes());
        for (bit, now, old) in [(0x0800, self.width, base.width), (0x0400, self.height, base.height)] {
            if now != old {
                pos |= bit;
                d.push(now.0);
                d.extend(now.1.to_le_bytes());
            }
        }
        if self.layer.0 != 0 {
            pos |= 0x0200;
            d.push(self.layer.0);
            d.extend(self.layer.1.to_le_bytes());
        }
        add(0x4000, with(pos, d));

        let content = self.content_section(&base, &mut pids);
        if content.len() > 2 {
            add(0x2000, content);
        }

        if self.caption_pid != 0 {
            pids.push(self.caption_pid);
            let mut f = 0x8000;
            let mut d = vec![1, 1];
            if (self.caption_flags, self.caption_offset) != (base.caption_flags, base.caption_offset) {
                f |= 0x4000;
                d.push(self.caption_flags);
                d.extend(self.caption_offset.to_le_bytes());
            }
            if (self.caption_width, self.caption_turns) != (base.caption_width, base.caption_turns) {
                f |= 0x2000;
                d.push(self.caption_width.0 | self.caption_turns << 2);
                d.extend(self.caption_width.1.to_le_bytes());
            }
            add(0x1000, with(f, d));
        }
        if self.border_pid != 0 && self.border_pid != base.border_pid {
            pids.push(self.border_pid);
            add(0x0800, with(0x8000, vec![1, 1]));
        } else if self.border != base.border {
            let one = self.border.as_ref().map(|b| pids.push(ensure_border(prefix, b))).is_some();
            add(0x0800, with(0x8000, vec![1, u8::from(one)]));
        }
        if self.fill_pid != 0 && (self.fill_pid, self.fill_colors) != (base.fill_pid, base.fill_colors) {
            pids.push(self.fill_pid);
            add(0x0400, self.fill_section(1));
        } else if self.fill != base.fill {
            let one = self.fill.map(|f| pids.push(ensure_fill(prefix, f))).is_some();
            add(0x0400, with(0x8000, vec![1, u8::from(one)]));
        }
        if self.wrap != base.wrap {
            add(0x0200, with(0x4000, vec![0xFF, self.wrap]));
        }
        if let Some(shape) = &self.shape {
            add(0x0020, shape.description());
        }
        let mut nd = vec![0; 14];
        let block = fields.len() as u16 + 2;
        nd.extend((block + 4).to_le_bytes());
        nd.extend(block.to_le_bytes());
        nd.extend(flags.to_le_bytes());
        nd.extend(fields);
        nd.extend([0, 0]);
        code([2, 1, 0][usize::from((self.general & 7).min(2))], &pids, &nd)
    }

    /// Anchor the box to the page (0), its paragraph (1) or the text line (2). As in WP's Box
    /// Position dialog the place stays between page and paragraph; a box in the text line starts
    /// with its top at that of the line.
    pub fn set_anchor(&mut self, kind: u8) {
        let old = self.general & 7;
        if old == kind {
            return;
        }
        self.general = self.general & !7 | kind;
        if kind == 2 || old == 2 {
            (self.h_offset, self.v_offset) = (0, 0);
            (self.h_flags, self.v_flags) = (1, 1);
        } else if kind == 1 {
            // Counted from the top of the paragraph, and not across columns.
            self.v_flags = 1;
            if self.h_flags & 3 == 2 {
                self.h_flags = self.h_flags & !3 | 1;
            }
        }
    }

    /// Let text run through the box, which lies before the text or behind it.
    pub fn set_before_text(&mut self, before: bool) {
        self.wrap = self.wrap & 0x10 | 6;
        self.layer.0 = if before { LAYER_IN_FRONT } else { LAYER_BEHIND };
    }

    /// Give all sides of the box the line `edge`, keeping its spacing.
    pub fn set_border(&mut self, edge: BorderEdgeStyle) {
        let line = line_style_of(edge);
        self.border_pid = 0;
        let border = self.border.get_or_insert_with(Border::default);
        border.edges = std::array::from_fn(|_| line.clone());
    }

    /// Translate the box description used by the dialogs, the JSON commands and macros.
    pub fn from_def(def: &GraphicsBoxDef) -> Self {
        let style = match def.kind {
            GraphicsBoxKind::TextBox => STYLE_TEXT,
            GraphicsBoxKind::Equation => STYLE_EQUATION,
            GraphicsBoxKind::InlineEquation => STYLE_INLINE_EQUATION,
            GraphicsBoxKind::UserBox => STYLE_USER,
            GraphicsBoxKind::ButtonBox => STYLE_BUTTON,
            GraphicsBoxKind::Image | GraphicsBoxKind::VectorDrawing | GraphicsBoxKind::Chart => STYLE_FIGURE,
        };
        let mut s = Self::system(style);
        let word = |v: i32| v.clamp(0, 0xFFFF) as u16;
        let offset = |v: i32| v.clamp(-32_768, 32_767) as i16;
        s.general = match def.anchor {
            BoxAnchor::Page => 0,
            BoxAnchor::Paragraph => 1,
            BoxAnchor::Character => 2,
        };
        if def.kind != GraphicsBoxKind::InlineEquation {
            s.h_flags = match def.horiz_align {
                BoxHorizAlign::Left => 1,
                BoxHorizAlign::Right => 5,
                BoxHorizAlign::Center => 9,
                BoxHorizAlign::Full => 0x0D,
                BoxHorizAlign::OffsetFromLeft => 0,
            };
            s.v_flags = match (def.anchor, def.vert_align) {
                (BoxAnchor::Page, BoxVertAlign::OffsetFromTop) => 0,
                (BoxAnchor::Paragraph, _) | (_, BoxVertAlign::Top | BoxVertAlign::OffsetFromTop) => 1,
                (_, BoxVertAlign::Bottom) => 5,
                (_, BoxVertAlign::Center) => 9,
                (_, BoxVertAlign::Baseline) => 0x0D,
            };
        }
        (s.h_offset, s.v_offset) = (offset(def.x_offset_wpu), offset(def.y_offset_wpu));
        if def.kind != GraphicsBoxKind::InlineEquation {
            for (size, v) in [(&mut s.width, def.width_wpu), (&mut s.height, def.height_wpu)] {
                *size = if v > 0 { (0, word(v)) } else { (1, size.1) };
            }
        }
        s.wrap = match def.wrap {
            BoxWrapType::SquareLargest => 0,
            BoxWrapType::SquareLeft => 1,
            BoxWrapType::SquareRight => 2,
            BoxWrapType::NeitherSide => 3,
            BoxWrapType::SquareBoth => 5,
            BoxWrapType::NoWrapBehind | BoxWrapType::NoWrapInFront => 6,
            BoxWrapType::ContourBoth => 0x15,
        };
        let line = line_style_of(def.border);
        s.border = (line.is_some() || def.inside_pad_wpu > 0 || def.outside_space_wpu > 0).then(|| Border {
            edges: std::array::from_fn(|_| line.clone()),
            inside: [word(def.inside_pad_wpu); 4],
            outside: [word(def.outside_space_wpu); 4],
            exact_spacing: true,
            ..Border::default()
        });
        s.fill_pattern = None;
        s.fill = def.fill_rgb.map(|c| if def.fill_shading_pct > 0 { tint(c, def.fill_shading_pct) } else { c });
        // Side, position to the border, centered.
        s.caption_flags = match def.caption_pos {
            CaptionPosition::TopOutside => 0x22,
            CaptionPosition::BottomInside => 0x27,
            CaptionPosition::TopInside => 0x26,
            CaptionPosition::None | CaptionPosition::BottomOutside => 0x23,
        };
        s
    }
}

fn line_style_of(edge: BorderEdgeStyle) -> Option<LineStyle> {
    let id = match edge.style {
        BorderLineStyle::None => return None,
        BorderLineStyle::Single => 0,
        BorderLineStyle::Double => -1,
        BorderLineStyle::Dashed => -2,
        BorderLineStyle::Dotted => -3,
        BorderLineStyle::Thick => -4,
        BorderLineStyle::ThickThin => -6,
        BorderLineStyle::ThinThick => -7,
    };
    let mut s = LineStyle::system(id);
    // 12 is what the dialogs offer as the normal thickness.
    let factor = u32::from(if edge.thickness_wpu == 12 { 16 } else { edge.thickness_wpu.max(1) });
    for l in &mut s.lines {
        l.width = (u32::from(l.width) * factor / 16).min(0xFFFF) as u16;
        l.rgb = edge.rgb;
    }
    Some(s)
}

/// What a new box contains.
pub(crate) enum NewContent<'a> {
    Image(&'a [u8]),
    Text(&'a [Token]),
    Equation(&'a str),
}

/// Build a box as WP 8.1 stores it. The packets in `reuse` (content, caption) are replaced instead
/// of adding new ones. Returns `None` for a picture that cannot be decoded.
pub(crate) fn new_box(
    prefix: &mut WpdPrefix,
    def: &GraphicsBoxDef,
    content: NewContent,
    caption: &[Token],
    reuse: (u16, u16),
) -> Option<(RawVariableFunction, u16)> {
    let mut s = BoxSpec::from_def(def);
    if matches!(content, NewContent::Image(_)) && def.width_wpu > 0 && def.height_wpu > 0 {
        // Both sizes were asked for: fill the box.
        s.content_align |= 0x10;
    }
    write_box(prefix, s, Some(content), caption, reuse)
}

/// Like [`new_box`], for a box that is described by WP's own settings.
pub(crate) fn write_box(
    prefix: &mut WpdPrefix,
    mut s: BoxSpec,
    content: Option<NewContent>,
    caption: &[Token],
    reuse: (u16, u16),
) -> Option<(RawVariableFunction, u16)> {
    let content_pid = match content {
        None => 0,
        Some(NewContent::Image(bytes)) => {
            store_picture(prefix, &mut s, bytes, reuse.0)?
        }
        Some(NewContent::Text(tokens)) => {
            s.content = CONTENT_TEXT;
            s.text_pid = add_text(prefix, tokens, None, false, reuse.0);
            s.text_pid
        }
        Some(NewContent::Equation(source)) => {
            store_equation(prefix, &mut s, source, reuse.0)
        }
    };
    if !caption.is_empty() {
        s.caption_pid = caption_packet(prefix, s.counter, caption, reuse.1);
    }
    Some((s.write(prefix), content_pid))
}

/// Convert a picture to WPG 2 and make it the content of the box, in place of packet `reuse`.
fn store_picture(prefix: &mut WpdPrefix, s: &mut BoxSpec, bytes: &[u8], reuse: u16) -> Option<u16> {
    let wpg = crate::wpg2::to_native(bytes)?;
    let size = crate::graphics::decode_wpg2(&wpg).ok()?;
    let word = |v: i32| v.clamp(1, 0xFFFF) as u16;
    s.content = CONTENT_IMAGE;
    s.native_size = (word(size.width_wpu), word(size.height_wpu));
    let data = match prefix.packets.iter_mut().find(|p| p.id == reuse && p.packet_type == PACKET_GRAPHICS_DATA) {
        Some(p) => {
            p.data = wpg;
            p.id
        }
        None => ensure_packet(prefix, PACKET_GRAPHICS_DATA, 0, wpg),
    };
    s.image_pid = picture_packet(prefix, data, "image.wpg");
    Some(s.image_pid)
}

/// Packet `64` of an equation that WP has not set yet.
const NO_FORMULA: [u8; 10] = [1, 0, 10, 0, 0, 0, 0, 0, 0, 0];

/// Make an equation the content of the box, in place of packet `reuse`.
fn store_equation(prefix: &mut WpdPrefix, s: &mut BoxSpec, source: &str, reuse: u16) -> u16 {
    s.content = CONTENT_EQUATION;
    let tokens: Vec<Token> =
        source.chars().map(|c| if c == '\n' { Token::HardReturn } else { Token::Char(c) }).collect();
    s.text_pid = store_text(prefix, &tokens, reuse);
    // WP lays the equation out in here. Equations without a packet of their own would all show
    // the last one.
    s.equation_pid = prefix.append_packet(0x04, PACKET_EQUATION_CACHE, 1, NO_FORMULA.to_vec());
    s.text_pid
}

/// The packet that names the picture `data`.
fn picture_packet(prefix: &mut WpdPrefix, data: u16, file: &str) -> u16 {
    let mut name = vec![1, 0];
    name.extend(data.to_le_bytes());
    name.extend([1, 0]);
    name.extend(file.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    ensure_packet(prefix, PACKET_GRAPHICS_BOX_STYLE, 0x01, name)
}

/// A new packet with a caption.
pub(crate) fn add_caption(prefix: &mut WpdPrefix, counter: u8, caption: &[Token]) -> u16 {
    caption_packet(prefix, counter, caption, 0)
}

fn caption_packet(prefix: &mut WpdPrefix, counter: u8, caption: &[Token], reuse: u16) -> u16 {
    // The counter of draw objects is none of WP's own; their captions have no number.
    let counter = (0x81..=0x85).contains(&counter).then_some((counter, 1));
    // The number and the text of the caption run together otherwise.
    let gap = counter.is_some() && !matches!(caption[0], Token::Char(' ') | Token::HardReturn);
    let caption = [if gap { &[Token::Char(' ')][..] } else { &[] }, caption].concat();
    add_text(prefix, &caption, counter, true, reuse)
}

/// The box code `rv` with its settings changed. Of its changes to the box style, those that
/// `change` does not touch stay as they are.
pub(crate) fn change_box(
    prefix: &mut WpdPrefix,
    rv: &RawVariableFunction,
    change: impl FnOnce(&mut BoxSpec),
) -> Option<RawVariableFunction> {
    let old = BoxSpec::read(rv, prefix)?;
    let mut new = old.clone();
    change(&mut new);
    if new == old {
        return Some(rv.clone());
    }
    if new.shape != old.shape {
        new.store_shape(prefix);
    }
    let (nd, _) = rv.non_deletable_and_deletable()?;
    let block = nd.get(18..18 + usize::from(u16_at(nd, 16)?))?;
    let all = rv.prefix_ids();
    let (&style, all) = all.split_first()?;
    let flags = u16_at(block, 0)?;
    // Each section with the packets it uses.
    let mut sections = Sections(&block[2..]);
    let mut left = all.iter().copied();
    let mut scratch = BoxSpec::default();
    let mut parts: Vec<(u16, Vec<u8>, Vec<u16>)> = Vec::new();
    for bit in (0..16).rev().map(|n| 1u16 << n).filter(|bit| flags & bit != 0) {
        let data = sections.next()?;
        let before = left.clone();
        let mut single = bit.to_le_bytes().to_vec();
        sized(&mut single, data);
        // Lets the section take its packets.
        let _ = scratch.apply_changes(&single, &mut left, prefix);
        let used = before.clone().take(before.len() - left.len()).collect();
        parts.push((bit, data.to_vec(), used));
    }
    let rest = left.collect::<Vec<_>>();
    let mut put = |bit: u16, data: Vec<u8>, pids: Vec<u16>| {
        parts.retain(|p| p.0 != bit);
        let at = parts.iter().position(|p| p.0 < bit).unwrap_or(parts.len());
        parts.insert(at, (bit, data, pids));
    };
    let with = |flags: u16, data: Vec<u8>| [flags.to_le_bytes().to_vec(), data].concat();
    let position = |s: &BoxSpec| (s.general, s.h_flags, s.h_offset, s.columns, s.v_flags, s.v_offset, s.width, s.height, s.layer);
    if position(&new) != position(&old) {
        let mut d = vec![0xFF, new.general, new.h_flags];
        d.extend(new.h_offset.to_le_bytes());
        d.extend(new.columns);
        d.push(new.v_flags);
        d.extend(new.v_offset.to_le_bytes());
        for (kind, size) in [new.width, new.height] {
            d.push(kind);
            d.extend(size.to_le_bytes());
        }
        let layered = if new.layer.0 != 0 { 0x0200 } else { 0 };
        if layered != 0 {
            d.push(new.layer.0);
            d.extend(new.layer.1.to_le_bytes());
        }
        put(0x4000, with(0x7C00 | layered, d), Vec::new());
    }
    let content = |s: &BoxSpec| {
        let pids = (s.image_pid, s.text_pid, s.equation_pid);
        let equation = (s.equation_font, s.equation_size, s.equation_color);
        (pids, equation, s.content, s.content_align, s.native_size, s.image_flags, s.scale, s.shift, s.text_turns, s.picture_change(), s.image_rest.clone())
    };
    if content(&new) != content(&old) {
        let base = BoxSpec::from_style(prefix, style).unwrap_or_else(|| BoxSpec::system(new.style));
        let mut pids = Vec::new();
        let data = new.content_section(&base, &mut pids);
        put(0x2000, data, pids);
    }
    let caption = |s: &BoxSpec| (s.caption_pid, s.caption_flags, s.caption_offset, s.caption_width, s.caption_turns);
    if caption(&new) != caption(&old) {
        let one = new.caption_pid != 0;
        let mut d = vec![1, u8::from(one), new.caption_flags];
        d.extend(new.caption_offset.to_le_bytes());
        d.push(new.caption_width.0 | new.caption_turns << 2);
        d.extend(new.caption_width.1.to_le_bytes());
        put(0x1000, with(0xE000, d), one.then_some(new.caption_pid).into_iter().collect());
    }
    if new.shape != old.shape {
        // A box that is given other content has no shape any more.
        put(0x0020, new.shape.as_ref().map_or_else(Vec::new, |s| s.description()), Vec::new());
    }
    if new.border != old.border || new.border_pid != old.border_pid {
        let chosen = (new.border_pid != old.border_pid).then_some(new.border_pid).filter(|&p| p != 0);
        let pid = chosen.or_else(|| new.border.as_ref().map(|b| ensure_border(prefix, b)));
        put(0x0800, with(0x8000, vec![1, u8::from(pid.is_some())]), pid.into_iter().collect());
    }
    if (new.fill_pid, new.fill_colors) != (old.fill_pid, old.fill_colors) && new.fill_pid != 0 {
        put(0x0400, new.fill_section(1), vec![new.fill_pid]);
    } else if new.fill != old.fill {
        let pid = new.fill.map(|f| ensure_fill(prefix, f));
        put(0x0400, with(0x8000, vec![1, u8::from(pid.is_some())]), pid.into_iter().collect());
    }
    if new.wrap != old.wrap {
        put(0x0200, with(0x4000, vec![0xFF, new.wrap]), Vec::new());
    }
    parts.retain(|p| p.0 != 0x0020 || !p.1.is_empty());
    let (mut flags, mut fields, mut pids) = (0, Vec::new(), vec![style]);
    for (bit, data, used) in parts {
        flags |= bit;
        sized(&mut fields, &data);
        pids.extend(used);
    }
    pids.extend(rest);
    let tail = nd.get(18 + block.len()..).unwrap_or_default();
    let len = fields.len() as u16 + 2;
    let mut out = nd[..14].to_vec();
    out.extend((len + 4).to_le_bytes());
    out.extend(len.to_le_bytes());
    out.extend(flags.to_le_bytes());
    out.extend(fields);
    out.extend(tail);
    Some(code([2, 1, 0][usize::from((new.general & 7).min(2))], &pids, &out))
}

/// Set the numbers shown in captions to the order of the boxes in the text.
pub(crate) fn number_captions(prefix: &mut WpdPrefix, tokens: &[Token]) {
    for (pid, text) in caption_updates(prefix, tokens) {
        prefix.update_subdocument_packet(pid, &text);
    }
}

/// Caption packets whose number is not that of the box in the text, with their new text.
pub(crate) fn caption_updates<'a>(
    prefix: &WpdPrefix,
    tokens: impl IntoIterator<Item = &'a Token>,
) -> Vec<(u16, Vec<Token>)> {
    let mut counts = [0u32; 5];
    let mut deleted = 0usize;
    let mut updates = Vec::new();
    for t in tokens {
        // Boxes that are kept only for Undo have no number.
        if let Token::RawFixed { code: 0xF1, payload } = t {
            match payload.first() {
                Some(0) => deleted += 1,
                Some(1) => deleted = deleted.saturating_sub(1),
                _ => {}
            }
        }
        let Some(s) = numbered_box(prefix, t).filter(|_| deleted == 0) else { continue };
        let count = &mut counts[usize::from(s.counter - 0x81)];
        *count += 1;
        let Some(mut text) = prefix.subdocument_tokens(s.caption_pid) else { continue };
        let code = |sub: u8| move |t: &Token| matches!(t, Token::RawVariable(r) if r.group == 0xDA && r.subgroup == sub);
        let (Some(from), Some(to)) = (text.iter().position(code(2)), text.iter().position(code(3))) else { continue };
        let number = count.to_string();
        if from >= to || text[from + 1..to].iter().map(|t| t.to_plain_text()).eq(number.chars().map(Some)) {
            continue;
        }
        text.splice(from + 1..to, number.chars().map(Token::Char));
        updates.push((s.caption_pid, text));
    }
    updates
}

/// The counter of the box `rv` and the text of its caption, if it has both.
pub(crate) fn numbered_caption(prefix: &WpdPrefix, rv: &RawVariableFunction) -> Option<(u8, Vec<Token>)> {
    if rv.group != 0xDF {
        return None;
    }
    let spec = BoxSpec::read(rv, prefix).filter(|s| (0x81..=0x85).contains(&s.counter))?;
    Some((spec.counter, prefix.subdocument_tokens(spec.caption_pid).unwrap_or_default()))
}

/// What WP's own caption of box number `number` starts with ("Figure 2").
pub(crate) fn standard_number(counter: u8, number: u32) -> Vec<Token> {
    number_tokens(counter, number).into_iter().filter(|t| !matches!(t, Token::RawVariable(_) | Token::RawFixed { .. })).collect()
}

/// The number in a caption with the words and attributes around it: what stands in its number style.
pub(crate) fn caption_number(caption: &[Token]) -> Vec<Token> {
    let code = |t: &Token, sub: u8| matches!(t, Token::RawVariable(r) if r.group == 0xDA && r.subgroup == sub);
    let Some(from) = caption.iter().position(|t| code(t, 2)) else { return Vec::new() };
    let open = |t: &Token, sub: u8| matches!(t, Token::RawVariable(r) if r.group == 0xDD && r.subgroup == sub);
    let start = caption[..from].iter().rposition(|t| open(t, 0x0A)).map_or(from, |n| n + 1);
    let end = caption[from..].iter().position(|t| open(t, 0x0B)).map_or(caption.len(), |n| from + n);
    let shown = |t: &&Token| !matches!(t, Token::RawVariable(_) | Token::RawFixed { .. });
    caption[start..end].iter().filter(shown).cloned().collect()
}

fn numbered_box(prefix: &WpdPrefix, t: &Token) -> Option<BoxSpec> {
    let Token::RawVariable(rv) = t else { return None };
    if rv.group != 0xDF {
        return None;
    }
    BoxSpec::read(rv, prefix).filter(|s| (0x81..=0x85).contains(&s.counter))
}

/// Convert a private `0xDB 0x80` box of older wordexact versions, reusing its packets.
/// A box whose picture cannot be decoded stays as it is.
pub(crate) fn upgrade_box(prefix: &mut WpdPrefix, rv: &RawVariableFunction) -> Option<RawVariableFunction> {
    let (def, content, caption) = rv.graphics_box_full()?;
    let text = |prefix: &WpdPrefix, pid: u16| {
        let mut t = prefix.subdocument_tokens(pid).unwrap_or_default();
        // The packet of a copied box may have been converted already.
        if matches!(t.first(), Some(Token::RawVariable(r)) if r.group == 0xDD && matches!(r.body.last(), Some(0x22 | 0x23))) {
            let is_off = |t: &Token| matches!(t, Token::RawVariable(r) if r.group == 0xDD && r.subgroup == 0x0B);
            let from = t.iter().rposition(is_off).map_or(0, |i| i + 1);
            t.drain(..from);
        }
        t
    };
    let mut cap = if caption != 0 { text(prefix, caption) } else { def.caption_label.chars().map(Token::Char).collect() };
    if def.caption_pos == CaptionPosition::None {
        cap.clear();
    }
    let reuse = (content, caption);
    let new = match def.kind {
        GraphicsBoxKind::TextBox => new_box(prefix, &def, NewContent::Text(&text(prefix, content)), &cap, reuse),
        GraphicsBoxKind::Equation | GraphicsBoxKind::InlineEquation => {
            let source = match prefix.graphics_data_bytes(content) {
                Some(b) if def.inline_source.is_empty() => String::from_utf8_lossy(b).into_owned(),
                _ => def.inline_source.clone(),
            };
            new_box(prefix, &def, NewContent::Equation(&source), &cap, reuse)
        }
        _ => {
            let bytes = prefix.graphics_data_bytes(prefix.graphics_ref_data_pid(content)?)?.to_vec();
            new_box(prefix, &def, NewContent::Image(&bytes), &cap, reuse)
        }
    };
    new.map(|n| n.0)
}

/// `true` for a native box or graphics line code.
pub fn is_graphics_code(rv: &RawVariableFunction) -> bool {
    rv.group == 0xDF && rv.subgroup <= 3
}

/// Places of the graphics codes in `tokens`, without those that WP keeps only for Undo
/// (`0xF1 0x00` .. `0xF1 0x01`).
pub fn graphics_codes(tokens: impl IntoIterator<Item = impl std::ops::Deref<Target = Token>>) -> Vec<usize> {
    let mut undone = 0u32;
    let mut out = Vec::new();
    for (i, t) in tokens.into_iter().enumerate() {
        match &*t {
            Token::RawFixed { code: 0xF1, payload } => match payload.first() {
                Some(0) => undone += 1,
                Some(1) => undone = undone.saturating_sub(1),
                _ => {}
            },
            Token::RawVariable(rv) if undone == 0 && is_graphics_code(rv) => out.push(i),
            _ => {}
        }
    }
    out
}

impl crate::document::Document {
    /// Give the box at `at` the border and the fill of these style packets, 0 for none.
    pub(crate) fn use_looks(&mut self, at: usize, border: u16, fill: u16, colors: Option<[[u8; 4]; 2]>) -> bool {
        let shown = self.wpd_prefix().map(|p| (read_border(p, border), read_fill_in(p, fill, colors)));
        let Some((new_border, new_fill)) = shown else { return false };
        self.change_box(at, |b| {
            if b.border_pid != border {
                (b.border_pid, b.border) = (border, new_border);
            }
            if (b.fill_pid, b.fill_colors) != (fill, colors) {
                (b.fill_pid, b.fill_colors) = (fill, colors);
                (b.fill, b.fill_pattern) = (new_fill.map(|f| f.0), new_fill.and_then(|f| f.1));
            }
        })
    }

    /// Insert an empty box of one of WP's styles. Returns the place of its code.
    pub fn insert_styled_box(&mut self, style: i16) -> usize {
        let prefix = self.ensure_wpd_prefix_mut();
        let pid = ensure_box_style(prefix, style);
        self.insert_box_of_style(pid)
    }

    /// Insert an empty box of the style in packet `pid`. Returns the place of its code.
    pub fn insert_box_of_style(&mut self, pid: u16) -> usize {
        let spec = self.wpd_prefix().and_then(|p| BoxSpec::from_style(p, pid)).unwrap_or_default();
        let text = [Token::HardReturn];
        let content = match spec.content {
            CONTENT_TEXT => Some(NewContent::Text(&text[..0])),
            CONTENT_EQUATION => Some(NewContent::Equation("")),
            _ => None,
        };
        self.insert_box_spec(spec, content, &[]);
        self.cursor().saturating_sub(1)
    }

    /// Put other content into the box at `at`: a picture, or nothing. `false` if it cannot be read.
    pub fn set_box_picture(&mut self, at: usize, picture: Option<&[u8]>) -> bool {
        let Some(old) = self.box_at(at) else { return false };
        let mut new = BoxSpec { shape: None, text_pid: 0, equation_pid: 0, image_pid: 0, ..old };
        new.native_size = (0, 0);
        match picture {
            Some(bytes) => {
                let prefix = self.wpd_prefix_for_edit();
                if store_picture(prefix, &mut new, bytes, 0).is_none() {
                    return false;
                }
            }
            None => new.content = 0,
        }
        self.change_box(at, |b| *b = new)
    }

    /// Show a file in the box at `at` without taking it into the document (`Image on Disk`).
    pub fn set_box_picture_on_disk(&mut self, at: usize, file: &str) -> bool {
        let Some(old) = self.box_at(at) else { return false };
        let Some(picture) = crate::graphics::SharedGraphic::on_disk(file) else { return false };
        let (w, h) = picture.decoded().natural_size_wpu();
        let word = |v: i32| v.clamp(1, 0xFFFF) as u16;
        let name: Vec<u8> = file.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let pid = ensure_packet(self.wpd_prefix_for_edit(), PACKET_GRAPHICS_BOX_STYLE, 0, name);
        let new = BoxSpec {
            shape: None,
            text_pid: 0,
            equation_pid: 0,
            image_pid: pid,
            content: CONTENT_IMAGE,
            native_size: (word(w), word(h)),
            ..old
        };
        self.change_box(at, |b| *b = new)
    }

    /// Turn the content of the box at `at` into text or an equation.
    pub fn set_box_source(&mut self, at: usize, text: &[Token], equation: bool) -> bool {
        let Some(old) = self.box_at(at) else { return false };
        let mut new = BoxSpec { shape: None, image_pid: 0, native_size: (0, 0), ..old };
        let prefix = self.wpd_prefix_for_edit();
        if equation {
            let source: String =
                text.iter().filter_map(|t| if t.is_line_break() { Some('\n') } else { t.to_plain_text() }).collect();
            store_equation(prefix, &mut new, &source, 0);
        } else {
            new.content = CONTENT_TEXT;
            new.equation_pid = 0;
            new.text_pid = add_text(prefix, text, None, false, 0);
        }
        self.change_box(at, |b| *b = new)
    }

    /// The font, size in fiftieths of a point and color of the equation at `at`; `None` is that of the
    /// document.
    pub fn set_equation_font(&mut self, at: usize, face: Option<&str>, size: Option<u16>, color: Option<[u8; 4]>) -> bool {
        if self.box_at(at).is_none_or(|b| b.content != CONTENT_EQUATION) {
            return false;
        }
        self.forget_formula(at);
        let font = face.map_or(0, |name| self.wpd_prefix_for_edit().add_desired_font_packet(name));
        self.change_box(at, |b| {
            (b.equation_font, b.equation_size, b.equation_color) = (font, size.unwrap_or(0), color);
        })
    }

    /// Name of the font of an equation box, if it is not that of the document.
    pub fn equation_face(&self, b: &BoxSpec) -> Option<String> {
        self.wpd_prefix()?.packet_by_id(b.equation_font)?.desired_font_name()
    }

    /// Give the equation box at `at` a packet `64` without a formula.
    pub(crate) fn forget_formula(&mut self, at: usize) {
        let Some(old) = self.box_at(at).filter(|b| self.formula(b).is_some()).map(|b| b.equation_pid) else { return };
        let new = self.wpd_prefix_for_edit().append_packet(0x04, PACKET_EQUATION_CACHE, 1, NO_FORMULA.to_vec());
        let Some(Token::RawVariable(mut rv)) = self.tokens().get(at).map(|t| t.clone()) else { return };
        rv.remap_prefix_ids(&[(old, new)].into());
        self.replace_code(at, Token::RawVariable(rv));
    }

    /// Give the box at `at` another of WP's box styles. What the box changes of its style stays.
    pub fn set_box_style(&mut self, at: usize, style: i16) -> bool {
        let pid = ensure_box_style(self.wpd_prefix_for_edit(), style);
        self.set_box_style_packet(at, pid)
    }

    pub fn set_box_style_packet(&mut self, at: usize, pid: u16) -> bool {
        let Some(Token::RawVariable(rv)) = self.tokens().get(at).map(|t| t.clone()) else { return false };
        if rv.group != 0xDF || rv.subgroup > 2 {
            return false;
        }
        let mut rv = rv;
        // The first packet of the code is the style.
        let Some(first) = rv.body.get_mut(2..4) else { return false };
        first.copy_from_slice(&pid.to_le_bytes());
        self.replace_code(at, Token::RawVariable(rv));
        true
    }

    /// The graphics line at `at`.
    pub fn graphics_line_at(&self, at: usize) -> Option<LineSpec> {
        match &*self.tokens().get(at)? {
            Token::RawVariable(rv) => LineSpec::read(rv, self.wpd_prefix()?),
            _ => None,
        }
    }

    pub fn set_graphics_line(&mut self, at: usize, line: &LineSpec) -> bool {
        if self.graphics_line_at(at).is_none() {
            return false;
        }
        let code = line.write(self.wpd_prefix_for_edit());
        self.replace_code(at, Token::RawVariable(code));
        true
    }

    /// The box or line whose code is nearest to the cursor.
    pub fn nearest_graphics_code(&self, line: bool) -> Option<usize> {
        let wanted = |i: &usize| {
            matches!(&*self.tokens().get(*i).unwrap(), Token::RawVariable(rv) if (rv.subgroup == 3) == line)
        };
        let all = graphics_codes(self.tokens().iter()).into_iter().filter(wanted);
        all.min_by_key(|i| i.abs_diff(self.cursor()))
    }
}
#[cfg(test)]
mod review {
    use super::*;
    /// A box of one of WP's styles says nothing that the style says already.
    #[test]
    fn written_styles_read_back_as_they_are() {
        for (style, name) in BOX_STYLES {
            let mut prefix = WpdPrefix::minimal_wp81().0;
            let pid = ensure_box_style(&mut prefix, style);
            let own = BoxSpec::system(style);
            let read = BoxSpec::from_style(&prefix, pid).unwrap();
            let same = BoxSpec {
                style_pid: own.style_pid, border_pid: own.border_pid, fill_pid: own.fill_pid, counter_pid: own.counter_pid, ..read.clone()
            };
            assert_eq!(same, own, "{name}");
        }
    }
}
