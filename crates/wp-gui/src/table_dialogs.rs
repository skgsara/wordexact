//! Table Format dialog: the cell, column, row and table formats of WP 8.1.

use fltk::app;
use fltk::button::{Button, CheckButton, ReturnButton};
use fltk::group::{Group, Tabs};
use fltk::input::{FloatInput, Input, IntInput};
use fltk::menu::Choice;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::{
    Attribute, BorderEdgeStyle, BorderLineStyle, CellJustify, CellNumberFormat, ColumnFormat,
    RowFormat, TableCellStyle, TableFormat, TablePosition, TableVertAlign, Wpu,
};

/// Formats of the row, column and cell the cursor is in, and changes to its table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableFormats {
    pub cell: TableCellStyle,
    pub column: ColumnFormat,
    pub row: RowFormat,
    pub table: TableFormat,
}

const JUSTIFY: [CellJustify; 6] = [
    CellJustify::Left,
    CellJustify::Full,
    CellJustify::Center,
    CellJustify::Right,
    CellJustify::FullAll,
    CellJustify::Decimal,
];
const JUSTIFY_NAMES: &str = "Left|Full|Center|Right|All|Decimal Align";
const LINES: [BorderLineStyle; 8] = [
    BorderLineStyle::None,
    BorderLineStyle::Single,
    BorderLineStyle::Double,
    BorderLineStyle::Dashed,
    BorderLineStyle::Dotted,
    BorderLineStyle::Thick,
    BorderLineStyle::ThinThick,
    BorderLineStyle::ThickThin,
];
const LINE_NAMES: &str = "None|Single|Double|Dashed|Dotted|Thick|Thin Thick|Thick Thin";
const NUMBER_NAMES: &str =
    "General|Fixed|Currency|Commas|Percent|Integer|Accounting|Scientific|Date|Text";

fn inches(wpu: u16) -> String {
    format!("{:.3}", f64::from(wpu) / 1200.0)
}

fn read_inches(input: &FloatInput) -> Option<u16> {
    let v: f64 = input.value().trim().parse().ok()?;
    u16::try_from(Wpu::from_inches(v).0).ok()
}

fn choice(x: i32, y: i32, w: i32, label: &str, names: &str, value: usize) -> Choice {
    let mut c = Choice::new(x, y, w, 24, None).with_label(label);
    c.add_choice(names);
    c.set_value(value as i32);
    c
}

fn index<T: PartialEq>(list: &[T], item: &T) -> usize {
    list.iter().position(|x| x == item).unwrap_or(0)
}

/// Choice of a line where the first entry keeps the present setting.
fn line_choice(x: i32, y: i32, label: &str, first: &str, edge: Option<BorderEdgeStyle>) -> Choice {
    let value = edge.map_or(0, |e| index(&LINES, &e.style) + 1);
    choice(x, y, 118, label, &format!("{first}|{LINE_NAMES}"), value)
}

fn read_line(c: &Choice, old: Option<BorderEdgeStyle>) -> Option<BorderEdgeStyle> {
    let style = *LINES.get(usize::try_from(c.value()).ok()?.checked_sub(1)?)?;
    match old {
        Some(e) if e.style == style => old,
        _ if style == BorderLineStyle::None => Some(BorderEdgeStyle::none()),
        _ => Some(BorderEdgeStyle { style, ..BorderEdgeStyle::default() }),
    }
}

fn attribute_checks(y: i32, set: &[Attribute]) -> [(CheckButton, Attribute); 3] {
    [("Bold", Attribute::Bold), ("Italic", Attribute::Italic), ("Underline", Attribute::Underline)]
        .map({
            let mut x = 28;
            move |(name, attr)| {
                let b = CheckButton::new(x, y, 90, 22, None).with_label(name);
                b.set_checked(set.contains(&attr));
                x += 96;
                (b, attr)
            }
        })
}

fn read_attributes(checks: &[(CheckButton, Attribute); 3], list: &mut Vec<Attribute>) {
    for (button, attr) in checks {
        if button.is_checked() != list.contains(attr) {
            list.retain(|a| a != attr);
            if button.is_checked() {
                list.push(*attr);
            }
        }
    }
}

fn number_inputs(y: i32, format: CellNumberFormat) -> (Choice, IntInput) {
    let [kind, digits] = format.to_bytes();
    let c = choice(130, y, 130, "Number type:", NUMBER_NAMES, usize::from(kind));
    let mut d = IntInput::new(330, y, 50, 24, "Digits:");
    d.set_value(&digits.to_string());
    (c, d)
}

fn read_number(inputs: &(Choice, IntInput), old: CellNumberFormat) -> CellNumberFormat {
    let kind = inputs.0.value().max(0) as u8;
    let digits = inputs.1.value().trim().parse().unwrap_or(2);
    if old.to_bytes() == [kind, digits] {
        return old;
    }
    CellNumberFormat::from_bytes(kind, digits)
}

fn hex(rgb: Option<[u8; 3]>) -> String {
    rgb.map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}")).unwrap_or_default()
}

/// Show the dialog; `None` when it was cancelled.
pub fn show_table_format_dialog(current: &TableFormats) -> Option<TableFormats> {
    let mut win = Window::default().with_size(420, 380).with_label("Table Format");
    win.make_modal(true);
    let tabs = Tabs::new(12, 12, 396, 320, "");
    let page = |name: &str| Group::new(12, 36, 396, 296, None).with_label(name);

    let cell = &current.cell;
    let g = page("Cell");
    let cell_just = choice(
        130,
        50,
        130,
        "Justification:",
        &format!("Column's|{JUSTIFY_NAMES}"),
        cell.justify.map_or(0, |j| index(&JUSTIFY, &j) + 1),
    );
    let valign = choice(
        130,
        80,
        130,
        "Vertical align:",
        "Top|Center|Bottom",
        match cell.vert_align {
            TableVertAlign::Top => 0,
            TableVertAlign::Center => 1,
            TableVertAlign::Bottom => 2,
        },
    );
    let cell_attrs = attribute_checks(112, &cell.attributes);
    let cell_number = number_inputs(142, cell.num_format);
    let line = |x, y, label, edge| line_choice(x, y, label, "Default", edge);
    let top = line(80, 176, "Top:", cell.border_top);
    let bottom = line(274, 176, "Bottom:", cell.border_bottom);
    let left = line(80, 206, "Left:", cell.border_left);
    let right = line(274, 206, "Right:", cell.border_right);
    let mut cell_fill = Input::new(130, 238, 90, 24, "Fill (#RRGGBB):");
    cell_fill.set_value(&hex(cell.fill_rgb));
    let locked = CheckButton::new(28, 270, 130, 22, "Lock cell");
    locked.set_checked(cell.locked);
    let ignored = CheckButton::new(164, 270, 220, 22, "Ignore cell when calculating");
    ignored.set_checked(cell.ignore_calc);
    g.end();

    let column = &current.column;
    let g = page("Column");
    let length = |y: i32, label: &str, v: String| {
        let mut i = FloatInput::new(150, y, 90, 24, None).with_label(label);
        i.set_value(&v);
        i
    };
    let width = length(50, "Width (inches):", inches(column.width_wpu));
    let fixed_width = CheckButton::new(250, 50, 140, 24, "Fixed width");
    fixed_width.set_checked(column.fixed_width);
    let margin_l = length(80, "Left margin:", inches(column.margin_left_wpu));
    let margin_r = length(110, "Right margin:", inches(column.margin_right_wpu));
    let col_just = choice(150, 144, 130, "Justification:", JUSTIFY_NAMES, index(&JUSTIFY, &column.justify));
    let mut digits = IntInput::new(150, 174, 50, 24, "Digits after point:");
    digits.set_value(&column.decimal_digits.to_string());
    let col_attrs = attribute_checks(206, &column.attributes);
    let col_number = number_inputs(238, column.num_format);
    g.end();

    let row = &current.row;
    let g = page("Row");
    let fixed = CheckButton::new(28, 50, 170, 24, "Fixed height (inches):");
    fixed.set_checked(row.fixed_height_wpu.is_some());
    let mut height = FloatInput::new(210, 50, 90, 24, None);
    height.set_value(&inches(row.fixed_height_wpu.unwrap_or(372)));
    let single = CheckButton::new(28, 80, 200, 24, "Single line");
    single.set_checked(row.single_line);
    let margin_t = length(114, "Top margin:", inches(row.margin_top_wpu.unwrap_or(100)));
    let margin_b = length(144, "Bottom margin:", inches(row.margin_bottom_wpu.unwrap_or(48)));
    let header = CheckButton::new(28, 178, 300, 24, "Header row (repeats on every page)");
    header.set_checked(row.is_header);
    let divide = CheckButton::new(28, 206, 300, 24, "Divide row across pages");
    divide.set_checked(row.divide_across_pages);
    g.end();

    let g = page("Table");
    let name = Input::new(150, 50, 180, 24, "New name:");
    let position = choice(150, 84, 130, "Position:", "(unchanged)|Left|Right|Center|Full|From left edge", 0);
    let mut from_left = FloatInput::new(150, 114, 90, 24, "Distance:");
    from_left.set_value("1.000");
    let default_line = line_choice(150, 148, "Default line:", "(unchanged)", None);
    let border = line_choice(150, 178, "Table border:", "(unchanged)", None);
    let table_fill = Input::new(150, 212, 90, 24, "Fill (#RRGGBB):");
    g.end();
    tabs.end();

    let mut ok = ReturnButton::new(236, 342, 80, 28, "OK");
    let mut cancel = Button::new(326, 342, 80, 28, "Cancel");
    let result: Rc<RefCell<Option<TableFormats>>> = Rc::new(RefCell::new(None));
    {
        let (res, mut w, old) = (result.clone(), win.clone(), current.clone());
        ok.set_callback(move |_| {
            let mut new = old.clone();
            let at = |c: &Choice| usize::try_from(c.value()).unwrap_or(0);
            let c = &mut new.cell;
            c.justify = at(&cell_just).checked_sub(1).map(|i| JUSTIFY[i.min(5)]);
            c.vert_align = match at(&valign) {
                1 => TableVertAlign::Center,
                2 => TableVertAlign::Bottom,
                _ => TableVertAlign::Top,
            };
            read_attributes(&cell_attrs, &mut c.attributes);
            c.num_format = read_number(&cell_number, old.cell.num_format);
            c.border_top = read_line(&top, old.cell.border_top);
            c.border_bottom = read_line(&bottom, old.cell.border_bottom);
            c.border_left = read_line(&left, old.cell.border_left);
            c.border_right = read_line(&right, old.cell.border_right);
            c.fill_rgb = crate::dialogs::parse_rgb_hex(&cell_fill.value());
            c.locked = locked.is_checked();
            c.ignore_calc = ignored.is_checked();

            let c = &mut new.column;
            // Values that were not edited keep their exact size.
            let read = |i: &FloatInput, old: u16| match read_inches(i) {
                Some(v) if i.value() != inches(old) => v,
                _ => old,
            };
            c.width_wpu = read(&width, c.width_wpu);
            c.fixed_width = fixed_width.is_checked();
            c.margin_left_wpu = read(&margin_l, c.margin_left_wpu);
            c.margin_right_wpu = read(&margin_r, c.margin_right_wpu);
            c.justify = JUSTIFY[at(&col_just).min(5)];
            c.decimal_digits = digits.value().trim().parse().unwrap_or(c.decimal_digits);
            read_attributes(&col_attrs, &mut c.attributes);
            c.num_format = read_number(&col_number, old.column.num_format);

            let r = &mut new.row;
            r.fixed_height_wpu =
                fixed.is_checked().then(|| read(&height, old.row.fixed_height_wpu.unwrap_or(372)));
            r.single_line = single.is_checked();
            let margin = |i: &FloatInput, old: Option<u16>, default: u16| {
                let v = read(i, old.unwrap_or(default));
                if old.is_none() && v == default { None } else { Some(v) }
            };
            r.margin_top_wpu = margin(&margin_t, r.margin_top_wpu, 100);
            r.margin_bottom_wpu = margin(&margin_b, r.margin_bottom_wpu, 48);
            r.is_header = header.is_checked();
            r.divide_across_pages = divide.is_checked();

            let name = name.value().trim().to_string();
            new.table = TableFormat {
                name: (!name.is_empty()).then_some(name),
                position: match at(&position) {
                    1 => Some(TablePosition::Left),
                    2 => Some(TablePosition::Right),
                    3 => Some(TablePosition::Center),
                    4 => Some(TablePosition::Full),
                    5 => read_inches(&from_left).map(TablePosition::Absolute),
                    _ => None,
                },
                default_line: read_line(&default_line, None),
                border: read_line(&border, None),
                fill_rgb: crate::dialogs::parse_rgb_hex(&table_fill.value()),
            };
            *res.borrow_mut() = Some(new);
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }
    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}
