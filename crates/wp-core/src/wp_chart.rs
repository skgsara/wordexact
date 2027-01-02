//! Charts as WP 8.1's own chart editor (WP Draw) keeps them: two records of the WPG 2.0 picture, before
//! what is drawn. Record `10` has the settings and record `11` the texts and the sheet of values.
//!
//! Read from charts that live WP 8.1 made, each with one setting changed; see `docs/re/38-graphics.md`.

use crate::chart_look::{ChartLook, SeriesPlaces};
use crate::chart::{ChartSeries, ChartSpec, ChartType, DEFAULT_CHART_PALETTE};

fn arrangement_of(places: SeriesPlaces) -> u8 {
    match places {
        SeriesPlaces::Overlap => 0,
        SeriesPlaces::Cluster => 1,
        SeriesPlaces::Stacked => 2,
        SeriesPlaces::Percent => 3,
    }
}

const KIND_BAR: u8 = 0;
const KIND_LINE: u8 = 1;
const KIND_AREA: u8 = 2;
const KIND_SCATTER: u8 = 3;
const KIND_PIE: u8 = 8;

/// The settings of a chart are parts with a type and a length.
const PART_AXIS: u8 = 0x02;
const PART_KIND: u8 = 0x05;
const PART_SPACE: u8 = 0x07;
const PART_SERIES: u8 = 0x08;
const PART_LOOK: u8 = 0x0C;
/// Where the fill color stands in a look.
const COLOR: usize = 35;
/// Start of the settings: two words, and the corners of the chart in the picture.
const SETTINGS_START: usize = 12;

/// Rows and columns of values read and written. WP's sheets have up to some hundred; more than that is damage.
const MOST_CELLS: usize = 999;
const SERIES: u8 = 24;
/// Texts of a chart: title, subtitle, both Y axes, X axis, legend and seven more.
const TEXTS: usize = 13;
const SUBTITLE: usize = 1;
const LEGEND: usize = 5;
/// What is shown: the parts of the axes' grids, and of legend, names of the axes and values.
const PART_GRID: u8 = 0x04;
const PART_SHOW: u8 = 0x0F;
const SHOW_LEGEND: u8 = 6;
const HIDE_X_NAMES: u8 = 7;
const HIDE_Y_NAMES: u8 = 8;
const SHOW_VALUES: u8 = 11;
/// In the last byte of an axis: this end is automatic.
const AUTO_HIGH: u8 = 1;
const AUTO_LOW: u8 = 2;
const AUTO_STEP: u8 = 8;
/// In the first byte of the space: with depth, and lying.
const DEEP: u8 = 1;
const LYING: u8 = 4;
const TITLE_Y: usize = 2;
const TITLE_X: usize = 4;

const WP_COLORS: [[u8; 3]; 12] = [
    [255, 255, 0], [0, 255, 0], [255, 0, 0], [0, 0, 255], [0, 255, 255], [255, 0, 255], [127, 63, 0], [0, 127, 0],
    [127, 0, 0], [0, 0, 127], [0, 127, 127], [127, 0, 127],
];

fn part(out: &mut Vec<u8>, kind: u8, data: &[u8]) {
    out.extend([kind, data.len() as u8]);
    out.extend(data);
}

/// The parts of a settings record, if it reads to its end.
fn parts(settings: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut rest = settings.get(SETTINGS_START..)?;
    let mut out = Vec::new();
    while let [kind, len, tail @ ..] = rest {
        let data = tail.get(..usize::from(*len))?;
        out.push((*kind, data));
        rest = &tail[data.len()..];
    }
    rest.is_empty().then_some(out)
}

/// Line and fill of a part of the chart: `group` and number, line color, fill color.
fn look(out: &mut Vec<u8>, group: u8, number: u8, line: [u8; 3], colors: [[u8; 3]; 2], on: u8) {
    let mut d = vec![group, number, 0, 0xFC, 0x7C, 0, 0, 0, 0, on, 0, 1, 0];
    d.extend(line);
    d.extend([0, 0, 0, 0, 0, 0, 0, 0, 0x40]);
    d.extend([0; 8]);
    d.extend([1, 0]);
    for c in colors {
        d.extend(c);
        d.push(0);
    }
    part(out, PART_LOOK, &d);
}

/// An axis: lowest and highest value, and the distance of its marks.
fn axis(number: u8, to: f64, step: f64, set: bool) -> Vec<u8> {
    let mut d = vec![number];
    for v in [1.0, to, 0.0, step] {
        d.extend(f64::to_le_bytes(v));
    }
    d.extend([2, if set { 0x9F } else { 0x1F }]);
    d
}

/// The font of a text, whose size is in 1200ths of an inch.
fn font(out: &mut Vec<u8>, number: u8, size: u16) {
    const KIND: [u8; 6] = [0x6E, 0x14, 0x8E, 0x08, 0, 0];
    let [ascent, descent] = [938u32, 134].map(|p| (u32::from(size) * p / 1000) as u16);
    let mut d = vec![number, 0, 0xE0, 0, 0];
    for v in [size, size, descent, ascent] {
        d.extend(v.to_le_bytes());
    }
    d.extend(KIND);
    d.extend([0; 12]);
    d.extend([0x18, 0]);
    d.extend("Helve-WP".encode_utf16().flat_map(u16::to_le_bytes));
    d.resize(57, 0);
    part(out, 0x18, &d);
    let mut d = vec![number, 0, 0];
    d.extend(ascent.to_le_bytes());
    d.extend(descent.to_le_bytes());
    d.extend([0x16, 0x1C]);
    d.extend(KIND);
    d.extend([0, 0, 0x10, 0x50, 0xEB, 0x13, 0xF7, 0x11, 0xC3, 1, 0x3B, 0]);
    d.extend(size.to_le_bytes());
    d.extend([0x50, 0, 0xE0]);
    part(out, 0x0E, &d);
}

/// The settings of a new chart.
fn new_settings(width: i32) -> Vec<u8> {
    const BLACK: [u8; 3] = [0; 3];
    const WHITE: [u8; 3] = [255; 3];
    let mut out = vec![0; SETTINGS_START];
    part(&mut out, 0x01, &[]);
    part(&mut out, 0x17, &[1, 1]);
    part(&mut out, PART_AXIS, &axis(0, 100.0, 20.0, true));
    part(&mut out, PART_AXIS, &axis(1, 0.0, 0.0, false));
    part(&mut out, PART_AXIS, &axis(2, 4.0, 0.5, false));
    part(&mut out, 0x03, &[0x23, 1, 0, 0, 0, 0xE0, 0, 0xE0]);
    look(&mut out, 1, 0, BLACK, [WHITE, [0, 0, 255]], 1);
    look(&mut out, 0, 0, BLACK, [WHITE, [0, 0, 255]], 1);
    for d in [[0, 1, 0], [1, 3, 0], [2, 0, 0]] {
        part(&mut out, 0x04, &[d[0], d[1], d[2], 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    part(&mut out, PART_KIND, &[0, 0, 3, 1, 0]);
    part(&mut out, 0x06, &[50; 4]);
    let mut space = vec![2, 0];
    for v in [-0.35, -0.77, -0.53, 0.0, 1.0, 0.0] {
        space.extend(f64::to_le_bytes(v));
    }
    space.extend([0x54, 0, 0x51, 0]);
    part(&mut out, PART_SPACE, &space);
    for s in 0..SERIES {
        let mark = match s {
            3 => 2,
            4 => 10,
            5 => 1,
            _ => [0, 3, 1][usize::from(s % 3)],
        };
        let other = [0, 1, 6, 8, 2, 9][usize::from(s % 6)];
        part(&mut out, PART_SERIES, &[s, 0, 0, 0, 1, mark, 0, 0, 0, 0, 1, other, 9, 3, 0, 0xE0]);
        look(&mut out, 2, s, BLACK, [WP_COLORS[usize::from(s % 12)], WHITE], 1);
    }
    let mut greys = Vec::new();
    for g in (0x6F..=0xFFu16).step_by(16).chain([0xFF]) {
        greys.extend(if g == 0xFF && greys.len() >= 40 { [255, 255, 255, 0] } else { [g as u8, 0, 0, 0] });
    }
    greys.resize(52, 0);
    part(&mut out, 0x09, &greys);
    for t in 0..TEXTS as u8 {
        let size = match t {
            0 => 2400,
            1 | 10 => 1201,
            5 => 1000,
            _ => 801,
        };
        // In WP's own pictures of 11 inches.
        let size = (size * width.clamp(600, 13_200) / 13_200) as u16;
        font(&mut out, t, size);
        look(&mut out, 3, t, BLACK, [BLACK, WHITE], 1);
        let place = match t {
            0 | 1 => 7,
            5 | 8..=10 => 0,
            _ => 1,
        };
        part(&mut out, 0x0D, &[t, if matches!(t, 6 | 11 | 12) { 0 } else { 0xFF }, place, 0, 0, 0, 0, 0]);
        look(&mut out, 4, t, if t == 7 { BLACK } else { WHITE }, [WHITE, BLACK], 1);
        part(&mut out, 0x0F, &[t, u8::from(t < 4), u8::from(t == 6), u8::from(t == 6)]);
    }
    part(&mut out, 0x0F, &[6, 0, 1, 1]);
    part(&mut out, 0x16, &[2, 1, 0]);
    out
}

/// The settings record for a chart: `old` are those it came with.
fn settings(spec: &ChartSpec, old: &[u8], highest: f64, step: f64) -> Vec<u8> {
    let fresh;
    let read = match parts(old) {
        Some(p) if !old.is_empty() => p,
        _ => {
            fresh = new_settings(spec.width_wpu);
            parts(&fresh).unwrap_or_default()
        }
    };
    let look = &spec.look;
    let arrangement = arrangement_of(spec.series_places());
    let kind = match spec.chart_type {
        ChartType::Bar | ChartType::StackedBar => KIND_BAR,
        ChartType::Line => KIND_LINE,
        ChartType::Area => KIND_AREA,
        ChartType::Scatter => KIND_SCATTER,
        ChartType::Pie => KIND_PIE,
    };
    let between = matches!(kind, KIND_LINE | KIND_AREA);
    let categories = spec.categories.len().max(1) as f64 - if between { 1.0 } else { 0.0 };
    let mut out = vec![0; 4];
    for v in [spec.width_wpu, spec.height_wpu] {
        out.extend((v.clamp(0, 0x7FFF) as u16).to_le_bytes());
    }
    out.resize(SETTINGS_START, 0);
    let pie = read.iter().any(|p| p.0 == 0x0A);
    for (i, &(part_kind, data)) in read.iter().enumerate() {
        let mut d = data.to_vec();
        match (part_kind, d.first().copied()) {
            (PART_AXIS, Some(0)) => {
                let scale = d.get(1..9).map(<[u8]>::to_vec);
                d = axis(0, highest, step, true);
                if let Some(scale) = scale {
                    d[1..9].copy_from_slice(&scale);
                }
                let low = look.lowest_milli.unwrap_or(0) as f64 / 1000.0;
                d[17..25].copy_from_slice(&low.to_le_bytes());
                let last = d.len() - 1;
                for (set, bit) in [(look.highest_milli, AUTO_HIGH), (look.lowest_milli, AUTO_LOW), (look.step_milli, AUTO_STEP)] {
                    if set.is_some() {
                        d[last] &= !bit;
                    }
                }
            }
            (PART_GRID, Some(n @ (0 | 2))) if d.len() >= 2 => {
                let on = if n == 0 { look.y_grid } else { look.x_grid };
                // WP's other kinds of lines stay.
                if on != (d[1] != 0) {
                    d[1] = on.into();
                }
            }
            (PART_SHOW, Some(n)) if d.len() >= 4 => match n {
                SHOW_LEGEND => {
                    (d[1], d[2]) = (look.legend.place[0].min(2), look.legend.place[1].min(2));
                    d[3] = d[3] & !7 | u8::from(look.legend.show) | u8::from(look.legend.vertical) << 1 | u8::from(look.legend.inside) << 2;
                }
                HIDE_X_NAMES => d[3] = d[3] & !1 | u8::from(!look.x_labels),
                HIDE_Y_NAMES => d[3] = d[3] & !1 | u8::from(!look.y_labels),
                SHOW_VALUES => d[3] = d[3] & !1 | u8::from(look.data_labels),
                _ => {}
            },
            (PART_AXIS, Some(2)) => d = axis(2, categories.max(1.0), 0.5, false),
            (PART_KIND, _) if d.len() >= 2 => (d[0], d[1]) = (kind, arrangement),
            (PART_SPACE, _) if !d.is_empty() => {
                d[0] = d[0] & !(DEEP | LYING) | 2 | if look.three_d { DEEP } else { 0 } | if look.horizontal { LYING } else { 0 };
            }
            (PART_SERIES, _) if d.len() >= 3 => d[2] = if kind == KIND_PIE { KIND_BAR } else { kind },
            (PART_LOOK, Some(2)) if d.len() >= 39 => {
                let s = usize::from(d[1]);
                let rgb = match spec.chart_type {
                    ChartType::Pie if s < spec.categories.len() => {
                        Some(DEFAULT_CHART_PALETTE[s % DEFAULT_CHART_PALETTE.len()])
                    }
                    ChartType::Pie => None,
                    _ => spec.series.get(s).map(|s| s.rgb),
                };
                if let Some(rgb) = rgb {
                    d[COLOR..COLOR + 3].copy_from_slice(&rgb);
                    // A line has the color of its pen.
                    if kind == KIND_LINE {
                        d[13..16].copy_from_slice(&rgb);
                    }
                }
            }
            (0x0A | 0x0B, _) if kind != KIND_PIE => continue,
            _ => {}
        }
        part(&mut out, part_kind, &d);
        // The slices of a pie have settings of their own, behind the distances.
        if kind == KIND_PIE && !pie && part_kind == PART_SPACE && !read[..i].iter().any(|p| p.0 == PART_SPACE) {
            for slice in 0..9u8 {
                let mut d = vec![slice, 0, 0, 0, 0x46, 0, 0x64, 0x64];
                d.resize(34, 0);
                part(&mut out, 0x0A, &d);
            }
            part(&mut out, 0x0B, &[0, 2, 2, 0, 0]);
        }
    }
    out
}

fn section(out: &mut Vec<u8>, kind: u16, data: &[u8]) {
    out.extend(kind.to_le_bytes());
    out.extend((data.len() as u16).to_le_bytes());
    out.extend(data);
}

/// Writes the cells of the sheet, row after row.
#[derive(Default)]
struct Cells {
    out: Vec<u8>,
    /// Row and column of the next cell, and the format of the last one.
    next: Option<(u16, u16)>,
    format: Option<u16>,
}

const CELL_TEXT: u8 = 5;
const CELL_WORD: u8 = 3;
const CELL_REAL: u8 = 1;
const CELL_SHORT_REAL: u8 = 2;
/// The cell is the next of its row.
const CELL_NEXT: u8 = 0x20;
/// The cell has the format of the one before.
const CELL_SAME: u8 = 0x80;
const FORMAT_TEXT: u16 = 0x4000;
const FORMAT_NUMBER: u16 = 0x2000;

impl Cells {
    fn start(&mut self, at: (u16, u16), kind: u8, format: u16) {
        let next = self.next == Some(at);
        let same = self.format == Some(format);
        self.out.push(kind | if next { CELL_NEXT } else { 0 } | if same { CELL_SAME } else { 0 });
        if !next {
            self.out.extend(at.0.to_le_bytes());
            self.out.extend(at.1.to_le_bytes());
        }
        if !same {
            self.out.extend(format.to_le_bytes());
        }
        (self.next, self.format) = (Some((at.0, at.1 + 1)), Some(format));
    }

    fn text(&mut self, at: (u16, u16), text: &str) {
        let text = wp_text(text);
        self.start(at, CELL_TEXT, FORMAT_TEXT);
        self.out.extend((text.len() as u16).to_le_bytes());
        self.out.extend(text);
    }

    fn number(&mut self, at: (u16, u16), milli: i64) {
        // Whole numbers have no sign.
        match u16::try_from(milli / 1000) {
            Ok(n) if milli % 1000 == 0 => {
                self.start(at, CELL_WORD, FORMAT_NUMBER);
                self.out.extend(n.to_le_bytes());
            }
            _ => {
                self.start(at, CELL_REAL, FORMAT_NUMBER);
                self.out.extend((milli as f64 / 1000.0).to_le_bytes());
            }
        }
    }
}

/// Text of a cell: ASCII, and WP characters as `F0`, number, set, `F0`.
fn wp_text(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for c in text.chars().take(4000) {
        match crate::wp_charsets::unicode_to_wp_extended_char(c) {
            _ if c.is_ascii() && !c.is_control() => out.push(c as u8),
            Some((set, n)) => out.extend([0xF0, n, set, 0xF0]),
            None => out.push(b'?'),
        }
    }
    out
}

fn read_text(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if let (0xF0, Some(&[n, set, 0xF0])) = (b, bytes.get(i + 1..i + 4)) {
            out.extend(crate::wp_charsets::wp_extended_char_to_unicode(set, n));
            i += 4;
        } else {
            out.push(if b == 0x80 { ' ' } else { char::from(b) });
            i += 1;
        }
    }
    out
}

/// The record with the texts and the sheet.
fn sheet(spec: &ChartSpec) -> Vec<u8> {
    let mut view = vec![0xFF, 0xFF];
    view.resize(20, 0);
    view.push(1);
    view.resize(149, 0);
    let mut out = vec![0];
    section(&mut out, 0, &view);
    let mut first = vec![1, 0, 1, 0, 10];
    first.resize(22, 0);
    section(&mut out, 1, &first);
    // How numbers are written: with a period and commas.
    section(&mut out, 0x14, &[1, 0x0F, 0xF0, 8, 0xFA, 0xF0, b' ', 0xF0, 4, 0xFA, 0xF0, b',', b' ', 0xF0, 0x10, 0xFA, 0xF0]);
    let mut texts = vec![TEXTS as u8];
    for i in 0..TEXTS {
        let text = match i {
            0 => &*spec.title,
            TITLE_Y => &*spec.y_label,
            TITLE_X => &*spec.x_label,
            SUBTITLE => &*spec.look.subtitle,
            LEGEND => &*spec.look.legend.title,
            _ => "",
        };
        let units: Vec<u16> = text.encode_utf16().take(255).collect();
        texts.push(units.len() as u8);
        texts.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    }
    section(&mut out, 10, &texts);
    out.extend([6, 0, 0, 0]);
    let mut cells = Cells::default();
    if spec.chart_type == ChartType::Pie {
        // A slice a row: its name in the legend, its label and its value.
        let values = spec.series.first().map_or(&[][..], |s| &s.values_milli);
        for (i, name) in spec.categories.iter().enumerate().take(MOST_CELLS) {
            let row = i as u16 + 1;
            cells.text((row, 0), name);
            cells.text((row, 1), name);
            cells.number((row, 2), values.get(i).copied().unwrap_or(0));
        }
    } else {
        for (i, name) in spec.categories.iter().enumerate().take(MOST_CELLS) {
            cells.text((0, i as u16 + 1), name);
        }
        for (i, series) in spec.series.iter().enumerate().take(MOST_CELLS) {
            let row = i as u16 + 1;
            cells.text((row, 0), &series.name);
            for (c, v) in series.values_milli.iter().enumerate().take(MOST_CELLS) {
                cells.number((row, c as u16 + 1), *v);
            }
        }
    }
    out.extend(cells.out);
    out.extend([0, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
    out
}

/// Both records for a chart. `highest` and `step` are of its value axis.
pub(crate) fn records(spec: &ChartSpec, highest: i64, step: i64) -> [Vec<u8>; 2] {
    let real = |milli: i64| milli as f64 / 1000.0;
    [settings(spec, &spec.wp_settings, real(highest), real(step)), sheet(spec)]
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn word(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
}

enum Value {
    Text(String),
    Number(i64),
}

/// The cells up to one of an unknown kind, or the end.
fn read_cells(mut r: Reader) -> Vec<((u16, u16), Value)> {
    let mut out = Vec::new();
    let mut at = (0u16, 0u16);
    let mut read = || -> Option<()> {
        let kind = r.byte()?;
        at = if kind & CELL_NEXT != 0 { (at.0, at.1.checked_add(1)?) } else { (0, 0) };
        if kind & CELL_NEXT == 0 {
            if kind & 0x1F == 0 {
                return None;
            }
            at = (r.word()?, r.word()?);
        }
        if kind & CELL_SAME == 0 {
            r.word()?;
        }
        let real = |v: f64| {
            if v.is_finite() { (v * 1000.0).round().clamp(-9e15, 9e15) as i64 } else { 0 }
        };
        let value = match kind & 0x1F {
            CELL_TEXT => {
                let n = r.word()?;
                Value::Text(read_text(r.take(n.into())?))
            }
            CELL_WORD => Value::Number(i64::from(r.word()?) * 1000),
            CELL_REAL => Value::Number(real(f64::from_le_bytes(r.take(8)?.try_into().ok()?))),
            CELL_SHORT_REAL => Value::Number(real(f32::from_le_bytes(r.take(4)?.try_into().ok()?).into())),
            _ => return None,
        };
        out.push((at, value));
        Some(())
    };
    while read().is_some() {}
    out
}

/// The chart of both records.
pub(crate) fn read(settings: &[u8], sheet: &[u8]) -> Option<ChartSpec> {
    let parts = parts(settings)?;
    let find = |kind: u8| parts.iter().find(|p| p.0 == kind).map(|p| p.1);
    let kind = *find(PART_KIND)?.first()?;
    let arrangement = *find(PART_KIND)?.get(1)?;
    let chart_type = match kind {
        KIND_BAR if matches!(arrangement, 2 | 3) => ChartType::StackedBar,
        KIND_BAR => ChartType::Bar,
        KIND_LINE => ChartType::Line,
        KIND_AREA => ChartType::Area,
        KIND_PIE => ChartType::Pie,
        // Of WP's high and low chart, the values are kept as points.
        _ => ChartType::Scatter,
    };
    let color = |s: usize| {
        let of = |p: &&(u8, &[u8])| p.0 == PART_LOOK && p.1.len() >= 39 && p.1[0] == 2 && usize::from(p.1[1]) == s;
        let wp = WP_COLORS[s % WP_COLORS.len()];
        parts.iter().find(of).map_or(wp, |p| [p.1[COLOR], p.1[COLOR + 1], p.1[COLOR + 2]])
    };
    let mut r = Reader(sheet);
    r.byte()?;
    let mut texts = Vec::new();
    let cells = loop {
        let (kind, n) = (r.word()?, r.word()?);
        if kind == 6 {
            break read_cells(r);
        }
        let mut data = Reader(r.take(n.into())?);
        if kind == 10 {
            for _ in 0..data.byte()? {
                let Some(n) = data.byte() else { break };
                let Some(raw) = data.take(usize::from(n) * 2) else { break };
                let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                texts.push(String::from_utf16_lossy(&units));
            }
        }
    };
    let text = |i: usize| texts.get(i).cloned().unwrap_or_default();
    let (mut categories, mut series): (Vec<String>, Vec<ChartSeries>) = (Vec::new(), Vec::new());
    let put = |list: &mut Vec<String>, i: u16, s: String| {
        list.resize(list.len().max(usize::from(i) + 1), String::new());
        list[usize::from(i)] = s;
    };
    let plain = |v: &Value| match v {
        Value::Text(t) => t.clone(),
        Value::Number(n) => crate::chart::milli_text(*n),
    };
    let cells = cells.into_iter().filter(|c| usize::from(c.0 .0.max(c.0 .1)) <= MOST_CELLS);
    if chart_type == ChartType::Pie {
        let mut values: Vec<i64> = Vec::new();
        for ((row, column), v) in cells.filter(|c| c.0 .0 > 0) {
            match (column, &v) {
                (0 | 1, _) if !plain(&v).is_empty() => put(&mut categories, row - 1, plain(&v)),
                (2, Value::Number(n)) => {
                    values.resize(values.len().max(row.into()), 0);
                    values[usize::from(row) - 1] = *n;
                }
                _ => {}
            }
        }
        series.push(ChartSeries { name: String::new(), values_milli: values, rgb: color(0) });
    } else {
        for ((row, column), v) in cells {
            let empty = |i| ChartSeries { name: String::new(), values_milli: Vec::new(), rgb: color(i) };
            if row > 0 {
                while series.len() < usize::from(row) {
                    series.push(empty(series.len()));
                }
            }
            match (row, column) {
                (0, 0) => {}
                (0, _) => put(&mut categories, column - 1, plain(&v)),
                (_, 0) => series[usize::from(row) - 1].name = plain(&v),
                _ => {
                    let values = &mut series[usize::from(row) - 1].values_milli;
                    values.resize(values.len().max(column.into()), 0);
                    values[usize::from(column) - 1] = if let Value::Number(n) = v { n } else { 0 };
                }
            }
        }
    }
    let first = |kind: u8, number: u8| parts.iter().find(|p| p.0 == kind && p.1.first() == Some(&number)).map_or(&[][..], |p| p.1);
    let mut look = ChartLook { subtitle: text(SUBTITLE), ..ChartLook::default() };
    let space = find(PART_SPACE).and_then(|d| d.first()).copied().unwrap_or(0);
    (look.three_d, look.horizontal) = (space & DEEP != 0, space & LYING != 0);
    let usual = ChartSpec { chart_type, ..ChartSpec::from_table_grid(chart_type, "", &[]) }.series_places();
    let places = [SeriesPlaces::Overlap, SeriesPlaces::Cluster, SeriesPlaces::Stacked, SeriesPlaces::Percent];
    look.places = places.get(usize::from(arrangement)).copied().filter(|p| *p != usual);
    if let [_, across, down, flags, ..] = first(PART_SHOW, SHOW_LEGEND) {
        look.legend.place = [(*across).min(2), (*down).min(2)];
        (look.legend.show, look.legend.vertical, look.legend.inside) = (flags & 1 != 0, flags & 2 != 0, flags & 4 != 0);
    }
    look.legend.title = text(LEGEND);
    let on = |number: u8| first(PART_SHOW, number).get(3).is_some_and(|f| f & 1 != 0);
    (look.x_labels, look.y_labels, look.data_labels) = (!on(HIDE_X_NAMES), !on(HIDE_Y_NAMES), on(SHOW_VALUES));
    (look.y_grid, look.x_grid) = (first(PART_GRID, 0).get(1) != Some(&0), first(PART_GRID, 2).get(1).is_some_and(|g| *g != 0));
    let scale = first(PART_AXIS, 0);
    if let Some(flags) = scale.get(34) {
        let real = |at: usize| {
            let v = scale.get(at..at + 8).and_then(|b| b.try_into().ok()).map_or(0.0, f64::from_le_bytes);
            if v.is_finite() { (v * 1000.0).round().clamp(-9e15, 9e15) as i64 } else { 0 }
        };
        let set = |bit: u8, at: usize| (flags & bit == 0).then(|| real(at));
        (look.highest_milli, look.lowest_milli, look.step_milli) = (set(AUTO_HIGH, 9), set(AUTO_LOW, 17), set(AUTO_STEP, 25));
    }
    Some(ChartSpec {
        chart_type,
        look,
        title: text(0),
        x_label: text(TITLE_X),
        y_label: text(TITLE_Y),
        categories,
        series,
        width_wpu: 0,
        height_wpu: 0,
        wp_settings: settings.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(chart_type: ChartType) -> ChartSpec {
        let grid = [["", "North", "Süd"], ["1st", "90", "12.5"], ["2nd", "-7", "123456"]];
        let grid = grid.map(|r| r.map(String::from).to_vec());
        let mut spec = ChartSpec::from_table_grid(chart_type, "Title", &grid);
        (spec.x_label, spec.y_label) = ("Across".into(), "Up".into());
        if chart_type == ChartType::Pie {
            spec.series.truncate(1);
            spec.series[0].name.clear();
            spec.series[0].rgb = DEFAULT_CHART_PALETTE[0];
        }
        spec
    }

    #[test]
    fn charts_come_back_from_their_records() {
        use ChartType::*;
        for kind in [Bar, StackedBar, Line, Area, Scatter, Pie] {
            let spec = chart(kind);
            let mut again = ChartSpec::from_wpg2_bytes(&spec.to_wpg2_bytes()).unwrap();
            assert!(!again.wp_settings.is_empty());
            again.wp_settings.clear();
            assert_eq!(again, spec);
        }
    }

    /// The sizes and the first bytes of the settings of a new chart in live WP 8.1, and its parts.
    #[test]
    fn new_settings_have_the_parts_of_wps() {
        let s = new_settings(13_200);
        assert_eq!(s.len(), 4507);
        let all = parts(&s).unwrap();
        assert_eq!(all.len(), 143);
        let count = |kind| all.iter().filter(|p| p.0 == kind).count();
        assert_eq!([0x02, 0x04, 0x08, 0x0C, 0x0D, 0x0E, 0x0F, 0x18].map(count), [3, 3, 24, 52, 13, 13, 14, 13]);
        let pie = settings(&chart(ChartType::Pie), &[], 100.0, 20.0);
        assert_eq!(parts(&pie).unwrap().len(), 153);
        // Another kind takes the slices away again.
        assert_eq!(parts(&settings(&chart(ChartType::Line), &pie, 100.0, 20.0)).unwrap().len(), 143);
    }

    /// Cells as WP 8.1 wrote them: text, whole, short and long numbers.
    #[test]
    fn cells_of_every_kind_are_read() {
        let mut bytes = b"\x05\x01\x00\x00\x00\x00\x40\x05\x00North".to_vec();
        bytes.extend([0x22, 0, 0x20, 0, 0, 0x48, 0x41, 0xA3, 0x32, 0]);
        bytes.extend([0xA2, 0, 0x20, 0xF1, 0x47, 0xA1, 0xFC, 0xA9, 0xF1, 0xD2, 0x4D, 0x62, 0x50, 0x3F]);
        bytes.extend([0, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
        let cells = read_cells(Reader(&bytes));
        let numbers: Vec<i64> = cells.iter().filter_map(|c| if let Value::Number(n) = c.1 { Some(n) } else { None }).collect();
        assert_eq!(numbers, [12_500, 50_000, 123_456_000, 1]);
        assert!(matches!(&cells[0], ((1, 0), Value::Text(t)) if t == "North"));
    }

    #[test]
    fn damaged_records_are_no_charts() {
        let [settings, sheet] = records(&chart(ChartType::Bar), 100_000, 25_000);
        for end in (0..sheet.len()).step_by(3) {
            let _ = read(&settings, &sheet[..end]);
        }
        for end in (0..settings.len()).step_by(61) {
            let _ = read(&settings[..end], &sheet);
        }
        let mut wild = sheet.clone();
        for i in 0..wild.len() {
            wild[i] ^= 0xA5;
            let _ = read(&settings, &wild);
        }
    }
}
