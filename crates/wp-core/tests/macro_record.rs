//! What the recorder writes for boxes, tables, notes and headers must make the same change when it is played.
//! `RECORDED_MACROS=DIR` writes each macro and the document it was recorded on, for a run in live WP 8.1.

use wp_core::macro_engine::{execute_macro, HeadlessMacroHost};
use wp_core::macro_record::commands_between;
use wp_core::native_graphics::CONTENT_TEXT;
use wp_core::graphics_styles::BoxLooks;
use wp_core::{CellNumberFormat, Document, GraphicsBoxDef, GraphicsBoxKind, HeaderFooterKind, HeaderFooterOccurrence, Token};

fn chars(text: &str) -> Vec<Token> {
    text.chars().map(Token::Char).collect()
}

fn box_places(doc: &Document) -> Vec<usize> {
    (0..doc.tokens().len()).filter(|&i| doc.box_at(i).is_some()).collect()
}

/// Codes without their bytes, and what the boxes and tables are.
fn shape(doc: &Document) -> String {
    let codes: Vec<String> = doc.tokens().iter().map(|t| match t {
        Token::RawVariable(v) => format!("<{:02X}{:02X}>", v.group, v.subgroup),
        t => t.to_plain_text().map_or("<>".into(), |c| c.to_string()),
    }).collect();
    let boxes: Vec<String> = box_places(doc).into_iter().map(|at| {
        let b = doc.box_at(at).unwrap();
        format!("{:?} {:?} {:?} {:?} {} {:?} {:?}", b.general & 7, (b.h_flags, b.h_offset), b.width, b.wrap, b.content, doc.box_looks(at).map(|l| l.border), doc.caption_text(at))
    }).collect();
    let cells: Vec<String> = (0..doc.tokens().len()).filter_map(|i| {
        let mut d = doc.clone();
        d.set_cursor(i);
        d.table_cell_style(None, None).map(|s| format!("{:?}{:?}{:?}{:?}{}", s.attributes, s.num_format, s.formula, s.fill_rgb, s.locked))
    }).collect();
    format!("{}\n{}\n{}", codes.concat(), boxes.join("\n"), cells.join("\n"))
}

fn check(name: &str, before: &Document, edit: impl FnOnce(&mut Document), picture: Option<&str>) -> Vec<String> {
    let mut after = before.clone();
    edit(&mut after);
    let commands = commands_between(before, &after, picture);
    let source = commands.join("\n") + "\n";
    let mut played = before.clone();
    let mut host = HeadlessMacroHost::new(&mut played);
    let run = execute_macro(&source, &mut host, 10_000).unwrap_or_else(|e| panic!("{name}: {e}\n{source}"));
    assert!(run.unknown_commands.is_empty(), "{name}: {:?}", run.unknown_commands);
    drop(host);
    assert_eq!(shape(&played), shape(&after), "{name}:\n{source}");
    if let Some(dir) = std::env::var_os("RECORDED_MACROS") {
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(format!("{name}.src")), &source).unwrap();
        std::fs::write(dir.join(format!("{name}.before.wpd")), before.to_wpd_bytes()).unwrap();
        std::fs::write(dir.join(format!("{name}.after.wpd")), after.to_wpd_bytes()).unwrap();
    }
    commands
}

fn text(text: &str) -> Document {
    let mut doc = Document::new();
    doc.insert_str(text);
    doc
}

#[test]
fn notes_headers_and_comments() {
    let doc = text("Q one");
    assert_eq!(check("footnote", &doc, |d| { let _ = d.insert_footnote(&chars("my note")); }, None), ["FootnoteCreate ()", "Type ({Text: \"my note\"})", "Close ()"]);
    check("endnote", &doc, |d| { let _ = d.insert_endnote(&chars("my note")); }, None);
    check("comment", &doc, |d| { let _ = d.insert_comment(&chars("say")); }, None);
    // The code stands at the start of the paragraph.
    let mut start = doc.clone();
    start.set_cursor(start.min_cursor());
    let header = check("header", &start, |d| { let _ = d.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &chars("head")); }, None);
    assert_eq!(header, ["HeaderA (Action: Create!)", "Type ({Text: \"head\"})", "Close ()"]);
    assert_eq!(check("bookmark", &doc, |d| { let _ = d.insert_bookmark("here"); }, None), ["BookmarkCreate (Name: \"here\")"]);
}

#[test]
fn boxes_and_what_is_changed_in_them() {
    let doc = text("Q one");
    let picture = std::env::temp_dir().join(format!("recorded_{}.bmp", std::process::id()));
    let mut bmp = b"BM".to_vec();
    bmp.extend([58u32, 0, 54, 40, 1, 1].iter().flat_map(|v| v.to_le_bytes()));
    bmp.extend([1, 0, 24, 0]);
    bmp.extend([0u32; 6].iter().flat_map(|v| v.to_le_bytes()));
    bmp.extend([200, 30, 30, 0]);
    std::fs::write(&picture, &bmp).unwrap();
    let def = GraphicsBoxDef { kind: GraphicsBoxKind::Image, width_wpu: 2400, height_wpu: 1200, ..Default::default() };
    let file = picture.to_str().unwrap();
    let commands = commands_between(&doc, &{
        let mut d = doc.clone();
        d.insert_image_box(&bmp, def.clone(), None).unwrap();
        d
    }, Some(file));
    assert_eq!(commands[..3], ["BoxCreate (BoxType: \"Figure\")".to_string(), "BoxContentType (Content: Image!)".into(), format!("BoxImageRetrieve (Action: MakeInternal!; Filename: \"{file}\")")]);
    assert_eq!(commands.last().unwrap(), "BoxEnd (State: Save!)");

    // A box at the start of its paragraph, as the macro puts it.
    let mut with_box = Document::new();
    with_box.insert_image_box(&bmp, def, None).unwrap();
    with_box.insert_str("Q one");
    let at = box_places(&with_box)[0];
    let width = check("box_width", &with_box, |d| { let _ = d.change_box(at, |b| b.width = (0, 1800)); }, None);
    assert_eq!(width, ["BoxEdit (BoxNumber: 1)", "BoxWidth (Width: 1.5\")", "BoxEnd (State: Save!)"]);
    check("box_wrap", &with_box, |d| { let _ = d.change_box(at, |b| b.wrap = 3); }, None);
    check("box_place", &with_box, |d| { let _ = d.change_box(at, |b| (b.h_flags, b.h_offset) = (1 | 1 << 2, 300)); }, None);
    check("box_border", &with_box, |d| { let _ = d.set_box_looks(at, &BoxLooks { border: Some("Double".into()), ..Default::default() }); }, None);
    check("box_caption", &with_box, |d| { let _ = d.set_box_caption(at, "named"); }, None);
    check("box_delete", &with_box, |d| d.remove_code(at), None);
    std::fs::remove_file(&picture).unwrap();

    let mut with_equation = doc.clone();
    with_equation.insert_equation_box("x OVER y", GraphicsBoxDef::default(), true, None);
    let equation = commands_between(&doc, &with_equation, None);
    assert_eq!(equation, ["EquationCreate ()", "Type ({Text: \"x OVER y\"})", "SubstructureExit ()", "BoxEnd (State: Save!)"]);
    let mut made = doc.clone();
    made.insert_text_box(&[], GraphicsBoxDef::default(), None);
    assert_eq!(commands_between(&doc, &made, None), ["TextBoxCreate ()"]);
    assert_eq!(made.box_at(box_places(&made)[0]).unwrap().content, CONTENT_TEXT);
}

#[test]
fn tables_and_their_cells() {
    let mut doc = text("Q one");
    doc.insert_token(Token::HardReturn);
    let table = check("table", &doc, |d| {
        d.insert_table(3, 2, None, &[], None);
        d.set_cursor(d.tokens().len() - 1);
    }, None);
    assert_eq!(table, ["TableCreate (Columns: 3; Rows: 2)", "TablePosition (PositionVal: AlignFull!)"]);
    doc.insert_table(3, 2, None, &[], None);
    let cell = (0..doc.tokens().len()).find(|&i| matches!(&doc.tokens()[i], Token::RawVariable(v) if (v.group, v.subgroup) == (0xD0, 0x0B))).unwrap();
    doc.set_cursor(cell + 1);
    doc.insert_str("5");
    doc.table_move_next_cell(false);
    assert_eq!(check("row", &doc, |d| { let _ = d.insert_table_row(false); }, None), ["TableInsertRow (NumberOfRows: 1; InsertPosition: After!)"]);
    assert_eq!(check("row_before", &doc, |d| { let _ = d.insert_table_row(true); }, None), ["TableInsertRow (NumberOfRows: 1; InsertPosition: Before!)"]);
    check("column", &doc, |d| { let _ = d.insert_table_col(false); }, None);
    check("column_gone", &doc, |d| { let _ = d.delete_table_col(); }, None);
    check("row_gone", &doc, |d| { let _ = d.delete_table_row(); }, None);
    let mut style = doc.table_cell_style(None, None).unwrap();
    style.attributes = vec![wp_core::Attribute::Bold];
    style.num_format = CellNumberFormat::Currency(2);
    (style.fill_rgb, style.shading_pct) = (Some([0; 3]), 70);
    style.formula = Some("A1+1".into());
    let cell = check("cell", &doc, |d| {
        d.set_table_cell_style(None, None, style.clone());
        d.recalculate_tables();
    }, None);
    assert_eq!(cell, [
        "TableCellAttributeOn ({Attribute: Bold!})",
        "TableCellNumberFormat (FormatType: Currency!)",
        "TableFormula (\"A1+1\")",
        "TableCellFillStyle (FillPattern: Fill70!)",
    ]);
    let mut column = doc.table_column_format(None).unwrap();
    column.width_wpu = 1800;
    column.margin_left_wpu = 120;
    check("column_format", &doc, |d| { let _ = d.set_table_column_format(None, &column); }, None);
    check("header_row", &doc, |d| { let _ = d.set_table_row_header(true); }, None);
}
