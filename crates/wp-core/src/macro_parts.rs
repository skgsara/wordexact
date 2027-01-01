//! Macro commands that work inside something else than the text: a note, a header, a comment, a
//! watermark, a full form, or the contents of a style. WP calls these places substructures. The
//! commands after `FootnoteCreate ()` type into the note until `SubstructureExit ()`, and those
//! between `StyleEditBegin` and `StyleEditEnd` change the style (docs/re/40-tools-menu.md).

use crate::codes::{HeaderFooterKind, HeaderFooterOccurrence, NoteKind};
use crate::document::Document;
use crate::macro_engine::{MacroHost, MacroValue};
use crate::macro_format::Args;
use crate::style_contents::EditedStyle;

enum Place {
    /// The code at this token.
    Code(usize),
    Style(EditedStyle),
}

/// The document that waits while the macro works in a part of it.
pub(crate) struct Part {
    outer: Document,
    anchor: Option<usize>,
    place: Place,
}

fn enter(parts: &mut Vec<Part>, host: &mut dyn MacroHost, place: Place) -> bool {
    let inner = match &place {
        Place::Code(at) => host.document().part_document(*at, false).map(|p| p.2),
        Place::Style(style) => host.document().style_document(*style),
    };
    let Some(mut inner) = inner else { return false };
    // Behind the number of a note, and behind the codes of a style.
    inner.move_cursor_doc_end();
    let anchor = host.selection_anchor();
    host.set_selection_anchor(None);
    let outer = std::mem::replace(host.document_mut(), inner);
    parts.push(Part { outer, anchor, place });
    true
}

/// Go back to the text, with or without the changes.
pub(crate) fn leave(parts: &mut Vec<Part>, host: &mut dyn MacroHost, keep: bool) -> bool {
    let Some(part) = parts.pop() else { return false };
    let inner = std::mem::replace(host.document_mut(), part.outer);
    host.set_selection_anchor(part.anchor);
    if keep {
        match part.place {
            Place::Code(at) => drop(host.document_mut().set_part_document(at, false, &inner)),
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

/// The note with this number, counted from the start of the text; without a number the next one
/// behind the cursor.
fn find_note(doc: &Document, kind: NoteKind, number: &str) -> Option<usize> {
    use crate::part_text::PartKind;
    let wanted = match kind {
        NoteKind::Footnote => PartKind::Footnote,
        NoteKind::Endnote => PartKind::Endnote,
    };
    let notes: Vec<usize> = (doc.min_cursor()..doc.tokens().len()).filter(|&i| doc.part_at(i, false).is_some_and(|p| p.0 == wanted)).collect();
    if number.trim().is_empty() {
        return notes.iter().copied().find(|&i| i >= doc.cursor());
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
) -> Option<bool> {
    let args = Args(args);
    let word = |at: usize| args.0.get(at).map(|a| a.1.as_string().to_ascii_lowercase()).unwrap_or_default();
    let word = |at: usize| word(at).trim_end_matches('!').to_string();
    let text_given = args.0.iter().any(|(n, v)| n.as_deref() == Some("text") || matches!(v, MacroValue::Str(s) if !s.is_empty()));
    Some(match name {
        "substructureexit" if !parts.is_empty() => leave(parts, host, true),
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
            if number.trim().is_empty() {
                // The next command without a number means the note after this one.
                let off = (at..host.document().tokens().len()).find(|&i| matches!(host.document().tokens().get(i), Some(crate::codes::Token::RawVariable(v)) if v.group == 0xD7 && v.subgroup % 2 == 1));
                host.document_mut().set_cursor(off.unwrap_or(at) + 1);
            }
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
                let start = doc.paragraph_start_at(doc.cursor());
                doc.set_cursor(start);
                match name {
                    "headera" => drop(doc.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &[])),
                    "headerb" => drop(doc.insert_header_footer(HeaderFooterKind::HeaderB, HeaderFooterOccurrence::Every, &[])),
                    "footera" => drop(doc.insert_header_footer(HeaderFooterKind::FooterA, HeaderFooterOccurrence::Every, &[])),
                    "footerb" => drop(doc.insert_header_footer(HeaderFooterKind::FooterB, HeaderFooterOccurrence::Every, &[])),
                    _ => {
                        let kind = if name == "watermarka" { crate::codes::WatermarkKind::WatermarkA } else { crate::codes::WatermarkKind::WatermarkB };
                        doc.insert_watermark(kind, HeaderFooterOccurrence::Every, &[], Some(25));
                    }
                }
            }
            let at = doc.header_code_near(doc.cursor(), subgroup);
            let end = doc.tokens().len();
            doc.set_cursor(end.saturating_sub(behind));
            let Some(at) = at else { return Some(false) };
            enter(parts, host, Place::Code(at))
        }
        "styleeditbegin" => {
            let style = word(0);
            let doc = host.document_mut();
            let edited = match &style[..] {
                "doc" | "docstyle" | "documentstyle" => Some(EditedStyle::Document),
                _ => {
                    let wanted = args.0.first().map(|a| a.1.as_string()).unwrap_or_default();
                    let plain = style.strip_suffix("style").unwrap_or(&style).to_string();
                    let known = doc.styles().into_iter().find(|s| s.name.eq_ignore_ascii_case(&wanted) || s.name.to_lowercase().replace(' ', "") == plain);
                    known.map(|s| EditedStyle::Style(s.pid))
                }
            };
            edited.is_some_and(|e| enter(parts, host, Place::Style(e)))
        }
        "styleeditend" => {
            let keep = word(0) != "cancel";
            if !matches!(parts.last(), Some(Part { place: Place::Style(_), .. })) {
                return Some(true);
            }
            leave(parts, host, keep)
        }
        // Which half of the codes is shown; ours are both in the same text.
        "stylecodes" => true,
        _ => return None,
    })
}

/// Enter the full form that was just marked.
pub(crate) fn enter_full_form(parts: &mut Vec<Part>, host: &mut dyn MacroHost) {
    if let Some(at) = code_before_cursor(host.document()) {
        enter(parts, host, Place::Code(at));
    }
}
