//! WP 8.1's macro commands for table formats, with the names and enumerations of WP's own macro
//! language.

use crate::codes::{Attribute, BorderEdgeStyle, BorderLineStyle, TableCellStyle, TableVertAlign};
use crate::document::Document;
use crate::macro_engine::{MacroHost, MacroValue};
use crate::native_table::{CellJustify, ColumnFormat, RowFormat, TableFormat, TablePosition};
use crate::table_formula::CellNumberFormat;

type Args<'a> = &'a [(Option<String>, MacroValue)];

fn word_at(args: Args, i: usize) -> String {
    let text = args.get(i).map(|(_, v)| v.as_string()).unwrap_or_default();
    text.trim_end_matches('!').to_ascii_lowercase()
}

/// A measurement; the macro engine gives inches as decimals and WP units as whole numbers.
fn wpu_at(args: Args, i: usize) -> Option<u16> {
    let wpu = match &args.get(i)?.1 {
        MacroValue::Int(n) if *n > 100 => *n,
        v => crate::units::Wpu::from_inches(v.as_f64()).0.into(),
    };
    u16::try_from(wpu).ok()
}

fn is_on(args: Args) -> bool {
    args.first().is_none_or(|(_, v)| v.as_bool())
}

fn rgb_at(args: Args, i: usize) -> Option<[u8; 3]> {
    let part = |k: usize| args.get(k).map(|(_, v)| v.as_i64().clamp(0, 255) as u8);
    Some([part(i)?, part(i + 1)?, part(i + 2)?])
}

/// `None` for a line style that is not known here.
fn line_style(name: &str) -> Option<BorderEdgeStyle> {
    let style = match name {
        "noline" => return Some(BorderEdgeStyle::none()),
        "singleline" | "single" => BorderLineStyle::Single,
        "doubleline" | "double" => BorderLineStyle::Double,
        "dashedline" | "dashed" => BorderLineStyle::Dashed,
        "dottedline" | "dotted" => BorderLineStyle::Dotted,
        "thickline" | "thick" => BorderLineStyle::Thick,
        "extrathickline" => {
            return Some(BorderEdgeStyle {
                thickness_wpu: 160,
                ..BorderEdgeStyle::default()
            })
        }
        "thinthickline" => BorderLineStyle::ThinThick,
        "thickthinline" => BorderLineStyle::ThickThin,
        _ => return None,
    };
    Some(BorderEdgeStyle { style, ..BorderEdgeStyle::default() })
}

fn justification(name: &str) -> Option<CellJustify> {
    Some(match name {
        "left" => CellJustify::Left,
        "full" => CellJustify::Full,
        "center" => CellJustify::Center,
        "right" => CellJustify::Right,
        "fullall" => CellJustify::FullAll,
        "decalign" => CellJustify::Decimal,
        _ => return None,
    })
}

pub(crate) fn number_format(name: &str) -> Option<CellNumberFormat> {
    Some(match name.trim_end_matches('!').to_ascii_lowercase().as_str() {
        "general" => CellNumberFormat::General,
        "integer" => CellNumberFormat::Integer,
        "fixed" | "fixed2" => CellNumberFormat::Fixed(2),
        "percent" => CellNumberFormat::Percent(2),
        "currency" => CellNumberFormat::Currency(2),
        "accounting" => CellNumberFormat::Accounting(2),
        "commas" | "comma" => CellNumberFormat::Commas(2),
        "scientific" => CellNumberFormat::Scientific(2),
        "dateformat" | "date" => CellNumberFormat::Date(0),
        "text" | "textformat" => CellNumberFormat::Text,
        _ => return None,
    })
}

fn with_decimals(format: CellNumberFormat, d: u8) -> CellNumberFormat {
    use CellNumberFormat::*;
    match format {
        General | Fixed(_) => Fixed(d),
        Percent(_) => Percent(d),
        Currency(_) => Currency(d),
        Accounting(_) => Accounting(d),
        Commas(_) => Commas(d),
        Scientific(_) => Scientific(d),
        other => other,
    }
}

fn fill_percent(name: &str) -> Option<u8> {
    name.strip_prefix("fill")?.parse().ok().filter(|p| *p <= 100)
}

fn change_attributes(list: &mut Vec<Attribute>, args: Args, on: bool, parse: fn(&MacroValue) -> Option<Attribute>) {
    for attr in args.iter().filter_map(|(_, v)| parse(v)) {
        list.retain(|a| *a != attr);
        if on {
            list.push(attr);
        }
    }
}

/// Run `command` (in lower case) if it is one of WP's table format commands.
pub(crate) fn run(
    command: &str,
    args: Args,
    doc: &mut Document,
    parse_attribute: fn(&MacroValue) -> Option<Attribute>,
) -> bool {
    let cell = |doc: &mut Document, change: &mut dyn FnMut(&mut TableCellStyle)| {
        if let Some(mut style) = doc.table_cell_style(None, None) {
            change(&mut style);
            doc.set_table_cell_style(None, None, style);
        }
    };
    let row = |doc: &mut Document, change: &mut dyn FnMut(&mut RowFormat)| {
        if let Some(mut format) = doc.table_row_format(None) {
            change(&mut format);
            doc.set_table_row_format(None, &format);
        }
    };
    let column = |doc: &mut Document, change: &mut dyn FnMut(&mut ColumnFormat)| {
        if let Some(mut format) = doc.table_column_format(None) {
            change(&mut format);
            doc.set_table_column_format(None, &format);
        }
    };
    match command {
        "tablecellline" => {
            let Some(edge) = line_style(&word_at(args, 1)) else { return true };
            let side = word_at(args, 0);
            cell(doc, &mut |s| {
                for (name, slot) in [
                    ("top", &mut s.border_top),
                    ("bottom", &mut s.border_bottom),
                    ("left", &mut s.border_left),
                    ("right", &mut s.border_right),
                ] {
                    if side == name || matches!(side.as_str(), "outside" | "all") {
                        *slot = Some(edge);
                    }
                }
            });
        }
        "tablecelllinecolor" => {
            if let Some(rgb) = rgb_at(args, 1) {
                doc.set_table_cell_line_color(rgb);
            }
        }
        "tablecellfillstyle" => {
            let name = word_at(args, 0);
            if let Some(shade) = fill_percent(&name) {
                cell(doc, &mut |s| (s.fill_rgb, s.shading_pct) = (Some([0; 3]), shade));
            } else if matches!(name.as_str(), "fillnone" | "nofill") {
                cell(doc, &mut |s| s.fill_rgb = None);
            }
        }
        "tablecellfillcolors" => {
            let shade = args.get(4).map_or(100, |(_, v)| v.as_i64().clamp(1, 100) as u8);
            if let Some(rgb) = rgb_at(args, 1) {
                cell(doc, &mut |s| (s.fill_rgb, s.shading_pct) = (Some(rgb), shade));
            }
        }
        "tablecelljustification" => {
            if let Some(j) = justification(&word_at(args, 0)) {
                cell(doc, &mut |s| s.justify = Some(j));
            }
        }
        "tablecellusecolumnjust" => cell(doc, &mut |s| {
            s.justify = if is_on(args) { None } else { s.justify.or(Some(CellJustify::Left)) };
        }),
        "tablecellverticalalignment" => {
            let align = match word_at(args, 0).as_str() {
                "top" => TableVertAlign::Top,
                "center" => TableVertAlign::Center,
                "bottom" => TableVertAlign::Bottom,
                _ => return true,
            };
            cell(doc, &mut |s| s.vert_align = align);
        }
        "tablecellattributeon" | "tablecellattributeoff" => {
            let on = command.ends_with("on");
            let of_column = doc.table_column_format(None).map(|f| f.attributes).unwrap_or_default();
            cell(doc, &mut |s| {
                // Attributes of a cell replace those of its column.
                if s.attributes.is_empty() {
                    s.attributes = of_column.clone();
                }
                change_attributes(&mut s.attributes, args, on, parse_attribute);
            });
        }
        "tablecellignorecalculation" => cell(doc, &mut |s| s.ignore_calc = is_on(args)),
        "tablecelllock" => cell(doc, &mut |s| s.locked = is_on(args)),
        "tablecellnumberformat" => {
            if let Some(f) = number_format(&word_at(args, 0)) {
                cell(doc, &mut |s| s.num_format = f);
            }
        }
        "tablecellnumberdecimaldigits" => {
            let digits = args.first().map_or(2, |(_, v)| v.as_i64().clamp(0, 15) as u8);
            cell(doc, &mut |s| s.num_format = with_decimals(s.num_format, digits));
        }
        "tableformula" => {
            let formula = args.first().map(|(_, v)| v.as_string()).unwrap_or_default();
            let format = doc.table_cell_style(None, None).map(|s| s.num_format).unwrap_or_default();
            doc.set_table_cell_formula(None, None, &formula, format);
        }
        "tableheader" => {
            doc.set_table_row_header(is_on(args));
        }
        "tablerowheight" => {
            let height = wpu_at(args, 1).filter(|_| word_at(args, 0) == "fixed");
            row(doc, &mut |f| f.fixed_height_wpu = height);
        }
        "tablerownumberoflines" => {
            let single = word_at(args, 0) == "single";
            row(doc, &mut |f| f.single_line = single);
        }
        "tablerowmargintop" => row(doc, &mut |f| f.margin_top_wpu = wpu_at(args, 0)),
        "tablerowmarginbottom" => row(doc, &mut |f| f.margin_bottom_wpu = wpu_at(args, 0)),
        "tablecolumnwidth" => {
            if let Some(w) = wpu_at(args, 0) {
                column(doc, &mut |f| f.width_wpu = w);
            }
        }
        "tablecolumnfixedwidth" => column(doc, &mut |f| f.fixed_width = is_on(args)),
        "tablecolumnjustification" => {
            if let Some(j) = justification(&word_at(args, 0)) {
                column(doc, &mut |f| f.justify = j);
            }
        }
        "tablecolumnmarginleft" => {
            if let Some(w) = wpu_at(args, 0) {
                column(doc, &mut |f| f.margin_left_wpu = w);
            }
        }
        "tablecolumnmarginright" => {
            if let Some(w) = wpu_at(args, 0) {
                column(doc, &mut |f| f.margin_right_wpu = w);
            }
        }
        "tablecolumnattributeon" | "tablecolumnattributeoff" => {
            let on = command.ends_with("on");
            column(doc, &mut |f| change_attributes(&mut f.attributes, args, on, parse_attribute));
        }
        "tablecolumndecimalaligndigits" => {
            let digits = args.first().map_or(2, |(_, v)| v.as_i64().clamp(0, 15) as u8);
            column(doc, &mut |f| (f.decimal_digits, f.decimal_distance_wpu) = (digits, None));
        }
        "tablecolumndecimalaligndist" => column(doc, &mut |f| f.decimal_distance_wpu = wpu_at(args, 0)),
        "tablecolumnnumberformat" => {
            if let Some(n) = number_format(&word_at(args, 0)) {
                column(doc, &mut |f| f.num_format = n);
            }
        }
        "tablecolumnnumberdecimaldigits" => {
            let digits = args.first().map_or(2, |(_, v)| v.as_i64().clamp(0, 15) as u8);
            column(doc, &mut |f| f.num_format = with_decimals(f.num_format, digits));
        }
        "tabledefaultline" => {
            let default_line = line_style(&word_at(args, 0));
            doc.set_table_format(&TableFormat { default_line, ..TableFormat::default() });
        }
        "tablefill" => {
            let shade = fill_percent(&word_at(args, 0)).map(i32::from);
            let fill_rgb = shade.map(|p| [((255 * (100 - p) + 50) / 100) as u8; 3]);
            doc.set_table_format(&TableFormat { fill_rgb, ..TableFormat::default() });
        }
        "tableposition" => {
            let position = Some(match word_at(args, 0).as_str() {
                "alignleft" => TablePosition::Left,
                "alignright" => TablePosition::Right,
                "aligncenter" => TablePosition::Center,
                "alignfull" => TablePosition::Full,
                _ => match wpu_at(args, 1) {
                    Some(at) => TablePosition::Absolute(at),
                    None => return true,
                },
            });
            doc.set_table_format(&TableFormat { position, ..TableFormat::default() });
        }
        "tablenamechange" => {
            // The new name is the last argument.
            let name = args.last().map(|(_, v)| v.as_string());
            doc.set_table_format(&TableFormat { name, ..TableFormat::default() });
        }
        "floatingcellformula" => {
            let formula = args.first().map(|(_, v)| v.as_string()).unwrap_or_default();
            doc.edit_floating_cell_at_cursor(|def| def.formula = formula);
        }
        "floatingcellnumberformat" => {
            if let Some(f) = number_format(&word_at(args, 0)) {
                doc.edit_floating_cell_at_cursor(|def| def.num_format = f);
            }
        }
        _ => return false,
    }
    true
}

/// WP's commands that change the grid of a table: `TableInsertRow (count; Before!)` and the like,
/// and joining the cells between the selection's ends.
pub(crate) fn run_grid(name: &str, args: Args, host: &mut dyn MacroHost) -> bool {
    /// More rows or columns than one macro command can sensibly ask for.
    const MAX_COUNT: i64 = 255;
    let count = args.first().map_or(1, |(_, v)| v.as_i64()).clamp(1, MAX_COUNT);
    let before = match word_at(args, 1).as_str() {
        "before" => Some(true),
        "after" => Some(false),
        _ => None,
    };
    match (name, before) {
        ("tableinsertrow", Some(before)) => {
            let _ = (0..count).all(|_| host.document_mut().insert_table_row(before));
        }
        ("tableinsertcolumn", Some(before)) => {
            let _ = (0..count).all(|_| host.document_mut().insert_table_col(before));
        }
        ("tabledeleterow", _) => {
            let _ = (0..count).all(|_| host.document_mut().delete_table_row());
        }
        ("tabledeletecolumn", _) => {
            let _ = (0..count).all(|_| host.document_mut().delete_table_col());
        }
        ("tablesplitcolumn", _) => {
            host.document_mut().split_table_cell(count.max(2) as usize, 1);
        }
        ("tablesplitrow", _) => {
            host.document_mut().split_table_cell(1, count.max(2) as usize);
        }
        ("selecttablerow" | "selecttablecolumn", _) => {
            let row = name == "selecttablerow";
            let line = host.document().table_line(row).unwrap_or_default();
            if let (Some(&start), Some(&end)) = (line.first(), line.last()) {
                host.set_selection_anchor(Some(start));
                host.document_mut().set_cursor(end);
            }
        }
        ("postablecelldown" | "postablecellup", _) => {
            let doc = host.document();
            let cursor = doc.cursor();
            let line = doc.table_line(false).unwrap_or_default();
            let next = match name {
                "postablecelldown" => line.into_iter().find(|&at| at > cursor),
                _ => line.into_iter().filter(|&at| at <= cursor).nth_back(1),
            };
            if let Some(at) = next {
                host.document_mut().set_cursor(at);
            }
        }
        ("tablecellsjoin", _) => {
            let doc = host.document();
            let from = host.selection_anchor().and_then(|a| doc.table_cell_at(a));
            let (Some(from), Some(to)) = (from, doc.table_cell_at(doc.cursor())) else { return true };
            if from.0 == to.0 {
                host.set_selection_anchor(None);
                host.document_mut().merge_table_cells(from.1, from.2, to.1, to.2);
            }
        }
        _ => return false,
    }
    true
}
