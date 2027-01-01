//! Places of letters in print.
//!
//! WP 8.1 breaks lines with whole WPU (1/1200 inch), but the letters it prints with its own faces
//! are bitmaps for 300 dots per inch, whose advances are whole dots (4 WPU). So the letters of a
//! printed line stand elsewhere than those of the same line in the window. The rules were read
//! from WP's own PostScript; see `docs/re/09-postscript-pdf-export.md`, section 1.6.

use super::{div_round_i64, Justification, PendingItem, PendingKind, TabTarget, SUB_WPU_PER_WPU};
use crate::codes::TabAlign;
use std::cell::Cell;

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
    let wpu = div_round_i64(item.sub_wpu_width, SUB_WPU_PER_WPU);
    if item.glyph.is_some() && unit(item) == DOT { dots(wpu) } else { wpu }
}

/// Rounded to whole dots, halves up.
pub(super) fn dots(wpu: i64) -> i64 {
    (wpu + DOT / 2).div_euclid(DOT) * DOT
}

fn unit(item: &PendingItem) -> i64 {
    match &item.glyph {
        Some((_, style, _)) if is_printer_face(&style.family) => 1,
        _ => DOT,
    }
}

/// The widths of the items of a line in print, and where its text begins.
pub(super) struct PrintedLine {
    pub(super) offset: i64,
    pub(super) steps: Vec<i64>,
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
        matches!(it.tab_meta.as_ref().map(|m| m.target), Some(TabTarget::MarginCenter | TabTarget::MarginRight))
    });
    // A tab ends at its place on the line, however wide the text before it came out. Aligned
    // text stands around that place with the width it has in print.
    let (mut at, mut printed, mut last) = (0i64, 0i64, 0usize);
    for i in 0..items.len() {
        if items[i].kind != PendingKind::Tab {
            at += natural[i];
            printed += steps[i];
            continue;
        }
        let end = (i + 1..items.len()).find(|&j| items[j].kind == PendingKind::Tab).unwrap_or(items.len());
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
        printed = at - back;
        last = i + 1;
    }
    let spare = room - printed;
    let mut offset = 0;
    if spare < 0 && !margin_align {
        // Text that came out wider than the line is pushed together from its start.
        take_away(items, &mut steps, last, -spare);
    } else if !margin_align {
        match just {
            Justification::Center => offset = spare / 2,
            Justification::Right => offset = spare,
            Justification::Full | Justification::All if stretch => widen(items, &mut steps, last, spare),
            _ => {}
        }
    }
    PrintedLine { offset, steps }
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
