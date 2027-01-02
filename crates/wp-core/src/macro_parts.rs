//! Macro commands that work inside something else than the text: a note, a header, a comment, a
//! watermark, a full form, or the contents of a style. WP calls these places substructures. The
//! commands after `FootnoteCreate ()` type into the note until `SubstructureExit ()`, and those
//! between `StyleEditBegin` and `StyleEditEnd` change the style (docs/re/40-tools-menu.md).

use crate::codes::{HeaderFooterKind, HeaderFooterOccurrence, NoteKind, Token};
use crate::document::Document;
use crate::macro_engine::{MacroHost, MacroValue};
use crate::macro_format::Args;
use crate::style_contents::EditedStyle;

enum Place {
    /// The code at this token.
    Code(usize),
    Style(EditedStyle),
    /// The text of the box that is being made, or its caption.
    Box { caption: bool },
}

/// The text of a box that the macro has left, and whether it is the caption.
pub(crate) type BoxText = (bool, Vec<Token>);

/// The document that waits while the macro works in a part of it.
pub(crate) struct Part {
    outer: Document,
    anchor: Option<usize>,
    place: Place,
}

impl Part {
    /// The kind and the number of the note this part is.
    pub(crate) fn note(&self) -> Option<(NoteKind, u32)> {
        let Place::Code(at) = self.place else { return None };
        let kind = |t: &Token| match t {
            Token::RawVariable(v) => v.note_on().map(|n| n.0),
            _ => None,
        };
        let this = self.outer.tokens().get(at).and_then(|t| kind(&t))?;
        let all = self.outer.tokens().iter_range(self.outer.min_cursor().min(at)..at + 1);
        Some((this, all.filter(|t| kind(t) == Some(this)).count() as u32))
    }
}

fn enter(parts: &mut Vec<Part>, host: &mut dyn MacroHost, place: Place) -> bool {
    let inner = match &place {
        Place::Code(at) => host.document().part_document(*at, false).map(|p| p.2),
        Place::Style(style) => host.document().style_document(*style),
        Place::Box { .. } => None,
    };
    let Some(mut inner) = inner else { return false };
    // In front of the text of a note but behind its number, and in front of the codes of a style.
    match &place {
        Place::Code(at) => {
            let numbered = matches!(host.document().tokens().get(*at).as_deref(), Some(Token::RawVariable(v)) if v.note_on().is_some());
            inner.move_cursor_text_start(numbered);
        }
        Place::Box { .. } => inner.move_cursor_doc_end(),
        Place::Style(_) => _ = inner.set_cursor(0),
    }
    enter_document(parts, host, place, inner);
    true
}

fn enter_document(parts: &mut Vec<Part>, host: &mut dyn MacroHost, place: Place, inner: Document) {
    let anchor = host.selection_anchor();
    host.set_selection_anchor(None);
    let outer = std::mem::replace(host.document_mut(), inner);
    parts.push(Part { outer, anchor, place });
}

/// Go into the text of a box or its caption, which now is `text`.
pub(crate) fn enter_box(parts: &mut Vec<Part>, host: &mut dyn MacroHost, caption: bool, text: Vec<Token>) {
    let doc = host.document();
    let inner = Document::of_part(doc.wpd_prefix().cloned(), text, *doc.page());
    enter_document(parts, host, Place::Box { caption }, inner);
}

pub(crate) fn in_box(parts: &[Part]) -> bool {
    matches!(parts.last(), Some(Part { place: Place::Box { .. }, .. }))
}

/// Go back to the text, with or without the changes.
pub(crate) fn leave(parts: &mut Vec<Part>, host: &mut dyn MacroHost, keep: bool, text: &mut Option<BoxText>) -> bool {
    let Some(part) = parts.pop() else { return false };
    let inner = std::mem::replace(host.document_mut(), part.outer);
    host.set_selection_anchor(part.anchor);
    if keep {
        match part.place {
            Place::Code(at) => drop(host.document_mut().set_part_document(at, false, &inner)),
            Place::Box { caption } => {
                let mut tokens: Vec<Token> = inner.tokens().iter().cloned().collect();
                let held = |p: &crate::wpd::prefix::WpdPrefix| inner.wpd_prefix().is_none_or(|e| p.holds_packets_of(e, &tokens));
                if !host.document().wpd_prefix().is_some_and(held) {
                    if let Some(source) = inner.wpd_prefix() {
                        host.document_mut().wpd_prefix_for_edit().adopt_packets(source, &mut tokens);
                    }
                }
                *text = Some((caption, tokens));
            }
            Place::Style(style) => {
                // The codes of the document's own style stand in front of the text.
                let behind = host.document().tokens().len() - host.document().cursor();
                host.document_mut().set_style_document(style, &inner);
                let end = host.document().tokens().len();
                host.document_mut().set_cursor(end.saturating_sub(behind));
            }
        }
    }
    true
}

/// The code before the cursor that holds a part: the one that was just made.
fn code_before_cursor(doc: &Document) -> Option<usize> {
    (0..doc.cursor()).rev().take(64).find(|&at| doc.part_at(at, false).is_some())
}

/// The note with this number, counted from the start of the text; without a number the last one in
/// front of the cursor, as in live WP 8.1.
fn find_note(doc: &Document, kind: NoteKind, number: &str) -> Option<usize> {
    use crate::part_text::PartKind;
    let wanted = match kind {
        NoteKind::Footnote => PartKind::Footnote,
        NoteKind::Endnote => PartKind::Endnote,
    };
    let notes: Vec<usize> = (doc.min_cursor()..doc.tokens().len()).filter(|&i| doc.part_at(i, false).is_some_and(|p| p.0 == wanted)).collect();
    if number.trim().is_empty() {
        return notes.iter().copied().rfind(|&i| i < doc.cursor());
    }
    notes.get(number.trim().parse::<usize>().ok()?.checked_sub(1)?).copied()
}

/// Carry out a command that enters or leaves a part. `None` if `name` is none of them, `Some(false)`
/// if what it names is not there, for which WP has the condition Not Found.
pub(crate) fn run(
    parts: &mut Vec<Part>,
    name: &str,
    args: &[(Option<String>, MacroValue)],
    host: &mut dyn MacroHost,
    text: &mut Option<BoxText>,
) -> Option<bool> {
    let args = Args(args);
    let word = |at: usize| args.0.get(at).map(|a| a.1.as_string().to_ascii_lowercase()).unwrap_or_default();
    let word = |at: usize| word(at).trim_end_matches('!').to_string();
    let text_given = args.0.iter().any(|(n, v)| n.as_deref() == Some("text") || matches!(v, MacroValue::Str(s) if !s.is_empty()));
    Some(match name {
        "substructureexit" if !parts.is_empty() => leave(parts, host, true, text),
        "footnotecreate" | "endnotecreate" | "commentcreate" if !text_given => {
            let doc = host.document_mut();
            match name {
                "footnotecreate" => doc.insert_footnote(&[]),
                "endnotecreate" => doc.insert_endnote(&[]),
                _ => doc.insert_comment(&[]),
            };
            let at = code_before_cursor(doc);
            at.is_some_and(|at| enter(parts, host, Place::Code(at)))
        }
        "footnoteedit" | "endnoteedit" => {
            let kind = if name == "footnoteedit" { NoteKind::Footnote } else { NoteKind::Endnote };
            let number = args.0.first().map(|a| a.1.as_string()).unwrap_or_default();
            let Some(at) = find_note(host.document(), kind, &number) else { return Some(false) };
            enter(parts, host, Place::Code(at))
        }
        // WP: HeaderA (Create!), HeaderA (Edit!); ours: HeaderA (Every!; "text").
        "headera" | "headerb" | "footera" | "footerb" | "watermarka" | "watermarkb" if matches!(&word(0)[..], "create" | "edit") && !text_given => {
            let subgroup = ["headera", "headerb", "footera", "footerb", "watermarka", "watermarkb"].iter().position(|n| *n == name).unwrap_or(0) as u8;
            let create = word(0) == "create";
            let doc = host.document_mut();
            // WP puts these codes at the start of the paragraph, and the cursor stays.
            let behind = doc.tokens().len() - doc.cursor();
            if create {
                let start = doc.place_of_code(0xD6, subgroup, None);
                doc.set_cursor(start);
                let content = doc.header_start(subgroup);
                let pages = match &word(1)[..] {
                    "oddpages" | "1" => HeaderFooterOccurrence::Odd,
                    "evenpages" | "2" => HeaderFooterOccurrence::Even,
                    _ => HeaderFooterOccurrence::Every,
                };
                // It takes the place of one of its kind that stands there already.
                doc.remove_codes_beside(0xD6, subgroup);
                let header = HeaderFooterKind::from_wpd_subgroup(subgroup);
                match (header, crate::codes::WatermarkKind::from_wpd_subgroup(subgroup)) {
                    (Some(kind), _) => drop(doc.insert_header_footer(kind, pages, &content)),
                    (None, Some(kind)) => drop(doc.insert_watermark(kind, pages, &content, None)),
                    _ => {}
                }
            }
            let at = doc.header_code_near(doc.cursor(), subgroup);
            let end = doc.tokens().len();
            doc.set_cursor(end.saturating_sub(behind));
            let Some(at) = at else { return Some(false) };
            enter(parts, host, Place::Code(at))
        }
        _ => return None,
    })
}

/// `HeaderA (Off!)`: a header that the same place has put in goes, and a code is written only where one from further
/// in front is in force.
pub(crate) fn header_off(doc: &mut Document, kind: HeaderFooterKind) {
    let subgroup = (0..4).find(|s| HeaderFooterKind::from_wpd_subgroup(*s) == Some(kind)).unwrap_or(0);
    let behind = doc.tokens().len() - doc.cursor();
    let place = doc.place_of_code(0xD6, subgroup, None);
    doc.set_cursor(place);
    doc.remove_codes_beside(0xD6, subgroup);
    let on = crate::layout::CaretFormat::at(doc, doc.cursor()).header_occurrence(usize::from(subgroup));
    if on.is_some_and(|o| o != HeaderFooterOccurrence::Discontinue) {
        doc.discontinue_header_footer(kind);
    }
    doc.set_cursor(doc.tokens().len().saturating_sub(behind));
}

/// The same for a watermark.
pub(crate) fn watermark_off(doc: &mut Document, kind: crate::codes::WatermarkKind) {
    let subgroup = if kind == crate::codes::WatermarkKind::WatermarkA { 4 } else { 5 };
    let behind = doc.tokens().len() - doc.cursor();
    let place = doc.place_of_code(0xD6, subgroup, None);
    doc.set_cursor(place);
    doc.remove_codes_beside(0xD6, subgroup);
    let on = doc.tokens().iter_range(0..doc.cursor()).rev().find_map(|t| match t {
        Token::RawVariable(v) if v.subgroup == subgroup => v.watermark_def().map(|d| d.1),
        _ => None,
    });
    if on.is_some_and(|o| o != HeaderFooterOccurrence::Discontinue) {
        doc.discontinue_watermark(kind);
    }
    doc.set_cursor(doc.tokens().len().saturating_sub(behind));
}

/// Go into the codes of a style.
pub(crate) fn enter_style(parts: &mut Vec<Part>, host: &mut dyn MacroHost, style: EditedStyle) -> bool {
    enter(parts, host, Place::Style(style))
}

pub(crate) fn in_style(parts: &[Part]) -> bool {
    matches!(parts.last(), Some(Part { place: Place::Style(_), .. }))
}

/// Enter the full form that was just marked.
pub(crate) fn enter_full_form(parts: &mut Vec<Part>, host: &mut dyn MacroHost) {
    if let Some(at) = code_before_cursor(host.document()) {
        enter(parts, host, Place::Code(at));
    }
}
