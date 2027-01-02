//! Large first letters of a paragraph (Format > Paragraph > Drop Cap). Rules measured in the
//! PostScript of WP 8.1; see `docs/re/37-format-commands.md`.

use super::boxes::style_rules;
use super::para_border::painted;
use super::*;
use crate::codes::BoxWrapType;
use crate::drop_cap::DropCap;
use crate::native_graphics::{read_border, read_fill, Border, LineStyle};

/// Leftmost place of the letters: WP's printer reaches no further.
const PRINTER_LEFT_EDGE_WPU: i32 = 360;

/// Space between a border or fill and the letters, at the sides and above and below: a tenth of
/// the height, at the sides in steps of a 300th of an inch.
fn inside_wpu(height: i32) -> (i32, i32) {
    ((height + 20) / 40 * 4, height / 10)
}

/// Large letters that stand on the page beside the line `line`.
pub(super) struct PlacedCap {
    pub(super) line: usize,
    glyphs: Vec<PositionedGlyph>,
    fill: Option<LayoutRect>,
    rules: Vec<LayoutRule>,
}

/// What the text has to do for the letters.
pub(super) struct CapRoom {
    pub(super) cap: PlacedCap,
    /// Stand for the letters in the first line.
    pub(super) gaps: Vec<PendingItem>,
    /// The place the lines beside the letters keep free.
    pub(super) area: BoxExclusion,
    pub(super) text_down_wpu: i32,
    /// First token behind the letters.
    pub(super) next: usize,
    /// Height that has to stay on one page.
    pub(super) height_wpu: i32,
}

/// Most letters a drop cap has: what the code can count, so that a word of any length has an end.
const MOST_LETTERS: usize = u8::MAX as usize;

/// The letters of the drop cap that starts at `from`: token and character of each.
fn letters(cap: &DropCap, tokens: &TokenBuffer, from: usize) -> Vec<(usize, char)> {
    let mut out = Vec::new();
    let mut count = 0;
    for at in from..tokens.len() {
        let Some(c) = tokens[at].to_plain_text() else {
            match &tokens[at] {
                Token::RawFixed { code: 0xF1, .. } => break,
                Token::RawVariable(rv) if matches!(rv.group, 0xD0 | 0xE0) => break,
                _ => continue,
            }
        };
        if matches!(c, '\n' | '\t') || (cap.characters == 0 && c == ' ') || tokens[at].is_line_break() {
            break;
        }
        out.push((at, c));
        count += usize::from(c != ' ');
        let most = if cap.characters == 0 { MOST_LETTERS } else { cap.characters.into() };
        if count >= most || out.len() >= 2 * MOST_LETTERS {
            break;
        }
    }
    while out.last().is_some_and(|l| l.1 == ' ') {
        out.pop();
    }
    out
}

/// Lay out the letters of `cap` at token `from`, which stands at `x` in a line that begins at
/// `y_top`. `None` if the paragraph has no letters there.
#[allow(clippy::too_many_arguments)]
pub(super) fn place(
    cap: &DropCap,
    doc: &Document,
    tokens: &TokenBuffer,
    from: usize,
    (x, y_top): (i32, i32),
    line: usize,
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> Option<CapRoom> {
    let letters = letters(cap, tokens, from);
    let mut next = letters.last()?.0 + 1;
    // A space behind them takes no room.
    let mut at = next;
    while let Some(token) = tokens.get(at) {
        at += 1;
        match token {
            // What WP's formatter noted about the letters.
            Token::RawVariable(rv) if rv.group == 0xE2 => {}
            t if t.to_plain_text() == Some(' ') && !t.is_line_break() => next = at,
            _ => break,
        }
    }
    let mut font = state.clone();
    font.letter_word_spacing = (100, 100);
    let packet = |pid: u16| doc.wpd_prefix().and_then(|p| p.packet_by_id(pid));
    if let Some(face) = packet(cap.font_pid).and_then(|p| p.layout_face()) {
        font.base_family = face.into();
    }
    for (code, count) in font.attr_counts.iter_mut().enumerate().take(16) {
        if cap.attribute_mask >> code & 1 != 0 {
            *count = cap.attributes >> code & 1;
        }
    }
    if let Some((rgb, shade)) = cap.color {
        font.text_color_rgb = rgb;
        font.text_shading_pct = shade.min(100);
    }
    let body = default_metrics_for(state, metrics);
    let lines = i32::from(cap.lines);
    let height = body.ascender_wpu + (lines - 1) * body.line_height_wpu;

    let prefix = doc.wpd_prefix();
    let border = prefix.filter(|_| cap.border_pid != 0).and_then(|p| read_border(p, cap.border_pid));
    let fill = prefix.filter(|_| cap.fill_pid != 0).and_then(|p| read_fill(p, cap.fill_pid)).map(|f| f.0);
    let framed = border.is_some() || fill.is_some();
    let border = border.unwrap_or_else(Border::default);
    let edge = |e: usize| border.edges[e].as_ref().map_or(0, LineStyle::thickness);
    let (side, above) = if framed { inside_wpu(height) } else { (0, 0) };
    let letter_height = (height - edge(2) - edge(3) - 2 * above).max(body.ascender_wpu / 4);

    // As large as makes the capitals that high.
    // WP measures the regular face for bold and italic letters too.
    let (_, style, _) = font.effective_style_and_offset('M');
    let style = FontStyle { bold: false, italic: false, ..style };
    let cap_wpu = div_round_i64(i64::from(metrics.cap_height_em(&style)) * i64::from(style.size_50pt), SUB_WPU_PER_WPU);
    let size = i64::from(letter_height) * i64::from(style.size_50pt) / cap_wpu.max(1);
    font.base_size_50pt = size.clamp(50, 60_000) as u32;
    let size_wpu = (font.base_size_50pt / 3) as i32;

    let mut items: Vec<PendingItem> = Vec::with_capacity(letters.len());
    for &(at, c) in &letters {
        items.push(make_char_pending_item(at, c, &font, metrics, options, None));
    }
    let width: i32 = items.iter().map(|i| i.advance_wpu).sum();
    let frame_width = width + 2 * side + edge(0) + edge(1);
    // Between the frame and the text on its right: a fifth of the size of the text.
    let outside = if framed { (state.effective_style_and_offset('M').1.size_50pt / 15) as i32 } else { 0 };
    let whole = frame_width + outside;
    // The part in the margin counts from the frame of the first letter, however many there are.
    // One letter that stands wholly in the margin keeps its distance from the text too.
    let first = items.first()?.advance_wpu + frame_width - width;
    let moved = first + if cap.into_margin == 0xFFFF && letters.len() == 1 { outside } else { 0 };
    let left = x - (i64::from(moved) * i64::from(cap.into_margin) / 0xFFFF) as i32;
    let left = left.max(PRINTER_LEFT_EDGE_WPU.min(x));
    // The letters with what reaches above and below capitals take as much as a line of their size.
    let own = font.line_metrics(metrics, &items.first()?.glyph.as_ref()?.1);
    let down = if cap.allow_diacritic { (own.ascender_wpu - height).max(0) } else { 0 };
    let baseline = y_top + down + height - edge(3) - above;

    let mut glyphs = Vec::with_capacity(items.len());
    let mut at_x = left + edge(0) + side;
    let under = own.underline_offset_wpu;
    for item in &items {
        if let Some((ch, style, dec)) = item.glyph {
            glyphs.push(PositionedGlyph {
                token_index: item.token_index,
                ch,
                style,
                x_wpu: at_x,
                baseline_y_wpu: baseline + item.y_shift_wpu,
                advance_wpu: item.advance_wpu,
                is_space: item.kind == PendingKind::Space,
                underline: dec.underline,
                double_underline: dec.double_underline,
                strikeout: dec.strikeout,
                redline: dec.redline,
                reverse_video: dec.reverse_video,
                outline: dec.outline,
                shadow: dec.shadow,
                underline_offset_wpu: under,
                underline_thickness_wpu: own.underline_thickness_wpu,
                strikeout_offset_wpu: own.strikeout_offset_wpu,
                color_rgb: dec.color_rgb,
                highlight_rgb: dec.highlight_rgb,
                run: RunStart::GoesOn,
            });
        }
        at_x += item.advance_wpu;
    }
    let top = y_top + down;
    // Room for what hangs below the line makes the frame higher, not the letters smaller.
    let under_line =
        if cap.allow_descender { size_wpu.min(WP81_AUTO_LEADING_WPU) - own.descender_wpu } else { 0 };
    let height = height + under_line;
    let mut rules = Vec::new();
    for (e, vertical, x, y, length) in [
        (2, false, left, top, frame_width),
        (3, false, left, top + height - edge(3), frame_width),
        (0, true, left, top, height),
        (1, true, left + frame_width - edge(1), top, height),
    ] {
        if let Some(style) = &border.edges[e] {
            style_rules(&mut rules, style, vertical, x, y, length);
        }
    }
    let fill = fill.map(|rgb| LayoutRect { x_wpu: left, y_wpu: top, width_wpu: frame_width, height_wpu: height, rgb });

    // The first line keeps the room free itself: one gap for each letter, so that the caret can
    // stand in front of every one of them.
    let right = left + whole;
    let mut room = (right - x).max(0);
    let count = items.len() as i32;
    let gaps = items.iter().enumerate().map(|(i, item)| {
        let share = if i as i32 == count - 1 { room } else { item.advance_wpu.min(room) };
        room -= share;
        PendingItem {
            token_index: item.token_index,
            kind: PendingKind::Glyph,
            sub_wpu_width: i64::from(share) * SUB_WPU_PER_WPU,
            drawn_less_sub: 0,
            advance_wpu: share,
            y_shift_wpu: 0,
            line_metrics: body,
            can_break_after: false,
            suppress_at_wrap: false,
            glyph: None,
            tab_meta: None,
            hyperlink_slot: None,
        }
    });
    let text_down_wpu = down + i32::from(cap.text_down) * body.line_height_wpu;
    Some(CapRoom {
        gaps: gaps.collect(),
        area: BoxExclusion {
            x0_wpu: left.min(x),
            y0_wpu: y_top,
            x1_wpu: right,
            y1_wpu: if cap.no_wrap { y_top } else { baseline + edge(3) + above + under_line },
            wrap: BoxWrapType::SquareRight,
        },
        text_down_wpu,
        next,
        height_wpu: height.max(lines * body.line_height_wpu) + down,
        cap: PlacedCap { line, glyphs, fill, rules },
    })
}

/// The drop cap whose letters start with `token`. Text in front of it on the line, as the number
/// of a footnote is, and the end of the paragraph leave it without letters.
pub(super) fn due(state: &mut LayoutState, line: &[PendingItem], token: &Token) -> Option<Arc<DropCap>> {
    let ends = token.is_line_break();
    let starts = !ends && token.to_plain_text().is_some_and(|c| !matches!(c, '\n' | '\t' | ' '));
    let cap = state.drop_cap.take_if(|_| starts || ends)?;
    (starts && line.iter().all(|item| item.glyph.is_none())).then_some(cap)
}

/// Margins of a line at `y_top` of a header, footer or note, which can stand beside letters.
pub(super) fn margins(state: &LayoutState, y_top: i32) -> (i32, i32) {
    let (left, right) = state.line_margins();
    match &state.cap_area {
        Some(area) if y_top < area.y1_wpu => (left.max(area.x1_wpu), right),
        _ => (left, right),
    }
}

/// As [`finish`] for a text whose lines are still moved to their columns one by one: the borders
/// go with their lines.
pub(super) fn finish_in_lines(caps: Vec<PlacedCap>, lines: &mut [LayoutLine]) {
    for mut cap in caps {
        let (at, fill, rules) = (cap.line, cap.fill.take(), std::mem::take(&mut cap.rules));
        finish(vec![cap], lines, &mut Vec::new(), &mut Vec::new());
        let (Some(line), Some(area)) = (lines.get_mut(at), fill.or_else(|| frame_of(&rules))) else { continue };
        line.boxes.push(LayoutGraphicsBox { anchor: crate::codes::BoxAnchor::Paragraph, ..painted(area, None, rules) });
    }
}

/// The place a border without a fill takes.
fn frame_of(rules: &[LayoutRule]) -> Option<LayoutRect> {
    let (x, y) = (rules.iter().map(|r| r.x0_wpu).min()?, rules.iter().map(|r| r.y0_wpu).min()?);
    let (x1, y1) = (rules.iter().map(|r| r.x1_wpu).max()?, rules.iter().map(|r| r.y1_wpu).max()?);
    Some(LayoutRect { x_wpu: x, y_wpu: y, width_wpu: x1 - x, height_wpu: y1 - y, rgb: [0xFF; 3] })
}

/// Put the letters into their lines, and their borders on the page.
pub(super) fn finish(
    caps: Vec<PlacedCap>,
    lines: &mut [LayoutLine],
    fills: &mut Vec<LayoutRect>,
    rules: &mut Vec<LayoutRule>,
) {
    for cap in caps {
        if let Some(line) = lines.get_mut(cap.line) {
            line.glyphs.splice(0..0, cap.glyphs);
            fills.extend(cap.fill);
            rules.extend(cap.rules);
        }
    }
}
