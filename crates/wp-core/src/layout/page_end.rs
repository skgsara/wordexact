//! What WP does with returns at the end of a page. See `docs/re/27-line-breaking.md`.

use super::{LayoutLine, LayoutState, LineBreakKind};
use crate::codes::{ForcedPage, Token};
use crate::token_buffer::TokenBuffer;

/// WP turns a hard return into this code when it hides it at the top of a page, and back when the
/// return is no longer there.
const DORMANT_RETURN: u8 = 0x87;

/// The return WP puts in itself, before a paragraph format code that stands inside a line.
const TEMPORARY_RETURN: u8 = 0xB9;

/// A dormant or temporary hard return counts as a hard return, except where [`text_start`] passes
/// over it.
pub(super) fn wake(tok: &Token) -> &Token {
    match tok {
        Token::RawSingleByte(DORMANT_RETURN | TEMPORARY_RETURN) => &Token::HardReturn,
        _ => tok,
    }
}

/// [`wake`] for token `at` of a text. The hard page of a converted file is one, but not in front
/// of a Force Page code: there it is the page end WP 5.x had put in for that code, which makes its
/// own here.
pub(super) fn wake_at(tokens: &TokenBuffer, at: usize) -> &Token {
    let tok = &tokens[at];
    if *tok != Token::RawSingleByte(crate::codes::HARD_PAGE_OF_WP5) {
        return wake(tok);
    }
    match tokens.get(at + 1) {
        Some(Token::RawVariable(v)) if (v.group, v.subgroup) == (0xD3, 0x13) => tok,
        _ => &Token::HardPage,
    }
}

/// First token to show on a page or in a column that starts at `start`. An empty line that comes
/// first, right after a hard return, is not shown. Of all codes only WP's own marks (`E2`, `F1`) may stand
/// between the two returns; with an attribute or a justification there the line is shown.
pub(super) fn text_start(tokens: &TokenBuffer, start: usize) -> usize {
    let before = token_before(tokens, start).and_then(|at| tokens.get(at)).map(wake);
    if !before.is_some_and(is_hard_return) {
        return start;
    }
    match (start..tokens.len()).find(|&at| !is_mark(&tokens[at])) {
        Some(at) if is_hard_return(wake(&tokens[at])) || ends_page_with_return(&tokens[at]) => at + 1,
        _ => start,
    }
}

fn is_mark(tok: &Token) -> bool {
    match tok {
        Token::RawVariable(rv) => rv.group == 0xE2,
        // Marks around text that can be undone.
        Token::RawFixed { code, .. } => *code == 0xF1,
        Token::RawSingleByte(b) => matches!(b, 0x9B | 0x9C),
        _ => false,
    }
}

fn ends_page_with_return(tok: &Token) -> bool {
    matches!(tok, Token::RawVariable(rv) if rv.is_hard_eol_soft_page())
}

/// The token before `start` that [`text_start`] looks at.
pub(super) fn token_before(tokens: &TokenBuffer, start: usize) -> Option<usize> {
    (0..start).rev().find(|&at| tokens.get(at).is_some_and(|t| !is_mark(t)))
}

fn is_hard_return(tok: &Token) -> bool {
    match tok {
        Token::HardReturn => true,
        Token::RawVariable(rv) => rv.is_hard_eol(),
        _ => false,
    }
}

/// Whether a paragraph ends at `tok`.
pub(super) fn ends_paragraph(tok: &Token) -> bool {
    is_hard_return(wake(tok))
        || match tok {
            Token::HardPage => true,
            Token::RawVariable(rv) => rv.is_hard_page() || rv.is_hard_eol_soft_page(),
            _ => false,
        }
}

/// Where a line starts, with everything needed to go on from there.
pub(super) struct LineStart {
    pub(super) token: usize,
    pub(super) state: LayoutState,
    pub(super) f1: usize,
    pub(super) footnotes: usize,
}

/// The last two lines that ended in a soft return.
#[derive(Default)]
pub(super) struct LastLines([Option<LineStart>; 2]);

impl LastLines {
    /// Only needed while Widow/Orphan is on.
    pub(super) fn push(&mut self, line: LineStart) {
        if line.state.widow_orphan || !line.state.delayed_codes.is_empty() {
            self.0[0] = self.0[1].take();
            self.0[1] = Some(line);
        }
    }

    /// The line that is `n` (1 or 2) before the current one.
    pub(super) fn back(self, n: usize) -> Option<LineStart> {
        let [second, first] = self.0;
        if n == 1 { first } else { second }
    }
}

/// Lines that Widow/Orphan moves to the next page. `soft` lines of a paragraph stand at the end of
/// the page, and only its last line comes after them if `one_left`. No line may stand alone.
pub(super) fn lines_to_move(soft: usize, one_left: bool) -> usize {
    if soft == 0 {
        return 0;
    }
    let moved = usize::from(one_left);
    moved + usize::from(soft - moved == 1)
}

/// Whether the text after a Force Page code in the first or a later line leaves page `number`.
pub(super) fn must_leave(wanted: ForcedPage, number: u32, first_line: bool) -> bool {
    match wanted {
        ForcedPage::Even => number % 2 == 1,
        ForcedPage::Odd => number % 2 == 0,
        ForcedPage::New => !first_line,
    }
}

pub(super) fn is_paper_size(tok: &Token) -> bool {
    matches!(tok, Token::RawVariable(rv) if rv.paper_size_wpu().is_some())
}

/// Whether text, a return, a tab, a box or a table comes at or behind `from`, and the last token looked at.
/// Without any of these WP prints no further page.
pub(super) fn anything_follows(tokens: &TokenBuffer, from: usize) -> (bool, usize) {
    let shows = |t: &Token| match wake(t) {
        Token::RawVariable(rv) => {
            matches!(rv.group, 0xD0 | 0xDB | 0xDF | 0xE0) || rv.is_table_def_on() || rv.note_on().is_some()
        }
        t => t.is_paragraph_end() || t.to_plain_text().is_some() || t.is_tab() || matches!(t, Token::HardPage),
    };
    match (from..tokens.len()).find(|&i| shows(&tokens[i])) {
        Some(at) => (true, at),
        None => (false, tokens.len()),
    }
}

/// Whether a hard page right behind the text of newspaper columns, whose `lines` and `frames` are placed, still
/// stands in one of them: on the last line of text, in the next column or with room for an empty line. It
/// then ends this page, however far down the longest column reaches (live probe, 2027-01-02).
pub(super) fn fits_in_column(lines: &[LayoutLine], frames: &[[i32; 4]], height: i32, bottom: i32) -> bool {
    let (Some(line), Some(last)) = (lines.last(), frames.last()) else { return false };
    line.ended_by != LineBreakKind::HardReturn
        || line.margin_left_wpu < last[0]
        || line.y_top_wpu + line.line_height_wpu + height <= bottom
}

/// Behind the codes that WP wrote at `at` where delayed codes came due (`D1 16` .. `D1 17`), at the end of a page of its
/// own. They repeat what `D1 15` holds, which takes effect here at the beginning of a page of this layout.
pub(super) fn repeated_codes_end(tokens: &TokenBuffer, at: usize) -> Option<usize> {
    if tokens.get(at)?.due_delay_codes() != Some(true) {
        return None;
    }
    let end = (at + 1..tokens.len()).take(64).find(|&i| tokens[i].due_delay_codes() == Some(false))?;
    Some(end + 1)
}

#[cfg(test)]
mod tests {
    use super::lines_to_move;

    #[test]
    fn no_line_of_a_paragraph_stands_alone() {
        // Lines on the page and after it, from the pages of WP 8.1.
        for (soft, rest, moved) in [(1, 2, 1), (2, 1, 2), (3, 1, 1), (4, 1, 1), (2, 2, 0), (1, 4, 1), (4, 2, 0)] {
            assert_eq!(lines_to_move(soft, rest == 1), moved, "{soft} + {rest}");
        }
    }
}
