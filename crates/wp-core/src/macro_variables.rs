//! WP 8.1's system variables (`?Page`, `?LeftCode`, `?FontBold` and so on). What each one gives was
//! read in the live program in an empty document, in text, among formatting, in a table and in a
//! note (docs/re/10-macros-and-preferences.md).

use crate::codes::{Attribute, HeaderFooterOccurrence, NoteKind, PageNumberMethod, PageNumberPosition, Token};
use crate::dates::DateTime;
use crate::document::Document;
use crate::layout::{CaretFormat, DocumentLayout, FallbackMetrics, LayoutOptions};
use crate::macro_engine::{MacroHost, MacroValue};
use crate::macro_measure::MeasureUnit;
use std::sync::Arc;

/// What the macro itself knows and the document does not.
pub(crate) struct Around<'a> {
    /// Inside a note, a header, a style and so on.
    pub in_part: bool,
    /// Number of the note the macro is inside of.
    pub note: Option<(NoteKind, u32)>,
    pub typeover: bool,
    pub search: &'a str,
    pub replace: &'a str,
    /// The place of the box that is being edited.
    pub edited_box: Option<usize>,
}

fn number(n: impl Into<i64>) -> MacroValue {
    MacroValue::Int(n.into())
}

fn flag(on: bool) -> MacroValue {
    MacroValue::Int(i64::from(on))
}

/// Measurements are given in inches.
fn inches(wpu: i32) -> MacroValue {
    MacroValue::Measure(f64::from(wpu) / 1200.0, MeasureUnit::Inches)
}

/// The value WP uses for a code in `?LeftCode` and `?RightCode`: the first byte of a code of one byte,
/// with the subgroup above it for the longer ones, and 0 for a character. The codes of line, page
/// and cell ends count as the one-byte codes they stand for.
pub(crate) fn code_number(token: &Token) -> i64 {
    let pair = |first: u8, sub: u8| match first {
        0xD0 if sub < 0x20 => 0xD0 - i64::from(sub),
        _ => i64::from(first) | i64::from(sub) << 8,
    };
    match token {
        Token::Char(_) | Token::ExtendedChar { .. } | Token::HardSpace => 0,
        Token::HardReturn => 0xCC,
        Token::SoftReturn => 0xCF,
        Token::HardPage => 0xC7,
        Token::Tab => pair(0xE0, 0x11),
        Token::AttrOn(a) => pair(0xF2, a.to_wpd_code()),
        Token::AttrOff(a) => pair(0xF3, a.to_wpd_code()),
        Token::MarginLeft(_) => pair(0xD2, 0x00),
        Token::MarginRight(_) => pair(0xD2, 0x01),
        Token::MarginTop(_) => pair(0xD1, 0x00),
        Token::MarginBottom(_) => pair(0xD1, 0x01),
        Token::RawSingleByte(b) => i64::from(*b),
        Token::RawFixed { code, payload } => pair(*code, payload.first().copied().unwrap_or(0)),
        Token::RawVariable(v) => pair(v.group, v.subgroup),
    }
}

/// The token before or behind the cursor, without the marks that WP keeps for itself.
fn beside(doc: &Document, left: bool) -> Option<Token> {
    let (at, min) = (doc.cursor(), doc.min_cursor());
    let shown = |t: &Token| !t.is_unseen_mark();
    if left {
        doc.tokens().iter_range(min.min(at)..at).rev().find(|t| shown(t)).cloned()
    } else {
        doc.tokens().iter_range(at..doc.tokens().len()).find(|t| shown(t)).cloned()
    }
}

fn character(token: Option<Token>) -> MacroValue {
    let text = token.filter(|t| code_number(t) == 0).and_then(|t| t.to_plain_text());
    MacroValue::Str(text.map(String::from).unwrap_or_default())
}

fn attribute(name: &str) -> Option<Attribute> {
    Some(match name {
        "extralarge" => Attribute::ExtraLarge,
        "verylarge" => Attribute::VeryLarge,
        "large" => Attribute::Large,
        "small" => Attribute::SmallPrint,
        "fine" => Attribute::FinePrint,
        "superscript" => Attribute::Superscript,
        "subscript" => Attribute::Subscript,
        "outline" => Attribute::Outline,
        "italics" => Attribute::Italic,
        "shadow" => Attribute::Shadow,
        "redline" => Attribute::Redline,
        "doubleunderline" => Attribute::DoubleUnderline,
        "bold" => Attribute::Bold,
        "strikeout" => Attribute::Strikeout,
        "underline" => Attribute::Underline,
        "smallcaps" => Attribute::SmallCaps,
        _ => return None,
    })
}

fn layout(host: &dyn MacroHost) -> Arc<DocumentLayout> {
    host.laid_out().unwrap_or_else(|| {
        Arc::new(crate::layout::layout_document_pages(host.document(), &FallbackMetrics, &LayoutOptions::default()))
    })
}

fn occurrence(on: Option<HeaderFooterOccurrence>) -> MacroValue {
    number(on.map_or(0, HeaderFooterOccurrence::to_wpd_code))
}

fn method(m: PageNumberMethod) -> MacroValue {
    number(match m {
        PageNumberMethod::Arabic => 0,
        PageNumberMethod::LowerAlpha => 1,
        PageNumberMethod::UpperAlpha => 2,
        PageNumberMethod::LowerRoman => 3,
        PageNumberMethod::UpperRoman => 4,
    })
}

/// A folder with a stroke at its end, as WP gives them.
fn folder(path: &str) -> MacroValue {
    let end = if path.is_empty() || path.ends_with('/') || path.ends_with('\\') { "" } else { "/" };
    MacroValue::Str(format!("{path}{end}"))
}

fn notes_before(doc: &Document, kind: NoteKind) -> i64 {
    let of_kind = |t: &Token| matches!(t, Token::RawVariable(v) if v.note_on().is_some_and(|n| n.0 == kind));
    doc.tokens().iter_range(doc.min_cursor().min(doc.cursor())..doc.cursor()).filter(|t| of_kind(t)).count() as i64
}

/// The value of the system variable `name`, in small letters and without its question mark. `None`:
/// this program does not have it.
pub(crate) fn value(name: &str, host: &dyn MacroHost, around: &Around) -> Option<MacroValue> {
    let doc = host.document();
    let format = || CaretFormat::at(doc, doc.cursor());
    let table = || doc.table_context_at_cursor();
    let now = || host.fixed_date().and_then(DateTime::parse).unwrap_or_else(DateTime::now);
    let files = &host.preferences().files;
    let numbered = |kind: NoteKind| match around.note {
        Some((inside, n)) if inside == kind => number(n),
        _ => number(notes_before(doc, kind)),
    };
    if let Some(attr) = name.strip_prefix("font").and_then(attribute) {
        // The bit of the attribute, or 0.
        let bit = 1_i64 << attr.to_wpd_code();
        return Some(number(if doc.is_attribute_active(attr) { bit } else { 0 }));
    }
    Some(match name {
        "leftcode" => number(beside(doc, true).map_or(0, |t| code_number(&t))),
        "rightcode" => number(beside(doc, false).map_or(0, |t| code_number(&t))),
        "leftchar" => character(beside(doc, true)),
        "rightchar" => character(beside(doc, false)),
        "docblank" => flag(doc.tokens().len() <= doc.min_cursor()),
        "docchanged" | "docmodified" => flag(host.document_changed()),
        "docnumber" => number(host.document_number()),
        "substructure" => flag(around.in_part),
        "intable" | "tableintable" | "betweentablecodes" => flag(table().is_some()),
        "cell" => table().map_or(number(0), |t| MacroValue::Str(format!("{}{}", crate::macro_engine::col_idx_to_letters(t.col), t.row + 1))),
        "row" => number(table().map_or(0, |t| t.row as i64 + 1)),
        "column" => number(table().map_or(0, |t| t.col as i64 + 1)),
        "tablelastcell" => flag(table().is_some_and(|t| t.row + 1 == t.num_rows && t.col + 1 == t.num_cols)),
        "currenttablename" => table().map_or(number(0), |t| MacroValue::Str(t.table_name)),
        "footnote" => numbered(NoteKind::Footnote),
        "endnote" => numbered(NoteKind::Endnote),
        "page" | "pagenumberingvalue" => number(layout(host).cursor.map_or(1, |c| c.displayed_page_number)),
        "totalpages" => number(layout(host).pages.len() as i64),
        "line" => inches(layout(host).cursor.map_or(doc.page().margin_top.0, |c| c.cursor.y_top_wpu)),
        "position" => inches(layout(host).cursor.map_or(doc.page().margin_left.0, |c| c.cursor.x_wpu)),
        "paperlength" => inches(format().page_size().1),
        "paperwidth" => inches(format().page_size().0),
        "marginleft" => inches(format().margins()[0]),
        "marginright" => inches(format().margins()[1]),
        "margintop" => inches(format().margins()[2]),
        "marginbottom" => inches(format().margins()[3]),
        // The edges that WP's printer cannot reach; the same for every document.
        "unprintableleftmargin" => MacroValue::Measure(0.29, MeasureUnit::Inches),
        "unprintablebottommargin" => MacroValue::Measure(0.22, MeasureUnit::Inches),
        "unprintablerightmargin" | "unprintabletopmargin" => MacroValue::Measure(0.25, MeasureUnit::Inches),
        "font" => MacroValue::Str(format().family().to_string()),
        "fontsize" => number((i64::from(format().size_50pt()) + 1) / 3),
        "documentfont" => MacroValue::Str(CaretFormat::at(doc, 0).family().to_string()),
        "justification" => number(doc.justification_code_at(doc.cursor()).unwrap_or(0)),
        "linespacing" => MacroValue::Float(f64::from(format().line_spacing_fp16()) / 65_536.0),
        "textcolorred" => number(format().text_color()[0]),
        "textcolorgreen" => number(format().text_color()[1]),
        "textcolorblue" => number(format().text_color()[2]),
        "columns" | "textcolumns" => number(format().column_count().max(1)),
        "centercurrentpage" => flag(format().centers_page().0),
        "centerpages" => flag(format().centers_page().1),
        "widoworphan" => flag(format().keeps_widows()),
        "hyphenation" => flag(format().hyphenates()),
        "kerning" => flag(doc.kerning_at_cursor()),
        "headeraoccur" => occurrence(format().header_occurrence(0)),
        "headerboccur" => occurrence(format().header_occurrence(1)),
        "footeraoccur" => occurrence(format().header_occurrence(2)),
        "footerboccur" => occurrence(format().header_occurrence(3)),
        "watermarkaoccur" | "watermarkboccur" => {
            let sub = if name == "watermarkaoccur" { 4 } else { 5 };
            occurrence(doc.tokens().iter_range(0..doc.cursor()).rev().find_map(|t| match t {
                Token::RawVariable(v) if v.subgroup == sub => v.watermark_def().map(|d| d.1),
                _ => None,
            }))
        }
        "pagenumberposition" => number(match format().page_numbers().0 {
            PageNumberPosition::None => 0,
            PageNumberPosition::TopLeft => 1,
            PageNumberPosition::TopCenter => 2,
            PageNumberPosition::TopRight => 3,
            PageNumberPosition::AlternatingTop => 4,
            PageNumberPosition::BottomLeft => 5,
            PageNumberPosition::BottomCenter => 6,
            PageNumberPosition::BottomRight => 7,
            PageNumberPosition::AlternatingBottom => 8,
        }),
        "pagenumberingon" => flag(format().page_numbers().0 != PageNumberPosition::None),
        "pagenumbermethod" => method(format().page_numbers().1),
        "linenumbering" => flag(doc.line_numbering_at_cursor().is_some_and(|n| n.on)),
        "language" => MacroValue::Str(doc.writing_at(doc.cursor()).language.iter().map(|b| char::from(*b)).collect()),
        "currentword" => {
            let (from, to) = doc.word_bounds_at(doc.cursor());
            MacroValue::Str(doc.plain_text_range(from, to))
        }
        "selectedtextsize" => {
            let at = doc.cursor();
            let text = host.selection_anchor().map_or(0, |a| doc.plain_text_range(a.min(at), a.max(at)).encode_utf16().count() * 2);
            number(text as i64)
        }
        "searchstring" => MacroValue::Str(around.search.to_string()),
        "replacestring" => MacroValue::Str(around.replace.to_string()),
        "typeoveractive" => flag(around.typeover),
        // The box that is edited, or the next one that is made.
        "boxnumber" => {
            let end = around.edited_box.unwrap_or(doc.cursor());
            let all = crate::native_graphics::graphics_codes(doc.tokens().iter());
            number(all.iter().filter(|i| **i < end && doc.box_at(**i).is_some()).count() as i64 + 1)
        }
        "boxcount" | "graphicslinecount" => {
            let boxes = name == "boxcount";
            let all = crate::native_graphics::graphics_codes(doc.tokens().iter());
            let wanted = |i: &usize| if boxes { doc.box_at(*i).is_some() } else { doc.graphics_line_at(*i).is_some() };
            number(all.iter().filter(|i| wanted(i)).count() as i64)
        }
        "datemonth" => number(now().month),
        "dateday" => number(now().day),
        "dateyear" => number(now().year),
        "dateweekday" => MacroValue::Str(now().weekday_name().to_string()),
        "timehour" => number(now().hour),
        "timeminute" => number(now().minute),
        "timesecond" => number(now().second),
        "majorversion" => number(6),
        "minorversion" | "interimversion" => number(0),
        "macroplaying" | "macroexecute" => number(1),
        "macrorecord" => number(0),
        "pathbackup" => folder(&files.backup_dir),
        "pathdocument" => folder(&files.default_dir),
        "pathmacros" => folder(&files.macros_dir),
        "pathmacrossupplemental" => folder(&files.supplemental_macros_dir),
        "pathtemplate" => folder(&files.styles_dir),
        // Nothing is kept beside the program or for its pictures; WP gives an empty text for such a place.
        "pathgraphics" | "pathgraphicssupplemental" | "pathprogram" | "pathshared" => MacroValue::Str(String::new()),
        "pathcurrent" => {
            MacroValue::Str(std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default())
        }
        "defaultdocumentextension" => MacroValue::Str(files.default_extension.clone()),
        _ => return None,
    })
}
