//! Places of letters in print.
//!
//! WP 8.1 breaks lines with whole WPU (1/1200 inch), but the letters it prints with its own faces
//! are bitmaps for 300 dots per inch, whose advances are whole dots (4 WPU). So the letters of a
//! printed line stand elsewhere than those of the same line in the window. The rules were read
//! from WP's own PostScript; see `docs/re/09-postscript-pdf-export.md`, section 1.6.

use super::{div_round_i64, FontMetricsProvider, FontStyle, Justification, PendingItem, PendingKind, TabTarget, SUB_WPU_PER_WPU};
use crate::codes::TabAlign;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// What a layout is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum OutputDevice {
    /// The window: every letter at its place in WPU.
    #[default]
    Screen,
    /// WP's PostScript: letters advance by whole dots of 1/300 inch. Lines and pages end at the same
    /// places.
    Printer,
    /// The same with the fonts of a PostScript printer chosen in WP: text in a font of the
    /// printer has the widths of Times, Helvetica and Courier in every size. WP then ends lines and pages by
    /// these, in its window too; without such a printer it uses faces of its own, as `Printer` does.
    PostScriptPrinter,
}

impl OutputDevice {
    /// The device the present layout is for.
    pub fn current() -> Self {
        DEVICE.get()
    }

    /// Whether fonts of the printer are those of a PostScript printer now.
    pub fn postscript_fonts() -> bool {
        Self::current() == Self::PostScriptPrinter
    }
}

thread_local! {
    static DEVICE: Cell<OutputDevice> = const { Cell::new(OutputDevice::Screen) };
}

thread_local! {
    static OWN_SPACES: Cell<bool> = const { Cell::new(false) };
}

/// Whether WP prints the spaces of a font of the PostScript printer with that font's own width instead of
/// a ninth of the size (in 1/50 point). This begins with the line behind a letter that had to come from
/// a symbol font, and ends with the next letter in one of WP's faces. Lines still end where they
/// would with the usual spaces. Right for 98% of 18,794 pieces of text in WP's print of the test files.
fn own_spaces(style: &FontStyle) -> bool {
    OWN_SPACES.get() && OutputDevice::postscript_fonts() && is_printer_face(&style.family)
}

thread_local! {
    /// Widths in 1/1000 em of letters in fonts of the PostScript printer, whose places are not rounded.
    static EXACT: RefCell<HashMap<(FontStyle, char), i32>> = RefCell::new(HashMap::new());
    /// Edges of the em dash in the styles that have one.
    static DASHES: RefCell<HashMap<FontStyle, (i32, i32)>> = RefCell::new(HashMap::new());
}

/// Remembers the width of a letter that is being set.
pub(super) fn note_width(metrics: &dyn FontMetricsProvider, style: &FontStyle, ch: char, em: i32) {
    if OutputDevice::postscript_fonts() && is_printer_face(&style.family) {
        EXACT.with_borrow_mut(|m| m.insert((*style, ch), em));
    } else if ch == '—' && active() {
        let edges = metrics.face_marks(style).dash_em;
        DASHES.with_borrow_mut(|m| m.insert(*style, edges));
    }
}

/// Advance of the em dash in print. WP takes the width of its bitmap, which has whole bytes, and
/// what it stands to the right of the pen: 691 of 741 advances in 39 faces from 8 to 48 point, nearly all
/// others are one dot off.
fn dash_advance(size_50pt: u32, (left, right): (i32, i32)) -> i64 {
    let dots = i64::from(size_50pt / 12);
    let at = |em: i32| (2 * i64::from(em) * dots + 1000).div_euclid(2000);
    let wide = at(right) - at(left);
    (at(left) + (wide + 7).div_euclid(8) * 8) * DOT
}

/// What rounding to whole WPU took from the width of a letter.
fn lost_in_rounding(item: &PendingItem) -> i64 {
    let Some((ch, style, _)) = &item.glyph else { return 0 };
    if !OutputDevice::postscript_fonts() || !is_printer_face(&style.family) {
        return 0;
    }
    if item.kind == PendingKind::Space {
        return rounded_off(own_space_em(style), style);
    }
    lost_by_letter(style, *ch)
}

fn rounded_off(em: i64, style: &FontStyle) -> i64 {
    let sub = em * i64::from(style.size_50pt);
    sub - div_round_i64(sub, SUB_WPU_PER_WPU) * SUB_WPU_PER_WPU
}

/// The same for the letter `ch` of a style, in 1/3000 WPU; 0 for one that was not set yet.
pub(super) fn lost_by_letter(style: &FontStyle, ch: char) -> i64 {
    if !OutputDevice::postscript_fonts() || !is_printer_face(&style.family) || is_from_symbol_font(ch) {
        return 0;
    }
    EXACT.with_borrow(|m| m.get(&(*style, ch)).copied()).map_or(0, |em| rounded_off(i64::from(em), style))
}

/// Width of the space that a font of the PostScript printer has itself, in 1/1000 em.
fn own_space_em(style: &FontStyle) -> i64 {
    match &*style.family {
        f if f.starts_with(crate::font_choice::PRINTER_TIMES) => 250,
        f if f.starts_with(crate::font_choice::PRINTER_UNIVERS) => 278,
        _ => 600,
    }
}

/// Notes what a finished line does to the spaces of those behind it.
fn see_symbols(items: &[PendingItem]) {
    if !OutputDevice::postscript_fonts() {
        return;
    }
    let mut own = OWN_SPACES.get();
    for (ch, style, _) in items.iter().filter_map(|it| it.glyph.as_ref()) {
        if (*ch == '‘' || crate::export::unicode_to_winansi_opt(*ch).is_none()) && !ch.is_control() && !matches!(ch, '\u{25cf}' | 'μ' | '≥') {
            own = true;
        } else if style.family.starts_with("Aachen") {
            // This face stands in for fonts of symbols.
            own |= *ch != ' ';
        } else if !is_printer_face(&style.family) && *ch != ' ' {
            own = false;
        }
    }
    OWN_SPACES.set(own);
}

/// To be called when the layout of a document begins.
pub(super) fn start_document() {
    OWN_SPACES.set(false);
    EXACT.with_borrow_mut(HashMap::clear);
    DASHES.with_borrow_mut(HashMap::clear);
}

/// Lays out for `device` until dropped.
pub(super) struct DeviceScope(OutputDevice);

impl DeviceScope {
    pub(super) fn new(device: OutputDevice) -> Self {
        Self(DEVICE.replace(device))
    }
}

impl Drop for DeviceScope {
    fn drop(&mut self) {
        DEVICE.set(self.0);
    }
}

pub(super) fn active() -> bool {
    DEVICE.get() != OutputDevice::Screen
}

/// A dot of WP's print: 1/300 inch.
const DOT: i64 = 4;

/// Whether the face is one of the printer's own, which are not printed as bitmaps.
fn is_printer_face(family: &str) -> bool {
    family.starts_with("Printer ") || family == crate::font_choice::LINE_PRINTER
}

/// Advance of a letter in print, in WPU.
pub(super) fn advance(item: &PendingItem) -> i64 {
    if item.kind == PendingKind::Space {
        if let Some((_, style, _)) = item.glyph.as_ref().filter(|(_, style, _)| own_spaces(style)) {
            return div_round_i64(own_space_em(style) * i64::from(style.size_50pt), SUB_WPU_PER_WPU);
        }
    }
    let wpu = div_round_i64(item.sub_wpu_width, SUB_WPU_PER_WPU);
    if let Some(('—', style, _)) = &item.glyph {
        // Not the width it has in the layout, but for fixed-pitch faces.
        let em = i64::from(style.size_50pt) / 3;
        if unit(item) == DOT && wpu * 100 > em * 70 {
            let edges = DASHES.with_borrow(|m| m.get(style).copied());
            return dash_advance(style.size_50pt, edges.unwrap_or(super::FaceMarks::default().dash_em));
        }
    }
    if item.glyph.is_some() && unit(item) == DOT { dots(wpu) } else { wpu }
}

/// Advance and following space of the dots of a dot leader.
pub(super) fn leader(style: &FontStyle, dot: i64, space: i64) -> (i64, i64) {
    if is_printer_face(&style.family) { (dot, space) } else { (dots(dot), dots(space)) }
}

/// Rounded to whole dots, halves up.
fn dots(wpu: i64) -> i64 {
    (wpu + DOT / 2).div_euclid(DOT) * DOT
}

fn unit(item: &PendingItem) -> i64 {
    match &item.glyph {
        Some((ch, style, _)) if is_printer_face(&style.family) && !is_from_symbol_font(*ch) => 1,
        _ => DOT,
    }
}

/// Whether a character is in no font of the printer. WP prints it from its own symbol fonts, as bitmaps.
fn is_from_symbol_font(ch: char) -> bool {
    // The opening single quote too, though these fonts have one (all 1,057 characters of five sets printed).
    ch == '‘' || !ch.is_ascii()
        && crate::export::unicode_to_winansi_opt(ch).is_none()
        && crate::export::unicode_to_adobe_symbol(ch).is_none()
}

/// Lower edge of an underline below the baseline and its thickness, and lower edge of a strikeout above
/// the baseline, for text of a size, in WPU. The underline is the same at every size: its middle is 24
/// WPU below the baseline (that of the second one 48). The strikeout is a quarter of the size up.
pub(super) fn bars(size_50pt: u32) -> (i32, i32, i32) {
    (30, 12, (size_50pt / 3 / 4) as i32 - 5)
}

/// The widths of the items of a line in print, and where its text begins, in 1/3000 WPU.
pub(super) struct PrintedLine {
    pub(super) offset: i64,
    pub(super) steps: Vec<i64>,
    /// How much further left than in the layout the text behind a tab begins, in WPU, by item.
    pub(super) back: Vec<i64>,
}

/// Places the items of a line that is `room` WPU wide. `natural` are their widths in the window
/// without what justification adds, in WPU. `stretch` says that the line is justified.
pub(super) fn place(
    items: &[PendingItem],
    natural: &[i64],
    room: i64,
    just: Justification,
    stretch: bool,
) -> PrintedLine {
    let mut steps: Vec<i64> = items.iter().map(advance).collect();
    let margin_align = items.iter().any(|it| {
        matches!(it.tab_meta.as_ref().map(|m| m.target), Some(TabTarget::MarginCenter { .. } | TabTarget::MarginRight))
    });
    // A tab ends at its place on the line, however wide the text before it came out. Aligned
    // text stands around that place with the width it has in print.
    let (mut at, mut printed, mut last) = (0i64, 0i64, 0usize);
    let mut backs = vec![0; items.len()];
    for i in 0..items.len() {
        if !items[i].is_room() {
            at += natural[i];
            printed += steps[i];
            continue;
        }
        let end = (i + 1..items.len()).find(|&j| items[j].is_room()).unwrap_or(items.len());
        let wider = |to: usize| (i + 1..to).map(|j| steps[j] - natural[j]).sum::<i64>();
        let back = match items[i].tab_meta.as_deref() {
            Some(m) => match m.align {
                TabAlign::Left => 0,
                TabAlign::Center => wider(end).div_euclid(2),
                TabAlign::Right => wider(end),
                TabAlign::Decimal => {
                    let point = |j: &usize| {
                        items[*j].glyph.as_ref().is_some_and(|(ch, _, _)| *ch == m.decimal_align_char)
                    };
                    wider((i + 1..end).find(point).unwrap_or(end))
                }
            },
            None => 0,
        };
        at += natural[i];
        steps[i] = at - back - printed;
        backs[i] = back;
        printed = at - back;
        last = i + 1;
    }
    let spare = room - printed;
    // A space at the end of the line needs no room.
    let space_behind: i64 = items.iter().zip(&steps).rev().take_while(|(it, _)| it.kind == PendingKind::Space).map(|(_, w)| w).sum();
    let mut offset = 0;
    if spare < 0 && spare + space_behind >= 0 && !margin_align {
    } else if spare < 0 && !margin_align && just != Justification::Left {
        // Text that came out wider than the line is pushed together from its start. With left
        // justification it runs over the margin.
        take_away(items, &mut steps, last, -spare);
    } else if !margin_align {
        match just {
            Justification::Center => offset = spare / 2,
            Justification::Right => offset = spare,
            Justification::Full | Justification::All if stretch => widen(items, &mut steps, last, spare),
            _ => {}
        }
    }
    see_symbols(items);
    // Letters of the printer's fonts stand where the sum of the exact widths puts them.
    let mut ahead = 0;
    for (step, it) in steps.iter_mut().zip(items) {
        *step *= SUB_WPU_PER_WPU;
        if it.is_room() {
            *step -= ahead;
            ahead = 0;
        } else {
            let lost = lost_in_rounding(it);
            *step += lost;
            ahead += lost;
        }
    }
    PrintedLine { offset: offset * SUB_WPU_PER_WPU, steps, back: backs }
}

fn take_away(items: &[PendingItem], steps: &mut [i64], from: usize, over: i64) {
    let letters: Vec<usize> = (from..items.len()).filter(|&i| items[i].glyph.is_some()).collect();
    let Some(&first) = letters.first() else { return };
    let unit = unit(&items[first]);
    let between = letters.len() as i64 - 1;
    let units = (over + unit - 1) / unit;
    if between == 0 || units < between {
        for &i in letters.iter().take(units as usize) {
            steps[i] -= unit;
        }
        return;
    }
    for &i in &letters[..letters.len() - 1] {
        steps[i] -= units / between * unit;
    }
    let spaces: Vec<usize> = letters.into_iter().filter(|&i| items[i].kind == PendingKind::Space).collect();
    let (rest, n) = (units % between, spaces.len() as i64);
    for (k, &i) in spaces.iter().enumerate() {
        steps[i] -= (rest / n + i64::from((k as i64) < rest % n)) * unit;
    }
}

fn widen(items: &[PendingItem], steps: &mut [i64], from: usize, mut spare: i64) {
    let letters: Vec<usize> = (from..items.len()).filter(|&i| items[i].glyph.is_some()).collect();
    let spaces: Vec<usize> = letters.iter().copied().filter(|&i| items[i].kind == PendingKind::Space).collect();
    let Some(&first) = letters.first() else { return };
    let unit = unit(&items[first]);
    let (n, between) = (spaces.len() as i64, letters.len() as i64 - 1);
    if items[first].glyph.as_ref().is_some_and(|(_, style, _)| own_spaces(style)) {
        // With spaces of the font's own width WP widens all letters alike.
        let each = spare / letters.len() as i64;
        letters.iter().for_each(|&i| steps[i] += each);
        return;
    }
    // Spaces do not grow without end; what is left then goes between all letters.
    let over = spare - n * super::MAX_SPACE_STRETCH_WPU;
    if over > 0 && between > 0 {
        for &i in &letters[..letters.len() - 1] {
            steps[i] += over / between;
        }
        spare -= over / between * between;
    }
    let Some(&space) = spaces.first() else { return };
    if spare < unit * n {
        for &i in spaces.iter().take((spare / unit) as usize) {
            steps[i] += unit;
        }
        steps[space] += spare % unit;
        return;
    }
    for &i in &spaces {
        steps[i] += spare / n;
    }
    // What does not divide goes to the first letters, unless it is less than two dots.
    let rest = spare % n;
    if unit == DOT && rest < 2 * DOT {
        steps[space] += rest;
    } else {
        for &i in letters.iter().take((rest / unit) as usize) {
            steps[i] += unit;
        }
        steps[space] += rest % unit;
    }
}

#[cfg(test)]
mod tests {
    use super::dash_advance;

    /// Advances in WP's print at 8, 12, 16, 24 and 48 point.
    #[test]
    fn em_dashes_are_as_wide_as_their_bitmaps() {
        let dots = |edges| [400, 600, 800, 1200, 2400].map(|size| dash_advance(size, edges) / 4);
        assert_eq!(dots((-6, 900)), [32, 48, 64, 95, 183], "Roman-WP");
        assert_eq!(dots((-2, 756)), [32, 40, 56, 80, 152], "Helve-WP");
        assert_eq!(dots((-2, 990)), [40, 56, 72, 104, 200], "most other faces");
    }
}
