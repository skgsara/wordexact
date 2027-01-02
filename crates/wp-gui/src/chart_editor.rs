//! WP's chart editor: a sheet with the names and values, the kind and the titles, and the chart below.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use fltk::app;
use fltk::button::{Button, ReturnButton};
use fltk::enums::{CallbackTrigger, ColorDepth, FrameType};
use fltk::frame::Frame;
use fltk::group::{Scroll, ScrollType};
use fltk::input::Input;
use fltk::menu::Choice;
use fltk::prelude::*;
use fltk::window::Window;
use wp_core::chart::{milli_text, parse_milli_int};
use wp_core::{ChartSeries, ChartSpec, ChartType, Document};

use crate::state::AppState;

const KINDS: [ChartType; 6] =
    [ChartType::Bar, ChartType::StackedBar, ChartType::Line, ChartType::Area, ChartType::Scatter, ChartType::Pie];
/// Least and most rows and columns of the sheet, with the names.
const SIDE: usize = 13;
const LONGEST: usize = 61;
const CELL: (i32, i32) = (74, 22);

/// What a new chart starts with: the numbers, colors and looks of WP's.
fn example() -> ChartSpec {
    let names = |all: &[&str]| all.iter().map(|s| s.to_string()).collect();
    let rows = [("North", [90, 50, 65, 85]), ("South", [50, 40, 45, 70]), ("East", [25, 30, 40, 20]), ("West", [10, 20, 30, 45])];
    let colors = [[255, 255, 0], [0, 255, 0], [255, 0, 0], [0, 0, 255]];
    let series = rows.iter().enumerate().map(|(i, (name, values))| ChartSeries {
        name: name.to_string(),
        values_milli: values.iter().map(|v| v * 1000).collect(),
        rgb: colors[i],
    });
    let legend = wp_core::ChartLegend { vertical: false, place: [0, 1], title: "Legend".to_string(), ..Default::default() };
    ChartSpec {
        chart_type: ChartType::Bar,
        title: "Title of Chart".to_string(),
        x_label: String::new(),
        y_label: String::new(),
        categories: names(&["1st Qtr", "2nd Qtr", "3rd Qtr", "4th Qtr"]),
        series: series.collect(),
        width_wpu: 4200,
        height_wpu: 2600,
        look: wp_core::ChartLook { three_d: true, places: Some(wp_core::SeriesPlaces::Overlap), legend, ..Default::default() },
        wp_settings: Vec::new(),
    }
}

/// Columns of values of a chart.
fn columns_of(chart: &ChartSpec) -> usize {
    chart.series.iter().map(|s| s.values_milli.len()).chain([chart.categories.len()]).max().unwrap_or(0)
}

/// Rows and columns of the sheet for a chart, with room for one more.
fn sheet_size(chart: &ChartSpec) -> (usize, usize) {
    ((chart.series.len() + 2).clamp(SIDE, LONGEST), (columns_of(chart) + 2).clamp(SIDE, LONGEST))
}

/// The cells of the sheet: names of the columns above, those of the rows at the left.
fn cells_of(chart: &ChartSpec, (rows, columns): (usize, usize)) -> Vec<Vec<String>> {
    let mut all = vec![vec![String::new(); columns]; rows];
    for (c, name) in chart.categories.iter().enumerate().take(columns - 1) {
        all[0][c + 1] = name.clone();
    }
    for (r, s) in chart.series.iter().enumerate().take(rows - 1) {
        all[r + 1][0] = s.name.clone();
        for (c, v) in s.values_milli.iter().enumerate().take(columns - 1) {
            all[r + 1][c + 1] = milli_text(*v);
        }
    }
    all
}

/// Names and series of the sheet up to its last used row and column. What `old` has beyond the sheet stays.
fn read_cells(cells: &[Vec<String>], old: &ChartSpec) -> (Vec<String>, Vec<ChartSeries>) {
    let used = |v: &str| !v.trim().is_empty();
    let width = cells.first().map_or(1, Vec::len);
    let rows = (1..cells.len()).rev().find(|r| cells[*r].iter().any(|v| used(v))).unwrap_or(0);
    let columns = (1..width).rev().find(|c| cells.iter().any(|r| r.get(*c).is_some_and(|v| used(v)))).unwrap_or(0);
    let (more_rows, more_columns) = (old.series.len() >= cells.len(), columns_of(old) >= width);
    let (rows, columns) = (if more_rows { cells.len() - 1 } else { rows }, if more_columns { width - 1 } else { columns });
    let mut names: Vec<String> = (1..=columns).map(|c| cells[0][c].trim().to_string()).collect();
    let mut series: Vec<ChartSeries> = (1..=rows)
        .map(|r| ChartSeries {
            name: cells[r][0].trim().to_string(),
            values_milli: (1..=columns).map(|c| parse_milli_int(&cells[r][c])).collect(),
            rgb: old.series.get(r - 1).map_or(wp_core::DEFAULT_CHART_PALETTE[(r - 1) % 6], |s| s.rgb),
        })
        .collect();
    if more_columns {
        names.extend(old.categories.iter().skip(columns).cloned());
        for (new, old) in series.iter_mut().zip(&old.series) {
            new.values_milli.extend(old.values_milli.iter().skip(columns));
        }
    }
    if more_rows {
        series.extend(old.series.iter().skip(rows).cloned());
    }
    (names, series)
}

/// The editor. `table` is the text of the table the cursor is in.
fn edit(st: &Rc<RefCell<AppState>>, start: &ChartSpec, table: Option<Vec<Vec<String>>>) -> Option<ChartSpec> {
    const W: i32 = 660;
    const H: i32 = 520;
    let mut win = Window::default().with_size(W, H).with_label("Chart Editor");
    win.make_modal(true);
    let mut kind = Choice::new(50, 8, 110, 24, "Chart:");
    kind.add_choice("Bar|Stacked Bar|Line|Area|Scatter|Pie");
    kind.set_value(KINDS.iter().position(|k| *k == start.chart_type).unwrap_or(0) as i32);
    let titles = [(210, 120, "Title:", &start.title), (382, 90, "Y Axis:", &start.y_label), (530, 90, "X Axis:", &start.x_label)];
    let titles = titles.map(|(x, w, label, value)| {
        let mut field = Input::new(x, 8, w, 24, label);
        field.set_value(value);
        field
    });
    let mut options = Button::new(162, H - 36, 90, 28, "Options...");
    options.set_tooltip("3-D, lying and stacked bars, legend, labels, axis and grid");
    let base = Rc::new(RefCell::new(start.clone()));
    let mut load = Button::new(W - 34, 8, 28, 24, "@>");
    load.set_tooltip("Take the values of the table the cursor is in");
    let mut scroll = Scroll::new(6, 40, W - 12, 166, None);
    scroll.set_frame(FrameType::DownBox);
    scroll.set_type(ScrollType::Both);
    let size = sheet_size(start);
    let first = cells_of(start, size);
    let cells: Vec<Vec<Input>> = (0..size.0)
        .map(|r| {
            (0..size.1)
                .map(|c| {
                    let mut i = Input::new(8 + c as i32 * CELL.0, 42 + r as i32 * CELL.1, CELL.0, CELL.1, None);
                    i.set_frame(FrameType::BorderBox);
                    i.set_text_size(12);
                    i.set_value(&first[r][c]);
                    if (r, c) == (0, 0) {
                        i.deactivate();
                        i.set_value("Labels");
                    }
                    i
                })
                .collect()
        })
        .collect();
    scroll.end();
    let pixels: Rc<RefCell<Vec<u8>>> = Rc::default();
    let mut picture = Frame::new(6, 212, W - 12, H - 212 - 46, None);
    picture.set_frame(FrameType::DownBox);
    {
        let pixels = pixels.clone();
        picture.draw(move |f| {
            let (w, h) = (f.w() - 4, f.h() - 4);
            if pixels.borrow().len() == (w * h * 4) as usize {
                let _ = fltk::draw::draw_image(&pixels.borrow(), f.x() + 2, f.y() + 2, w, h, ColorDepth::Rgba8);
            }
        });
    }
    let mut ok = ReturnButton::new(6, H - 36, 70, 28, "OK");
    let mut cancel = Button::new(84, H - 36, 70, 28, "Cancel");
    win.end();

    let read: Rc<dyn Fn() -> ChartSpec> = {
        let (kind, titles, cells, base) = (kind.clone(), titles.clone(), cells.clone(), base.clone());
        Rc::new(move || {
            let start = base.borrow().clone();
            let text: Vec<Vec<String>> = cells.iter().map(|r| r.iter().map(InputExt::value).collect()).collect();
            let (categories, series) = read_cells(&text, &start);
            let chart_type = usize::try_from(kind.value()).ok().and_then(|i| KINDS.get(i)).copied();
            let [title, y_label, x_label] = [0, 1, 2].map(|i| titles[i].value());
            let chart_type = chart_type.unwrap_or(start.chart_type);
            // A pie shows one row: the first.
            let series = if chart_type == ChartType::Pie { series.into_iter().take(1).collect() } else { series };
            // The ways of stacked bars belong to that kind.
            let mut look = start.look.clone();
            if chart_type != start.chart_type {
                look.places = look.places.filter(|p| matches!(p, wp_core::SeriesPlaces::Overlap) && chart_type == ChartType::Bar);
            }
            ChartSpec { chart_type, title, y_label, x_label, categories, series, look, ..start }
        })
    };
    let redraw: Rc<dyn Fn()> = {
        let (read, st, picture) = (read.clone(), st.clone(), picture.clone());
        Rc::new(move || {
            let (w, h) = (picture.w() - 4, picture.h() - 4);
            let mut doc = Document::new();
            let none = wp_core::Wpu(0);
            let real = |px: i32| wp_core::Wpu(px * 1200 / 72);
            doc.set_page_geometry(wp_core::PageGeometry {
                width: real(w),
                height: real(h),
                margin_left: none,
                margin_right: none,
                margin_top: none,
                margin_bottom: none,
            });
            let chart = read();
            let scale = f64::from(real(h).0 - 200) / f64::from(chart.height_wpu.max(1));
            let size = [chart.width_wpu, chart.height_wpu].map(|v| (f64::from(v) * scale.min(f64::from(real(w).0 - 200) / f64::from(chart.width_wpu.max(1)))) as u16);
            if let Some(at) = doc.insert_box_named("Image") {
                doc.set_box_picture(at, Some(&chart.to_wpg2_bytes()));
                doc.change_box(at, |b| {
                    (b.general, b.h_flags, b.v_flags, b.wrap) = (0x10, 0, 0, 6);
                    (b.h_offset, b.v_offset) = (((real(w).0 - i32::from(size[0])) / 2) as i16, 100);
                    (b.width, b.height) = ((0, size[0]), (0, size[1]));
                });
            }
            *pixels.borrow_mut() = crate::dialogs::render_box_preview_rgba(st.borrow().renderer(), &doc, w as u32, h as u32);
            picture.clone().redraw();
        })
    };
    redraw();
    {
        let (read, redraw, base, mut kind) = (read.clone(), redraw.clone(), base.clone(), kind.clone());
        options.set_callback(move |_| {
            let Some(new) = crate::chart_options::chart_options(&read()) else { return };
            kind.set_value(KINDS.iter().position(|k| *k == new.chart_type).unwrap_or(0) as i32);
            *base.borrow_mut() = new;
            redraw();
        });
    }
    {
        let redraw = redraw.clone();
        kind.set_callback(move |_| redraw());
    }
    for field in titles.iter().chain(cells.iter().flatten()) {
        let redraw = redraw.clone();
        let mut field = field.clone();
        field.set_trigger(CallbackTrigger::Changed);
        field.set_callback(move |_| redraw());
    }
    match table {
        Some(table) => {
            let (cells, redraw) = (cells.clone(), redraw.clone());
            load.set_callback(move |_| {
                // In a table the series are the columns.
                let chart = ChartSpec::from_table_grid(ChartType::Bar, "", &table);
                for (row, values) in cells.iter().zip(cells_of(&chart, size)) {
                    for (cell, v) in row.iter().zip(values).filter(|(c, _)| c.active()) {
                        cell.clone().set_value(&v);
                    }
                }
                redraw();
            });
        }
        None => load.deactivate(),
    }
    let done = Rc::new(Cell::new(false));
    {
        let (done, win) = (done.clone(), win.clone());
        ok.set_callback(move |_| {
            done.set(true);
            win.clone().hide();
        });
    }
    {
        let win = win.clone();
        cancel.set_callback(move |_| win.clone().hide());
    }
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    done.get().then(|| read())
}

/// Insert > Graphics > Chart: the editor, and a box of WP's Image style with the chart.
pub fn insert(st: &Rc<RefCell<AppState>>) -> bool {
    let table = st.borrow().document().current_table_grid_text();
    let Some(chart) = edit(st, &example(), table) else { return false };
    let wpg = chart.to_wpg2_bytes();
    st.borrow_mut().box_edit_at("Inserted Chart", |doc| {
        let at = doc.insert_box_named("Image")?;
        doc.set_box_picture(at, Some(&wpg));
        doc.change_box(at, |b| {
            (b.width, b.height) = ((0, chart.width_wpu as u16), (0, chart.height_wpu as u16));
        });
        Some(at)
    });
    true
}

/// Change the chart in the box at `at`. `None`: there is none in it.
pub fn change(st: &Rc<RefCell<AppState>>, at: usize) -> Option<bool> {
    let start = st.borrow().document().box_chart(at)?;
    let Some(new) = edit(st, &start, None).filter(|new| *new != start) else { return Some(false) };
    st.borrow_mut().box_edit_at("Edited Chart", |doc| {
        doc.set_box_picture(at, Some(&new.to_wpg2_bytes()));
        Some(at)
    });
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_gives_back_the_chart() {
        let chart = example();
        let (names, series) = read_cells(&cells_of(&chart, (SIDE, SIDE)), &chart);
        assert_eq!((names, series), (chart.categories.clone(), chart.series.clone()));
        // A row taken away, and a new one with its own color.
        let mut cells = cells_of(&chart, (SIDE, SIDE));
        cells[3] = vec![String::new(); SIDE];
        assert_eq!(read_cells(&cells, &chart).1.len(), 4);
        cells[4] = vec![String::new(); SIDE];
        assert_eq!(read_cells(&cells, &chart).1.len(), 2);
        cells[4][0] = "West".into();
        cells[4][1] = "-1.5".into();
        let (_, series) = read_cells(&cells, &chart);
        assert_eq!((series.len(), &*series[3].name, series[3].values_milli[0]), (4, "West", -1500));
    }

    /// Charts of WP have sheets of any size; opening and closing the editor must not cut them.
    #[test]
    fn a_large_chart_keeps_all_rows_and_columns() {
        for (rows, columns) in [(3, 24), (30, 4), (90, 100)] {
            let chart = ChartSpec {
                categories: (0..columns).map(|c| format!("c{c}")).collect(),
                series: (0..rows)
                    .map(|r| ChartSeries {
                        name: format!("r{r}"),
                        values_milli: (0..columns as i64).map(|c| (c + 1) * 1000).collect(),
                        rgb: [r as u8; 3],
                    })
                    .collect(),
                ..example()
            };
            let mut cells = cells_of(&chart, sheet_size(&chart));
            assert_eq!(read_cells(&cells, &chart), (chart.categories.clone(), chart.series.clone()));
            cells[1][1] = "7".into();
            assert_eq!(read_cells(&cells, &chart).1[0].values_milli[..2], [7000, 2000]);
        }
    }
}
