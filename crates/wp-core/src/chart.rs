//! Clean-room vector scene (`xwpdraw` equivalent) and charting engine compiling to WPG 2.0.
//!
//! Uses pure integer arithmetic (`i64` milli-values and integer trig) so generated
//! WPG 2.0 vector drawings and charts are bit-identical across all 9 platforms.

use crate::graphics::{
    decode_wpg2, encode_wpg2, integer_sin_cos_1024, VectorGraphic, VectorPrimitive,
};
use serde::{Deserialize, Serialize};

/// Editable shape inside a clean-room `VectorScene`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VectorShape {
    Line {
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        stroke_rgb: [u8; 3],
        stroke_wpu: i32,
        #[serde(default)]
        arrow_end: bool,
        #[serde(default)]
        dashed: bool,
    },
    Rect {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        #[serde(default)]
        radius_wpu: i32,
        fill_rgb: Option<[u8; 3]>,
        stroke_rgb: Option<[u8; 3]>,
        stroke_wpu: i32,
    },
    Ellipse {
        cx: i32,
        cy: i32,
        rx: i32,
        ry: i32,
        fill_rgb: Option<[u8; 3]>,
        stroke_rgb: Option<[u8; 3]>,
        stroke_wpu: i32,
    },
    Polygon {
        points: Vec<[i32; 2]>,
        fill_rgb: Option<[u8; 3]>,
        stroke_rgb: Option<[u8; 3]>,
        stroke_wpu: i32,
    },
    Text {
        x: i32,
        y: i32,
        text: String,
        size_50pt: u32,
        rgb: [u8; 3],
        #[serde(default)]
        bold: bool,
    },
}

/// Editable clean-room vector drawing scene (`xwpdraw` equivalent).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorScene {
    pub width_wpu: i32,
    pub height_wpu: i32,
    #[serde(default)]
    pub bg_rgb: Option<[u8; 3]>,
    pub shapes: Vec<VectorShape>,
}

impl Default for VectorScene {
    fn default() -> Self {
        Self {
            width_wpu: 3000,
            height_wpu: 2000,
            bg_rgb: Some([255, 255, 255]),
            shapes: Vec::new(),
        }
    }
}

impl VectorScene {
    /// The shapes as a picture.
    pub fn to_vector_graphic(&self) -> VectorGraphic {
        let mut primitives = Vec::new();
        for shape in &self.shapes {
            match shape {
                VectorShape::Line {
                    x0,
                    y0,
                    x1,
                    y1,
                    stroke_rgb,
                    stroke_wpu,
                    arrow_end,
                    dashed,
                } => {
                    primitives.push(VectorPrimitive::Line {
                        x0: *x0,
                        y0: *y0,
                        x1: *x1,
                        y1: *y1,
                        stroke_rgb: *stroke_rgb,
                        stroke_wpu: (*stroke_wpu).max(1),
                        dashed: *dashed,
                    });
                    if *arrow_end {
                        primitives.push(arrow_head([*x0, *y0], [*x1, *y1], *stroke_rgb, *stroke_wpu));
                    }
                }
                VectorShape::Rect {
                    x,
                    y,
                    w,
                    h,
                    radius_wpu,
                    fill_rgb,
                    stroke_rgb,
                    stroke_wpu,
                } => {
                    primitives.push(VectorPrimitive::Rect {
                        x: *x,
                        y: *y,
                        w: (*w).max(1),
                        h: (*h).max(1),
                        radius_wpu: (*radius_wpu).max(0),
                        fill_rgb: *fill_rgb,
                        stroke_rgb: *stroke_rgb,
                        stroke_wpu: (*stroke_wpu).max(1),
                    });
                }
                VectorShape::Ellipse {
                    cx,
                    cy,
                    rx,
                    ry,
                    fill_rgb,
                    stroke_rgb,
                    stroke_wpu,
                } => {
                    primitives.push(VectorPrimitive::Ellipse {
                        cx: *cx,
                        cy: *cy,
                        rx: (*rx).max(1),
                        ry: (*ry).max(1),
                        fill_rgb: *fill_rgb,
                        stroke_rgb: *stroke_rgb,
                        stroke_wpu: (*stroke_wpu).max(1),
                    });
                }
                VectorShape::Polygon {
                    points,
                    fill_rgb,
                    stroke_rgb,
                    stroke_wpu,
                } => {
                    if !points.is_empty() {
                        primitives.push(VectorPrimitive::Polygon {
                            points: points.clone(),
                            closed: true,
                            fill_rgb: *fill_rgb,
                            stroke_rgb: *stroke_rgb,
                            stroke_wpu: (*stroke_wpu).max(1),
                        });
                    }
                }
                VectorShape::Text {
                    x,
                    y,
                    text,
                    size_50pt,
                    rgb,
                    bold,
                } => {
                    primitives.push(VectorPrimitive::Text {
                        x: *x,
                        y: *y,
                        text: text.clone(),
                        size_50pt: (*size_50pt).max(100),
                        rgb: *rgb,
                        bold: *bold,
                    });
                }
            }
        }
        VectorGraphic {
            width_wpu: self.width_wpu.max(120),
            height_wpu: self.height_wpu.max(120),
            bg_rgb: self.bg_rgb,
            primitives,
            meta_json: None,
        }
    }

    pub fn to_wpg2_bytes(&self) -> Vec<u8> {
        encode_wpg2(&self.to_vector_graphic())
    }

    pub fn from_wpg2_bytes(bytes: &[u8]) -> Option<Self> {
        let vg = decode_wpg2(bytes).ok()?;
        // Earlier versions of wordexact kept the shapes in a record of their own.
        if let Some(val) = vg.meta_json.as_deref().and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok()) {
            if val.get("kind")?.as_str()? != "vector_scene" {
                return None;
            }
            return serde_json::from_value(val.get("data")?.clone()).ok();
        }
        Self::of_picture(&vg)
    }

    /// The shapes of any drawing, WP's included. `None`: it has parts that are no shapes, such as bitmaps,
    /// or that a [`VectorShape`] cannot hold.
    pub fn of_picture(vg: &VectorGraphic) -> Option<Self> {
        let mut shapes = Vec::new();
        for p in &vg.primitives {
            match p.clone() {
                // One of the pieces of a dashed line, whose ends and pattern are not known here.
                VectorPrimitive::Line { dashed: true, .. } => return None,
                VectorPrimitive::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, dashed } => {
                    shapes.push(VectorShape::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, arrow_end: false, dashed });
                }
                VectorPrimitive::Rect { x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, stroke_wpu } => {
                    shapes.push(VectorShape::Rect { x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, stroke_wpu });
                }
                VectorPrimitive::Ellipse { cx, cy, rx, ry, fill_rgb, stroke_rgb, stroke_wpu } => {
                    shapes.push(VectorShape::Ellipse { cx, cy, rx, ry, fill_rgb, stroke_rgb, stroke_wpu });
                }
                VectorPrimitive::Polygon { points, closed: true, fill_rgb, stroke_rgb, stroke_wpu } => {
                    if let Some(VectorShape::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, arrow_end, .. }) = shapes.last_mut() {
                        if *p == arrow_head([*x0, *y0], [*x1, *y1], *stroke_rgb, *stroke_wpu) {
                            *arrow_end = true;
                            continue;
                        }
                    }
                    shapes.push(VectorShape::Polygon { points, fill_rgb, stroke_rgb, stroke_wpu });
                }
                VectorPrimitive::Polygon { points, stroke_rgb: Some(stroke_rgb), stroke_wpu, .. } => {
                    for l in points.windows(2) {
                        let ([x0, y0], [x1, y1]) = (l[0], l[1]);
                        let (arrow_end, dashed) = (false, false);
                        shapes.push(VectorShape::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, arrow_end, dashed });
                    }
                }
                VectorPrimitive::Text { x, y, text, size_50pt, rgb, bold } => {
                    shapes.push(VectorShape::Text { x, y, text, size_50pt, rgb, bold });
                }
                _ => return None,
            }
        }
        // A rectangle over the whole picture is its background.
        let mut bg_rgb = vg.bg_rgb;
        if let Some(VectorShape::Rect { x: 0, y: 0, w, h, radius_wpu: 0, fill_rgb: Some(rgb), stroke_rgb: None, .. }) = shapes.first() {
            if (*w, *h) == (vg.width_wpu, vg.height_wpu) {
                bg_rgb = Some(*rgb);
                shapes.remove(0);
            }
        }
        Some(Self { width_wpu: vg.width_wpu, height_wpu: vg.height_wpu, bg_rgb, shapes })
    }
}

/// The head of an arrow that ends at `b`.
fn arrow_head(a: [i32; 2], b: [i32; 2], rgb: [u8; 3], stroke_wpu: i32) -> VectorPrimitive {
    let [dx, dy] = [0, 1].map(|i| i64::from(b[i] - a[i]));
    let len = isqrt_i64(dx * dx + dy * dy).max(1);
    let long = (i64::from(stroke_wpu.max(12)) * 6).clamp(80, 220);
    let wide = long * 2 / 3;
    let base = [i64::from(b[0]) - dx * long / len, i64::from(b[1]) - dy * long / len];
    let side = [-dy * wide / (2 * len), dx * wide / (2 * len)];
    let corner = |sign: i64| [(base[0] + sign * side[0]) as i32, (base[1] + sign * side[1]) as i32];
    VectorPrimitive::Polygon {
        points: vec![b, corner(1), corner(-1)],
        closed: true,
        fill_rgb: Some(rgb),
        stroke_rgb: Some(rgb),
        stroke_wpu: 12,
    }
}

/// Supported chart types compiled deterministically to WPG 2.0 vector graphics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartType {
    Bar,
    StackedBar,
    Line,
    Pie,
    Area,
    Scatter,
}

impl ChartType {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Bar => "Bar",
            Self::StackedBar => "Stacked Bar",
            Self::Line => "Line",
            Self::Pie => "Pie",
            Self::Area => "Area",
            Self::Scatter => "Scatter",
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "stacked_bar" | "stackedbar" | "stacked" => Self::StackedBar,
            "line" => Self::Line,
            "pie" => Self::Pie,
            "area" => Self::Area,
            "scatter" | "xy" => Self::Scatter,
            _ => Self::Bar,
        }
    }
}

/// Default Motif-inspired accessible series palette.
pub const DEFAULT_CHART_PALETTE: [[u8; 3]; 6] = [
    [42, 98, 168],  // steel blue
    [196, 74, 54],  // brick red
    [60, 148, 86],  // forest green
    [214, 154, 38], // ochre
    [122, 82, 160], // plum
    [68, 158, 170], // teal
];

/// Data series inside a `ChartSpec` (values stored as integer thousandths to eliminate float drift).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartSeries {
    pub name: String,
    pub values_milli: Vec<i64>,
    #[serde(default = "default_series_rgb")]
    pub rgb: [u8; 3],
}

fn default_series_rgb() -> [u8; 3] {
    DEFAULT_CHART_PALETTE[0]
}

/// Complete chart specification compiling to WPG 2.0 vectors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartSpec {
    pub chart_type: ChartType,
    pub title: String,
    #[serde(default)]
    pub x_label: String,
    #[serde(default)]
    pub y_label: String,
    pub categories: Vec<String>,
    pub series: Vec<ChartSeries>,
    #[serde(default = "default_chart_w")]
    pub width_wpu: i32,
    #[serde(default = "default_chart_h")]
    pub height_wpu: i32,
    /// What WP's chart editor offers beyond the kind and the titles.
    #[serde(default)]
    pub look: crate::chart_look::ChartLook,
    /// The settings record of a chart that WP made. What wordexact has no name for stays as it is.
    #[serde(skip)]
    pub wp_settings: Vec<u8>,
}

fn default_chart_w() -> i32 {
    4200
}
fn default_chart_h() -> i32 {
    2600
}

impl ChartSpec {
    /// Construct a `ChartSpec` from a table grid (row 0 = headers, col 0 = category labels).
    pub fn from_table_grid(chart_type: ChartType, title: &str, grid: &[Vec<String>]) -> Self {
        let mut categories = Vec::new();
        let mut series = Vec::new();
        if grid.len() >= 2 && grid[0].len() >= 2 {
            let num_series = grid[0].len() - 1;
            for s in 0..num_series {
                series.push(ChartSeries {
                    name: grid[0][s + 1].trim().to_string(),
                    values_milli: Vec::new(),
                    rgb: DEFAULT_CHART_PALETTE[s % DEFAULT_CHART_PALETTE.len()],
                });
            }
            for row in &grid[1..] {
                categories.push(row.first().map(|s| s.trim().to_string()).unwrap_or_default());
                for (s, ser) in series.iter_mut().enumerate() {
                    let cell = row.get(s + 1).map(|v| v.as_str()).unwrap_or("0");
                    ser.values_milli.push(parse_milli_int(cell));
                }
            }
        }
        Self {
            chart_type,
            title: title.to_string(),
            x_label: String::new(),
            y_label: String::new(),
            categories,
            series,
            width_wpu: default_chart_w(),
            height_wpu: default_chart_h(),
            look: crate::chart_look::ChartLook::default(),
            wp_settings: Vec::new(),
        }
    }

    /// Render the chart deterministically into pure-integer `VectorGraphic` primitives.
    pub fn to_vector_graphic(&self) -> VectorGraphic {
        let w = self.width_wpu.max(1200);
        let h = self.height_wpu.max(900);
        let mut prims = Vec::new();

        // White background and thin outer frame.
        prims.push(VectorPrimitive::Rect {
            // All of its line is inside the picture.
            x: 6,
            y: 6,
            w: w - 12,
            h: h - 12,
            radius_wpu: 0,
            fill_rgb: Some([255, 255, 255]),
            stroke_rgb: Some([120, 120, 120]),
            stroke_wpu: 12,
        });

        if self.look != crate::chart_look::ChartLook::default() {
            self.draw_looks(&mut prims, w, h);
            return VectorGraphic { width_wpu: w, height_wpu: h, bg_rgb: Some([255, 255, 255]), primitives: prims, meta_json: None };
        }
        let mut top_pad = 160i32;
        if !self.title.is_empty() {
            let est_w = (self.title.len() as i32 * 110).min(w - 200);
            prims.push(VectorPrimitive::Text {
                x: ((w - est_w) / 2).max(80),
                y: 260,
                text: self.title.clone(),
                size_50pt: 600,
                rgb: [0, 0, 0],
                bold: true,
            });
            top_pad = 400;
        }

        if !self.y_label.is_empty() && self.chart_type != ChartType::Pie {
            // Upright, at the top of the axis.
            top_pad += 200;
            prims.push(VectorPrimitive::Text {
                x: 80,
                y: top_pad - 90,
                text: self.y_label.clone(),
                size_50pt: 400,
                rgb: [0; 3],
                bold: false,
            });
        }

        // Legend strip on top-right or below chart if multiple series.
        let bot_pad = if !self.x_label.is_empty() { 480 } else { 360 };
        let legend_w = if self.chart_type == ChartType::Pie || self.series.len() > 1 {
            980
        } else {
            160
        };
        let left_pad = 580i32;
        let plot_x = left_pad;
        let plot_y = top_pad;
        let plot_w = (w - left_pad - legend_w).max(400);
        let plot_h = (h - top_pad - bot_pad).max(360);

        if self.chart_type == ChartType::Pie {
            let vals: Vec<i64> = self
                .series
                .first()
                .map(|s| s.values_milli.iter().map(|v| (*v).max(0)).collect())
                .unwrap_or_default();
            let total = vals.iter().map(|v| i128::from(*v)).sum::<i128>().max(1);
            let share = |v: i64, whole: i128| (i128::from(v) * whole + total / 2) / total;
            let cx = plot_x + plot_w / 2;
            let cy = plot_y + plot_h / 2;
            let rad = (plot_w.min(plot_h) / 2 - 40).max(120);
            let mut cur_deg10 = 900i32; // start at 12 o'clock
            for (i, &val) in vals.iter().enumerate() {
                if val <= 0 {
                    continue;
                }
                let sweep = share(val, 3600).clamp(10, 3600) as i32;
                let end_deg10 = cur_deg10 - sweep;
                let rgb = DEFAULT_CHART_PALETTE[i % DEFAULT_CHART_PALETTE.len()];
                prims.push(VectorPrimitive::Arc {
                    cx,
                    cy,
                    rx: rad,
                    ry: rad,
                    start_deg10: end_deg10,
                    end_deg10: cur_deg10,
                    pie: true,
                    fill_rgb: Some(rgb),
                    stroke_rgb: Some([255, 255, 255]),
                    stroke_wpu: 12,
                });
                // Legend entry on right.
                let lx = plot_x + plot_w + 80;
                let ly = plot_y + 80 + i as i32 * 220;
                if ly + 120 < h {
                    let lbl = self
                        .categories
                        .get(i)
                        .map(|s| s.as_str())
                        .unwrap_or("Item");
                    prims.push(VectorPrimitive::Rect {
                        x: lx,
                        y: ly,
                        w: 120,
                        h: 120,
                        radius_wpu: 0,
                        fill_rgb: Some(rgb),
                        stroke_rgb: Some([0, 0, 0]),
                        stroke_wpu: 12,
                    });
                    prims.push(VectorPrimitive::Text {
                        x: lx + 160,
                        y: ly + 100,
                        text: format!("{lbl} ({}%)", share(val, 100)),
                        size_50pt: 400,
                        rgb: [0, 0, 0],
                        bold: false,
                    });
                }
                cur_deg10 = end_deg10;
            }
        } else {
            // Compute axis range cleanly in integer milli-units.
            let num_cats = self
                .categories
                .len()
                .max(self.series.iter().map(|s| s.values_milli.len()).max().unwrap_or(0))
                .max(1);
            // The axis goes `below` marks under zero and `marks` in all, `step` from one to the next.
            let (step, below, marks) = self.value_axis();
            let zero_y = plot_y + plot_h - plot_h * below / marks;
            let range = step * i64::from(marks);
            // Way of a value from zero, upwards.
            let up = |value: i64| -> i32 {
                let n = i128::from(value) * i128::from(plot_h);
                let half = i128::from(range / 2) * n.signum();
                let way = (n + half) / i128::from(range);
                way.clamp(i128::from(zero_y - plot_y - plot_h), i128::from(zero_y - plot_y)) as i32
            };

            // Gridlines and the values at them.
            for t in 0..=marks {
                let gy = plot_y + plot_h - (plot_h * t) / marks;
                prims.push(VectorPrimitive::Line {
                    x0: plot_x,
                    y0: gy,
                    x1: plot_x + plot_w,
                    y1: gy,
                    stroke_rgb: if t == below { [0, 0, 0] } else { [208, 208, 208] },
                    stroke_wpu: 12,
                    dashed: false,
                });
                let tick_v = step * i64::from(t - below);
                prims.push(VectorPrimitive::Text {
                    x: 80,
                    y: gy + 48,
                    text: fmt_milli_short(tick_v),
                    size_50pt: 350,
                    // WP crowds the letters of text that is not black at these sizes.
                    rgb: [0; 3],
                    bold: false,
                });
            }
            // Y-axis spine.
            prims.push(VectorPrimitive::Line {
                x0: plot_x,
                y0: plot_y,
                x1: plot_x,
                y1: plot_y + plot_h,
                stroke_rgb: [0, 0, 0],
                stroke_wpu: 12,
                dashed: false,
            });

            let slot_w = (plot_w / num_cats as i32).max(40);
            let n_ser = self.series.len().max(1) as i32;

            match self.chart_type {
                ChartType::Bar => {
                    let group_w = (slot_w * 7) / 10;
                    let bar_w = (group_w / n_ser).max(24);
                    for ci in 0..num_cats {
                        let gx = plot_x + ci as i32 * slot_w + (slot_w - bar_w * n_ser) / 2;
                        for (si, ser) in self.series.iter().enumerate() {
                            let bh = up(ser.values_milli.get(ci).copied().unwrap_or(0));
                            if bh != 0 {
                                prims.push(VectorPrimitive::Rect {
                                    x: gx + si as i32 * bar_w,
                                    y: zero_y - bh.max(0),
                                    w: (bar_w - 10).max(12),
                                    h: bh.abs(),
                                    radius_wpu: 0,
                                    fill_rgb: Some(ser.rgb),
                                    stroke_rgb: Some([0, 0, 0]),
                                    stroke_wpu: 12,
                                });
                            }
                        }
                    }
                }
                ChartType::StackedBar => {
                    let bar_w = ((slot_w * 6) / 10).max(32);
                    for ci in 0..num_cats {
                        let bx = plot_x + ci as i32 * slot_w + (slot_w - bar_w) / 2;
                        // Values under zero are stacked downwards.
                        let (mut above, mut under) = (0i64, 0i64);
                        for ser in &self.series {
                            let val = ser.values_milli.get(ci).copied().unwrap_or(0);
                            let sum = if val < 0 { &mut under } else { &mut above };
                            let from = up(*sum);
                            *sum = sum.saturating_add(val);
                            let to = up(*sum);
                            if from != to {
                                prims.push(VectorPrimitive::Rect {
                                    x: bx,
                                    y: zero_y - from.max(to),
                                    w: bar_w,
                                    h: (to - from).abs(),
                                    radius_wpu: 0,
                                    fill_rgb: Some(ser.rgb),
                                    stroke_rgb: Some([0, 0, 0]),
                                    stroke_wpu: 12,
                                });
                            }
                        }
                    }
                }
                ChartType::Line | ChartType::Area => {
                    for ser in &self.series {
                        let mut pts = Vec::with_capacity(num_cats);
                        for ci in 0..ser.values_milli.len() {
                            let px = plot_x + ci as i32 * slot_w + slot_w / 2;
                            let py = zero_y - up(ser.values_milli[ci]);
                            pts.push([px, py]);
                        }
                        if self.chart_type == ChartType::Area && pts.len() >= 2 {
                            let mut poly = Vec::with_capacity(pts.len() + 2);
                            poly.push([pts[0][0], zero_y]);
                            poly.extend_from_slice(&pts);
                            poly.push([pts[pts.len() - 1][0], zero_y]);
                            let tint = [
                                ((ser.rgb[0] as u32 * 45 + 255 * 55 + 50) / 100) as u8,
                                ((ser.rgb[1] as u32 * 45 + 255 * 55 + 50) / 100) as u8,
                                ((ser.rgb[2] as u32 * 45 + 255 * 55 + 50) / 100) as u8,
                            ];
                            prims.push(VectorPrimitive::Polygon {
                                points: poly,
                                closed: true,
                                fill_rgb: Some(tint),
                                stroke_rgb: None,
                                stroke_wpu: 12,
                            });
                        }
                        if pts.len() >= 2 {
                            prims.push(VectorPrimitive::Polygon {
                                points: pts.clone(),
                                closed: false,
                                fill_rgb: None,
                                stroke_rgb: Some(ser.rgb),
                                stroke_wpu: 24,
                            });
                        }
                        for [px, py] in pts {
                            prims.push(VectorPrimitive::Rect {
                                x: px - 24,
                                y: py - 24,
                                w: 48,
                                h: 48,
                                radius_wpu: 0,
                                fill_rgb: Some(ser.rgb),
                                stroke_rgb: Some([0, 0, 0]),
                                stroke_wpu: 12,
                            });
                        }
                    }
                }
                ChartType::Scatter => {
                    for ser in &self.series {
                        for (ci, &val) in ser.values_milli.iter().enumerate() {
                            let px = plot_x + ci as i32 * slot_w + slot_w / 2;
                            let py = zero_y - up(val);
                            prims.push(VectorPrimitive::Ellipse {
                                cx: px,
                                cy: py,
                                rx: 36,
                                ry: 36,
                                fill_rgb: Some(ser.rgb),
                                stroke_rgb: Some([0, 0, 0]),
                                stroke_wpu: 12,
                            });
                        }
                    }
                }
                ChartType::Pie => {}
            }

            // Category X labels.
            for (ci, cat) in self.categories.iter().enumerate() {
                let cx = plot_x + ci as i32 * slot_w + slot_w / 4;
                prims.push(VectorPrimitive::Text {
                    x: cx,
                    y: plot_y + plot_h + 180,
                    text: cat.clone(),
                    size_50pt: 350,
                    rgb: [0, 0, 0],
                    bold: false,
                });
            }
            if !self.x_label.is_empty() {
                prims.push(VectorPrimitive::Text {
                    x: plot_x + plot_w / 2 - (self.x_label.len() as i32 * 40),
                    y: h - 110,
                    text: self.x_label.clone(),
                    size_50pt: 400,
                    rgb: [0; 3],
                    bold: false,
                });
            }
            // Legend when multiple series.
            if self.series.len() > 1 {
                for (si, ser) in self.series.iter().enumerate() {
                    let lx = plot_x + plot_w + 80;
                    let ly = plot_y + 80 + si as i32 * 220;
                    prims.push(VectorPrimitive::Rect {
                        x: lx,
                        y: ly,
                        w: 120,
                        h: 120,
                        radius_wpu: 0,
                        fill_rgb: Some(ser.rgb),
                        stroke_rgb: Some([0, 0, 0]),
                        stroke_wpu: 12,
                    });
                    prims.push(VectorPrimitive::Text {
                        x: lx + 160,
                        y: ly + 100,
                        text: ser.name.clone(),
                        size_50pt: 380,
                        rgb: [0, 0, 0],
                        bold: false,
                    });
                }
            }
        }

        VectorGraphic {
            width_wpu: w,
            height_wpu: h,
            bg_rgb: Some([255, 255, 255]),
            primitives: prims,
            meta_json: None,
        }
    }

    /// Top of the value axis.
    fn highest_milli(&self) -> i64 {
        let values = |c: usize| self.series.iter().map(move |s| s.values_milli.get(c).copied().unwrap_or(0).max(0));
        let columns = 0..self.series.iter().map(|s| s.values_milli.len()).max().unwrap_or(0);
        let top = match self.chart_type {
            ChartType::StackedBar => columns.map(|c| values(c).fold(0, i64::saturating_add)).max(),
            _ => columns.flat_map(values).max(),
        };
        nice_ceil_milli(top.unwrap_or(0).max(1000))
    }

    /// Distance of the marks of the value axis, how many are below zero, and how many there are in all.
    fn value_axis(&self) -> (i64, i32, i32) {
        let highest = self.highest_milli();
        let values = |c: usize| self.series.iter().map(move |s| s.values_milli.get(c).copied().unwrap_or(0).min(0));
        let columns = 0..self.series.iter().map(|s| s.values_milli.len()).max().unwrap_or(0);
        let lowest = match self.chart_type {
            ChartType::StackedBar => columns.map(|c| values(c).fold(0, i64::saturating_add)).min(),
            _ => columns.flat_map(values).min(),
        };
        let deep = lowest.unwrap_or(0).saturating_neg();
        if deep <= 0 {
            return (highest / 4, 0, 4);
        }
        let none_above = self.series.iter().all(|s| s.values_milli.iter().all(|v| *v <= 0));
        let step = (if none_above { nice_ceil_milli(deep) } else { highest.max(nice_ceil_milli(deep)) } / 4).max(1);
        let marks = |v: i64| (v / step + i64::from(v % step != 0)).clamp(0, 8) as i32;
        let below = marks(deep).max(1);
        (step, below, below + if none_above { 0 } else { marks(highest) })
    }

    /// The picture of the chart with the records by which WP's chart editor knows it again.
    pub fn to_wpg2_bytes(&self) -> Vec<u8> {
        let picture = self.to_vector_graphic();
        let sized = Self { width_wpu: picture.width_wpu, height_wpu: picture.height_wpu, ..self.clone() };
        let (step, below, marks) = self.value_axis();
        let (top, step) = if self.look == crate::chart_look::ChartLook::default() {
            (step * i64::from(marks - below).max(1), step)
        } else {
            let axis = self.axis_of_look();
            (axis.high, self.look.step_milli.unwrap_or(axis.step))
        };
        crate::wpg2::encode_chart(&picture, &crate::wp_chart::records(&sized, top, step))
    }

    /// The chart in a picture: one that WP made, or wordexact.
    pub fn from_wpg2_bytes(bytes: &[u8]) -> Option<Self> {
        if let Some([settings, sheet]) = crate::wpg2::chart_records(bytes) {
            let (w, h) = crate::graphics::decode_graphic(bytes).ok()?.natural_size_wpu();
            return crate::wp_chart::read(settings, sheet).map(|c| Self { width_wpu: w, height_wpu: h, ..c });
        }
        // Earlier versions of wordexact had a record of their own.
        let vg = decode_wpg2(bytes).ok()?;
        let val: serde_json::Value = serde_json::from_str(vg.meta_json.as_deref()?).ok()?;
        if val.get("kind")?.as_str()? == "chart_spec" {
            serde_json::from_value(val.get("data")?.clone()).ok()
        } else {
            None
        }
    }
}

/// The color of a slice of a pie.
pub(crate) fn slice_color(i: usize) -> [u8; 3] {
    DEFAULT_CHART_PALETTE[i % DEFAULT_CHART_PALETTE.len()]
}

pub(crate) fn nice_ceil_milli(v: i64) -> i64 {
    let target = v.clamp(1000, 100_000_000_000_000_000);
    let mut mag = 1000i64;
    while mag * 10 < target {
        mag *= 10;
    }
    for m in [1i64, 2, 4, 5, 8, 10] {
        let cand = m * mag;
        if cand >= target {
            return cand;
        }
    }
    mag * 10
}

pub(crate) fn fmt_milli_short(milli: i64) -> String {
    if milli % 1000 == 0 {
        format!("{}", milli / 1000)
    } else {
        let neg = milli < 0;
        let a = milli.unsigned_abs();
        let w = a / 1000;
        let f = (a % 1000) / 100;
        if neg {
            format!("-{w}.{f}")
        } else {
            format!("{w}.{f}")
        }
    }
}

/// A value in full.
pub fn milli_text(milli: i64) -> String {
    let sign = if milli < 0 { "-" } else { "" };
    let text = format!("{sign}{}.{:03}", milli.unsigned_abs() / 1000, milli.unsigned_abs() % 1000);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Parse a numeric string like `"$1,234.50"` into integer thousandths (`1234500`).
pub fn parse_milli_int(s: &str) -> i64 {
    let mut clean = String::new();
    let mut neg = false;
    let t = s.trim();
    if t.starts_with('(') && t.ends_with(')') {
        neg = true;
    }
    for ch in t.chars() {
        if ch == '-' {
            neg = true;
        } else if ch.is_ascii_digit() || ch == '.' {
            clean.push(ch);
        }
    }
    let mut parts = clean.split('.');
    let whole: i64 = parts.next().unwrap_or("0").parse().unwrap_or(0);
    let mut frac = 0i64;
    if let Some(fs) = parts.next() {
        let mut mul = 100i64;
        for b in fs.bytes().take(3) {
            frac += (b - b'0') as i64 * mul;
            mul /= 10;
        }
    }
    let out = whole.saturating_mul(1000).saturating_add(frac);
    if neg { -out } else { out }
}

fn isqrt_i64(n: i64) -> i64 {
    if n <= 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// Re-export trigger ensuring `integer_sin_cos_1024` stays visibly linked for chart geometry tests.
pub fn pie_label_offset(deg10: i32, radius_wpu: i32) -> (i32, i32) {
    let (s, c) = integer_sin_cos_1024(deg10);
    (
        ((radius_wpu as i64 * c as i64) / 1024) as i32,
        -((radius_wpu as i64 * s as i64) / 1024) as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_scene_and_charts_roundtrip_wpg2() {
        let scene = VectorScene {
            width_wpu: 3000,
            height_wpu: 1800,
            bg_rgb: Some([255, 255, 255]),
            shapes: vec![
                VectorShape::Rect {
                    x: 100,
                    y: 100,
                    w: 800,
                    h: 500,
                    radius_wpu: 60,
                    fill_rgb: Some([220, 232, 248]),
                    stroke_rgb: Some([40, 80, 140]),
                    stroke_wpu: 12,
                },
                VectorShape::Line {
                    x0: 900,
                    y0: 350,
                    x1: 1800,
                    y1: 350,
                    stroke_rgb: [0, 0, 0],
                    stroke_wpu: 12,
                    arrow_end: true,
                    dashed: false,
                },
            ],
        };
        let bytes = scene.to_wpg2_bytes();
        let restored = VectorScene::from_wpg2_bytes(&bytes).unwrap();
        assert_eq!(restored, scene);

        let grid = vec![
            vec!["Quarter".into(), "Revenue".into(), "Cost".into()],
            vec!["Q1".into(), "120".into(), "80".into()],
            vec!["Q2".into(), "150".into(), "95".into()],
        ];
        for ct in [
            ChartType::Bar,
            ChartType::StackedBar,
            ChartType::Line,
            ChartType::Pie,
            ChartType::Area,
            ChartType::Scatter,
        ] {
            let spec = ChartSpec::from_table_grid(ct, "Quarterly", &grid);
            let wb = spec.to_wpg2_bytes();
            let decoded = ChartSpec::from_wpg2_bytes(&wb).unwrap();
            assert_eq!(decoded.chart_type, ct);
            assert!(!spec.to_vector_graphic().primitives.is_empty());
        }
    }

    #[test]
    fn chart_text_keeps_its_weight_and_axis_titles_through_wpg() {
        let spec = ChartSpec {
            x_label: "Quarter".into(),
            y_label: "Units".into(),
            ..ChartSpec::from_table_grid(
                ChartType::Bar,
                "Sales",
                &[vec!["".into(), "North".into()], vec!["Q1".into(), "10".into()]],
            )
        };
        let picture = crate::graphics::decode_wpg2(&spec.to_wpg2_bytes()).unwrap();
        let texts: Vec<(&str, bool)> = picture
            .primitives
            .iter()
            .filter_map(|p| match p {
                VectorPrimitive::Text { text, bold, .. } => Some((text.as_str(), *bold)),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&("Sales", true)), "{texts:?}");
        assert!(texts.contains(&("Units", false)) && texts.contains(&("Quarter", false)), "{texts:?}");
    }
}
