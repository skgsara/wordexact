//! Commands for graphics in `wp-cli json`: shapes, lines, boxes of WP's styles, bar codes
//! (docs/re/38-graphics.md).

use serde::{Deserialize, Serialize};
use wp_core::draw_object::{LineEnd, ShadowSide, ShapeFill, ShapeKind, ShapeLine, ShapeShadow, SHADOW_RGB, SHADOW_WPU, THIN_LINE};
use wp_core::fill::{FillKind, GradientShape};
use wp_core::graphics_styles::{BoxLooks, FillLook, StyleSort};
use wp_core::native_graphics::{Border, BoxSpec, LineSpec, LineStyle, StyleLine};
use wp_core::Document;

/// A change of the look of a shape. What is left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ShapeLook {
    /// 0 for no line.
    line_width_wpu: Option<u16>,
    /// 0 to 14, in the order of WP's list.
    dash: Option<u8>,
    line_rgb: Option<[u8; 3]>,
    /// `false` for no fill.
    fill: Option<bool>,
    fill_rgb: Option<[u8; 3]>,
    back_rgb: Option<[u8; 3]>,
    /// WP's pattern number, 0 for one color.
    pattern: Option<u8>,
    /// Shape (`linear`, `radial`, `rectangular`), angle, and center in percent from the left and top.
    gradient: Option<(String, i16, u16, u16)>,
    /// `flat`, `round`, `square` or `arrow` for the start and the end.
    ends: Option<[String; 2]>,
    /// `none`, `top_left`, `bottom_left`, `bottom_right` or `top_right`.
    shadow: Option<String>,
    shadow_rgb: Option<[u8; 3]>,
}

impl ShapeLook {
    fn apply(&self, b: &mut BoxSpec) -> Result<(), String> {
        let end = |name: &String| {
            Ok(match name.as_str() {
                "flat" => LineEnd::Flat,
                "round" => LineEnd::Round,
                "square" => LineEnd::Square,
                "arrow" => LineEnd::Arrow,
                _ => return Err(format!("no line end {name}")),
            })
        };
        let ends = match &self.ends {
            Some([a, b]) => Some([end(a)?, end(b)?]),
            None => None,
        };
        let shadow = match self.shadow.as_deref() {
            None => None,
            Some("none") => Some(None),
            Some("top_left") => Some(Some(ShadowSide::TopLeft)),
            Some("bottom_left") => Some(Some(ShadowSide::BottomLeft)),
            Some("bottom_right") => Some(Some(ShadowSide::BottomRight)),
            Some("top_right") => Some(Some(ShadowSide::TopRight)),
            Some(other) => return Err(format!("no shadow {other}")),
        };
        let gradient = match &self.gradient {
            None => None,
            Some(g) => Some(gradient_kind(g)?),
        };
        b.change_shape(|s| {
            let mut line = s.line.unwrap_or(ShapeLine { width: THIN_LINE, dash: 0, rgb: [0; 3] });
            line.width = self.line_width_wpu.unwrap_or(line.width);
            line.dash = self.dash.unwrap_or(line.dash).min(wp_core::draw_object::DASH_STYLES - 1);
            line.rgb = self.line_rgb.unwrap_or(line.rgb);
            if s.line.is_some() || self.line_width_wpu.is_some() {
                s.line = (line.width > 0).then_some(line);
            }
            if !s.kind.is_open() {
                let old = s.fill;
                let mut fill = old.unwrap_or(ShapeFill { fg: wp_core::draw_object::NEW_FILL, bg: [255; 3], kind: None });
                fill.fg = self.fill_rgb.unwrap_or(fill.fg);
                fill.bg = self.back_rgb.unwrap_or(fill.bg);
                if let Some(n) = self.pattern {
                    fill.kind = (1..=31).contains(&n).then_some(FillKind::Pattern(n));
                }
                fill.kind = gradient.or(fill.kind);
                s.fill = self.fill.unwrap_or(old.is_some()).then_some(fill);
            }
            s.ends = ends.unwrap_or(s.ends);
            if let Some(side) = shadow {
                let old = s.shadow;
                s.shadow = side.map(|side| ShapeShadow {
                    side,
                    dx: old.map_or(SHADOW_WPU, |o| o.dx),
                    dy: old.map_or(SHADOW_WPU, |o| o.dy),
                    rgb: old.map_or(SHADOW_RGB, |o| o.rgb),
                });
            }
            if let (Some(shadow), Some(rgb)) = (&mut s.shadow, self.shadow_rgb) {
                shadow.rgb = rgb;
            }
        });
        Ok(())
    }
}

/// A change of a graphics line.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LineLook {
    vertical: Option<bool>,
    /// A name of WP's Line Style list.
    style: Option<String>,
    thickness_wpu: Option<u16>,
    rgb: Option<[u8; 3]>,
    length_wpu: Option<u16>,
    /// `left`, `right`, `center`, `full` or `set`; for vertical lines `top`, `bottom` and so on.
    horizontal: Option<String>,
    vertical_position: Option<String>,
    x_wpu: Option<i16>,
    y_wpu: Option<i16>,
    space_wpu: Option<[u16; 2]>,
}

fn side(name: &str) -> Result<u8, String> {
    Ok(match name {
        "set" => 0,
        "left" | "top" => 1,
        "right" | "bottom" => 1 | 1 << 2,
        "center" => 1 | 2 << 2,
        "full" => 1 | 3 << 2,
        "baseline" => 2,
        _ => return Err(format!("no position {name}")),
    })
}

impl LineLook {
    fn apply(&self, doc: &Document, l: &mut LineSpec) -> Result<(), String> {
        if self.vertical.is_some_and(|v| v != l.vertical) {
            *l = if l.vertical { LineSpec::horizontal() } else { LineSpec::vertical() };
        }
        if let Some(name) = &self.style {
            if !l.set_style(name) {
                // One of the document's own.
                l.set_own_style(doc.line_style_look(name).ok_or(format!("no line style {name}"))?);
            }
        }
        l.thickness = self.thickness_wpu.unwrap_or(l.thickness);
        if let Some(rgb) = self.rgb {
            (l.rgb, l.style_color) = (rgb, false);
        }
        l.length = self.length_wpu.unwrap_or(l.length);
        if let Some(name) = &self.horizontal {
            l.h_flags = side(name)?;
        }
        if let Some(name) = &self.vertical_position {
            l.v_flags = side(name)?;
        }
        if let Some(x) = self.x_wpu {
            (l.h_flags, l.h_offset) = (0, x);
        }
        if let Some(y) = self.y_wpu {
            (l.v_flags, l.v_offset) = (0, y);
        }
        l.space = self.space_wpu.unwrap_or(l.space);
        Ok(())
    }
}

/// A change of a box, in WP's own terms. What is left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BoxLook {
    /// `page`, `paragraph` or `character`.
    anchor: Option<String>,
    horizontal: Option<String>,
    vertical: Option<String>,
    x_wpu: Option<i16>,
    y_wpu: Option<i16>,
    /// 0 for the size of the content.
    width_wpu: Option<u16>,
    height_wpu: Option<u16>,
    /// `square`, `contour`, `neither`, `behind` or `front`, and the side text runs on.
    wrap: Option<String>,
    wrap_side: Option<String>,
    /// Where the content stands in the box: `left`, `right`, `center` and `top`, `bottom`, `center`.
    content_position: Option<[String; 2]>,
    /// Quarter turns of text counterclockwise, or degrees of a picture.
    text_turns: Option<u8>,
    image_degrees: Option<i16>,
    mirror: Option<[bool; 2]>,
    image_scale_percent: Option<[u16; 2]>,
    image_shift_percent: Option<[i16; 2]>,
    brightness_percent: Option<i16>,
    contrast_percent: Option<i16>,
    black_and_white: Option<bool>,
    invert: Option<bool>,
    caption_side: Option<String>,
    caption_turns: Option<u8>,
    /// How far the caption is moved along its side, as a length or in percent of the side.
    caption_offset_wpu: Option<i16>,
    caption_offset_percent: Option<i16>,
    /// 0 a length, 1 or 2 a share of 65535 (note 38), and the number.
    caption_width: Option<(u8, u16)>,
    /// Of an equation: face, size in fiftieths of a point, color and shade.
    equation_face: Option<String>,
    equation_size_50pt: Option<u16>,
    equation_rgb: Option<[u8; 4]>,
}

impl BoxLook {
    /// The font of an equation, which is set again with it.
    fn apply_equation(&self, doc: &mut Document, at: usize) {
        if self.equation_face.is_none() && self.equation_size_50pt.is_none() && self.equation_rgb.is_none() {
            return;
        }
        let Some(now) = doc.box_at(at) else { return };
        let face = self.equation_face.clone().or_else(|| doc.equation_face(&now));
        let size = self.equation_size_50pt.or((now.equation_size > 0).then_some(now.equation_size));
        doc.set_equation_font(at, face.as_deref(), size, self.equation_rgb.or(now.equation_color));
    }

    fn apply(&self, b: &mut BoxSpec) -> Result<(), String> {
        if let Some(anchor) = &self.anchor {
            let kind = match anchor.as_str() {
                "page" => 0,
                "paragraph" => 1,
                "character" => 2,
                _ => return Err(format!("no anchor {anchor}")),
            };
            b.set_anchor(kind);
        }
        if let Some(name) = &self.horizontal {
            (b.h_flags, b.h_offset) = (side(name)?, 0);
        }
        if let Some(name) = &self.vertical {
            // That of the content, for a box in a line of text.
            let side = if name == "baseline" { 1 | 3 << 2 } else { side(name)? };
            (b.v_flags, b.v_offset) = (b.v_flags & 0x20 | side, 0);
        }
        b.h_offset = self.x_wpu.unwrap_or(b.h_offset);
        b.v_offset = self.y_wpu.unwrap_or(b.v_offset);
        for (size, new) in [(&mut b.width, self.width_wpu), (&mut b.height, self.height_wpu)] {
            match new {
                Some(0) => size.0 = 1,
                Some(v) => *size = (0, v),
                None => {}
            }
        }
        if self.wrap.is_some() || self.wrap_side.is_some() {
            let side = match self.wrap_side.as_deref() {
                None | Some("largest") => 0,
                Some("left") => 1,
                Some("right") => 2,
                Some("both") => 5,
                Some(other) => return Err(format!("no side {other}")),
            };
            match self.wrap.as_deref().unwrap_or("square") {
                "square" => b.wrap = side,
                "contour" => b.wrap = 0x10 | side,
                "neither" => b.wrap = 3,
                "behind" => b.set_before_text(false),
                "front" => b.set_before_text(true),
                other => return Err(format!("no wrapping {other}")),
            }
        }
        if let Some([across, down]) = &self.content_position {
            let at = |names: [&str; 3], name: &String| {
                names.iter().position(|n| n == name).map(|i| i as u8).ok_or(format!("no position {name}"))
            };
            let place = at(["left", "right", "center"], across)? | at(["top", "bottom", "center"], down)? << 2;
            b.content_align = b.content_align & !0x0F | place;
        }
        b.text_turns = self.text_turns.map_or(b.text_turns, |t| t & 3);
        b.turn = self.image_degrees.map_or(b.turn, |d| i32::from(d.rem_euclid(360)) << 16);
        if let Some([x, y]) = self.mirror {
            b.image_flags = b.image_flags & 0x3F | u8::from(x) << 7 | u8::from(y) << 6;
        }
        let part = |v: i32| v * 65_536 / 100;
        if let Some([x, y]) = self.image_scale_percent {
            b.scale = (part(x.min(999).into()), part(y.min(999).into()));
        }
        if let Some([x, y]) = self.image_shift_percent {
            b.shift = (part(x.into()), part(y.into()));
        }
        b.brightness = self.brightness_percent.map_or(b.brightness, |v| part(v.clamp(-100, 100).into()));
        b.contrast = self.contrast_percent.map_or(b.contrast, |v| part(v.clamp(-100, 100).into()));
        for (bit, on) in [(8, self.black_and_white), (4, self.invert)] {
            if let Some(on) = on {
                b.image_flags = b.image_flags & !bit | if on { bit } else { 0 };
            }
        }
        if let Some(name) = &self.caption_side {
            let side = ["left", "right", "top", "bottom"].iter().position(|n| n == name).ok_or("no such caption side")?;
            b.caption_flags = b.caption_flags & !3 | side as u8;
        }
        b.caption_turns = self.caption_turns.map_or(b.caption_turns, |t| t & 3);
        b.caption_width = self.caption_width.map_or(b.caption_width, |(kind, v)| (kind & 3, v));
        if let Some(v) = self.caption_offset_wpu {
            (b.caption_flags, b.caption_offset) = (b.caption_flags & !0x40, v);
        }
        if let Some(v) = self.caption_offset_percent {
            (b.caption_flags, b.caption_offset) = (b.caption_flags | 0x40, (i32::from(v) * 0x8000 / 100).clamp(-0x8000, 0x7FFF) as i16);
        }
        Ok(())
    }
}

/// A border and a fill by the names of their styles, WP's or the document's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Looks {
    #[serde(default)]
    border: Option<String>,
    #[serde(default)]
    fill: Option<String>,
    /// Foreground and background, each with its shade in percent.
    #[serde(default)]
    fill_colors: Option<[[u8; 4]; 2]>,
}

impl Looks {
    fn names(self) -> BoxLooks {
        BoxLooks { border: self.border, fill: self.fill, fill_colors: self.fill_colors }
    }
}

/// What a graphics style is to be. What is left out stays as the style has it, or as a new style starts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StyleLook {
    /// Lines of a line style: width, space to the next one, color, and dash pattern (0 to 5).
    lines: Option<Vec<(u16, u16, [u8; 3], u8)>>,
    /// Names of the line styles of a border: left, right, top, bottom.
    edges: Option<[Option<String>; 4]>,
    radius_wpu: Option<u16>,
    inside_wpu: Option<[u16; 4]>,
    outside_wpu: Option<[u16; 4]>,
    /// 0 none, 1 upper left, 2 lower left, 3 lower right, 4 upper right; width; color.
    border_shadow: Option<(u8, u16, [u8; 3])>,
    colors: Option<[[u8; 4]; 2]>,
    pattern: Option<u8>,
    gradient: Option<(String, i16, u16, u16)>,
    /// Border and fill of a box style.
    looks: Option<Looks>,
    #[serde(flatten)]
    place: BoxLook,
}

fn gradient_kind((shape, degrees, x, y): &(String, i16, u16, u16)) -> Result<FillKind, String> {
    let shape = match shape.as_str() {
        "linear" => GradientShape::Linear,
        "radial" => GradientShape::Radial,
        "rectangular" => GradientShape::Rectangular,
        _ => return Err(format!("no gradient {shape}")),
    };
    let part = |p: u16| (u32::from(p.min(100)) * 65_535 / 100) as u16;
    Ok(FillKind::Gradient { shape, steps: 0, degrees: *degrees, center: (part(*x), part(*y)) })
}

fn sort_of(name: &str) -> Result<StyleSort, String> {
    Ok(match name {
        "box" => StyleSort::Box,
        "line" => StyleSort::Line,
        "border" => StyleSort::Border,
        "fill" => StyleSort::Fill,
        _ => return Err(format!("no kind of style {name}")),
    })
}

fn save_style(doc: &mut Document, sort: StyleSort, name: &str, look: StyleLook) -> Result<(), String> {
    match sort {
        StyleSort::Line => {
            let mut style = doc.line_style_look(name).unwrap_or_else(|| LineSpec::horizontal().style);
            if let Some(lines) = look.lines {
                style = LineStyle {
                    lines: lines.into_iter().map(|(width, gap, rgb, dash)| StyleLine { width, gap, rgb, dash }).collect(),
                };
            }
            doc.save_line_style(name, &style);
        }
        StyleSort::Border => {
            let mut b = doc.border_style_look(name).or_else(|| doc.border_style_look("Single")).unwrap_or_default();
            if let Some(edges) = look.edges {
                for (edge, name) in b.edges.iter_mut().zip(edges) {
                    *edge = match name {
                        Some(name) => Some(doc.line_style_look(&name).ok_or(format!("no line style {name}"))?),
                        None => None,
                    };
                }
            }
            b.radius = look.radius_wpu.unwrap_or(b.radius);
            b.exact_spacing |= look.inside_wpu.is_some() || look.outside_wpu.is_some();
            b.inside = look.inside_wpu.unwrap_or(b.inside);
            b.outside = look.outside_wpu.unwrap_or(b.outside);
            b.shadow = look.border_shadow.unwrap_or(b.shadow);
            doc.save_border_style(name, &Border { ..b });
        }
        StyleSort::Fill => {
            let start = FillLook { colors: [[0, 0, 0, 100], [255, 255, 255, 100]], kind: None };
            let mut f = doc.fill_style_look(name).unwrap_or(start);
            f.colors = look.colors.unwrap_or(f.colors);
            if let Some(n) = look.pattern {
                f.kind = (1..=31).contains(&n).then_some(FillKind::Pattern(n));
            }
            if let Some(g) = &look.gradient {
                f.kind = Some(gradient_kind(g)?);
            }
            doc.save_fill_style(name, &f);
        }
        StyleSort::Box => {
            let mut b = doc.box_style_look(name).unwrap_or_default();
            look.place.apply(&mut b)?;
            if let Some(looks) = look.looks {
                if !doc.looks_into(&mut b, &looks.names()) {
                    return Err("there is no such border or fill style".into());
                }
            }
            doc.save_box_style(name, &b);
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum GraphicsCommand {
    /// Insert > Shape: two places of the mouse in WPU on the page, or the corners of a polyline or polygon.
    InsertShape {
        /// `line`, `polyline`, `polygon`, `rectangle`, `rounded_rectangle`, `circle`, `ellipse`, `arrow`.
        shape: String,
        points: Vec<[i32; 2]>,
        #[serde(flatten)]
        look: ShapeLook,
    },
    ChangeShape {
        token_index: usize,
        #[serde(flatten)]
        look: ShapeLook,
    },
    /// Insert > Shape > Custom Line.
    InsertCustomLine {
        #[serde(flatten)]
        look: LineLook,
    },
    ChangeGraphicsLine {
        token_index: usize,
        #[serde(flatten)]
        look: LineLook,
    },
    /// Insert > Graphics > Custom Box: an empty box of one of WP's styles, with text or a picture.
    InsertStyledBox {
        style: String,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        image: Option<std::path::PathBuf>,
        #[serde(flatten)]
        look: BoxLook,
    },
    /// The box commands of WP's Graphics menu on the property bar.
    EditBox {
        token_index: usize,
        #[serde(default)]
        style: Option<String>,
        #[serde(default)]
        looks: Option<Looks>,
        #[serde(default)]
        caption: Option<String>,
        #[serde(flatten)]
        look: BoxLook,
    },
    /// Insert > Other > Bar Code.
    InsertBarCode { digits: String },
    /// Format > Graphics Styles: change a style, or make a new one. `sort` is `box`, `line`, `border` or `fill`.
    SaveGraphicsStyle {
        sort: String,
        name: String,
        #[serde(flatten)]
        look: Box<StyleLook>,
    },
    DeleteGraphicsStyle { sort: String, name: String },
    ListGraphicsStyles { sort: String },
    /// Every box and graphics line of the text, with WP's own numbers.
    ListGraphics,
}

fn describe(doc: &Document, at: usize) -> Option<serde_json::Value> {
    if let Some(l) = doc.graphics_line_at(at) {
        return Some(serde_json::json!({
            "token_index": at, "kind": "line", "vertical": l.vertical, "style": l.style_name,
            "h_flags": l.h_flags, "x_wpu": l.h_offset, "v_flags": l.v_flags, "y_wpu": l.v_offset,
            "length_wpu": l.length, "thickness_wpu": l.thickness, "space_wpu": l.space, "rgb": l.rgb,
        }));
    }
    let b = doc.box_at(at)?;
    let looks = doc.box_looks(at)?;
    Some(serde_json::json!({
        "token_index": at, "kind": "box", "style": wp_core::native_graphics::box_style_name(b.style),
        "anchor": b.general & 7, "h_flags": b.h_flags, "x_wpu": b.h_offset, "v_flags": b.v_flags, "y_wpu": b.v_offset,
        "width": b.width, "height": b.height, "wrap": b.wrap, "layer": b.layer, "content": b.content,
        "text_turns": b.text_turns, "image_flags": b.image_flags, "turn": b.turn,
        "caption": doc.caption_text(at), "caption_flags": b.caption_flags, "text": doc.part_text(at).map(|p| p.1),
        "border": looks.border, "fill": looks.fill,
        "shape": b.shape.as_ref().map(|s| s.kind.name()), "shape_size": b.shape.as_ref().map(|s| s.size),
        "line_width_wpu": b.shape.as_ref().and_then(|s| s.line).map(|l| l.width),
        "dash": b.shape.as_ref().and_then(|s| s.line).map(|l| l.dash),
    }))
}

impl GraphicsCommand {
    pub fn run(self, doc: &mut Document) -> Result<serde_json::Value, String> {
        let place = |at: usize| Ok(serde_json::json!({ "ok": true, "token_index": at }));
        /// Apply a change that may be refused.
        fn change<T: Default>(ok: bool, result: Result<T, String>) -> Result<serde_json::Value, String> {
            result.map(|_| serde_json::json!({ "ok": ok }))
        }
        match self {
            Self::InsertShape { shape, points, look } => {
                // A mistake in the command changes nothing.
                look.apply(&mut BoxSpec::default())?;
                let kind = match shape.as_str() {
                    "line" => ShapeKind::Line,
                    "polyline" => ShapeKind::Polyline,
                    "polygon" => ShapeKind::Polygon,
                    "rectangle" => ShapeKind::Rectangle,
                    "rounded_rectangle" => ShapeKind::RoundedRectangle,
                    "circle" => ShapeKind::Circle,
                    "ellipse" => ShapeKind::Ellipse,
                    "arrow" => ShapeKind::Arrow,
                    _ => return Err(format!("no shape {shape}")),
                };
                let at = doc.insert_shape(kind, &points).ok_or("a shape needs two different places")?;
                let mut result = Ok(());
                doc.change_box(at, |b| result = look.apply(b));
                result?;
                place(at)
            }
            Self::ChangeShape { token_index, look } => {
                if doc.box_at(token_index).is_none_or(|b| b.shape.is_none()) {
                    return Err("there is no shape at token_index".into());
                }
                let mut result = Ok(());
                let ok = doc.change_box(token_index, |b| result = look.apply(b));
                change(ok, result)
            }
            Self::InsertCustomLine { look } => {
                let mut line = LineSpec::horizontal();
                look.apply(doc, &mut line)?;
                doc.insert_graphics_line(&line);
                place(doc.cursor().saturating_sub(1))
            }
            Self::ChangeGraphicsLine { token_index, look } => {
                let mut line = doc.graphics_line_at(token_index).ok_or("there is no line at token_index")?;
                look.apply(doc, &mut line)?;
                change(doc.set_graphics_line(token_index, &line), Ok(()))
            }
            Self::InsertStyledBox { style, text, image, look } => {
                look.apply(&mut BoxSpec::default())?;
                let picture = match &image {
                    Some(path) => {
                        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
                        if wp_core::decode_graphic(&bytes).is_err() {
                            return Err(format!("{} is no picture wordexact can read", path.display()));
                        }
                        Some(bytes)
                    }
                    None => None,
                };
                let at = doc.insert_box_named(&style).ok_or(format!("no box style {style}"))?;
                if let Some(text) = text {
                    let equation = doc.box_at(at).is_some_and(|b| b.content == wp_core::native_graphics::CONTENT_EQUATION);
                    doc.set_box_source(at, &wp_core::text_with_numbers(&text), equation);
                }
                if picture.is_some() {
                    doc.set_box_picture(at, picture.as_deref());
                }
                let mut result = Ok(());
                doc.change_box(at, |b| result = look.apply(b));
                result?;
                look.apply_equation(doc, at);
                place(at)
            }
            Self::EditBox { token_index, style, looks, caption, look } => {
                if doc.box_at(token_index).is_none() {
                    return Err("there is no box at token_index".into());
                }
                look.apply(&mut BoxSpec::default())?;
                // Names of the lists, or those the box has now.
                let now = doc.box_looks(token_index).unwrap_or_default();
                let unknown = |sort, name: &Option<String>, now: &Option<String>| {
                    let listed = |n: &String| doc.graphics_style_names(sort).iter().any(|s| s.eq_ignore_ascii_case(n.trim()));
                    name != now && !name.as_ref().is_none_or(listed)
                };
                let wrong = |l: &Looks| {
                    unknown(StyleSort::Border, &l.border, &now.border) || unknown(StyleSort::Fill, &l.fill, &now.fill)
                };
                if looks.as_ref().is_some_and(wrong) {
                    return Err("there is no such border or fill style".into());
                }
                if let Some(style) = style {
                    if !doc.set_box_style_named(token_index, &style) {
                        return Err(format!("no box style {style}"));
                    }
                }
                if let Some(looks) = looks {
                    if !doc.set_box_looks(token_index, &looks.names()) {
                        return Err("there is no such border or fill style".into());
                    }
                }
                if let Some(caption) = caption {
                    doc.set_box_caption(token_index, &caption);
                }
                let mut result = Ok(());
                let ok = doc.change_box(token_index, |b| result = look.apply(b));
                look.apply_equation(doc, token_index);
                change(ok, result)
            }
            Self::SaveGraphicsStyle { sort, name, look } => {
                save_style(doc, sort_of(&sort)?, &name, *look)?;
                Ok(serde_json::json!({ "ok": true }))
            }
            Self::DeleteGraphicsStyle { sort, name } => {
                Ok(serde_json::json!({ "ok": doc.delete_graphics_style(sort_of(&sort)?, &name) }))
            }
            Self::ListGraphicsStyles { sort } => {
                Ok(serde_json::json!({ "ok": true, "styles": doc.graphics_style_names(sort_of(&sort)?) }))
            }
            Self::ListGraphics => {
                let all = wp_core::native_graphics::graphics_codes(doc.tokens().iter());
                let list: Vec<_> = all.into_iter().filter_map(|at| describe(doc, at)).collect();
                Ok(serde_json::json!({ "ok": true, "graphics": list }))
            }
            Self::InsertBarCode { digits } => {
                if !doc.insert_bar_code(&digits) {
                    return Err("a ZIP code has 5, 9 or 11 digits".into());
                }
                place(doc.cursor().saturating_sub(1))
            }
        }
    }
}
