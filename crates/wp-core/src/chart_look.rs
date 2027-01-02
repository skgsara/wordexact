//! The looks WP's chart editor offers: depth, lying bars, how the series stand to each other, legend, labels,
//! grid and ends of the value axis, and the drawing of a chart with them.
//!
//! The geometry is measured from the pictures live WP 8.1 drew of its own new chart with one setting changed
//! (`docs/re/38-graphics.md`): the depth goes up and to the right by 16 % and 19 % of the plot, a bar takes half
//! of its place, and sides away from the light have half the color.

use serde::{Deserialize, Serialize};

use crate::chart::{fmt_milli_short, nice_ceil_milli, ChartSpec, ChartType};
use crate::graphics::{integer_sin_cos_1024, VectorPrimitive};

/// How the series of a chart stand to each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeriesPlaces {
    /// Before each other; in a chart with depth behind each other.
    Overlap,
    /// Beside each other.
    Cluster,
    /// On each other.
    Stacked,
    /// On each other, as parts of a hundred.
    Percent,
}

/// The legend of a chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartLegend {
    pub show: bool,
    /// Within the chart's axes instead of beside them.
    pub inside: bool,
    /// The names under each other.
    pub vertical: bool,
    /// 0 left, 1 center, 2 right; 0 top, 1 middle, 2 bottom.
    pub place: [u8; 2],
    pub title: String,
}

impl Default for ChartLegend {
    fn default() -> Self {
        Self { show: true, inside: false, vertical: true, place: [2, 0], title: String::new() }
    }
}

/// The looks of a chart. The default is wordexact's plain chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartLook {
    pub three_d: bool,
    /// Bars that lie.
    pub horizontal: bool,
    /// `None` is the usual way of the chart's kind.
    pub places: Option<SeriesPlaces>,
    pub legend: ChartLegend,
    /// Names along the axes, and the values at the series.
    pub x_labels: bool,
    pub y_labels: bool,
    pub data_labels: bool,
    pub y_grid: bool,
    pub x_grid: bool,
    /// Ends and marks of the value axis in thousandths; `None` is automatic.
    pub lowest_milli: Option<i64>,
    pub highest_milli: Option<i64>,
    pub step_milli: Option<i64>,
    pub subtitle: String,
}

impl Default for ChartLook {
    fn default() -> Self {
        Self {
            three_d: false,
            horizontal: false,
            places: None,
            legend: ChartLegend::default(),
            x_labels: true,
            y_labels: true,
            data_labels: false,
            y_grid: true,
            x_grid: false,
            lowest_milli: None,
            highest_milli: None,
            step_milli: None,
            subtitle: String::new(),
        }
    }
}

const BLACK: [u8; 3] = [0; 3];
const WHITE: [u8; 3] = [255; 3];
const THIN: i32 = 12;
/// Depth is counted from 0 at the front to this at the back.
const DEEP: i32 = 1024;
/// Most marks of a value axis; a step that is set can be far too small.
const MOST_MARKS: i64 = 60;

/// Height of letters in WPU.
fn height(size_50pt: u32) -> i32 {
    size_50pt as i32 / 3
}

/// Rough width of a text, good enough to center it and to leave room.
fn text_width(text: &str, size_50pt: u32) -> i32 {
    let units: i32 = text
        .chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | 't' | 'f' | 'I' | ' ' | '.' | ',' | ':' | '\'' | '|' => 28,
            'm' | 'w' | 'M' | 'W' => 85,
            c if c.is_uppercase() => 68,
            _ => 55,
        })
        .sum();
    (i64::from(units) * i64::from(height(size_50pt)) / 100).clamp(0, 30_000) as i32
}

fn mul(v: i32, n: i32, d: i32) -> i32 {
    (i64::from(v) * i64::from(n) / i64::from(d.max(1))) as i32
}

/// Ends of the value axis and the distance of its marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ValueAxis {
    pub low: i64,
    pub high: i64,
    pub step: i64,
}

/// The plot: its front, and the way to its back.
struct Plot {
    x: i32,
    /// Bottom of the front.
    y: i32,
    w: i32,
    h: i32,
    deep: [i32; 2],
    lying: bool,
}

impl Plot {
    /// Length of the axis of names, and of the one of values.
    fn lengths(&self) -> (i32, i32) {
        if self.lying { (self.h, self.w) } else { (self.w, self.h) }
    }

    /// A place `along` the names, `up` the values and `z` into the depth.
    fn at(&self, along: i32, up: i32, z: i32) -> [i32; 2] {
        let (x, y) = if self.lying { (up, along) } else { (along, up) };
        [self.x + x + mul(self.deep[0], z, DEEP), self.y - y - mul(self.deep[1], z, DEEP)]
    }
}

fn area(points: &[[i32; 2]], fill: [u8; 3], line: bool) -> VectorPrimitive {
    VectorPrimitive::Polygon {
        points: points.to_vec(),
        closed: true,
        fill_rgb: Some(fill),
        stroke_rgb: line.then_some(BLACK),
        stroke_wpu: THIN,
    }
}

fn line(a: [i32; 2], b: [i32; 2]) -> VectorPrimitive {
    VectorPrimitive::Line { x0: a[0], y0: a[1], x1: b[0], y1: b[1], stroke_rgb: BLACK, stroke_wpu: THIN, dashed: false }
}

fn text(x: i32, y: i32, text: &str, size_50pt: u32, bold: bool) -> VectorPrimitive {
    VectorPrimitive::Text { x, y, text: text.to_string(), size_50pt, rgb: BLACK, outline_rgb: None, bold }
}

/// The color of a side away from the light.
fn dark(c: [u8; 3]) -> [u8; 3] {
    c.map(|v| v / 2)
}

/// A bar with its front, and the sides that are seen.
fn bar(out: &mut Vec<VectorPrimitive>, plot: &Plot, along: [i32; 2], up: [i32; 2], z: [i32; 2], color: [u8; 3]) {
    let (up, flat) = ([up[0].min(up[1]), up[0].max(up[1])], plot.deep == [0, 0]);
    let p = |a: usize, u: usize, b: usize| plot.at(along[a], up[u], z[b]);
    out.push(area(&[p(0, 0, 0), p(0, 1, 0), p(1, 1, 0), p(1, 0, 0)], color, true));
    if !flat {
        out.push(area(&[p(0, 1, 0), p(0, 1, 1), p(1, 1, 1), p(1, 1, 0)], dark(color), true));
        out.push(area(&[p(1, 0, 0), p(1, 1, 0), p(1, 1, 1), p(1, 0, 1)], dark(color), true));
    }
}

impl ChartSpec {
    /// How the series stand, by the look or by the kind of the chart.
    pub fn series_places(&self) -> SeriesPlaces {
        self.look.places.unwrap_or(match self.chart_type {
            ChartType::Bar => SeriesPlaces::Cluster,
            ChartType::StackedBar => SeriesPlaces::Stacked,
            _ => SeriesPlaces::Overlap,
        })
    }

    fn value(&self, series: usize, column: usize) -> i64 {
        self.series.get(series).and_then(|s| s.values_milli.get(column)).copied().unwrap_or(0)
    }

    fn columns(&self) -> usize {
        self.series.iter().map(|s| s.values_milli.len()).chain([self.categories.len()]).max().unwrap_or(0).max(1)
    }

    /// Where the part of each series starts and ends in a column.
    fn spans(&self, column: usize) -> Vec<[i64; 2]> {
        let values = (0..self.series.len()).map(|s| self.value(s, column));
        let places = self.series_places();
        if !matches!(places, SeriesPlaces::Stacked | SeriesPlaces::Percent) {
            return values.map(|v| [0, v]).collect();
        }
        let whole = values.clone().map(|v| i128::from(v.unsigned_abs())).sum::<i128>().max(1);
        let (mut above, mut under) = (0i128, 0i128);
        let real = |v: i128| -> i64 {
            let v = if places == SeriesPlaces::Percent { v * 100_000 / whole } else { v };
            v.clamp(-1_000_000_000_000_000, 1_000_000_000_000_000) as i64
        };
        values
            .map(|v| {
                let sum = if v < 0 { &mut under } else { &mut above };
                let from = *sum;
                *sum += i128::from(v);
                [real(from), real(*sum)]
            })
            .collect()
    }

    /// The value axis, with the ends that are set.
    pub(crate) fn axis_of_look(&self) -> ValueAxis {
        let ends: Vec<i64> = (0..self.columns()).flat_map(|c| self.spans(c)).flatten().collect();
        let (top, deep) = (ends.iter().copied().max().unwrap_or(0).max(0), ends.iter().copied().min().unwrap_or(0).min(0));
        let percent = self.series_places() == SeriesPlaces::Percent;
        let reach = if percent { 100_000 } else { nice_ceil_milli(top.max(deep.saturating_neg()).max(1000)) };
        let step = self.look.step_milli.filter(|s| *s > 0).unwrap_or(reach / 5).max(1);
        let round_up = |v: i64| (v / step + i64::from(v % step != 0)).saturating_mul(step);
        let high = self.look.highest_milli.unwrap_or(if top > 0 { round_up(top) } else { 0 });
        let low = self.look.lowest_milli.unwrap_or(-round_up(deep.saturating_neg()));
        const END: i64 = 1_000_000_000_000_000_000;
        let (low, high, step) = (low.clamp(-END, END), high.clamp(-END, END), step.min(END));
        let (low, high) = if low < high { (low, high) } else { (low, low.saturating_add(step)) };
        // A step that is set can be far too small for the ends.
        let least = (i128::from(high) - i128::from(low)) / i128::from(MOST_MARKS);
        ValueAxis { low, high, step: i128::from(step).max(least).max(1).min(i128::from(i64::MAX)) as i64 }
    }

    /// The drawing of a chart whose looks are not the plain ones, behind its ground.
    pub(crate) fn draw_looks(&self, out: &mut Vec<VectorPrimitive>, w: i32, h: i32) {
        let size = |at_usual: i32| mul(w, at_usual, 4200).clamp(150, 3000) as u32;
        let (title, small, names) = (size(600), size(350), size(300));
        let look = &self.look;
        let edge = mul(w, 80, 4200);
        let mut top = edge;
        for (words, size) in [(&self.title, title), (&look.subtitle, names + names / 4)] {
            if !words.is_empty() {
                top += height(size);
                out.push(text((w - text_width(words, size)).max(0) / 2, top, words, size, size == title));
                top += height(size) / 3;
            }
        }
        // left, top, right, bottom of what is left for legend and plot.
        let mut room = [edge, top + edge / 2, w - edge, h - edge];
        // A legend beside the plot takes a quarter of the picture, as in WP.
        let most = if look.legend.place[0] == 1 || look.legend.inside { w * 9 / 10 } else { w * 27 / 100 };
        let legend = self.legend_of_look(names, most);
        let mut legend_at = None;
        if let Some((_, [lw, lh])) = &legend {
            let (lw, lh) = (*lw, *lh);
            if !look.legend.inside {
                let [across, down] = look.legend.place;
                let x = [room[0], (room[0] + room[2] - lw) / 2, room[2] - lw][usize::from(across.min(2))];
                let y = [room[1], (room[1] + room[3] - lh) / 2, room[3] - lh][usize::from(down.min(2))];
                legend_at = Some([x, y]);
                match (across, down) {
                    (0, _) => room[0] += lw + edge,
                    (1, 0) => room[1] += lh + edge,
                    (1, _) => room[3] -= lh + edge,
                    _ => room[2] -= lw + edge,
                }
            }
        }
        let inner = if self.chart_type == ChartType::Pie { self.draw_pie(out, room, names) } else { self.draw_plot(out, room, names, small) };
        if let Some((parts, [lw, lh])) = legend {
            let at = legend_at.unwrap_or_else(|| {
                let [across, down] = look.legend.place;
                let x = [inner[0], (inner[0] + inner[2] - lw) / 2, inner[2] - lw][usize::from(across.min(2))];
                let y = [inner[1], (inner[1] + inner[3] - lh) / 2, inner[3] - lh][usize::from(down.min(2))];
                [x, y]
            });
            out.push(VectorPrimitive::Rect {
                x: at[0],
                y: at[1],
                w: lw,
                h: lh,
                radius_wpu: 0,
                fill_rgb: Some(WHITE),
                stroke_rgb: Some(BLACK),
                stroke_wpu: THIN,
            });
            for (x, y, color, words) in parts {
                match color {
                    Some(c) => {
                        let side = height(names);
                        out.push(VectorPrimitive::Rect {
                            x: at[0] + x,
                            y: at[1] + y - side + side / 8,
                            w: side,
                            h: side,
                            radius_wpu: 0,
                            fill_rgb: Some(c),
                            stroke_rgb: Some(BLACK),
                            stroke_wpu: THIN,
                        });
                        out.push(text(at[0] + x + side * 5 / 3, at[1] + y, &words, names, false));
                    }
                    None => out.push(text(at[0] + x, at[1] + y, &words, small, false)),
                }
            }
        }
    }

    /// The color and name of each row of the legend.
    fn legend_rows(&self) -> Vec<([u8; 3], &str)> {
        if self.chart_type == ChartType::Pie {
            return self.categories.iter().enumerate().map(|(i, n)| (crate::chart::slice_color(i), &**n)).collect();
        }
        self.series.iter().map(|s| (s.rgb, &*s.name)).collect()
    }

    /// The parts of the legend by their place in its box, and the size of the box.
    #[allow(clippy::type_complexity)]
    fn legend_of_look(&self, names: u32, most: i32) -> Option<(Vec<(i32, i32, Option<[u8; 3]>, String)>, [i32; 2])> {
        let rows = self.legend_rows();
        if !self.look.legend.show || rows.is_empty() {
            return None;
        }
        let tall = height(names);
        let cell = rows.iter().map(|r| text_width(r.1, names)).max().unwrap_or(0) + tall * 3;
        let mut y = tall / 2;
        let mut parts = Vec::new();
        let words = &self.look.legend.title;
        let fitting = ((most - tall) / cell.max(1)).clamp(1, rows.len().min(8) as i32);
        let across = if self.look.legend.vertical { 1 } else { fitting };
        let title_size = names + names / 6;
        let width = (cell * across + tall).max(text_width(words, title_size) + tall);
        if !words.is_empty() {
            y += height(title_size);
            parts.push(((width - text_width(words, title_size)) / 2, y, None, words.clone()));
            y += tall / 3;
        }
        for (i, (color, name)) in rows.iter().enumerate() {
            if i as i32 % across == 0 {
                y += tall * 5 / 4;
            }
            parts.push((tall / 2 + cell * (i as i32 % across), y, Some(*color), name.to_string()));
        }
        Some((parts, [width, y + tall / 2]))
    }

    /// A pie as WP draws one: from the right against the clock, each slice with its name. Gives its place back.
    fn draw_pie(&self, out: &mut Vec<VectorPrimitive>, room: [i32; 4], names: u32) -> [i32; 4] {
        let values: Vec<i64> = self.series.first().map(|s| s.values_milli.iter().map(|v| (*v).max(0)).collect()).unwrap_or_default();
        let total = values.iter().map(|v| i128::from(*v)).sum::<i128>().max(1);
        let (cx, cy) = ((room[0] + room[2]) / 2, (room[1] + room[3]) / 2);
        let radius = ((room[2] - room[0]) / 2).min((room[3] - room[1]) / 2).max(60);
        let (ry, thick) = if self.look.three_d { (radius * 4 / 5, radius / 5) } else { (radius, 0) };
        let rim = |deg10: i32| {
            let (s, c) = integer_sin_cos_1024(deg10);
            [cx + mul(radius, c, 1024), cy - thick / 2 - mul(ry, s, 1024)]
        };
        let mut from = 0i32;
        let mut sum = 0i128;
        let mut labels = Vec::new();
        for (i, v) in values.iter().enumerate().filter(|(_, v)| **v > 0) {
            sum += i128::from(*v);
            let to = (sum * 3600 / total) as i32;
            let color = crate::chart::slice_color(i);
            // The rim is seen on the lower half.
            let (a, b) = (from.max(1800), to);
            if thick > 0 && a < b {
                let steps = ((b - a) / 30).max(1);
                let upper: Vec<[i32; 2]> = (0..=steps).map(|n| rim(a + (b - a) * n / steps)).collect();
                let lower = upper.iter().rev().map(|p| [p[0], p[1] + thick]);
                out.push(area(&upper.iter().copied().chain(lower).collect::<Vec<_>>(), dark(color), true));
            }
            out.push(VectorPrimitive::Arc {
                cx,
                cy: cy - thick / 2,
                rx: radius,
                ry,
                start_deg10: from,
                end_deg10: to,
                pie: true,
                fill_rgb: Some(color),
                stroke_rgb: Some(BLACK),
                stroke_wpu: THIN,
            });
            let (s, c) = integer_sin_cos_1024((from + to) / 2);
            let mut words = if self.look.x_labels { self.categories.get(i).cloned().unwrap_or_default() } else { String::new() };
            if self.look.data_labels {
                let share = (i128::from(*v) * 100 + total / 2) / total;
                words = format!("{words} {share}%").trim().to_string();
            }
            labels.push(([cx + mul(radius * 3 / 5, c, 1024), cy - thick / 2 - mul(ry * 3 / 5, s, 1024)], words));
            from = to;
        }
        for (at, words) in labels.into_iter().filter(|l| !l.1.is_empty()) {
            boxed_text(out, at, &words, names);
        }
        [cx - radius, cy - radius, cx + radius, cy + radius]
    }

    /// Axes, grid and series. Gives the place of the front of the plot back.
    fn draw_plot(&self, out: &mut Vec<VectorPrimitive>, room: [i32; 4], names: u32, small: u32) -> [i32; 4] {
        let look = &self.look;
        let lying = look.horizontal && matches!(self.chart_type, ChartType::Bar | ChartType::StackedBar);
        let axis = self.axis_of_look();
        let marks: Vec<i64> = {
            let first = axis.low.div_euclid(axis.step) * axis.step;
            (0..=MOST_MARKS + 1).map(|n| first.saturating_add(axis.step.saturating_mul(n))).filter(|v| (axis.low..=axis.high).contains(v)).collect()
        };
        let percent = self.series_places() == SeriesPlaces::Percent;
        let value_name = |v: i64| format!("{}{}", fmt_milli_short(v), if percent { "%" } else { "" });
        let widest = |all: &mut dyn Iterator<Item = String>| all.map(|t| text_width(&t, names)).max().unwrap_or(0);
        let value_w = if look.y_labels { widest(&mut marks.iter().map(|v| value_name(*v))) } else { 0 };
        let name_w = if look.x_labels { widest(&mut self.categories.iter().cloned()) } else { 0 };
        let (tall, tick) = (height(names), height(names) / 3);
        // WP turns the titles of the axes with lying bars.
        let (left_title, bottom_title) = if lying { (&self.x_label, &self.y_label) } else { (&self.y_label, &self.x_label) };
        let mut room = room;
        if !left_title.is_empty() {
            room[1] += height(small);
            out.push(text(room[0], room[1], left_title, small, false));
            room[1] += height(small) / 2;
        }
        if !bottom_title.is_empty() {
            let x = (room[0] + room[2] - text_width(bottom_title, small)) / 2;
            out.push(text(x, room[3] - height(small) / 4, bottom_title, small, false));
            room[3] -= height(small) * 3 / 2;
        }
        let left = room[0] + tick * 2 + if lying { name_w } else { value_w };
        let under = if if lying { look.y_labels } else { look.x_labels } { tall * 3 / 2 } else { 0 };
        // The last name of a line stands under the end of the axis.
        if matches!(self.chart_type, ChartType::Line | ChartType::Area) && !look.three_d && look.x_labels {
            room[2] -= name_w / 2;
        }
        let (wide, high) = ((room[2] - left).max(200), (room[3] - under - tick - room[1]).max(200));
        let deep = if look.three_d { [wide * 16 / 100, high * 19 / 100] } else { [0, 0] };
        let plot = Plot { x: left, y: room[3] - under - tick, w: wide - deep[0], h: high - deep[1], deep, lying };
        let (long, tower) = plot.lengths();
        let span = i128::from(axis.high) - i128::from(axis.low);
        let up = |v: i64| ((i128::from(v.clamp(axis.low, axis.high)) - i128::from(axis.low)) * i128::from(tower) / span.max(1)) as i32;
        let columns = self.columns() as i32;
        let between = matches!(self.chart_type, ChartType::Line | ChartType::Area);
        // Where a column has its middle, and the lines between them.
        let middle = |c: i32| if between { mul(long, c, (columns - 1).max(1)) } else { mul(long, 2 * c + 1, 2 * columns) };

        // The walls and the floor.
        let frame = |z: i32| [plot.at(0, 0, z), plot.at(0, tower, z), plot.at(long, tower, z), plot.at(long, 0, z)];
        if look.three_d {
            let (front, back) = (frame(0), frame(DEEP));
            out.push(area(&back, WHITE, true));
            out.push(area(&[front[0], front[1], back[1], back[0]], WHITE, true));
            out.push(area(&[front[0], front[3], back[3], back[0]], WHITE, true));
        } else {
            let [a, b, _, d] = frame(0);
            out.extend([line(a, b), line(a, d)]);
        }
        for v in &marks {
            let u = up(*v);
            if look.y_grid || *v == 0 {
                if look.three_d {
                    out.push(line(plot.at(0, u, 0), plot.at(0, u, DEEP)));
                }
                out.push(line(plot.at(0, u, DEEP), plot.at(long, u, DEEP)));
            }
            let [x, y] = plot.at(0, u, 0);
            let end = if lying { [x, y + tick] } else { [x - tick, y] };
            out.push(line([x, y], end));
            if look.y_labels {
                let words = value_name(*v);
                let wide = text_width(&words, names);
                out.push(if lying { text(x - wide / 2, y + tick + tall, &words, names, false) } else { text(x - tick * 3 / 2 - wide, y + tall * 3 / 8, &words, names, false) });
            }
        }
        for c in 0..columns {
            let at = middle(c);
            if look.x_grid {
                let g = if between { at } else { mul(long, c, columns) };
                out.push(line(plot.at(g, 0, DEEP), plot.at(g, tower, DEEP)));
                if look.three_d {
                    out.push(line(plot.at(g, 0, 0), plot.at(g, 0, DEEP)));
                }
            }
            let [x, y] = plot.at(at, 0, 0);
            out.push(line([x, y], if lying { [x - tick, y] } else { [x, y + tick] }));
            if let Some(name) = self.categories.get(c as usize).filter(|_| look.x_labels) {
                let wide = text_width(name, names);
                out.push(if lying { text(x - tick * 3 / 2 - wide, y + tall * 3 / 8, name, names, false) } else { text(x - wide / 2, y + tick + tall, name, names, false) });
            }
        }

        let many = self.series.len().max(1) as i32;
        let places = self.series_places();
        let behind = look.three_d && places == SeriesPlaces::Overlap;
        // The depth of a series: a lane of its own, or the middle half of all of it.
        let lane = |s: i32| {
            if behind {
                let wide = DEEP / many;
                [(many - 1 - s) * wide + wide / 4, (many - 1 - s) * wide + wide * 3 / 4]
            } else if look.three_d {
                [DEEP / 4, DEEP * 3 / 4]
            } else {
                [0, 0]
            }
        };
        let spans: Vec<Vec<[i64; 2]>> = (0..columns).map(|c| self.spans(c as usize)).collect();
        let base = up(0i64.clamp(axis.low, axis.high));
        match self.chart_type {
            ChartType::Bar | ChartType::StackedBar => {
                let slot = long / columns;
                let whole = slot / 2;
                let draw = |out: &mut Vec<VectorPrimitive>, s: i32, c: i32| {
                    let [v0, v1] = spans[c as usize][s as usize].map(up);
                    if v0 == v1 {
                        return;
                    }
                    let start = middle(c) - whole / 2;
                    let (from, wide) = match places {
                        SeriesPlaces::Cluster => (start + mul(whole, s, many), whole / many),
                        // Each half before the one behind it.
                        SeriesPlaces::Overlap if !behind => {
                            let wide = whole * 2 / (many + 1);
                            (start + s * wide / 2, wide)
                        }
                        _ => (start, whole),
                    };
                    bar(out, &plot, [from, from + wide.max(6)], [v0, v1], lane(s), self.series[s as usize].rgb);
                };
                let series = self.series.len() as i32;
                if behind || (!look.three_d && places == SeriesPlaces::Overlap) {
                    for s in 0..series {
                        (0..columns).for_each(|c| draw(out, s, c));
                    }
                } else {
                    for c in 0..columns {
                        (0..series).for_each(|s| draw(out, s, c));
                    }
                }
            }
            ChartType::Line | ChartType::Area => {
                let filled = self.chart_type == ChartType::Area;
                let stacked = matches!(places, SeriesPlaces::Stacked | SeriesPlaces::Percent);
                let order: Vec<usize> = (0..self.series.len()).collect();
                for s in order {
                    let [z0, z1] = lane(s as i32);
                    let color = self.series[s].rgb;
                    let used = if stacked { columns } else { (self.series[s].values_milli.len() as i32).min(columns) };
                    let over = |c: i32| up(spans[c as usize][s][1]);
                    let beneath = |c: i32| if filled { up(spans[c as usize][s][0]) } else { over(c) - tower / 16 };
                    for c in 0..used - 1 {
                        let (a, b) = (middle(c), middle(c + 1));
                        if look.three_d {
                            out.push(area(&[plot.at(a, over(c), z0), plot.at(a, over(c), z1), plot.at(b, over(c + 1), z1), plot.at(b, over(c + 1), z0)], dark(color), true));
                        }
                        if look.three_d || filled {
                            out.push(area(&[plot.at(a, beneath(c), z0), plot.at(a, over(c), z0), plot.at(b, over(c + 1), z0), plot.at(b, beneath(c + 1), z0)], color, !filled));
                        }
                    }
                    if used == 0 {
                        continue;
                    }
                    let tops: Vec<[i32; 2]> = (0..used).map(|c| plot.at(middle(c), over(c), z0)).collect();
                    let last = used - 1;
                    if look.three_d && used > 1 {
                        let (x, o, u) = (middle(last), over(last), beneath(last));
                        out.push(area(&[plot.at(x, u, z0), plot.at(x, o, z0), plot.at(x, o, z1), plot.at(x, u, z1)], dark(color), true));
                    }
                    if filled {
                        let bottoms = (0..used).rev().map(|c| plot.at(middle(c), beneath(c), z0));
                        let points: Vec<[i32; 2]> = tops.iter().copied().chain(bottoms).collect();
                        out.push(VectorPrimitive::Polygon { points, closed: true, fill_rgb: None, stroke_rgb: Some(BLACK), stroke_wpu: THIN });
                    } else if !look.three_d {
                        out.push(VectorPrimitive::Polygon { points: tops, closed: false, fill_rgb: None, stroke_rgb: Some(color), stroke_wpu: 24 });
                    }
                }
            }
            ChartType::Scatter => {
                let side = (tall / 2).max(20);
                for (s, series) in self.series.iter().enumerate() {
                    let [z0, z1] = lane(s as i32);
                    for (c, v) in series.values_milli.iter().enumerate() {
                        let (a, u) = (middle(c as i32), up(*v));
                        bar(out, &plot, [a - side / 2, a + side / 2], [u - side / 2, u + side / 2], [z0, z1], series.rgb);
                    }
                }
            }
            ChartType::Pie => {}
        }
        if look.data_labels {
            for (c, column) in spans.iter().enumerate() {
                for s in 0..self.series.len() {
                    if c >= self.series[s].values_milli.len() {
                        continue;
                    }
                    let shift = match (places, self.chart_type) {
                        (SeriesPlaces::Cluster, ChartType::Bar) => mul(long / columns / 2, 2 * s as i32 + 1, 2 * many) - long / columns / 4,
                        _ => 0,
                    };
                    let [v0, v1] = column[s].map(up);
                    let on = matches!(places, SeriesPlaces::Stacked | SeriesPlaces::Percent);
                    let at = if on { (v0 + v1) / 2 } else { v1 + if v1 >= base { tall * 3 / 4 } else { -tall * 3 / 4 } };
                    let at = plot.at(middle(c as i32) + shift, at, lane(s as i32)[0]);
                    boxed_text(out, at, &fmt_milli_short(self.value(s, c)), names);
                }
            }
        }
        [plot.x, plot.y - plot.h, plot.x + plot.w, plot.y]
    }
}

/// A text in a white box around its middle.
fn boxed_text(out: &mut Vec<VectorPrimitive>, at: [i32; 2], words: &str, size: u32) {
    let (wide, tall) = (text_width(words, size), height(size));
    out.push(VectorPrimitive::Rect {
        x: at[0] - wide / 2 - tall / 6,
        y: at[1] - tall / 2 - tall / 8,
        w: wide + tall / 3,
        h: tall * 9 / 8,
        radius_wpu: 0,
        fill_rgb: Some(WHITE),
        stroke_rgb: Some(BLACK),
        stroke_wpu: THIN,
    });
    out.push(text(at[0] - wide / 2, at[1] + tall * 3 / 8, words, size, false));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(kind: ChartType, look: ChartLook) -> ChartSpec {
        let grid = [["", "North", "South", "East"], ["1st", "90", "50", "25"], ["2nd", "50", "40", "30"], ["3rd", "65", "45", "-40"]];
        let grid = grid.map(|r| r.map(String::from).to_vec());
        ChartSpec { look, ..ChartSpec::from_table_grid(kind, "Title", &grid) }
    }

    const KINDS: [ChartType; 6] =
        [ChartType::Bar, ChartType::StackedBar, ChartType::Line, ChartType::Area, ChartType::Scatter, ChartType::Pie];

    fn every_look() -> Vec<ChartLook> {
        let plain = ChartLook::default();
        let mut all = vec![
            ChartLook { three_d: true, ..plain.clone() },
            ChartLook { three_d: true, horizontal: true, x_grid: true, ..plain.clone() },
            ChartLook { horizontal: true, data_labels: true, ..plain.clone() },
            ChartLook { legend: ChartLegend { show: false, ..ChartLegend::default() }, y_grid: false, ..plain.clone() },
            ChartLook { legend: ChartLegend { inside: true, vertical: false, place: [1, 2], title: "Legend".into(), ..ChartLegend::default() }, ..plain.clone() },
            ChartLook { lowest_milli: Some(20_000), highest_milli: Some(60_000), step_milli: Some(1), ..plain.clone() },
            ChartLook { x_labels: false, y_labels: false, subtitle: "Second line".into(), ..plain.clone() },
        ];
        for places in [SeriesPlaces::Overlap, SeriesPlaces::Cluster, SeriesPlaces::Stacked, SeriesPlaces::Percent] {
            all.push(ChartLook { places: Some(places), ..plain.clone() });
            all.push(ChartLook { places: Some(places), three_d: true, ..plain.clone() });
        }
        all
    }

    /// Nothing leaves the picture, whatever the looks and the values.
    #[test]
    fn every_look_stays_in_its_picture() {
        for kind in KINDS {
            for look in every_look() {
                let mut c = chart(kind, look);
                for (w, h) in [(4200, 2600), (1200, 900), (13_200, 9000)] {
                    (c.width_wpu, c.height_wpu) = (w, h);
                    for p in &c.to_vector_graphic().primitives {
                        let points: Vec<[i32; 2]> = match p {
                            VectorPrimitive::Polygon { points, .. } => points.clone(),
                            VectorPrimitive::Line { x0, y0, x1, y1, .. } => vec![[*x0, *y0], [*x1, *y1]],
                            VectorPrimitive::Rect { x, y, w, h, .. } => vec![[*x, *y], [*x + *w, *y + *h]],
                            _ => Vec::new(),
                        };
                        for [x, y] in points {
                            assert!((-60..=w + 60).contains(&x) && (-60..=h + 60).contains(&y), "{kind:?} {:?} {w}: {x} {y}", c.look);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn wild_values_and_ends_do_not_stop_the_drawing() {
        for kind in KINDS {
            for look in every_look() {
                let mut c = chart(kind, look);
                c.series[0].values_milli = vec![i64::MAX, i64::MIN, 0];
                (c.look.lowest_milli, c.look.highest_milli) = (Some(i64::MIN), Some(i64::MAX));
                let _ = c.to_vector_graphic();
                c.series.clear();
                c.categories.clear();
                let _ = c.to_vector_graphic();
            }
        }
    }

    /// Live WP 8.1 kept every one of these settings in its file and reads them back.
    #[test]
    fn looks_come_back_from_wps_records() {
        for kind in KINDS {
            for look in every_look() {
                let c = chart(kind, look);
                let again = ChartSpec::from_wpg2_bytes(&c.to_wpg2_bytes()).unwrap();
                let mut want = c.look.clone();
                if want.places == Some(chart(kind, ChartLook::default()).series_places()) {
                    want.places = None;
                }
                // Stacked bars that stand beside each other are bars.
                assert_eq!(again.series_places(), c.series_places(), "{kind:?}");
                want.places = None;
                assert_eq!(ChartLook { places: None, ..again.look }, want, "{kind:?}");
            }
        }
    }

    #[test]
    fn parts_of_a_hundred_reach_it() {
        let c = chart(ChartType::Bar, ChartLook { places: Some(SeriesPlaces::Percent), ..ChartLook::default() });
        assert_eq!(c.spans(0), [[0, 54_545], [54_545, 84_848], [84_848, 100_000]]);
        assert_eq!(c.axis_of_look(), ValueAxis { low: -40_000, high: 100_000, step: 20_000 });
    }
}
