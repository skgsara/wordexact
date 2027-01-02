//! How WP 8.1 measures text: whole-WPU advances, its own space width, line heights and the test
//! that ends a line. Rules and test vectors: `docs/re/27-line-breaking.md`.

use super::*;
use std::cell::{Cell, RefCell};

/// Right hyphenation zone of a new document, in 1/256 of the line width.
pub(super) const DEFAULT_HZONE_RIGHT_256: u8 = 10;

/// Advance of a character: rounded to whole WPU, each character alone. `em` is in 1/1000 em.
pub(super) fn advance_sub(em: i32, size_50pt: u32) -> i64 {
    let sub = i64::from(em) * i64::from(size_50pt);
    div_round_i64(sub.max(0), SUB_WPU_PER_WPU) * SUB_WPU_PER_WPU
}

/// [`advance_sub`] for a letter of `style`. The widths of the faces are kept in 1/1000 em. In Univers as WP's window has
/// it, 537 (`a`, `c`, `e`, `k`, `L`) is a little less, 536.7 to 536.9: 81, 89, 215 and 429 WPU at 9, 10, 24 and 48 points. At
/// 10 points that is the difference between 89 and 90, and a letter of text in five.
pub(super) fn letter_sub(style: &FontStyle, em: i32, size_50pt: u32) -> i64 {
    let below = em == 537 && style.family.starts_with(crate::font_choice::PRINTER_UNIVERS);
    if below && i64::from(em) * i64::from(size_50pt) % SUB_WPU_PER_WPU == SUB_WPU_PER_WPU / 2 {
        return advance_sub(em - 1, size_50pt);
    }
    advance_sub(em, size_50pt)
}

/// Advance of a space: a third of the font size in a proportional font, whatever the font says.
pub(super) fn space_sub(metrics: &dyn FontMetricsProvider, style: &FontStyle) -> i64 {
    if metrics.is_fixed_pitch(style) {
        return advance_sub(metrics.char_width_em(style, ' '), style.size_50pt);
    }
    div_round_i64(i64::from(style.size_50pt), 9) * SUB_WPU_PER_WPU
}

/// What justification adds to the spaces of a line.
///
/// WP counts it in pixels of its window (12 WPU at 100 %, by which the lines are laid out): the width of the line less that of its
/// text, each rounded to whole pixels, divided among the spaces in 1/256 pixel, rounded towards 0.
/// The spaces before a letter then move it by whole WPU, rounded towards 0. Found from the columns of 4,000
/// letters in 56 justified lines of WP's window, all of which it gives.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SpaceExtra {
    /// For one space, in 1/`unit` WPU.
    each: i64,
    /// Spaces that get 1/3000 WPU more, when `unit` is that.
    more: i64,
    /// WPU to a pixel, if `unit` is 1/256 pixel.
    pixel: Option<i64>,
}

impl SpaceExtra {
    /// For text `text` WPU wide with `spaces` spaces in a line `room` WPU wide.
    pub(super) fn of_line(room: i32, text: i32, spaces: i64) -> Self {
        Self::in_window(room, text, spaces, 12)
    }

    /// The same in a window with `pixel` WPU to a pixel.
    pub(super) fn in_window(room: i32, text: i32, spaces: i64, pixel: i64) -> Self {
        let pixels = |wpu: i32| (2 * i64::from(wpu) + pixel).div_euclid(2 * pixel);
        let missing = pixels(room) - pixels(text);
        Self { each: if spaces > 0 { missing * 256 / spaces } else { 0 }, more: 0, pixel: Some(pixel) }
    }

    /// WPU that `spaces` spaces get together, when counted in pixels.
    pub(super) fn before(&self, spaces: i64) -> i64 {
        spaces * self.each * self.pixel.unwrap_or(0) / 256
    }

    /// Exactly `total_sub` in all.
    pub(super) fn exact(total_sub: i64, spaces: i64) -> Self {
        if spaces == 0 {
            return Self::default();
        }
        Self { each: total_sub.div_euclid(spaces), more: total_sub.rem_euclid(spaces), pixel: None }
    }

    pub(super) fn is_none(&self) -> bool {
        self.each == 0 && self.more == 0
    }

    /// For the space number `index` of the line, counted from 0.
    pub(super) fn of_space(&self, index: i64) -> i64 {
        if self.pixel.is_some() {
            return (self.before(index + 1) - self.before(index)) * SUB_WPU_PER_WPU;
        }
        self.each + i64::from(index < self.more)
    }
}

/// Average width of small letters and spaces in English text, in 1/1000 em. The weights are those
/// of the average width in TrueType fonts; WP's own figures differ from it by 3% at most.
fn average_width_em(metrics: &dyn FontMetricsProvider, style: &FontStyle) -> i32 {
    const WEIGHTS: [i32; 26] = [
        64, 14, 27, 35, 100, 20, 14, 42, 63, 3, 6, 35, 20, 56, 56, 17, 4, 49, 56, 71, 31, 10, 18, 3, 18, 2,
    ];
    if metrics.is_fixed_pitch(style) {
        return metrics.char_width_em(style, 'n');
    }
    let letters: i32 = ('a'..='z').zip(WEIGHTS).map(|(c, w)| w * metrics.char_width_em(style, c)).sum();
    (letters + 166 * 333 + 500) / 1000
}

/// Width of the average letter of a font in WPU; see [`average_width_em`].
pub(super) fn average_advance_wpu(metrics: &dyn FontMetricsProvider, style: &FontStyle) -> i32 {
    (advance_sub(average_width_em(metrics, style), style.size_50pt) / SUB_WPU_PER_WPU) as i32
}

/// What Letter and Word Spacing add to a character, in WPU. Both are percentages: of the font's
/// average letter, and of the space of [`space_sub`]. WP 8.1 rounds down. In its window a font of the
/// printer moves in whole dots of 1/300 inch: what is added is then rounded to the nearest 4 WPU.
pub(super) fn spacing_extra(
    (letter, word): (u16, u16),
    metrics: &dyn FontMetricsProvider,
    style: &FontStyle,
    is_space: bool,
) -> i32 {
    let (percent, normal) = if is_space {
        (word, space_sub(metrics, style))
    } else {
        (letter, advance_sub(average_width_em(metrics, style), style.size_50pt))
    };
    let normal = (normal / SUB_WPU_PER_WPU) as i32;
    let extra = (normal * (i32::from(percent) - 100)).div_euclid(100);
    if (style.family.starts_with("Printer ") || *style.family == *crate::font_choice::LINE_PRINTER) && !OutputDevice::postscript_fonts() {
        return (extra.abs() + 2) / 4 * 4 * extra.signum();
    }
    extra
}

/// Space above the baseline and below it for a face with cap height `cap_em` and descender depth
/// `desc_em` (both positive, in 1/1000 em). WP's window puts the baseline of every fixed-pitch face at
/// 11/16 of the line; its print goes by the face, as with others.
pub(super) fn line_split(size_50pt: u32, cap_em: i32, desc_em: i32, fixed_pitch: bool) -> (i32, i32) {
    let em = (size_50pt / 3) as i32;
    if fixed_pitch && !printed::active() {
        let below = (em * 5 + 8) / 16;
        return (em - below, below);
    }
    let wpu = |v: i32| div_round_i64(i64::from(v) * i64::from(size_50pt), SUB_WPU_PER_WPU) as i32;
    let (cap, desc) = (wpu(cap_em), wpu(desc_em));
    let rest = em - cap - desc;
    let leading = if fixed_pitch { 0 } else { WP81_AUTO_LEADING_WPU };
    let below = desc + rest.div_euclid(2) + rest.rem_euclid(2) - leading / 2;
    (em + leading - below, below)
}

/// How far bold, italic and bold italic text of the printer's Times reaches below that of the
/// regular face, by font size. The line is not higher unless faces are mixed.
const PRINTER_TIMES_DEPTH: [(u32, [i32; 3]); 18] = [
    (400, [1, 2, 4]), (450, [1, 2, 3]), (500, [1, 2, 4]), (550, [2, 3, 5]), (600, [1, 2, 4]),
    (650, [2, 3, 5]), (700, [2, 3, 6]), (720, [1, 3, 5]), (800, [2, 4, 6]), (900, [1, 4, 6]),
    (1000, [2, 5, 8]), (1100, [2, 5, 9]), (1200, [3, 5, 10]), (1400, [3, 6, 11]),
    (1800, [4, 8, 14]), (2000, [4, 8, 15]), (2400, [4, 10, 18]), (3000, [5, 12, 22]),
];

/// See [`PRINTER_TIMES_DEPTH`]. Other faces are measured like their regular one; only the bold italic of Roman-WP stands
/// a little higher and that of Bitstream Arrus a little lower, in the window and in print. Read with `?Line` from lines
/// that mix it with upright text in 45 sizes from 6 to 28.5 point; Helve-WP has no difference.
fn style_depth(style: &FontStyle) -> i32 {
    // Asked for every character, and nearly always for the style of the one before.
    thread_local!(static LAST: Cell<Option<(FontStyle, i32)>> = const { Cell::new(None) });
    if let Some((_, depth)) = LAST.get().filter(|(s, _)| s == style) {
        return depth;
    }
    let depth = style_depth_of(style);
    LAST.set(Some((*style, depth)));
    depth
}

fn style_depth_of(style: &FontStyle) -> i32 {
    let bold = style.bold || style.family.contains("Bold");
    let italic = style.italic || style.family.contains("Italic");
    let column = match (bold, italic) {
        (false, false) => return 0,
        (true, false) => 0,
        (false, true) => 1,
        (true, true) => 2,
    };
    if style.family.starts_with(crate::font_choice::PRINTER_TIMES) {
        let near = |size: u32| size.abs_diff(style.size_50pt);
        let (size, depths) = PRINTER_TIMES_DEPTH.into_iter().min_by_key(|&(size, _)| near(size)).unwrap_or_default();
        let scaled = i64::from(depths[column]) * i64::from(style.size_50pt);
        return div_round_i64(scaled, i64::from(size.max(1))) as i32;
    }
    // Cap height and depth of the regular and the italic face: bold italic text stands as the italic one says.
    const MIXED: [(&str, [(i32, i32); 2]); 2] =
        [("Roman-WP", [(662, 210), (661, 197)]), ("Bitstream Arrus", [(729, 289), (729, 294)])];
    match MIXED.iter().find(|(name, _)| column == 2 && style.family.starts_with(name)) {
        Some((_, marks)) => {
            let [regular, italic] = marks.map(|(cap, depth)| line_split(style.size_50pt, cap, depth, false).0);
            regular - italic
        }
        None => 0,
    }
}

/// A font's answers, remembered while one page is laid out: text asks for the same few styles
/// and characters again and again. The font must not change during that time.
pub(super) struct CachedMetrics<'a> {
    inner: &'a dyn FontMetricsProvider,
    /// Widths of ASCII characters in the two styles asked for last; `i32::MIN` is "not yet".
    widths: RefCell<[Option<(FontStyle, [i32; 128])>; 2]>,
    /// The same of the widths in the window, where they are others (`i32::MAX`: they are not).
    drawn: RefCell<Option<(FontStyle, [i32; 128])>>,
    lines: Cell<[Option<(FontStyle, FontLineMetrics)>; 2]>,
    fixed: Cell<[Option<(FontStyle, bool)>; 2]>,
}

impl<'a> CachedMetrics<'a> {
    pub(super) fn new(inner: &'a dyn FontMetricsProvider) -> Self {
        Self {
            inner,
            widths: RefCell::new([None; 2]),
            drawn: RefCell::new(None),
            lines: Cell::new([None; 2]),
            fixed: Cell::new([None; 2]),
        }
    }
}

/// The value kept for `style` in a cache of the two styles used last, or a new one from `make`.
fn two_styles<T: Copy>(
    cache: &Cell<[Option<(FontStyle, T)>; 2]>,
    style: &FontStyle,
    make: impl FnOnce() -> T,
) -> T {
    let [first, second] = cache.get();
    if let Some((_, value)) = first.filter(|(s, _)| s == style) {
        return value;
    }
    let value = match second.filter(|(s, _)| s == style) {
        Some((_, value)) => value,
        None => make(),
    };
    cache.set([Some((*style, value)), first]);
    value
}

impl FontMetricsProvider for CachedMetrics<'_> {
    fn face_marks(&self, style: &FontStyle) -> super::FaceMarks {
        self.inner.face_marks(style)
    }

    fn drawn_width_em(&self, style: &FontStyle, ch: char) -> Option<i32> {
        let at = ch as usize;
        if at >= 128 {
            return self.inner.drawn_width_em(style, ch);
        }
        let mut drawn = self.drawn.borrow_mut();
        let (_, table) = match &mut *drawn {
            Some(kept) if kept.0 == *style => kept,
            other => other.insert((*style, [i32::MIN; 128])),
        };
        if table[at] == i32::MIN {
            table[at] = self.inner.drawn_width_em(style, ch).unwrap_or(i32::MAX);
        }
        Some(table[at]).filter(|&em| em != i32::MAX)
    }

    fn cap_height_em(&self, style: &FontStyle) -> i32 {
        self.inner.cap_height_em(style)
    }

    fn char_width_em(&self, style: &FontStyle, ch: char) -> i32 {
        let at = ch as usize;
        if at >= 128 {
            return self.inner.char_width_em(style, ch);
        }
        let mut widths = self.widths.borrow_mut();
        if !widths[0].as_ref().is_some_and(|(s, _)| s == style) {
            widths.swap(0, 1);
            if !widths[0].as_ref().is_some_and(|(s, _)| s == style) {
                widths[0] = Some((*style, [i32::MIN; 128]));
            }
        }
        let Some((_, table)) = widths[0].as_mut() else {
            return self.inner.char_width_em(style, ch);
        };
        if table[at] == i32::MIN {
            table[at] = self.inner.char_width_em(style, ch);
        }
        table[at]
    }

    fn kern_em(&self, style: &FontStyle, left: char, right: char) -> i32 {
        self.inner.kern_em(style, left, right)
    }

    fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32 {
        self.inner.char_advance_wpu(style, ch)
    }

    fn kern_wpu(&self, style: &FontStyle, left: char, right: char) -> i32 {
        self.inner.kern_wpu(style, left, right)
    }

    fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics {
        two_styles(&self.lines, style, || self.inner.line_metrics_wpu(style))
    }

    fn is_fixed_pitch(&self, style: &FontStyle) -> bool {
        two_styles(&self.fixed, style, || self.inner.is_fixed_pitch(style))
    }
}

/// Line metrics of a style. Bold and italic do not change the height of a line.
pub(super) fn line_metrics(metrics: &dyn FontMetricsProvider, style: &FontStyle) -> FontLineMetrics {
    let mut lm = metrics.line_metrics_wpu(style);
    if OutputDevice::postscript_fonts() && style.family.starts_with("Printer ") {
        // These have a baseline of their own in each style: 12 point Times Italic stands 2 WPU higher in
        // its line, so that a line which mixes it with upright text is 226 high, not 224.
        return lm;
    }
    if style.bold || style.italic {
        let regular = FontStyle { bold: false, italic: false, ..style.clone() };
        let plain = metrics.line_metrics_wpu(&regular);
        (lm.ascender_wpu, lm.descender_wpu) = (plain.ascender_wpu, plain.descender_wpu);
        lm.line_height_wpu = plain.line_height_wpu;
    }
    let depth = style_depth(style);
    lm.ascender_wpu -= depth;
    lm.descender_wpu -= depth;
    lm
}

impl LayoutState {
    /// Line metrics of a style where this state is in force. A fixed line height leaves three
    /// quarters of it above the baseline, whatever the font.
    pub(super) fn line_metrics(&self, metrics: &dyn FontMetricsProvider, style: &FontStyle) -> FontLineMetrics {
        let mut lm = line_metrics(metrics, style);
        let height = self.fixed_line_wpu;
        if height > 0 {
            lm.line_height_wpu = height;
            lm.ascender_wpu = height * 3 / 4;
            lm.descender_wpu = lm.ascender_wpu - height;
        }
        if self.leading_wpu != 0 {
            let added = self.leading_wpu.max(1 - lm.line_height_wpu);
            lm.line_height_wpu += added;
            lm.descender_wpu -= added;
        }
        lm
    }
}

/// Height of a line in line spacing `fp16` (1/65536).
pub(super) fn spaced(height_wpu: i32, fp16: u32) -> i32 {
    ((i64::from(height_wpu) * i64::from(fp16)) >> 16).max(1) as i32
}

/// Whether a space in front of the tokens `rest` ends its line, which is `too_wide` with it. Two spaces that go
/// beyond the margin stay on the line, others begin the next one. One is enough if a code that changes something
/// stands between it and the return (18 kinds of code, live probe): the return then has a line of its own.
pub(super) fn spaces_end_line<'a>(
    item: &PendingItem,
    line: &mut PendingLine,
    avail_sub: i64,
    too_wide: bool,
    rest: impl Iterator<Item = &'a Token>,
    (state, doc): (&LayoutState, &Document),
) -> bool {
    let is_space = |it: &PendingItem| it.kind == PendingKind::Space && it.suppress_at_wrap;
    if !is_space(item) {
        return false;
    }
    if line.last().is_some_and(is_space) {
        return line.end_sub(None, avail_sub) > avail_sub;
    }
    too_wide && !line.is_empty() && changes_something_before_return(rest, state, doc)
}

fn changes_something_before_return<'a>(rest: impl Iterator<Item = &'a Token>, state: &LayoutState, doc: &Document) -> bool {
    let mut changes = false;
    let mut now = state.clone();
    for tok in rest {
        match tok {
            Token::HardReturn => return changes,
            Token::RawVariable(rv) if rv.is_hard_eol() => return changes,
            Token::RawVariable(rv) if matches!(rv.group, 0xE0 | 0xD0) || tok.to_plain_text().is_some() => return false,
            // The end of a style; codes that are not part of the format: a start of Block Protect, Conditional End of Page.
            Token::RawVariable(rv) if matches!((rv.group, rv.subgroup), (0xDD, 0x08) | (0xD4, 0x1F | 0x26)) => changes = true,
            Token::AttrOn(_) | Token::AttrOff(_) | Token::RawVariable(_) | Token::MarginLeft(_) | Token::MarginRight(_) => {
                changes = changes || now.apply_inline_formatting_token(tok, doc) && now != *state;
            }
            Token::RawSingleByte(0x8C) => {}
            _ => return false,
        }
    }
    false
}

/// Whether a line would be too long with one more item, so that the item starts a new line.
///
/// `end` is the end of the line with the item, `cur_end` without it. A justified line may be a
/// little too long, because its spaces are squeezed: by the right hyphenation zone. Its last word
/// may stand there, but no other word can follow a space that ends beyond the margin. Of the width an
/// indent takes from the line, `indent_wpu`, the zone has no part (60 documents).
pub(super) fn overflows(
    end: i64,
    cur_end: i64,
    avail_sub: i64,
    just: Justification,
    last_break: Option<usize>,
    line: &[PendingItem],
    hzone_right_256: u8,
    indent_wpu: i32,
) -> bool {
    if end <= avail_sub {
        return false;
    }
    if !matches!(just, Justification::Full | Justification::All) {
        return true;
    }
    let width = avail_sub / SUB_WPU_PER_WPU;
    let text = (width - i64::from(indent_wpu)).max(0);
    if end > (width * 256 + text * i64::from(hzone_right_256)) / 256 * SUB_WPU_PER_WPU {
        return true;
    }
    last_break
        .filter(|&b| line.get(b).is_some_and(|it| it.suppress_at_wrap))
        .is_some_and(|b| {
            let word: i64 = line[b + 1..].iter().map(|it| it.sub_wpu_width).sum();
            cur_end - word > avail_sub
        })
}

/// Whether a tab starts a new line because its stop is at the right margin or beyond.
///
/// The text before it stays on the line, also if it ends right at the margin.
pub(super) fn tab_starts_line(item: &PendingItem, line: &mut PendingLine, avail_sub: i64) -> bool {
    use crate::codes::TabAlign;
    let at_margins = |m: &TabMeta| matches!(m.target, TabTarget::MarginRight | TabTarget::MarginCenter { .. });
    if item.tab_meta.as_deref().is_some_and(at_margins) && !line.is_empty() {
        // Text set at the margins begins a line if the one before it is full.
        return line.end_sub(None, avail_sub) >= avail_sub;
    }
    if !matches!(item.kind, PendingKind::Tab | PendingKind::Gap) || line.is_empty() {
        return false;
    }
    if line.end_sub(None, avail_sub) > avail_sub {
        // Only squeezed text or spaces reach beyond the margin. They stay on their line. A gap without width
        // is a place for a hyphen.
        return item.kind == PendingKind::Tab || item.tab_meta.is_some();
    }
    match item.tab_meta.as_deref() {
        // Text can end at the margin, but not begin there.
        Some(TabMeta { target: target @ TabTarget::FixedWpu(_), align, .. }) => {
            let stop = resolve_tab_target_sub(*target, avail_sub);
            stop > avail_sub || stop == avail_sub && *align != TabAlign::Right
        }
        Some(_) => false,
        None => item.sub_wpu_width > 0 && line.end_sub(Some(item), avail_sub) >= avail_sub,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_and_line_height_match_wp() {
        // Ascents measured in WP 8.1 at 10, 12, 14.4, 24 and 60 pt.
        let sizes = [500, 600, 720, 1200, 3000];
        for (cap, desc, ascents) in [
            (662, 210, [156, 181, 210, 326, 762]),
            (683, 227, [157, 182, 211, 327, 764]),
            (729, 289, [156, 180, 209, 324, 756]),
            (718, 207, [161, 187, 217, 338, 791]),
        ] {
            for (size, ascent) in sizes.into_iter().zip(ascents) {
                let (above, below) = line_split(size, cap, desc, false);
                assert_eq!((above, above + below), (ascent, size as i32 / 3 + 24), "{cap}/{desc} at {size}");
            }
        }
        for (size, ascent) in sizes.into_iter().zip([114, 137, 165, 275, 687]) {
            let (above, below) = line_split(size, 564, 154, true);
            assert_eq!((above, above + below), (ascent, size as i32 / 3));
        }
    }

    /// Counts what a layout asks of the font.
    #[derive(Default)]
    struct Counting {
        widths: Cell<usize>,
        lines: Cell<usize>,
    }

    impl FontMetricsProvider for Counting {
        fn char_width_em(&self, style: &FontStyle, ch: char) -> i32 {
            self.widths.set(self.widths.get() + 1);
            FallbackMetrics.char_width_em(style, ch)
        }
        fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32 {
            FallbackMetrics.char_advance_wpu(style, ch)
        }
        fn kern_wpu(&self, style: &FontStyle, left: char, right: char) -> i32 {
            FallbackMetrics.kern_wpu(style, left, right)
        }
        fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics {
            self.lines.set(self.lines.get() + 1);
            FallbackMetrics.line_metrics_wpu(style)
        }
    }

    /// Every character asked the font for its width and for the height of its line.
    #[test]
    fn a_page_asks_the_font_once_for_a_style_and_a_character() {
        let mut doc = Document::new();
        for i in 0..60 {
            doc.insert_str(&format!("Paragraph {i} of plain text that fills its lines. "));
            doc.toggle_attribute(Attribute::Bold);
            doc.insert_str("Some of it is bold, ");
            doc.toggle_attribute(Attribute::Bold);
            doc.insert_str("and the rest is not: the quick brown fox jumps over the lazy dog.\n");
        }
        let chars = doc.tokens().iter().filter(|t| matches!(t, Token::Char(_))).count();
        let font = Counting::default();
        let opts = LayoutOptions::default();
        let layout = layout_document_pages(&doc, &font, &opts);
        assert!(layout == layout_document_pages(&doc, &FallbackMetrics, &opts));
        let pages = layout.pages.len();
        assert!(chars > 6000 && pages >= 2, "{chars} characters on {pages} pages");
        let (widths, lines) = (font.widths.get(), font.lines.get());
        assert!(widths < 200 * pages, "{widths} widths asked for {chars} characters");
        assert!(lines < 200 * pages, "{lines} line heights asked for {chars} characters");
    }

    #[test]
    fn spaces_do_not_depend_on_the_font() {
        let style = |size_50pt| FontStyle { size_50pt, ..FontStyle::default() };
        for (size, wpu) in [(600, 67), (500, 56), (200, 22), (2400, 267)] {
            assert_eq!(space_sub(&FallbackMetrics, &style(size)), wpu * SUB_WPU_PER_WPU);
        }
    }

    /// Lines of upright and bold italic text in WP 8.1: how much higher than one of upright text alone.
    #[test]
    fn bold_italic_text_makes_a_mixed_line_higher() {
        let more = |family: &str, size_50pt| {
            style_depth_of(&FontStyle { family: family.into(), bold: true, italic: true, size_50pt })
        };
        assert_eq!([375, 400, 550, 600, 650, 700, 1000, 1025, 1275].map(|s| more("Roman-WP", s)), [0, -1, -2, -1, -2, -1, -1, -3, -3]);
        assert_eq!([500, 550, 650, 700, 1250].map(|s| more("Bitstream Arrus", s)), [1, 1, 0, 1, 2]);
        assert_eq!(more("Helve-WP", 1000), 0);
    }
}
