//! WP's macro commands for graphics boxes and lines (`BoxCreate`..`BoxEnd`,
//! `GraphicsLineCreate`..`GraphicsLineEnd`, `HLineCreate`, `VLineCreate`).

use crate::codes::Token;
use crate::document::Document;
use crate::macro_engine::MacroValue;
use crate::native_graphics::*;

type Args = [(Option<String>, MacroValue)];

/// The box or line that is being made.
#[derive(Debug, Clone)]
pub(crate) enum Draft {
    Box(Box<BoxDraft>),
    Line(LineSpec),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct BoxDraft {
    spec: BoxSpec,
    /// Width and height were both set.
    sized: (bool, bool),
    image: Vec<u8>,
    content: Vec<Token>,
    caption: Vec<Token>,
    /// Where the text that is being edited starts in the document, and whether it is the caption.
    editing: Option<(usize, bool)>,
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

fn number(args: &Args, at: usize, max: i64) -> u8 {
    args.get(at).map_or(0, |a| a.1.as_i64().clamp(0, max)) as u8
}

fn yes(args: &Args, at: usize) -> bool {
    word(args, at) != "no" && args.get(at).is_none_or(|a| a.1.as_string() != "0")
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
        "hlinecreate" => doc.insert_graphics_line(&LineSpec::horizontal()),
        "vlinecreate" => doc.insert_graphics_line(&LineSpec::vertical()),
        "graphicslinecreate" => {
            let line = if word(args, 0) == "vertical" { LineSpec::vertical() } else { LineSpec::horizontal() };
            *draft = Some(Draft::Line(line));
        }
        "graphicslineend" => {
            if let Some(Draft::Line(line)) = draft.take_if(|d| matches!(d, Draft::Line(_))) {
                if word(args, 0) != "cancel" {
                    doc.insert_graphics_line(&line);
                }
            }
        }
        "boxcreate" => {
            let spec = BoxSpec::system(box_style(&word(args, 0)));
            *draft = Some(Draft::Box(Box::new(BoxDraft { spec, ..BoxDraft::default() })));
        }
        "boxend" => {
            if let Some(Draft::Box(mut b)) = draft.take_if(|d| matches!(d, Draft::Box(_))) {
                b.end_edit(doc);
                if word(args, 0) != "cancel" {
                    b.insert(doc);
                }
            }
        }
        // Commands that change a setting do nothing outside of Create and End.
        _ if name.starts_with("graphicsline") => {
            if let Some(Draft::Line(line)) = draft {
                line_command(line, name, args);
            }
        }
        _ if name.starts_with("box")
            || name == "substructureexit"
            || (matches!(name, "bordersetspacing" | "borderinsidespacing" | "borderoutsidespacing") && matches!(draft, Some(Draft::Box(_)))) =>
        {
            if let Some(Draft::Box(b)) = draft {
                b.command(name, args, doc);
            }
        }
        _ => return false,
    }
    true
}

fn line_command(l: &mut LineSpec, name: &str, args: &Args) {
    let first = word(args, 0);
    match &name["graphicsline".len()..] {
        "type" => {
            let vertical = first == "vertical";
            if vertical != l.vertical {
                *l = if vertical { LineSpec::vertical() } else { LineSpec::horizontal() };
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
        "thickness" => l.thickness = size(args, 0).unwrap_or(l.thickness),
        "spacing" => l.space = [size(args, 0).unwrap_or(0), size(args, 1).unwrap_or(0)],
        // Name; red; green; blue; shade.
        "color" => {
            let c = [1, 2, 3].map(|i| number(args, i, 255));
            l.rgb = if args.len() > 4 { crate::native_graphics::tint(c, number(args, 4, 100)) } else { c };
        }
        _ => {}
    }
}

impl BoxDraft {
    fn end_edit(&mut self, doc: &mut Document) {
        let Some((start, caption)) = self.editing.take() else { return };
        let end = doc.cursor();
        if start >= end {
            return;
        }
        let tokens = (start..end).filter_map(|i| doc.tokens().get(i).cloned()).collect();
        doc.delete_range(start, end);
        *(if caption { &mut self.caption } else { &mut self.content }) = tokens;
    }

    fn insert(self, doc: &mut Document) {
        let mut spec = self.spec;
        let equation: String;
        let content = if !self.image.is_empty() {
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
        doc.insert_box_spec(spec, content, &self.caption);
    }

    fn command(&mut self, name: &str, args: &Args, doc: &mut Document) {
        let s = &mut self.spec;
        let first = word(args, 0);
        match name {
            "boxtextedit" | "boxcontentedit" => {
                if name == "boxtextedit" {
                    s.content = CONTENT_TEXT;
                }
                self.end_edit(doc);
                self.editing = Some((doc.cursor(), false));
            }
            "boxcaptionedit" => {
                self.end_edit(doc);
                self.editing = Some((doc.cursor(), true));
            }
            "boxtexteditend" | "boxcaptioneditend" | "boxcontenteditend" | "substructureexit" => self.end_edit(doc),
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
                if let Some(b) = args.last().and_then(|a| std::fs::read(a.1.as_string()).ok()) {
                    self.image = b;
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
            "boxpageoffset" => set_bits(&mut s.general, 8, yes(args, 0)),
            "boxoverlap" => set_bits(&mut s.general, 0x10, yes(args, 0)),
            "boxchangelineheight" => set_bits(&mut s.v_flags, 0x20, !yes(args, 0)),
            "boxcontentposition" => {
                let align = |at: usize| side(&word(args, at)).unwrap_or(0).min(2);
                s.content_align = s.content_align & 0x10 | align(0) | align(1) << 2;
            }
            "boxcontentpreserveaspectratio" => set_bits(&mut s.content_align, 0x10, !yes(args, 0)),
            "boxtextangle" => {
                s.text_turns = match first.as_str() {
                    "degrees90" => 1,
                    "degrees180" => 2,
                    "degrees270" => 3,
                    _ => 0,
                }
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
            "boxborder" if first == "none" => s.border = None,
            "boxborder" if first == "single" => {
                let line = Some(LineStyle::system(0));
                s.border.get_or_insert_default().edges = std::array::from_fn(|_| line.clone());
            }
            _ => {}
        }
    }
}
