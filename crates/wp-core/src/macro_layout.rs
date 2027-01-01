//! The lines of the document a macro works on. Commands such as `PosLineBeg` and the Tab key
//! depend on where the lines end, which only a program with fonts knows.

use crate::document::{Document, TabKeyPlace};
use crate::layout::DocumentLayout;
use std::cell::RefCell;
use std::sync::Arc;

/// Lays out the document of a macro when a command asks for it, and keeps the result until the
/// document changes.
pub struct MacroLayout<'a> {
    make: &'a dyn Fn(&Document) -> DocumentLayout,
    last: RefCell<Option<(u64, u64, Arc<DocumentLayout>)>>,
}

impl<'a> MacroLayout<'a> {
    pub fn new(make: &'a dyn Fn(&Document) -> DocumentLayout) -> Self {
        Self { make, last: RefCell::new(None) }
    }

    pub fn of(&self, doc: &Document) -> Arc<DocumentLayout> {
        let mut last = self.last.borrow_mut();
        match &*last {
            Some((id, revision, layout)) if (*id, *revision) == (doc.doc_id(), doc.revision()) => layout.clone(),
            _ => {
                let layout = Arc::new((self.make)(doc));
                *last = Some((doc.doc_id(), doc.revision(), layout.clone()));
                layout
            }
        }
    }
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

/// The place of the Tab key for `doc`.
pub(crate) fn tab_key_place(doc: &Document, layout: Option<&DocumentLayout>) -> TabKeyPlace {
    layout.map_or_else(TabKeyPlace::default, |layout| TabKeyPlace::of(doc, layout))
}
