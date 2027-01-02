//! View > Show ¶: the marks WP 8.1 draws for spaces, hard returns, tabs, indents, centring and
//! flush right (docs/re/30-menu-inventory.md, "Show ¶").
//!
//! The marks are small fixed bitmaps. WP draws them in the same size at every zoom and every font
//! size; their shapes and places below were read from captures of the live program at 50, 75,
//! 100, 150 and 200 percent.

use wp_core::layout::LayoutLine;
use wp_core::{AdvanceKind, Document, TabAction, Token};

use crate::PixelBuffer;

/// One mark of Show ¶.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symbol {
    /// A space or a hard space: a square of 3 by 3 pixels.
    Space,
    /// A hard return.
    HardReturn,
    /// A tab of any kind (left, centre, right, decimal, with or without dot leaders).
    Tab,
    /// An indent or a double indent.
    Indent,
    /// Centre on margins.
    Center,
    /// Flush right.
    FlushRight,
    /// An advance, by so many WPU down (negative is up) or to a place.
    Advance(i32),
}

impl Symbol {
    /// Rows of the bitmap from the top, one string per row, `#` for ink.
    pub fn rows(self) -> &'static [&'static str] {
        match self {
            Symbol::Space => &["###", "###", "###"],
            Symbol::HardReturn => &[
                ".#####", "#..#.#", "#..#.#", ".#####", "...#.#", "...#.#", "...#.#", "...#.#",
            ],
            Symbol::Tab => &[
                ".....#...", "......#..", ".......#.", "#########", ".......#.", "......#..", ".....#...",
            ],
            Symbol::Indent => &[
                ".#.....#.", "..#...#..", "...#.#...", "####.####", "...#.#...", "..#...#..", ".#.....#.",
            ],
            Symbol::Center => &[
                "...#..#...",
                "..#.##.#..",
                ".#..##..#.",
                "#..#..#..#",
                ".#..##..#.",
                "..#.##.#..",
                "...#..#...",
            ],
            Symbol::FlushRight => &[
                ".....#..#", "......#.#", ".......##", "#########", ".......##", "......#.#", ".....#..#",
            ],
            // The first column was never seen: the guide line of the margin hides it.
            Symbol::Advance(_) => &["..#....#..", "..#.....#.", "#####.####", "..#.....#.", "..#....#.."],
        }
    }

    /// Columns between the position of the code and the left column of the bitmap.
    pub fn dx(self) -> i32 {
        match self {
            Symbol::HardReturn => HARD_RETURN_DX,
            _ => 0,
        }
    }

    /// Row of the bitmap's top, counted from the lowest row of letters that stand on the
    /// baseline (negative is up).
    pub fn top(self) -> i32 {
        match self {
            Symbol::Space => -4,
            Symbol::HardReturn | Symbol::Advance(_) => -7,
            _ => -8,
        }
    }
}

/// The pilcrow starts this many columns right of the end of the line's text.
const HARD_RETURN_DX: i32 = 2;

/// The mark of a token that is not drawn as a glyph, if WP shows one for it.
pub fn symbol_of(token: &Token) -> Option<Symbol> {
    match token {
        Token::HardReturn => Some(Symbol::HardReturn),
        Token::Tab => Some(Symbol::Tab),
        Token::RawVariable(v) => {
            if v.is_hard_eol() {
                return Some(Symbol::HardReturn);
            }
            if let Some((kind, amount)) = v.advance_spec() {
                return Some(Symbol::Advance(match kind {
                    AdvanceKind::Down => amount,
                    AdvanceKind::Up => -amount,
                    _ => 0,
                }));
            }
            match v.tab_action()? {
                // WP shows the arrow of a tab at the margin the line was moved out from. The line of the layout does
                // not tell that margin, so there is no mark here.
                TabAction::BackTab => None,
                TabAction::LeftTab { .. }
                | TabAction::CenterTab { .. }
                | TabAction::RightTab { .. }
                | TabAction::DecimalTab { .. } => Some(Symbol::Tab),
                TabAction::LeftIndent | TabAction::DoubleIndent => Some(Symbol::Indent),
                TabAction::CenterOnMargins { .. } => Some(Symbol::Center),
                TabAction::FlushRight { .. } => Some(Symbol::FlushRight),
            }
        }
        _ => None,
    }
}

/// The marked codes among the tokens `first..=last`, in document order.
pub fn marks_in(doc: &Document, first: usize, last: usize) -> Vec<(usize, Symbol)> {
    let tokens = doc.tokens();
    let end = last.saturating_add(1).min(tokens.len());
    let is_back = |i: usize| matches!(tokens.get(i), Some(Token::RawVariable(v)) if v.tab_action() == Some(TabAction::BackTab));
    // An indent that a back tab takes back shows nothing, as WP does it.
    let undone = |i: usize, s: Symbol| s == Symbol::Indent && is_back(i + 1);
    (first..end).filter_map(|i| symbol_of(tokens.get(i)?).filter(|&s| !undone(i, s)).map(|s| (i, s))).collect()
}

/// Draw one mark with its bitmap's left column at `x`; `base_row` is the lowest row of letters
/// standing on the baseline. Nothing is drawn in the columns `keep`: WP draws its margin
/// guidelines over the marks.
pub fn draw_symbol(
    buf: &mut PixelBuffer,
    symbol: Symbol,
    x: i32,
    base_row: i32,
    rgba: [u8; 4],
    clip: [i32; 4],
    keep: &[i32],
) {
    let top = base_row.saturating_add(symbol.top());
    for (r, row) in symbol.rows().iter().enumerate() {
        for (c, b) in row.bytes().enumerate() {
            if b == b'#' && !keep.contains(&x.saturating_add(c as i32)) {
                buf.fill_rect_clipped(x.saturating_add(c as i32), top.saturating_add(r as i32), 1, 1, rgba, clip);
            }
        }
    }
}

/// Distance between default tab stops, used where the layout does not tell where a code ends.
const DEFAULT_TAB_WPU: i32 = 600;

/// Where the marks of the lines of one page stand: `(symbol, x in WPU from the page's left edge,
/// baseline in WPU, glyph index)`. The glyph index is set for spaces, whose column is the one
/// of their glyph.
pub fn place_marks(lines: &[LayoutLine], marks: &[(usize, Symbol)]) -> Vec<PlacedMark> {
    let mut out = Vec::new();
    let mut seen_to = 0usize;
    for (li, line) in lines.iter().enumerate() {
        for (gi, g) in line.glyphs.iter().enumerate() {
            if g.is_space && (g.ch == ' ' || g.ch == '\u{a0}') {
                out.push(PlacedMark {
                    symbol: Symbol::Space,
                    line: li,
                    glyph: Some(gi),
                    x_wpu: g.x_wpu,
                    baseline_wpu: g.baseline_y_wpu,
                });
            }
        }
        // Codes of this line, each once: a line may end at the token the next one starts with.
        let from = line.start_token.max(seen_to);
        let lo = marks.partition_point(|m| m.0 < from);
        let hi = marks.partition_point(|m| m.0 <= line.end_token);
        if lo >= hi {
            continue;
        }
        seen_to = line.end_token.saturating_add(1);
        let mut gi = 0usize;
        let mut pen = line.margin_left_wpu;
        let mut pen_known = true;
        for (k, &(ti, symbol)) in (lo..).zip(&marks[lo..hi]) {
            // Glyphs in front of the code move the pen to their end.
            let mut passed: Option<usize> = None;
            while gi < line.glyphs.len() && line.glyphs[gi].token_index < ti {
                passed = Some(gi);
                gi += 1;
            }
            if let Some(p) = passed {
                let g = &line.glyphs[p];
                pen = g.x_wpu.saturating_add(g.advance_wpu);
                pen_known = true;
            }
            if !pen_known {
                // A code behind another one whose end is not known: the next default stop.
                let rel = pen.saturating_sub(line.margin_left_wpu).max(0);
                pen = line.margin_left_wpu.saturating_add((rel / DEFAULT_TAB_WPU + 1).saturating_mul(DEFAULT_TAB_WPU));
            }
            // What stands before an advance down is as much higher.
            let down = |m: &(usize, Symbol)| if let Symbol::Advance(d) = m.1 { d } else { 0 };
            let later: i32 = marks[k..hi].iter().map(down).fold(0, i32::saturating_add);
            out.push(PlacedMark { symbol, line: li, glyph: None, x_wpu: pen, baseline_wpu: line.baseline_y_wpu.saturating_sub(later) });
            match symbol {
                Symbol::Tab | Symbol::Indent => match line.tab_ends.iter().find(|t| t.0 == ti) {
                    Some(&(_, end)) => {
                        pen = end;
                        pen_known = true;
                    }
                    None => pen_known = false,
                },
                _ => {}
            }
        }
    }
    out
}

/// A mark and the place it is drawn at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacedMark {
    pub symbol: Symbol,
    /// Index of the line in the slice given to [`place_marks`].
    pub line: usize,
    /// For a space: the index of its glyph in the line.
    pub glyph: Option<usize>,
    pub x_wpu: i32,
    pub baseline_wpu: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmaps_are_rectangles_of_the_sizes_seen_in_wp() {
        let sizes = [
            (Symbol::Space, 3, 3),
            (Symbol::HardReturn, 6, 8),
            (Symbol::Tab, 9, 7),
            (Symbol::Indent, 9, 7),
            (Symbol::Center, 10, 7),
            (Symbol::FlushRight, 9, 7),
            (Symbol::Advance(0), 10, 5),
        ];
        for (s, w, h) in sizes {
            assert_eq!(s.rows().len(), h, "{s:?}");
            assert!(s.rows().iter().all(|r| r.len() == w), "{s:?}");
        }
    }

    #[test]
    fn every_kind_of_tab_is_an_arrow_but_not_after_an_indent() {
        use wp_core::RawVariableFunction as F;
        let tok = |a| Token::RawVariable(F::tab_action_code(a));
        assert_eq!(symbol_of(&tok(TabAction::CenterTab { dot_leader: true })), Some(Symbol::Tab));
        assert_eq!(symbol_of(&tok(TabAction::DecimalTab { dot_leader: false })), Some(Symbol::Tab));
        assert_eq!(symbol_of(&tok(TabAction::LeftIndent)), Some(Symbol::Indent));
        assert_eq!(symbol_of(&tok(TabAction::CenterOnMargins { dot_leader: false })), Some(Symbol::Center));
        assert_eq!(symbol_of(&tok(TabAction::FlushRight { dot_leader: false })), Some(Symbol::FlushRight));
        assert_eq!(symbol_of(&tok(TabAction::BackTab)), None);
        let mut doc = Document::new();
        let from = doc.cursor();
        doc.insert_tab_action(TabAction::LeftIndent);
        doc.insert_tab_action(TabAction::BackTab);
        assert_eq!(marks_in(&doc, from, doc.tokens().len()), []);
        assert_eq!(symbol_of(&Token::HardPage), None);
        assert_eq!(symbol_of(&Token::Char(' ')), None);
    }

    fn ink(s: Symbol) -> usize {
        s.rows().iter().map(|r| r.bytes().filter(|b| *b == b'#').count()).sum()
    }

    /// "a b", a tab, "c", a hard return, an indent and "d": the pixels Show ¶ adds are the
    /// square in the space, the arrow where the tab starts, the pilcrow two columns behind "c"
    /// and the indent mark at the margin, whose left column is the guideline's.
    #[test]
    fn show_symbols_adds_exactly_the_marks_at_their_places() {
        use crate::{PageRenderer, RenderConfig};
        let mut doc = Document::new();
        doc.insert_str("a b");
        doc.insert_tab_action(TabAction::LeftTab { dot_leader: false });
        doc.insert_str("c");
        doc.insert_token(Token::HardReturn);
        doc.insert_tab_action(TabAction::LeftIndent);
        doc.insert_str("d");
        let renderer = PageRenderer::new();
        let off = RenderConfig { width_px: 850, height_px: 400, ..RenderConfig::default() };
        let on = RenderConfig { show_symbols: true, ..off };
        let plain = renderer.render_with_metrics(&doc, &off);
        let marked = renderer.render_with_metrics(&doc, &on);
        let mut added = Vec::new();
        for y in 0..400u32 {
            for x in 0..850u32 {
                if plain.buffer.get_pixel(x, y) != marked.buffer.get_pixel(x, y) {
                    assert_eq!(marked.buffer.get_pixel(x, y), [0, 0, 0, 255]);
                    added.push((x as i32, y as i32));
                }
            }
        }
        let want = ink(Symbol::Space) + ink(Symbol::Tab) + ink(Symbol::HardReturn) + ink(Symbol::Indent) - 1;
        assert_eq!(added.len(), want);

        let lines = &marked.layout.lines;
        let px = |wpu: i32| (wpu * 100 + 600).div_euclid(1200);
        let sheet_x = marked.page_rects[0].x;
        let sheet_y = marked.page_rects[0].y;
        let base_row = sheet_y + px(lines[0].baseline_y_wpu) - 1;
        let glyph = |ch: char| lines[0].glyphs.iter().find(|g| g.ch == ch).unwrap();
        // The arrow's shaft: nine pixels in the fifth row above the letters' lowest row.
        let tab_x = sheet_x + px(glyph('b').x_wpu + glyph('b').advance_wpu);
        for c in 0..9 {
            assert!(added.contains(&(tab_x + c, base_row - 5)), "shaft column {c}");
        }
        assert!(!added.contains(&(tab_x + 9, base_row - 5)));
        // The pilcrow's stems reach down to the letters' lowest row.
        let end_x = sheet_x + px(glyph('c').x_wpu + glyph('c').advance_wpu);
        assert!(added.contains(&(end_x + 2 + 3, base_row)) && added.contains(&(end_x + 2 + 5, base_row)));
        assert!(!added.contains(&(end_x + 2 + 4, base_row)));
        // The square of the space is three rows high and ends two rows above that row.
        let rows: Vec<i32> = added.iter().filter(|p| p.0 < tab_x && p.1 <= base_row).map(|p| p.1).collect();
        assert_eq!((rows.iter().min(), rows.iter().max()), (Some(&(base_row - 4)), Some(&(base_row - 2))));
        // The indent mark of the second line starts in the guideline's column, which stays.
        let margin_x = sheet_x + px(lines[1].margin_left_wpu);
        let base2 = sheet_y + px(lines[1].baseline_y_wpu) - 1;
        assert!(!added.contains(&(margin_x, base2 - 5)));
        assert!(added.contains(&(margin_x + 1, base2 - 5)) && added.contains(&(margin_x + 8, base2 - 5)));
    }
}
