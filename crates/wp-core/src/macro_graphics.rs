//! WP's macro commands for graphics boxes and lines (`BoxCreate` or `BoxEdit`..`BoxEnd`,
//! `GraphicsLineCreate` or `GraphicsLineEdit`..`GraphicsLineEnd`, `HLineCreate`, `VLineCreate`), for
//! graphics styles (`BoxStyleCreate`, `LineStyleCreate`, `BorderStyleCreate`, `FillStyleCreate` and
//! their Edit, End and Delete) and `BarcodePOSTNET`.

use crate::codes::Token;
use crate::document::Document;
use crate::fill::{FillKind, GradientShape};
use crate::graphics_styles::{FillLook, StyleSort};
use crate::macro_engine::MacroValue;
use crate::native_graphics::*;

type Args = [(Option<String>, MacroValue)];

/// The box or line that is being made.
#[derive(Debug, Clone)]
pub(crate) enum Draft {
    Box(Box<BoxDraft>),
    /// A line, and its place if it is there already.
    Line(Box<LineSpec>, Option<usize>),
    BoxStyle(String, Box<BoxDraft>),
    /// A line style, and the segment being changed.
    LineStyle(String, LineStyle, usize),
    BorderStyle(String, Box<Border>),
    FillStyle(String, FillLook),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct BoxDraft {
    spec: BoxSpec,
    /// Where the box is in the document, if it is being edited.
    at: Option<usize>,
    /// The style belongs to a paragraph or a page: the code stands at the start of the paragraph, and the
    /// cursor goes there, even if the macro attaches the box to something else (live WP 8.1).
    in_front: bool,
    /// Made by `TextBoxCreate`: the box is complete when its text is left.
    whole: bool,
    /// Names of the style, border and fill that were asked for. An empty name is none.
    style: Option<String>,
    border: Option<Option<String>>,
    fill: Option<Option<String>>,
    /// Width and height were both set.
    sized: (bool, bool),
    /// Face, size and color of an equation, if the macro set one of them.
    equation: Option<(Option<String>, Option<u16>, Option<[u8; 4]>)>,
    image: Vec<u8>,
    /// Name of the file, if it stays one.
    on_disk: Option<String>,
    content: Vec<Token>,
    caption: Vec<Token>,
    /// Colors of the fill, in front and behind.
    fill_colors: Option<[[u8; 4]; 2]>,
}

/// The place of the box that is being edited, if it is in the document already.
pub(crate) fn edited_box(draft: &Option<Draft>) -> Option<usize> {
    match draft {
        Some(Draft::Box(b)) => b.at,
        _ => None,
    }
}

/// For the commands that edit the text of a box: whether it is the caption, and the text there is.
pub(crate) fn text_to_edit(draft: &mut Option<Draft>, name: &str, doc: &mut Document) -> Option<(bool, Vec<Token>)> {
    let Some(Draft::Box(b)) = draft else { return None };
    let caption = match name {
        "boxtextedit" | "boxcontentedit" => false,
        "boxcaptionedit" => true,
        _ => return None,
    };
    if name == "boxtextedit" {
        b.spec.content = CONTENT_TEXT;
    }
    let now = if caption { &b.caption } else { &b.content };
    if !now.is_empty() {
        return Some((caption, now.clone()));
    }
    let pid = if caption { b.spec.caption_pid } else { b.spec.text_pid };
    if let Some(text) = Some(pid).filter(|p| *p != 0).and_then(|p| doc.subdocument_tokens(p)) {
        return Some((caption, text));
    }
    // A caption is written with the number and style of its kind; its text alone is made here.
    let text = if caption || b.spec.content == CONTENT_EQUATION { Vec::new() } else { doc.style_start(34) };
    Some((caption, text))
}

/// Whether the box is complete now that its text was left.
pub(crate) fn box_is_whole(draft: &Option<Draft>) -> bool {
    matches!(draft, Some(Draft::Box(b)) if b.whole)
}

pub(crate) fn take_text(draft: &mut Option<Draft>, text: Option<(bool, Vec<Token>)>) {
    if let (Some(Draft::Box(b)), Some((caption, tokens))) = (draft, text) {
        *(if caption { &mut b.caption } else { &mut b.content }) = tokens;
    }
}

/// Lower-case text of an argument, without the `!` of an enumeration.
fn word(args: &Args, at: usize) -> String {
    args.get(at).map(|a| a.1.as_string().trim_end_matches('!').to_ascii_lowercase()).unwrap_or_default()
}

/// A measure. Like WP, a number without a unit is in WP units when it cannot be inches.
fn measure(args: &Args, at: usize) -> Option<i32> {
    match &args.get(at)?.1 {
        MacroValue::Int(n) if n.abs() > 100 => Some((*n).clamp(-60_000, 60_000) as i32),
        v @ (MacroValue::Int(_) | MacroValue::Float(_)) => {
            Some((v.as_f64() * 1200.0).round().clamp(-60_000.0, 60_000.0) as i32)
        }
        _ => None,
    }
}

fn offset(args: &Args, at: usize) -> i16 {
    measure(args, at).unwrap_or(0).clamp(-32_768, 32_767) as i16
}

fn size(args: &Args, at: usize) -> Option<u16> {
    measure(args, at).map(|v| v.clamp(0, 0xFFFF) as u16)
}

/// A measure that is usually small, such as a thickness: a whole number here came from a measure with its
/// unit, which the reader of the macro has turned into WP units.
fn thin(args: &Args, at: usize) -> Option<u16> {
    match args.get(at)?.1 {
        MacroValue::Int(n) => Some(n.clamp(0, 0xFFFF) as u16),
        _ => size(args, at),
    }
}

fn number(args: &Args, at: usize, max: i64) -> u8 {
    args.get(at).map_or(0, |a| a.1.as_i64().clamp(0, max)) as u8
}

fn yes(args: &Args, at: usize) -> bool {
    word(args, at) != "no" && args.get(at).is_none_or(|a| a.1.as_string() != "0")
}

/// A factor in 16.16.
fn factor(args: &Args, at: usize, without: f64) -> i32 {
    part(args.get(at).map_or(without, |a| a.1.as_f64()))
}

fn part(v: f64) -> i32 {
    (v.clamp(-360.0, 360.0) * 65_536.0).round() as i32
}

fn turns(name: &str) -> u8 {
    match name {
        "degrees90" | "1" => 1,
        "degrees180" | "2" => 2,
        "degrees270" | "3" => 3,
        _ => 0,
    }
}

/// Position within the reference: left or top, right or bottom, center, full.
fn side(name: &str) -> Option<u8> {
    Some(match name {
        "left" | "top" => 0,
        "right" | "bottom" => 1,
        "center" => 2,
        "fullalign" | "full" | "baseline" => 3,
        _ => return None,
    })
}

fn set_bits(v: &mut u8, mask: u8, on: bool) {
    *v = if on { *v | mask } else { *v & !mask };
}

fn box_style(name: &str) -> i16 {
    match name.trim_end_matches("box") {
        "table" => STYLE_TABLE,
        "text" => STYLE_TEXT,
        "user" => STYLE_USER,
        "equation" => STYLE_EQUATION,
        "button" => STYLE_BUTTON,
        "watermarkimage" | "watermark" => STYLE_WATERMARK,
        "inlineequation" => STYLE_INLINE_EQUATION,
        _ => STYLE_FIGURE,
    }
}

/// Run a graphics command. `false`: not a command of this module.
pub(crate) fn run(draft: &mut Option<Draft>, name: &str, args: &Args, doc: &mut Document) -> bool {
    match name {
        // A ZIP code; the second argument allows a merge field, which is not supported.
        "barcodepostnet" => {
            let zip = args.first().map(|a| a.1.as_string()).unwrap_or_default();
            doc.insert_bar_code(&zip);
        }
        "hlinecreate" => doc.insert_graphics_line(&LineSpec::horizontal()),
        "vlinecreate" => doc.insert_graphics_line(&LineSpec::vertical()),
        "graphicslinecreate" => {
            let vertical = matches!(&*word(args, 0), "vertical" | "verticalline" | "1");
            let line = if vertical { LineSpec::vertical() } else { LineSpec::horizontal() };
            *draft = Some(Draft::Line(Box::new(line), None));
        }
        "graphicslineedit" | "graphicslineeditnext" => {
            let found = find_code(doc, name, args, |doc, i| doc.graphics_line_at(i).is_some());
            let line = found.and_then(|at| doc.graphics_line_at(at));
            *draft = line.map(|line| Draft::Line(Box::new(line), found));
        }
        "graphicslinedelete" => {
            if let Some(at) = find_code(doc, name, args, |doc, i| doc.graphics_line_at(i).is_some()) {
                doc.remove_code(at);
            }
        }
        "graphicslineend" => {
            if let Some(Draft::Line(line, at)) = draft.take_if(|d| matches!(d, Draft::Line(..))) {
                match at {
                    _ if word(args, 0) == "cancel" => {}
                    Some(at) => {
                        doc.set_graphics_line(at, &line);
                    }
                    None => doc.insert_graphics_line(&line),
                }
            }
        }
        "boxcreate" => {
            // The style as this document has it.
            let style = box_style(&word(args, 0));
            let look = box_style_name(style).and_then(|name| doc.box_style_look(name));
            let spec = look.unwrap_or_else(|| BoxSpec::system(style));
            let in_front = spec.general & 7 != 2;
            *draft = Some(Draft::Box(Box::new(BoxDraft { spec, in_front, ..BoxDraft::default() })));
        }
        // Their text follows; see `text_of_new_box`.
        "textboxcreate" | "equationcreate" if args.is_empty() => {
            let (kind, content) = if name == "textboxcreate" { ("Text", CONTENT_TEXT) } else { ("InlineEquation", CONTENT_EQUATION) };
            run(draft, "boxcreate", &[(None, MacroValue::Str(kind.into()))], doc);
            if let Some(Draft::Box(b)) = draft {
                b.spec.content = content;
                b.whole = name == "textboxcreate";
            }
        }
        "boxedit" | "boxeditnext" | "boxeditprevious" => {
            let found = find_code(doc, name, args, |doc, i| doc.box_at(i).is_some());
            *draft = found.and_then(|at| Some((at, doc.box_at(at)?))).map(|(at, spec)| {
                let sized = (spec.width.0 == 0, spec.height.0 == 0);
                Draft::Box(Box::new(BoxDraft { spec, sized, at: Some(at), ..BoxDraft::default() }))
            });
        }
        "boxdelete" => {
            if let Some(at) = find_code(doc, name, args, |doc, i| doc.box_at(i).is_some()) {
                doc.remove_code(at);
            }
        }
        _ if name.contains("style") && style_command(draft, name, args, doc) => {}
        "boxend" => {
            if let Some(Draft::Box(b)) = draft.take_if(|d| matches!(d, Draft::Box(_))) {
                if word(args, 0) != "cancel" {
                    match b.at {
                        Some(at) => b.replace(doc, at),
                        None => b.insert(doc),
                    }
                }
            }
        }
        // Commands that change a setting do nothing outside of Create and End.
        _ if name.starts_with("graphicsline") => {
            if let Some(Draft::Line(line, _)) = draft {
                line_command(line, name, args);
            }
        }
        _ if name.starts_with("box")
            || (matches!(name, "bordersetspacing" | "borderinsidespacing" | "borderoutsidespacing") && matches!(draft, Some(Draft::Box(_) | Draft::BoxStyle(..)))) =>
        {
            if let Some(Draft::Box(b) | Draft::BoxStyle(_, b)) = draft {
                b.command(name, args, doc);
            }
        }
        _ if name.starts_with("linesegment") => {
            if let Some(Draft::LineStyle(_, style, at)) = draft {
                segment_command(style, at, &name["linesegment".len()..], args);
            }
        }
        _ if name.starts_with("border") && matches!(draft, Some(Draft::BorderStyle(..))) => {
            if let Some(Draft::BorderStyle(_, b)) = draft {
                border_command(b, &name["border".len()..], args, doc);
            }
        }
        "fillcolors" if matches!(draft, Some(Draft::Box(_) | Draft::BoxStyle(..))) => {
            if let Some(Draft::Box(b) | Draft::BoxStyle(_, b)) = draft {
                b.fill_colors = Some([color(args, 0), color(args, 5)]);
            }
        }
        _ if name.starts_with("fill") && matches!(draft, Some(Draft::FillStyle(..))) => {
            if let Some(Draft::FillStyle(_, f)) = draft {
                fill_command(f, &name["fill".len()..], args);
            }
        }
        // Parts of a style outside of one do nothing, as in WP.
        "borderleftline" | "borderrightline" | "bordertopline" | "borderbottomline" | "bordercornerradius"
        | "borderdropshadow" | "borderinsidespacing" | "borderoutsidespacing" | "bordersetspacing" | "fillcolors"
        | "fillsetwpg2" | "fillsetgradient" => {}
        _ => return false,
    }
    true
}

/// The box or line a command means: by its number in the document, or the next or the one before the
/// cursor. Like WP, a number that does not exist means none.
fn find_code(doc: &Document, name: &str, args: &Args, is: impl Fn(&Document, usize) -> bool) -> Option<usize> {
    let all: Vec<usize> = graphics_codes(doc.tokens().iter()).into_iter().filter(|&i| is(doc, i)).collect();
    let cursor = doc.cursor();
    if name.ends_with("next") {
        return all.into_iter().find(|&i| i >= cursor);
    }
    if name.ends_with("previous") {
        return all.into_iter().rfind(|&i| i < cursor);
    }
    // The number is the last argument: `BoxDelete` names the kind of box first.
    let number = args.iter().rev().find_map(|a| if let MacroValue::Int(n) = a.1 { Some(n) } else { None })?;
    all.get(usize::try_from(number).ok()?.checked_sub(1)?).copied()
}

/// Create, Edit, End and Delete of the four kinds of styles. `false`: another command.
fn style_command(draft: &mut Option<Draft>, name: &str, args: &Args, doc: &mut Document) -> bool {
    let (sort, rest) = if let Some(rest) = name.strip_prefix("boxstyle") {
        (StyleSort::Box, rest)
    } else if let Some(rest) = name.strip_prefix("linestyle") {
        (StyleSort::Line, rest)
    } else if let Some(rest) = name.strip_prefix("borderstyle") {
        (StyleSort::Border, rest)
    } else if let Some(rest) = name.strip_prefix("fillstyle") {
        (StyleSort::Fill, rest)
    } else {
        return false;
    };
    let style = args.first().map(|a| a.1.as_string()).unwrap_or_default();
    match rest {
        "create" | "edit" => {
            *draft = Some(match sort {
                StyleSort::Box => {
                    let spec = doc.box_style_look(&style).unwrap_or_default();
                    let sized = (spec.width.0 == 0, spec.height.0 == 0);
                    Draft::BoxStyle(style, Box::new(BoxDraft { spec, sized, ..BoxDraft::default() }))
                }
                StyleSort::Line => {
                    let look = doc.line_style_look(&style).unwrap_or_else(|| LineSpec::horizontal().style);
                    Draft::LineStyle(style, look, 0)
                }
                StyleSort::Border => {
                    let look = doc.border_style_look(&style).or_else(|| doc.border_style_look("Single"));
                    Draft::BorderStyle(style, Box::new(look.unwrap_or_default()))
                }
                StyleSort::Fill => {
                    let start = FillLook { colors: [[0, 0, 0, 100], [255, 255, 255, 100]], kind: None };
                    Draft::FillStyle(style.clone(), doc.fill_style_look(&style).unwrap_or(start))
                }
            });
        }
        "name" => {
            if let Some(
                Draft::BoxStyle(old, _) | Draft::LineStyle(old, ..) | Draft::BorderStyle(old, _) | Draft::FillStyle(old, _),
            ) = draft
            {
                *old = style;
            }
        }
        "delete" => {
            doc.delete_graphics_style(sort, &style);
        }
        "end" => {
            let keep = !matches!(&*word(args, 0), "cancel" | "0");
            match draft.take() {
                _ if !keep => {}
                Some(Draft::BoxStyle(name, mut b)) => {
                    BoxDraft::named_looks(&b.border, &b.fill, &mut b.spec, doc);
                    doc.save_box_style(&name, &b.spec);
                }
                Some(Draft::LineStyle(name, style, _)) => {
                    doc.save_line_style(&name, &style);
                }
                Some(Draft::BorderStyle(name, border)) => {
                    doc.save_border_style(&name, &border);
                }
                Some(Draft::FillStyle(name, fill)) => {
                    doc.save_fill_style(&name, &fill);
                }
                other => *draft = other,
            }
        }
        _ => return false,
    }
    true
}

/// A color: a name (ignored), red, green, blue and shade from argument `at` on.
fn color(args: &Args, at: usize) -> [u8; 4] {
    let [r, g, b] = [1, 2, 3].map(|i| number(args, at + i, 255));
    [r, g, b, if args.len() > at + 4 { number(args, at + 4, 100) } else { 100 }]
}

fn segment_command(style: &mut LineStyle, at: &mut usize, name: &str, args: &Args) {
    let black = StyleLine { width: 0x10, gap: 0x10, rgb: [0; 3], dash: 0 };
    match name {
        "create" => {
            *at = usize::from(number(args, 0, 64)).min(style.lines.len());
            style.lines.insert(*at, black);
        }
        "edit" => *at = usize::from(number(args, 0, 64)).min(style.lines.len().saturating_sub(1)),
        "delete" => {
            let n = usize::from(number(args, 0, 64));
            if n < style.lines.len() && style.lines.len() > 1 {
                style.lines.remove(n);
            }
        }
        _ => {
            let Some(line) = style.lines.get_mut(*at) else { return };
            match name {
                "width" => line.width = thin(args, 0).unwrap_or(line.width),
                "spacing" => line.gap = thin(args, 0).unwrap_or(line.gap),
                // The set of dashes, and the number in it.
                "setwpg2" => line.dash = number(args, 1, 14),
                "color" => {
                    let [r, g, b, shade] = color(args, 0);
                    line.rgb = tint([r, g, b], shade);
                }
                _ => {}
            }
        }
    }
}

/// The line style an argument means: a name, one of WP's words, or its number.
fn line_style_of(args: &Args, at: usize, doc: &Document) -> Option<LineStyle> {
    let given = args.get(at)?;
    if let MacroValue::Int(n) = given.1 {
        return crate::line_styles::by_number(n).and_then(|name| doc.line_style_look(name));
    }
    let text = given.1.as_string();
    let known = crate::line_styles::names().find(|n| crate::line_styles::macro_name(n).eq_ignore_ascii_case(&text));
    let bare = text.trim_end_matches('!').to_ascii_lowercase();
    let known = known.or_else(|| {
        crate::line_styles::names()
            .find(|n| crate::line_styles::macro_name(n).trim_end_matches('!').eq_ignore_ascii_case(&bare))
    });
    doc.line_style_look(known.unwrap_or(&text))
}

fn border_command(b: &mut Border, name: &str, args: &Args, doc: &Document) {
    let sizes = |old: [u16; 4]| std::array::from_fn(|i| thin(args, i).unwrap_or(old[i]));
    match name {
        "leftline" => b.edges[0] = line_style_of(args, 0, doc),
        "rightline" => b.edges[1] = line_style_of(args, 0, doc),
        "topline" => b.edges[2] = line_style_of(args, 0, doc),
        "bottomline" => b.edges[3] = line_style_of(args, 0, doc),
        "cornerradius" => b.radius = thin(args, 0).unwrap_or(b.radius),
        // WP 8.1 stores them in the order left, right, top, bottom, whatever its help says.
        "insidespacing" => b.inside = sizes(b.inside),
        "outsidespacing" => b.outside = sizes(b.outside),
        "setspacing" => b.exact_spacing = yes(args, 0),
        "dropshadow" => {
            let corner = match &*word(args, 0) {
                "upperleft" | "1" => 1,
                "lowerleft" | "2" => 2,
                "lowerright" | "3" => 3,
                "upperright" | "4" => 4,
                _ => 0,
            };
            let [r, g, bl, shade] = color(args, 2);
            b.shadow = (corner, thin(args, 1).unwrap_or(120), tint([r, g, bl], shade));
        }
        _ => {}
    }
}

fn fill_command(f: &mut FillLook, name: &str, args: &Args) {
    match name {
        "colors" => f.colors = [color(args, 0), color(args, 5)],
        // The set of patterns, and the number in it.
        "setwpg2" => f.kind = Some(FillKind::Pattern(number(args, 1, 31))).filter(|k| *k != FillKind::Pattern(0)),
        // Shape; angle; place of the center in percent; how the steps are counted.
        "setgradient" => {
            let shape = match &*word(args, 0) {
                "radialgradient" | "1" => GradientShape::Radial,
                "rectangulargradient" | "2" => GradientShape::Rectangular,
                _ => GradientShape::Linear,
            };
            let part = |at| (u32::from(number(args, at, 100)) * 65_535 / 100) as u16;
            let degrees = args.get(1).map_or(0, |a| a.1.as_i64().rem_euclid(360)) as i16;
            f.kind = Some(FillKind::Gradient { shape, steps: 0, degrees, center: (part(2), part(3)) });
        }
        _ => {}
    }
}

fn line_command(l: &mut LineSpec, name: &str, args: &Args) {
    let first = word(args, 0);
    match &name["graphicsline".len()..] {
        "type" => {
            let vertical = first == "vertical";
            if vertical != l.vertical {
                // Live WP 8.1 begins with a horizontal line: its length stays, and the line gets an eighth of an
                // inch of space and stands at the top margin.
                let length = l.length;
                *l = if vertical { LineSpec::vertical() } else { LineSpec::horizontal() };
                if vertical {
                    (l.length, l.space, l.v_flags) = (length, [150, 0], 1);
                }
            }
        }
        "horizontalposition" => match side(&first) {
            Some(at) => l.h_flags = 1 | at << 2,
            None if first == "betweencolumns" => {
                l.h_flags = 2;
                l.column = number(args, 2, 64).max(1);
            }
            None => (l.h_flags, l.h_offset) = (0, offset(args, 1)),
        },
        "verticalposition" => match side(&first) {
            _ if first == "baseline" => l.v_flags = 2,
            Some(at) => l.v_flags = 1 | at << 2,
            None => (l.v_flags, l.v_offset) = (0, offset(args, 1)),
        },
        "length" => l.length = size(args, 0).unwrap_or(l.length),
        "thickness" => l.thickness = thin(args, 0).unwrap_or(l.thickness),
        "style" => {
            let text = args.first().map(|a| a.1.as_string()).unwrap_or_default();
            let number = args.first().and_then(|a| if let MacroValue::Int(n) = a.1 { Some(n) } else { None });
            let named = crate::line_styles::names().find(|n| {
                let word = crate::line_styles::macro_name(n);
                n.eq_ignore_ascii_case(&text) || word.trim_matches(|c| c == '!' || c == '"').eq_ignore_ascii_case(text.trim_end_matches('!'))
            });
            if let Some(name) = number.and_then(crate::line_styles::by_number).or(named) {
                let (color, own) = (l.rgb, l.style_color);
                l.set_style(name);
                if !own {
                    (l.rgb, l.style_color) = (color, false);
                }
            }
        }
        "usecolor" => l.style_color = yes(args, 0),
        "spacing" => l.space = [thin(args, 0).unwrap_or(0), thin(args, 1).unwrap_or(0)],
        // Name; red; green; blue; shade.
        "color" => {
            l.style_color = false;
            let c = [1, 2, 3].map(|i| number(args, i, 255));
            l.rgb = if args.len() > 4 { crate::native_graphics::tint(c, number(args, 4, 100)) } else { c };
        }
        _ => {}
    }
}

impl BoxDraft {
    fn insert(self, doc: &mut Document) {
        let mut spec = self.spec;
        let equation: String;
        let content = if self.on_disk.is_some() {
            None
        } else if !self.image.is_empty() {
            Some(NewContent::Image(&self.image))
        } else if self.content.is_empty() {
            None
        } else if spec.content == CONTENT_EQUATION {
            equation = self.content.iter().filter_map(Token::to_plain_text).collect();
            Some(NewContent::Equation(&equation))
        } else {
            Some(NewContent::Text(&self.content))
        };
        if self.sized == (true, false) {
            spec.height.0 = 1;
        } else if self.sized == (false, true) {
            spec.width.0 = 1;
        }
        Self::named_looks(&self.border, &self.fill, &mut spec, doc);
        spec.fill_colors = self.fill_colors.or(spec.fill_colors);
        if self.in_front {
            // Behind the boxes that are there already.
            let is_box = |i: usize| matches!(&doc.tokens()[i], Token::RawVariable(v) if v.group == 0xDF && v.subgroup < 3) || doc.tokens()[i].is_unseen_mark();
            let (start, end) = doc.line_token_bounds(doc.cursor());
            let place = (start..end).find(|&i| !is_box(i)).unwrap_or(end);
            doc.set_cursor(place);
        }
        doc.insert_box_spec(spec, content, &self.caption);
        if let Some(file) = &self.on_disk {
            let at = (0..doc.cursor()).rev().find(|&i| doc.box_at(i).is_some());
            at.map(|at| doc.set_box_picture_on_disk(at, file));
        }
        if let Some((face, size, color)) = self.equation {
            let at = (0..doc.cursor()).rev().find(|&i| doc.box_at(i).is_some());
            at.map(|at| doc.set_equation_font(at, face.as_deref(), size, color));
        }
    }

    /// Carry out the commands for the border and the fill. What was not named stays that of the style.
    fn named_looks(border: &Option<Option<String>>, fill: &Option<Option<String>>, spec: &mut BoxSpec, doc: &mut Document) {
        if let Some(name) = border {
            doc.border_into(spec, name.as_deref());
        }
        if let Some(name) = fill {
            doc.fill_into(spec, name.as_deref());
        }
    }

    /// Put the settings into the box at `at`.
    fn replace(self, doc: &mut Document, at: usize) {
        if let Some(name) = &self.style {
            doc.set_box_style_named(at, name);
        }
        if let Some(mut spec) = doc.box_at(at) {
            Self::named_looks(&self.border, &self.fill, &mut spec, doc);
            spec.fill_colors = self.fill_colors.or(spec.fill_colors);
            doc.change_box(at, |b| *b = spec);
        }
        if !self.image.is_empty() {
            match &self.on_disk {
                Some(file) => doc.set_box_picture_on_disk(at, file),
                None => doc.set_box_picture(at, Some(&self.image)),
            };
        } else if !self.content.is_empty() {
            doc.set_box_source(at, &self.content, self.spec.content == CONTENT_EQUATION);
        }
        if !self.caption.is_empty() {
            let text: String = self.caption.iter().filter_map(Token::to_plain_text).collect();
            doc.set_box_caption(at, &text);
        }
        if let Some((face, size, color)) = self.equation {
            doc.set_equation_font(at, face.as_deref(), size, color);
        }
        let new = self.spec;
        doc.change_box(at, |b| {
            *b = BoxSpec {
                style: b.style,
                style_pid: b.style_pid,
                content: b.content,
                image_pid: b.image_pid,
                text_pid: b.text_pid,
                equation_pid: b.equation_pid,
                native_size: b.native_size,
                caption_pid: b.caption_pid,
                border: b.border.clone(),
                border_pid: b.border_pid,
                fill: b.fill,
                fill_pid: b.fill_pid,
                fill_colors: b.fill_colors,
                fill_pattern: b.fill_pattern,
                shape: b.shape.clone(),
                equation_font: b.equation_font,
                equation_size: b.equation_size,
                equation_color: b.equation_color,
                ..new
            };
        });
    }

    fn command(&mut self, name: &str, args: &Args, doc: &mut Document) {
        let s = &mut self.spec;
        let first = word(args, 0);
        match name {
            // The text is taken over by `take_text`.
            "boxtexteditend" | "boxcaptioneditend" | "boxcontenteditend" => {}
            "boxcontenttype" => {
                s.content = match first.as_str() {
                    "text" => CONTENT_TEXT,
                    "image" => CONTENT_IMAGE,
                    "equation" => CONTENT_EQUATION,
                    _ => 0,
                }
            }
            // Mode; file name.
            "boximageretrieve" => {
                let file = args.last().map(|a| a.1.as_string()).unwrap_or_default();
                if let Ok(b) = std::fs::read(&file) {
                    self.image = b;
                    self.on_disk = (first == "leaveexternal").then_some(file);
                }
            }
            "boxattachto" => {
                let anchor = match first.as_str() {
                    "page" => 0,
                    "character" => 2,
                    _ => 1,
                };
                s.general = s.general & !7 | anchor;
                if anchor == 2 {
                    (s.h_flags, s.v_flags) = (1, 0x0D);
                } else if anchor == 1 {
                    s.v_flags = 1;
                }
            }
            "boxhorizontalalignment" => {
                let reference = if first == "aligncolumns" { 2 } else { 1 };
                s.h_flags = reference | side(&word(args, 1)).unwrap_or(0) << 2;
                s.h_offset = offset(args, 2);
                if reference == 2 {
                    let from = number(args, 3, 64).max(1);
                    s.columns = [from, number(args, 4, 64).max(from)];
                }
            }
            "boxhorizontalposition" => (s.h_flags, s.h_offset) = (0, offset(args, 0)),
            "boxverticalalignment" => {
                s.v_flags = s.v_flags & 0x20 | 1 | side(&first).unwrap_or(0) << 2;
                s.v_offset = offset(args, 1);
            }
            "boxverticalposition" => {
                s.v_flags = s.v_flags & 0x20 | u8::from(s.general & 7 != 0);
                s.v_offset = offset(args, 0);
            }
            "boxwidth" | "boxheight" => {
                let wide = name == "boxwidth";
                let (field, sized) =
                    if wide { (&mut s.width, &mut self.sized.0) } else { (&mut s.height, &mut self.sized.1) };
                match size(args, 0) {
                    Some(v) => (*field, *sized) = ((0, v.max(1)), true),
                    None => (field.0, *sized) = (1, false),
                }
            }
            "boxtextflow" => {
                let to = match first.as_str() {
                    "largestside" => 0,
                    "leftside" => 1,
                    "rightside" => 2,
                    "neitherside" => 3,
                    "columnar" => 4,
                    "bothsides" => 5,
                    _ => 6,
                };
                s.wrap = s.wrap & 0x10 | to;
            }
            "boxtextflowcontour" => set_bits(&mut s.wrap, 0x10, yes(args, 0)),
            "boxtextflowsquare" => set_bits(&mut s.wrap, 0x10, false),
            "boxpageoffset" => set_bits(&mut s.general, 8, yes(args, 0)),
            "boxoverlap" => set_bits(&mut s.general, 0x10, yes(args, 0)),
            "boxchangelineheight" => set_bits(&mut s.v_flags, 0x20, !yes(args, 0)),
            "boxcontentposition" => {
                let align = |at: usize| side(&word(args, at)).unwrap_or(0).min(2);
                s.content_align = s.content_align & 0x10 | align(0) | align(1) << 2;
            }
            "boxcontentpreserveaspectratio" => set_bits(&mut s.content_align, 0x10, !yes(args, 0)),
            "boxtextangle" => {
                s.text_turns = turns(&first);
            }
            // Side; place at the border; alignment; offset.
            "boxcaptionposition" => {
                let edge = match first.as_str() {
                    "left" => 0,
                    "right" => 1,
                    "top" => 2,
                    _ => 3,
                };
                let place = match word(args, 1).as_str() {
                    "insideborder" => 1,
                    "onborder" => 2,
                    _ => 0,
                };
                s.caption_flags = edge | place << 2 | side(&word(args, 2)).unwrap_or(0).min(2) << 4;
                s.caption_offset = offset(args, 3);
            }
            "boxcaptionformatting" => {
                s.caption_width = match size(args, 0) {
                    Some(v) => (0, v),
                    None => (2, 0xFFFF),
                }
            }
            "bordersetspacing" => {
                if let Some(b) = &mut s.border {
                    b.exact_spacing = !yes(args, 0);
                }
            }
            "borderinsidespacing" | "borderoutsidespacing" => {
                if let Some(b) = s.border.as_mut().filter(|b| b.exact_spacing) {
                    let values = [0, 1, 2, 3].map(|i| size(args, i).unwrap_or(0));
                    *(if name == "borderinsidespacing" { &mut b.inside } else { &mut b.outside }) = values;
                }
            }
            "boxborder" | "boxfill" => {
                // A name of a style, its number, or one of WP's words.
                let given = args.first().map(|a| &a.1);
                let text = given.map(MacroValue::as_string).unwrap_or_default();
                let number = if let Some(MacroValue::Int(n)) = given { Some(*n) } else { None };
                let border = name == "boxborder";
                let sort = if border { StyleSort::Border } else { StyleSort::Fill };
                let bare = text.trim_end_matches('!').replace(' ', "").to_ascii_lowercase();
                let by_number = number.and_then(|n| {
                    if border {
                        crate::border_styles::BorderStyle::by_macro_number(n).map(|s| s.name)
                    } else {
                        crate::border_styles::FillStyle::by_macro_number(n).map(|s| s.name)
                    }
                });
                let names = doc.graphics_style_names(sort);
                let same = |n: &&String| {
                    let plain = n.replace(' ', "").to_ascii_lowercase();
                    plain == bare || format!("{plain}border") == bare || format!("{plain}fill") == bare
                };
                let found = by_number.map(str::to_string).or_else(|| names.iter().find(same).cloned());
                // Live WP 8.1 ties a figure box to the paragraph again here, when its look changes.
                let same = border && found.as_deref() == Some("Single");
                if s.style == STYLE_FIGURE && s.general & 7 == 0 && !same {
                    s.general |= 1;
                }
                *(if border { &mut self.border } else { &mut self.fill }) = Some(found);
            }
            "boxchangestyle" => {
                let text = args.first().map(|a| a.1.as_string()).unwrap_or_default();
                let words = ["Figure", "Table", "Text Box", "User", "Equation", "Button", "Watermark", "Inline Equation"];
                let number = args.first().and_then(|a| if let MacroValue::Int(n) = a.1 { usize::try_from(n).ok() } else { None });
                let known = number.or_else(|| text.ends_with('!').then(|| usize::from(box_style(&first).unsigned_abs())));
                let name = known.and_then(|n| words.get(n)).map_or(text, |w| w.to_string());
                // A new box starts again with the settings of the other style.
                match doc.box_style_look(&name).filter(|_| self.at.is_none()) {
                    Some(look) => *s = BoxSpec { content: if s.content == 0 { look.content } else { s.content }, ..look },
                    None => self.style = Some(name),
                }
            }
            "boxcounter" => {
                s.counter = match first.as_str() {
                    "figurecounter" | "1" => 0x81,
                    "tableboxcounter" | "2" => 0x82,
                    "textboxcounter" | "3" => 0x83,
                    "userboxcounter" | "4" => 0x84,
                    "equationcounter" | "5" => 0x85,
                    _ => 0,
                }
            }
            "boxequationfont" | "boxequationfontsize" | "boxequationcolor" => {
                let now = (doc.equation_face(s), Some(s.equation_size).filter(|n| *n > 0), s.equation_color);
                let font = self.equation.get_or_insert(now);
                match name {
                    "boxequationfont" => font.0 = args.first().map(|a| a.1.as_string()).filter(|n| !n.is_empty()),
                    "boxequationfontsize" => {
                        let points = args.first().map_or(0.0, |a| a.1.as_f64());
                        // A measure with its unit is in WP units here.
                        let size = if points > 200.0 { points * 3.0 } else { points * 50.0 };
                        font.1 = Some(size.clamp(0.0, 36_000.0) as u16).filter(|n| *n > 0);
                    }
                    _ => font.2 = Some(color(args, 0)),
                }
            }
            "boxcaptionrotation" => s.caption_turns = turns(&first),
            "boximagerotate" => {
                let degrees = args.first().map_or(0.0, |a| a.1.as_f64()).rem_euclid(360.0);
                s.turn = part(degrees);
            }
            "boximagescaling" => s.scale = (factor(args, 0, 1.0), factor(args, 1, 1.0)),
            "boximagemove" => s.shift = (factor(args, 0, 0.0), factor(args, 1, 0.0)),
            "boximagebrightness" => s.brightness = factor(args, 0, 0.0).clamp(-65_536, 65_536),
            "boximagecontrast" => s.contrast = factor(args, 0, 0.0).clamp(-65_536, 65_536),
            "boximageblackwhitethreshold" => s.threshold = number(args, 0, 255).max(1),
            "boximageflipx" => set_bits(&mut s.image_flags, 0x80, yes(args, 0)),
            "boximageflipy" => set_bits(&mut s.image_flags, 0x40, yes(args, 0)),
            "boximageinvertcolors" => set_bits(&mut s.image_flags, 4, yes(args, 0)),
            "boximagemonochrome" => set_bits(&mut s.image_flags, 8, yes(args, 0)),
            "boximageshowbackground" => set_bits(&mut s.image_flags, 0x10, yes(args, 0)),
            "boximagefill" => {
                s.image_flags = s.image_flags & !3 | match first.as_str() {
                    "transparent" | "1" => 1,
                    "white" | "2" => 2,
                    _ => 0,
                }
            }
            _ => {}
        }
    }
}
