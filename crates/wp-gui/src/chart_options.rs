//! What WP's chart editor has in its Options menu: Layout, Series, Axis, Grid, Titles, Legend and Labels, here in
//! one dialog with WP's names.

use crate::border_forms::swatch;
use crate::format_forms::Form;
use fltk::prelude::*;
use std::rc::Rc;
use wp_core::chart::{milli_text, parse_milli_int};
use wp_core::{ChartSpec, ChartType, SeriesPlaces};

/// The places of a legend as WP names them, from the left to the right of the picture.
const PLACES: [(&str, [u8; 2]); 9] = [
    ("Top Left", [0, 0]),
    ("Middle Left", [0, 1]),
    ("Bottom Left", [0, 2]),
    ("Top Center", [1, 0]),
    ("Middle Center", [1, 1]),
    ("Bottom Center", [1, 2]),
    ("Top Right", [2, 0]),
    ("Middle Right", [2, 1]),
    ("Bottom Right", [2, 2]),
];
const STYLES: [SeriesPlaces; 4] = [SeriesPlaces::Cluster, SeriesPlaces::Overlap, SeriesPlaces::Stacked, SeriesPlaces::Percent];
/// Series whose color can be set here.
const COLORS: usize = 10;

/// WP's settings of a chart. `None` is Cancel.
pub fn chart_options(chart: &ChartSpec) -> Option<ChartSpec> {
    let look = &chart.look;
    let form = Form::new("Chart Options", 560, 440);
    form.frame(6, 18, 180, 158, "Layout");
    let deep = form.check(14, 24, "3-D", look.three_d);
    let lying = form.check(14, 48, "Horizontal", look.horizontal);
    let rows = [(14, 74, "Cluster"), (14, 98, "Overlap"), (14, 122, "Stacked"), (14, 146, "Stacked 100%")];
    let places = form.radios(&rows, STYLES.iter().position(|s| *s == chart.series_places()).unwrap_or(0));

    form.frame(196, 18, 356, 158, "Legend");
    let legend = form.check(204, 24, "Display Legend", look.legend.show);
    let inside = form.radios(&[(204, 50, "Inside Chart"), (204, 74, "Outside Chart")], usize::from(!look.legend.inside));
    let upright = form.radios(&[(380, 50, "Horizontal"), (380, 74, "Vertical")], look.legend.vertical.into());
    let names: Vec<&str> = PLACES.iter().map(|p| p.0).collect();
    let at = PLACES.iter().position(|p| p.1 == look.legend.place).unwrap_or(1);
    let position = form.choice(276, 106, 140, "Position:", &names, at);
    let name = form.text(276, 138, 200, "Name:", &look.legend.title);

    form.frame(6, 194, 250, 100, "Labels");
    let x_labels = form.check(14, 200, "X Axis", look.x_labels);
    let y_labels = form.check(14, 224, "Y Axis", look.y_labels);
    let data = form.check(14, 248, "Data Labels", look.data_labels);
    form.frame(266, 194, 286, 100, "Axis");
    let end = |y: i32, label: &str, value: Option<i64>| {
        form.text(400, y, 90, label, &value.map(milli_text).unwrap_or_default())
    };
    let low = end(200, "Minimum Value:", look.lowest_milli);
    let high = end(226, "Maximum Value:", look.highest_milli);
    let step = end(252, "Major Grid Value:", look.step_milli);
    form.note(272, 274, 276, 18, "An empty field is automatic.");

    form.frame(6, 312, 250, 70, "Grid");
    let y_grid = form.check(14, 318, "Lines at the Values", look.y_grid);
    let x_grid = form.check(14, 344, "Lines between the Columns", look.x_grid);
    form.frame(266, 312, 286, 70, "Titles");
    let subtitle = form.text(340, 334, 204, "Subtitle:", &look.subtitle);

    let pie = chart.chart_type == ChartType::Pie;
    form.frame(6, 400, 546, 50, "Series Colors");
    let shown = chart.series.iter().take(if pie { 0 } else { COLORS });
    let colors: Vec<_> = shown
        .enumerate()
        .map(|(i, series)| {
            let mut button = form.color_button(16 + 52 * i as i32, 416, "");
            button.set_tooltip(&format!("Color of {}", series.name));
            swatch(button, [series.rgb[0], series.rgb[1], series.rgb[2], 100], Rc::default())
        })
        .collect();
    if !form.run(460) {
        return None;
    }
    let mut new = chart.clone();
    let style = STYLES[places.chosen().min(3)];
    // Bars on each other are a kind of their own in wordexact's list of kinds.
    new.chart_type = match (chart.chart_type, style) {
        (ChartType::Bar | ChartType::StackedBar, SeriesPlaces::Stacked | SeriesPlaces::Percent) => ChartType::StackedBar,
        (ChartType::Bar | ChartType::StackedBar, _) => ChartType::Bar,
        (kind, _) => kind,
    };
    let l = &mut new.look;
    (l.three_d, l.horizontal) = (deep.value(), lying.value());
    (l.legend.show, l.legend.inside, l.legend.vertical) = (legend.value(), inside.chosen() == 0, upright.chosen() == 1);
    l.legend.place = PLACES[usize::try_from(position.value()).unwrap_or(1).min(8)].1;
    l.legend.title = name.value();
    (l.x_labels, l.y_labels, l.data_labels) = (x_labels.value(), y_labels.value(), data.value());
    (l.y_grid, l.x_grid) = (y_grid.value(), x_grid.value());
    let number = |f: &fltk::input::Input| Some(f.value()).filter(|t| !t.trim().is_empty()).map(|t| parse_milli_int(&t));
    (l.lowest_milli, l.highest_milli) = (number(&low), number(&high));
    l.step_milli = number(&step).filter(|s| *s > 0);
    l.subtitle = subtitle.value();
    l.places = None;
    if new.series_places() != style {
        new.look.places = Some(style);
    }
    for (series, color) in new.series.iter_mut().zip(colors.iter()) {
        let [r, g, b, _] = color.get();
        series.rgb = [r, g, b];
    }
    Some(new)
}
