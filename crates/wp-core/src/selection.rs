//! Edit > Select > Rectangle and Tabular Column: selections that take a part of every line.
//!
//! How WP 8.1 chooses, cuts and pastes them is in `docs/re/39-editing-selections.md`. Selected
//! cells of a table are in `document/cell_block.rs`.

use crate::codes::Token;
use crate::document::{CopiedText, Document};
use crate::layout::{DocumentLayout, LayoutLine, LineBreakKind, PositionedGlyph};
use crate::wpd::WpdPrefix;
use serde::{Deserialize, Serialize};

/// What a selection is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectKind {
    /// Everything from one place to another; whole cells when both are in one table.
    #[default]
    Text,
    /// Whole cells, even if it is only one.
    Cells,
    Rectangle,
    TabularColumn,
}

/// A selection as the window draws it: the kind and, for the two that take a part of every line,
/// the left and right edge of that part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SelectShape {
    #[default]
    Text,
    Cells,
    Rectangle(i32, i32),
    TabularColumn(i32, i32),
}

/// Text that stands between two tabs of a line, or between a tab and an end of the line.
struct Column {
    start: usize,
    end: usize,
    x0: i32,
    x1: i32,
}

fn is_tab(t: &Token) -> bool {
    t.is_tab() || matches!(t, Token::RawVariable(v) if v.tab_action().is_some())
}

/// Places between the letters of `line`: token and place across the page.
fn columns_of(doc: &Document, line: &LayoutLine) -> Vec<Column> {
    let mut out: Vec<Column> = Vec::new();
    let mut start = line.start_token;
    let mut x = line.x_start_wpu;
    for i in line.start_token..=line.end_token {
        let tab = i < line.end_token && doc.tokens().get(i).is_some_and(is_tab);
        if !tab && i < line.end_token {
            continue;
        }
        let glyphs = || line.glyphs.iter().filter(|g| (start..i).contains(&g.token_index));
        let x0 = glyphs().next().map_or(x, |g| g.x_wpu);
        let x1 = glyphs().next_back().map_or(x0, |g| g.x_wpu + g.advance_wpu);
        out.push(Column { start, end: i, x0, x1 });
        x = line.tab_ends.iter().find(|(t, _)| *t == i).map_or(x1, |(_, end)| *end);
        start = i + 1;
    }
    out
}

fn line_of(layout: &DocumentLayout, pos: usize) -> Option<&LayoutLine> {
    let (page, line) = layout.page_and_line_for_cursor(pos);
    layout.pages.get(page)?.lines.get(line)
}

fn x_of(layout: &DocumentLayout, pos: usize) -> Option<i32> {
    let (page, line) = layout.page_and_line_for_cursor(pos);
    let page = layout.pages.get(page)?;
    page.lines.get(line)?;
    Some(page.token_x_wpu_on_line(line, pos))
}

/// The edges of a rectangle or of tabular columns from `a` to `b`. `layout` must hold the lines of
/// both places.
pub fn select_shape(doc: &Document, layout: &DocumentLayout, kind: SelectKind, a: usize, b: usize) -> SelectShape {
    match kind {
        SelectKind::Text => SelectShape::Text,
        SelectKind::Cells => SelectShape::Cells,
        SelectKind::Rectangle => match (x_of(layout, a), x_of(layout, b)) {
            (Some(x), Some(y)) => SelectShape::Rectangle(x.min(y), x.max(y)),
            _ => SelectShape::Text,
        },
        SelectKind::TabularColumn => {
            let column = |pos: usize| {
                let columns = columns_of(doc, line_of(layout, pos)?);
                columns.into_iter().find(|c| (c.start..=c.end).contains(&pos)).map(|c| (c.x0, c.x1))
            };
            match (column(a), column(b)) {
                (Some(x), Some(y)) => SelectShape::TabularColumn(x.0.min(y.0), x.1.max(y.1)),
                _ => SelectShape::Text,
            }
        }
    }
}

impl SelectShape {
    /// The part of `line` that is selected, as tokens. The range is empty where the line is too short.
    fn range_on(&self, doc: &Document, line: &LayoutLine) -> (usize, usize) {
        let last = line.glyphs.last().map_or(line.start_token, |g| g.token_index + 1).max(line.start_token);
        match *self {
            Self::Rectangle(left, right) => {
                let inside = |x0: i32, width: i32| {
                    let middle = x0 + width / 2;
                    middle >= left && middle < right
                };
                let mut glyphs = line.glyphs.iter().filter(|g| inside(g.x_wpu, g.advance_wpu));
                match glyphs.next() {
                    Some(first) => {
                        let end = glyphs.next_back().unwrap_or(first).token_index + 1;
                        (first.token_index, end)
                    }
                    None => (last, last),
                }
            }
            Self::TabularColumn(left, right) => {
                let columns = columns_of(doc, line);
                let first = columns.iter().find(|c| c.x1 >= left && c.x0 <= right);
                match (first, columns.iter().rev().find(|c| c.x0 <= right)) {
                    (Some(a), Some(b)) if a.start <= b.start => (a.start, b.end),
                    _ => (last, last),
                }
            }
            Self::Text | Self::Cells => (line.start_token, line.end_token),
        }
    }

    /// The selected part of every line from the one of `a` to the one of `b`. Lines that `layout`
    /// does not hold are left out.
    pub fn ranges(&self, doc: &Document, layout: &DocumentLayout, a: usize, b: usize) -> Vec<(usize, usize)> {
        if matches!(self, Self::Text | Self::Cells) {
            return vec![(a.min(b), a.max(b))];
        }
        let (lo, hi) = (a.min(b), a.max(b));
        let lines = layout.pages.iter().flat_map(|p| &p.lines);
        let wanted = lines.filter(|l| l.start_token <= hi && owns_or_follows(l, lo));
        let mut out: Vec<(usize, usize)> = wanted.map(|l| self.range_on(doc, l)).collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Whether `pos` is on `line` or in front of it.
fn owns_or_follows(line: &LayoutLine, pos: usize) -> bool {
    match line.ended_by {
        LineBreakKind::SoftReturn | LineBreakKind::SoftPage => pos < line.end_token,
        _ => pos <= line.end_token,
    }
}

/// Lines on the clipboard, cut or copied as a rectangle or as tabular columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedRows {
    pub tabular: bool,
    pub rows: Vec<CopiedText>,
}

/// Copy `ranges`, one row for each.
pub fn copy_rows(doc: &Document, tabular: bool, ranges: &[(usize, usize)]) -> CopiedRows {
    CopiedRows { tabular, rows: ranges.iter().map(|&(lo, hi)| doc.copied_range(lo, hi)).collect() }
}

/// Delete `ranges`, which are in the order of the text. The cursor ends where the part of its line was.
pub fn delete_rows(doc: &mut Document, ranges: &[(usize, usize)]) {
    let from_end = doc.tokens().len() - doc.cursor().min(doc.tokens().len());
    let cursor = doc.cursor();
    let own = ranges.iter().rposition(|&(lo, _)| lo <= cursor).unwrap_or(0);
    let mut behind = None;
    for (i, &(lo, hi)) in ranges.iter().enumerate().rev() {
        if lo < hi {
            doc.delete_range_quietly(lo, hi);
        }
        if i == own {
            behind = Some(doc.tokens().len() - lo.min(doc.tokens().len()));
        }
    }
    doc.set_cursor(doc.tokens().len().saturating_sub(behind.unwrap_or(from_end)));
}

/// Width of a space in the font of `g`: a third of the size, or that of any letter if all are equal.
fn space_like(g: &PositionedGlyph) -> i32 {
    let family = g.style.family.to_ascii_lowercase();
    if family.contains("courier") || family.contains("mono") {
        g.advance_wpu
    } else {
        g.style.size_50pt as i32 / 9
    }
}

/// Where one row of a paste goes.
struct PastePlace {
    at: usize,
    /// Spaces in front, where the line is too short.
    spaces: usize,
}

/// Put `rows` into the line of the cursor and the lines below it. A rectangle goes to the same
/// place across the page on every line. Tabular columns go in front of the column of the cursor, or
/// behind it with the cursor at its end. Lines that are missing are added.
pub fn paste_rows(
    doc: &mut Document,
    layout: &DocumentLayout,
    source: Option<&WpdPrefix>,
    rows: &CopiedRows,
) {
    let cursor = doc.cursor();
    let cell = doc.table_cell_at(cursor);
    let lines: Vec<&LayoutLine> = layout.pages.iter().flat_map(|p| &p.lines).collect();
    let Some(first) = line_of(layout, cursor).and_then(|l| lines.iter().position(|m| std::ptr::eq(*m, l))) else {
        return;
    };
    let x = x_of(layout, cursor).unwrap_or(0);
    // The font of a space that has to be added.
    let near = lines[first..].iter().chain(lines[..first].iter().rev()).find_map(|l| l.glyphs.last());
    let space = near.map_or(60, space_like).max(1);

    let home = columns_of(doc, lines[first]);
    let in_column = home.iter().position(|c| (c.start..=c.end).contains(&cursor)).unwrap_or(0);
    let behind = home.get(in_column).is_some_and(|c| cursor == c.end && c.start < c.end);
    // Behind a column that a tab follows WP puts the text behind the next one.
    let target = if behind { (in_column + 1).min(home.len() - 1) } else { in_column };

    let mut places = Vec::new();
    for line in lines[first..].iter().take(rows.rows.len()) {
        if line.start_token > cursor && doc.table_cell_at(line.start_token) != cell {
            break;
        }
        let end = line.end_token;
        let place = if rows.tabular {
            let columns = columns_of(doc, line);
            let at = match columns.get(target) {
                Some(c) if behind => c.end,
                Some(c) => c.start,
                None => end,
            };
            PastePlace { at, spaces: 0 }
        } else {
            let mut at = None;
            for g in &line.glyphs {
                if at.is_none() && g.x_wpu + g.advance_wpu / 2 >= x {
                    at = Some(g.token_index);
                }
            }
            let x1 = line.glyphs.last().map_or(line.x_start_wpu, |g| g.x_wpu + g.advance_wpu);
            PastePlace { at: at.unwrap_or(end), spaces: ((x - x1).max(0) + space / 2).div_euclid(space) as usize }
        };
        places.push(place);
    }
    if places.is_empty() {
        return;
    }
    places[0].spaces = 0;
    if !rows.tabular {
        places[0].at = cursor;
    }

    let spaces_to_x = ((x - lines[first].margin_left_wpu).max(0) + space / 2).div_euclid(space) as usize;
    let put = |doc: &mut Document, place: &PastePlace, new_line: bool, row: &CopiedText| {
        doc.set_cursor(place.at);
        if new_line {
            doc.insert_token(Token::HardReturn);
        }
        if !row.is_empty() {
            (0..place.spaces).for_each(|_| doc.insert_token(Token::Char(' ')));
            doc.insert_copied_from(source, row);
        }
    };
    // From the last line to the first, so that the places stay right. What has no line goes behind
    // the last one.
    let end = lines[first + places.len() - 1].end_token;
    for row in rows.rows[places.len()..].iter().rev() {
        let spaces = if rows.tabular { 0 } else { spaces_to_x };
        put(doc, &PastePlace { at: end, spaces }, true, row);
    }
    for (place, row) in places.iter().zip(&rows.rows).rev() {
        put(doc, place, false, row);
    }
    doc.set_cursor(places[0].at);
}
