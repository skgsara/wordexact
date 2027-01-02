//! The lines of the document a macro works on. Commands such as `PosLineBeg` and the Tab key
//! depend on where the lines end, which only a program with fonts knows.

use crate::codes::Token;
use crate::document::{Document, TabKeyPlace};
use crate::layout::DocumentLayout;
use crate::layout::OutputDevice;
use std::cell::RefCell;
use std::sync::Arc;

/// The last layout of the document of a macro, which is used until the document changes.
#[derive(Default)]
pub struct LayoutMemory {
    last: RefCell<Option<(u64, u64, Arc<DocumentLayout>)>>,
}

/// Lays out the document of a macro when a command asks for it.
pub struct MacroLayout<'a> {
    make: &'a dyn Fn(&Document, OutputDevice) -> DocumentLayout,
    memory: LayoutMemory,
}

impl LayoutMemory {
    pub fn of(&self, doc: &Document, make: &dyn Fn(&Document, OutputDevice) -> DocumentLayout) -> Arc<DocumentLayout> {
        let mut last = self.last.borrow_mut();
        if let Some((id, revision, layout)) = &mut *last {
            if (*id, *revision) == (doc.doc_id(), doc.revision()) {
                if layout.cursor.is_some_and(|c| c.cursor.token_index == doc.cursor()) {
                    return layout.clone();
                }
                // Only the cursor has moved.
                if let Some(cursor) = moved_cursor(layout, doc) {
                    Arc::make_mut(layout).cursor = Some(cursor);
                    return layout.clone();
                }
            }
        }
        let layout = Arc::new(make(doc, OutputDevice::Screen));
        *last = Some((doc.doc_id(), doc.revision(), layout.clone()));
        layout
    }
}

impl<'a> MacroLayout<'a> {
    pub fn new(make: &'a dyn Fn(&Document, OutputDevice) -> DocumentLayout) -> Self {
        Self { make, memory: LayoutMemory::default() }
    }

    pub fn of(&self, doc: &Document) -> Arc<DocumentLayout> {
        self.memory.of(doc, self.make)
    }

    /// The document as it is printed, for export and printing.
    pub fn printed(&self, doc: &Document) -> DocumentLayout {
        (self.make)(doc, OutputDevice::PostScriptPrinter)
    }
}

fn moved_cursor(layout: &DocumentLayout, doc: &Document) -> Option<crate::layout::DocumentCursor> {
    let at = doc.cursor();
    let holds = |p: &&Arc<crate::layout::PageLayout>| p.lines.iter().any(|l| l.start_token <= at && at <= l.end_token);
    let page = layout.pages.iter().find(holds)?;
    Some(page.document_cursor(crate::layout::caret_from_lines(page, doc.tokens(), at)?))
}

/// Where a cursor command for lines goes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineMove {
    Start,
    End,
    Up,
    Down,
}

/// Move the cursor of `doc` by lines. Without a layout every paragraph counts as one line.
/// `goal` is the place across the page that Up and Down keep, with the cursor it belongs to.
pub(crate) fn move_by_line(
    doc: &mut Document,
    layout: Option<&DocumentLayout>,
    by: LineMove,
    goal: &mut Option<(usize, i32)>,
) {
    let Some(layout) = layout else {
        match by {
            LineMove::Start => doc.move_cursor_line_start(),
            LineMove::End => doc.move_cursor_line_end(),
            LineMove::Up => drop(doc.move_cursor_up()),
            LineMove::Down => drop(doc.move_cursor_down()),
        }
        return;
    };
    let (at, min) = (doc.cursor(), doc.min_cursor());
    let delta = match by {
        LineMove::Start => {
            doc.set_cursor(layout.visual_line_bounds(at, min).0);
            return;
        }
        LineMove::End => {
            doc.set_cursor(layout.visual_line_bounds(at, min).1);
            return;
        }
        LineMove::Up => -1,
        LineMove::Down => 1,
    };
    let x = goal.filter(|(cursor, _)| *cursor == at).map(|(_, x)| x);
    if let Some((to, x)) = layout.move_cursor_vertical(at, delta, x, min) {
        doc.set_cursor(to);
        *goal = Some((doc.cursor(), x));
    }
}

/// What the cursor and the delete keys pass while Reveal Codes is closed.
fn is_code(t: &Token) -> bool {
    match t {
        Token::AttrOn(_) | Token::AttrOff(_) => true,
        Token::MarginLeft(_) | Token::MarginRight(_) | Token::MarginTop(_) | Token::MarginBottom(_) => true,
        Token::RawFixed { code: 0xF1, .. } => true,
        Token::RawVariable(v) => match v.group {
            0xD1..=0xD3 | 0xDD => true,
            // Not the codes of tables, nor Overstrike (0x29), which is one letter to the keys.
            0xD4 => v.subgroup < 0x29 || v.subgroup >= 0x3E,
            _ => false,
        },
        t => t.is_unseen_mark(),
    }
}

/// Put the cursor right behind the last letter in front of it. `false` if there is none.
fn step_behind_letter(doc: &mut Document) -> bool {
    let letter = (doc.min_cursor()..doc.cursor()).rev().find(|&i| !is_code(&doc.tokens()[i]));
    if let Some(at) = letter {
        doc.set_cursor(at + 1);
    }
    letter.is_some()
}

/// `PosCharNext ()` and `PosCharPrevious ()` with Reveal Codes closed, as live WP 8.1 does them:
/// codes are no places (with Reveal Codes open each of them is one). To the right the cursor passes the codes in front of the next letter and
/// that letter, to the left the letter and the codes in front of it, so it always stands right
/// behind a letter.
pub fn move_by_character(doc: &mut Document, forward: bool) {
    let only_codes = |doc: &Document, from: usize, to: usize| doc.tokens().iter_range(from..to).all(is_code);
    loop {
        let from = doc.cursor();
        let moved = if forward { doc.move_cursor_right() } else { doc.move_cursor_left() };
        if !moved || !only_codes(doc, from.min(doc.cursor()), from.max(doc.cursor())) {
            break;
        }
    }
    if !forward {
        // Codes that begin the document stay in front.
        step_behind_letter(doc);
    }
}

/// Delete (`forward`) and Backspace with Reveal Codes closed take the next letter on that side, and
/// the codes between stay. Puts the cursor beside that letter; `false` if there is none.
pub fn step_to_letter(doc: &mut Document, forward: bool) -> bool {
    if !forward {
        return step_behind_letter(doc);
    }
    while doc.tokens().get(doc.cursor()).is_some_and(is_code) && doc.move_cursor_right() {}
    doc.cursor() < doc.tokens().len()
}

/// The place of the Tab key for `doc`.
pub(crate) fn tab_key_place(doc: &Document, layout: Option<&DocumentLayout>) -> TabKeyPlace {
    layout.map_or_else(TabKeyPlace::default, |layout| TabKeyPlace::of(doc, layout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_cursor_is_where_a_new_layout_puts_it() {
        let mut doc = Document::new();
        doc.insert_str("One two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen.");
        doc.insert_token(Token::HardReturn);
        doc.insert_advance(crate::codes::AdvanceKind::Down, 2400);
        doc.insert_str("Lower");
        doc.insert_token(Token::HardPage);
        doc.insert_str("On the next page");
        let make = |d: &Document, _: OutputDevice| {
            crate::layout::layout_document_pages(d, &crate::layout::FallbackMetrics, &crate::layout::LayoutOptions::default())
        };
        let kept = MacroLayout::new(&make);
        for at in doc.min_cursor()..=doc.tokens().len() {
            doc.set_cursor(at);
            assert_eq!(kept.of(&doc).cursor, make(&doc, OutputDevice::Screen).cursor, "cursor at {at}");
        }
    }
}
