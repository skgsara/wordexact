//! Text at a center tab stop that is too wide for its line. See `docs/re/27-line-breaking.md`.

use super::*;

/// How often WP 8.1 measures the line again. Cutting text that is wider than the paper counts as one.
const STEPS: usize = 3;

/// Widest text, in sub units, that stays on the line after the center tab `item` (token `idx`), put into
/// the tab. WP places all text up to the next tab or the end of the paragraph as if it were centered,
/// ends the line where that reaches the right margin, and does the same with the line it got, until the
/// last word begins before the margin. Such a line can end beyond the margin.
///
/// Returns the last token read.
#[allow(clippy::too_many_arguments)]
pub(super) fn limit(
    item: &mut PendingItem,
    (tokens, idx): (&TokenBuffer, usize),
    line_left_wpu: i32,
    avail_sub: i64,
    state: &LayoutState,
    doc: &Document,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> usize {
    let Some(tm) = item.tab_meta.as_mut() else { return idx };
    let TabTarget::FixedWpu(stop) = tm.target else { return idx };
    if tm.align != crate::codes::TabAlign::Center {
        return idx;
    }
    let mut state = state.clone();
    let mut last: Option<(char, FontStyle)> = None;
    // Where each word begins and ends.
    let mut words: Vec<(i64, i64)> = Vec::new();
    let (mut at, mut open) = (0i64, false);
    let mut read = idx;
    for i in idx + 1..tokens.len() {
        read = i;
        let tok = page_end::wake(&tokens[i]);
        if tok.is_line_break() || tok.is_tab() || page_end::ends_paragraph(tok) {
            break;
        }
        if state.apply_inline_formatting_token(tok, doc) {
            continue;
        }
        let Some(it) =
            make_token_pending_item(tok, i, at, line_left_wpu, &state, metrics, options, last.as_ref())
        else {
            continue;
        };
        if it.kind == PendingKind::Tab {
            break;
        }
        last = it.glyph.as_ref().map(|(ch, style, _)| (*ch, style.clone()));
        let from = at;
        at += it.sub_wpu_width;
        if it.suppress_at_wrap {
            open = false;
            continue;
        }
        match words.last_mut().filter(|_| open) {
            Some(word) => word.1 = at,
            None => words.push((from, at)),
        }
        open = !it.can_break_after;
    }
    let target = i64::from(stop) * SUB_WPU_PER_WPU;
    let edge = i64::from(PRINTER_LEFT_EDGE_WPU - line_left_wpu) * SUB_WPU_PER_WPU;
    tm.room_sub = room(&words, target, avail_sub, edge);
    read
}

/// Width of the text up to the last of `words` that stays, or `None` if all of them fit.
fn room(words: &[(i64, i64)], target: i64, avail: i64, edge: i64) -> Option<i64> {
    let mut width = words.last()?.1;
    let start = |width: i64| (target - width / 2).max(edge);
    if start(width) + width <= avail {
        return None;
    }
    let first_over = |start: i64| words.partition_point(|w| start + w.1 <= avail);
    for step in 0..STEPS {
        let count = if step == 0 && edge + width > avail {
            first_over(edge)
        } else {
            first_over(start(width))
        };
        let &(begin, end) = words.get(count.checked_sub(1)?)?;
        width = end;
        if start(width) + begin < avail {
            break;
        }
    }
    Some(width)
}

#[cfg(test)]
mod tests {
    use super::room;

    /// Words that stay on the first line in live WP 8.1 (2027-01-01): `the` is 245 wide and `winter`
    /// 512, a space 67, the margins 1200 and 9000. For each stop: words in the paragraph, words on the line.
    #[test]
    fn as_many_words_stay_as_in_wp() {
        #[rustfmt::skip]
        let seen: &[(i64, i64, &[(usize, usize)])] = &[
            (5000, 245, &[(25, 25), (26, 25), (27, 26), (28, 27), (29, 27), (36, 27), (52, 27)]),
            (5000, 512, &[(13, 13), (14, 13), (15, 14), (16, 15), (17, 15), (28, 15)]),
            (7000, 245, &[(13, 13), (14, 13), (15, 14), (17, 14), (22, 14), (27, 14), (28, 16), (39, 16)]),
            (7000, 512, &[(7, 7), (8, 7), (9, 8), (12, 8), (15, 8), (16, 9), (22, 9)]),
            (8000, 245, &[(6, 6), (7, 6), (8, 7), (9, 7), (10, 8), (11, 8), (12, 7), (13, 7), (14, 8), (17, 8),
                (18, 7), (21, 7), (22, 8), (27, 8), (28, 11), (35, 11)]),
            (2500, 245, &[(27, 27), (28, 27), (45, 27)]),
            (4300, 512, &[(14, 14), (15, 15), (16, 15), (23, 15)]),
            (8000, 512, &[(3, 3), (4, 3), (5, 4), (6, 4), (7, 5), (8, 5), (9, 4), (10, 4), (11, 5), (14, 5),
                (15, 4), (16, 6), (19, 6)]),
        ];
        for &(stop, word, lines) in seen {
            for &(count, stay) in lines {
                let words: Vec<(i64, i64)> =
                    (0..count as i64).map(|i| (i * (word + 67), i * (word + 67) + word)).collect();
                let width = room(&words, stop - 1200, 7800, 348 - 1200);
                let here = width.map_or(count, |w| words.iter().filter(|x| x.1 <= w).count());
                assert_eq!(here, stay, "{count} words of {word} at {stop}");
            }
        }
    }
}
