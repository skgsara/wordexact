//! More of WP 8.1's macro commands: cells of tables, text shade, column definitions, hypertext,
//! styles, and the commands about WP's own window, which change no document. Each was played in
//! the live program (docs/re/40-tools-menu.md).

use crate::codes::{ColumnDef, ColumnType, ColumnWidthSpec, HyperlinkDef, RawVariableFunction, Token};
use crate::document::Document;
use crate::StyleKind;
use crate::macro_engine::{MacroHost, MacroValue};
use crate::macro_format::Args;

/// What came of a command.
pub(crate) enum Done {
    Yes,
    /// The place or thing it names does not exist.
    NotFound,
    /// It is not one of these commands.
    No,
}

/// Commands about tool bars, pictures on the screen and locks that hold only in WP's window.
const SCREEN: &[&str] = &[
    "buttonbarselect", "closegraphicscontrolbar", "tabledisablecelllocks", "boxupdatedisplay", "hypertext", "toolbarselect",
];

fn place(args: &Args, name: &str, at: usize) -> String {
    args.text(name, at).unwrap_or_default().trim_end_matches('!').to_ascii_lowercase()
}

/// `ColumnsDefinition (Newspaper!; 1.0; {width; Fixed!; gap; Fixed!; width; Fixed!})`. `list`: the
/// values between the braces.
pub(crate) fn define_columns(args: &[(Option<String>, MacroValue)], list: &[MacroValue], host: &mut dyn MacroHost) {
    let args = Args(args);
    let col_type = match args.choice("columnstype", 0, &["newspaper", "newspaperbalanced", "parallel", "parallelblockprotect"]) {
        Some(1) => ColumnType::BalancedNewspaper,
        Some(2) => ColumnType::Parallel,
        Some(3) => ColumnType::ParallelBlockProtect,
        _ => ColumnType::Newspaper,
    };
    let spacing = args.get("verticalspacing", 1).map_or(1.0, MacroValue::as_f64).clamp(0.0, 100.0);
    let specs: Vec<ColumnWidthSpec> = list
        .chunks(2)
        .filter_map(|pair| {
            let fixed = pair.get(1).is_none_or(|d| !matches!(d.as_string().to_ascii_lowercase().get(..4), Some("prop" | "notf")) && *d != MacroValue::Int(0));
            let size = &pair[0];
            Some(match (fixed, size) {
                // A measurement comes as WP units; a small number without a unit means inches.
                (true, MacroValue::Int(n)) if *n > 11 => ColumnWidthSpec::FixedWpu((*n).min(60_000) as i32),
                (true, v) => ColumnWidthSpec::FixedWpu((v.as_f64().clamp(0.0, 50.0) * 1200.0).round() as i32),
                // WP shares what is left in equal parts; 1 is written just below itself.
                (false, MacroValue::Float(part)) => ColumnWidthSpec::Proportional((part.clamp(0.01, 1.0) * 65_535.0) as u16),
                (false, _) => ColumnWidthSpec::Proportional(u16::MAX),
            })
        })
        .collect();
    // WP has room for 24 columns.
    if specs.len() < 3 || specs.len() > 47 || specs.len().is_multiple_of(2) {
        return;
    }
    let def = ColumnDef { col_type, row_spacing_fp16: (spacing * 65536.0) as u32, num_cols: specs.len().div_ceil(2) as u8, specs };
    host.document_mut().insert_paragraph_code(RawVariableFunction::column_define(&def));
}

/// `StyleCreate (Name; Type; Method; Library)`. `current`: the font and size of the text that the
/// style takes over, with its color and attributes.
pub(crate) fn create_style(args: &[(Option<String>, MacroValue)], doc: &mut Document, current: Option<(&str, u32)>) {
    let args = Args(args);
    let kind = match &place(&args, "type", 1)[..] {
        "characterstyle" | "characterpairedstyle" => StyleKind::Character,
        "documentstyle" | "openstyle" => StyleKind::Open,
        _ => StyleKind::Paragraph,
    };
    let name = args.text("name", 0).unwrap_or_default();
    if name.trim().is_empty() || doc.styles().iter().any(|s| s.name.eq_ignore_ascii_case(name.trim())) {
        return;
    }
    let mut on = Vec::new();
    if let Some((font, size)) = current {
        let color = doc.tokens().iter_range(0..doc.cursor()).rev().find_map(|t| match t {
            Token::RawVariable(v) => v.text_color_rgb(),
            _ => None,
        });
        let [r, g, b] = color.unwrap_or_default();
        if !font.is_empty() {
            let pid = doc.wpd_prefix_for_edit().add_desired_font_packet(font);
            doc.note_prefix_mutated();
            on.push(Token::RawVariable(RawVariableFunction::font_face(pid, size)));
        }
        on.push(Token::RawVariable(RawVariableFunction::font_size(size)));
        on.push(Token::RawVariable(RawVariableFunction::text_color(r, g, b)));
        on.extend(doc.active_attributes().into_iter().map(Token::AttrOn));
    }
    doc.create_style(name.trim(), kind, &on, &[]);
}

pub(crate) fn run(name: &str, args: &[(Option<String>, MacroValue)], host: &mut dyn MacroHost) -> Done {
    let args = Args(args);
    match name {
        _ if SCREEN.contains(&name) => {}
        "postablecell" => {
            let cell = args.text("cell", 0).unwrap_or_default();
            let Some(at) = host.document().find_table_cell(&cell) else { return Done::NotFound };
            host.set_selection_anchor(None);
            host.document_mut().set_cursor(at);
        }
        "poscellnext" | "poscellprevious" => {
            host.set_selection_anchor(None);
            let doc = host.document_mut();
            if name == "poscellnext" { doc.table_move_next_cell(false) } else { doc.table_move_prev_cell() };
        }
        "selectcell" => {
            let Some(cell) = host.document().cell_body_at_cursor() else { return Done::NotFound };
            host.set_selection_anchor(Some(cell.start));
            host.document_mut().set_cursor(cell.end);
        }
        "tablecalculate" => drop(host.document_mut().recalculate_tables()),
        "lineheight" => {
            let auto = place(&args, "height", 0) == "auto";
            let height = if auto { 0 } else { args.wpu("height", 0).unwrap_or(0).clamp(0, 0xFFFF) as u16 };
            host.document_mut().set_line_height(height);
        }
        "textshade" => {
            let percent = args.int("shadingvalue", 0).unwrap_or(100).clamp(0, 100) as u8;
            host.document_mut().insert_token(Token::RawVariable(RawVariableFunction::text_shading(percent)));
        }
        "hypertextcreate" => {
            let text = |name: &str, at: usize| args.text(name, at).unwrap_or_default();
            let macro_name = text("macro", 1);
            // A link never starts a macro here; the name stays in the link as its target.
            let def = HyperlinkDef { target: macro_name, bookmark: text("bookmark", 2) };
            let cursor = host.document().cursor();
            match host.selection_anchor().filter(|a| *a != cursor) {
                Some(a) => {
                    host.set_selection_anchor(None);
                    host.document_mut().apply_hyperlink_to_range(&def, a.min(cursor), a.max(cursor));
                }
                None => return Done::NotFound,
            }
        }
        "stylecreate" => create_style(args.0, host.document_mut(), None),
        "outlineend" => {
            let doc = host.document_mut();
            let Some(pid) = doc.outline_pid_at_cursor() else { return Done::Yes };
            doc.insert_token(Token::HardReturn);
            doc.begin_outline(pid, true);
        }
        "outlineparagraphnumber" => {
            let level = args.int("level", 0).unwrap_or(1).clamp(1, 8) as u8;
            host.document_mut().insert_paragraph_number(level);
        }
        _ => return Done::No,
    }
    Done::Yes
}
