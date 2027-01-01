//! Tables in WordPerfect's own encoding. Byte strings and measures were read from files and
//! PostScript that WP 8.1 wrote for tables made with its macros (`docs/re/25-native-tables.md`);
//! nothing here is taken from a real document.

use wp_core::codes::{BorderEdgeStyle, BorderLineStyle, RawVariableFunction, TableCellSpan, TableCellStyle};
use wp_core::layout::{layout_document_pages, DocumentLayout, FallbackMetrics, LayoutOptions};
use wp_core::native_table::{row_format, CellCode};
use wp_core::table_formula::CellNumberFormat;
use wp_core::{CellJustify, ColumnFormat, Document, RowFormat, TableFormat, TablePosition, Token};

fn chars(s: &str) -> Vec<Token> {
    s.chars().map(Token::Char).collect()
}

/// A table whose cells hold `A1`, `B1`, ..., with the cursor in the first one.
fn table(cols: usize, rows: usize) -> Document {
    let mut d = Document::new();
    let cells: Vec<_> = (0..cols * rows)
        .map(|i| chars(&format!("{}{}", char::from(b'A' + (i % cols) as u8), i / cols + 1)))
        .collect();
    d.insert_table(cols, rows, None, &cells, None);
    while d.table_move_prev_cell() {
        if d.table_context_at_cursor().is_some_and(|c| (c.row, c.col) == (0, 0)) {
            break;
        }
    }
    d
}

fn reload(d: &Document) -> Document {
    let bytes = d.to_wpd_bytes();
    let back = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(back.to_wpd_bytes(), bytes);
    back
}

fn layout(d: &Document) -> DocumentLayout {
    layout_document_pages(d, &FallbackMetrics, &LayoutOptions::default())
}

/// `(x0, y0, x1, y1)` of every painted table line on page `p`, thickness included.
fn strokes(dl: &DocumentLayout, p: usize) -> Vec<(i32, i32, i32, i32)> {
    dl.pages[p]
        .table_rules
        .iter()
        .map(|r| (r.x0_wpu, r.y0_wpu, r.x1_wpu + r.thickness_wpu, r.y1_wpu + r.thickness_wpu))
        .collect()
}

fn codes(d: &Document) -> Vec<RawVariableFunction> {
    d.tokens()
        .iter()
        .filter_map(|t| match t {
            Token::RawVariable(v) if v.is_table_row() || v.is_table_cell() => Some(v.clone()),
            _ => None,
        })
        .collect()
}

fn text(d: &Document) -> Vec<Vec<String>> {
    d.first_table_grid_text().unwrap()
}

fn cell(sub: u8, nd: &[u8]) -> RawVariableFunction {
    let mut body = vec![0, nd.len() as u8, 0];
    body.extend(nd);
    RawVariableFunction::new(0xD0, sub, body)
}

fn line(style: BorderLineStyle, thickness_wpu: u16) -> BorderEdgeStyle {
    BorderEdgeStyle { style, thickness_wpu, rgb: [0, 0, 0] }
}

fn encoded(code: &RawVariableFunction) -> Vec<u8> {
    wp_core::wpd::encode_document_area(&[Token::RawVariable(code.clone())])
}

#[test]
fn row_attributes_written_by_wp_are_read_and_kept() {
    // Fixed height 0.5", header row, centred and bold; the inner block describes the cell before.
    let nd = [
        0x0A, 0, 1, 0xB0, 4, 0, 0, 0, 0, 1, 0x1F, 0x20, 0x80, 0x06, 0x58, 0x02, 0x80, 0x82, 0x64, 0, 0x82, 0x84,
        0x03, 0x02, 0x02, 0, 0x10, 0, 0, 0x84,
    ];
    let code = cell(0x0B, &nd);
    let f = row_format(&code);
    assert_eq!((f.fixed_height_wpu, f.is_header, f.margin_top_wpu), (Some(600), true, Some(100)));
    let parsed = CellCode::parse(&code).unwrap();
    assert_eq!(parsed.text_format().justify, Some(CellJustify::Center));
    assert_eq!(parsed.to_code(&code), code);
}

#[test]
fn one_byte_cell_codes_are_cells() {
    // WP shortens the codes of plain cells it has not formatted: C6 = Cell, C5 = Row, BF = Table Off.
    let mut bytes = table(2, 2).to_wpd_bytes();
    for sub in [0x11, 0x0A] {
        let at = bytes.windows(2).rposition(|w| w == [0xD0, sub]).unwrap();
        let len = usize::from(u16::from_le_bytes([bytes[at + 2], bytes[at + 3]]));
        bytes.splice(at..at + len, [0xD0 - sub]);
    }
    let mut d = Document::from_wpd_bytes(&bytes).unwrap();
    assert!(d.to_wpd_bytes().ends_with(&[0xC6, b'B', b'2', 0xBF]));
    assert_eq!(text(&d), [["A1", "B1"], ["A2", "B2"]]);
    assert_eq!(strokes(&layout(&d), 0), strokes(&layout(&table(2, 2)), 0));
    // An attribute needs the full code.
    d.set_cursor(d.tokens().len() - 2);
    let style = TableCellStyle { shading_pct: 20, fill_rgb: Some([0; 3]), ..Default::default() };
    assert!(d.set_table_cell_style(None, None, style));
    let d = reload(&d);
    assert_eq!(text(&d), [["A1", "B1"], ["A2", "B2"]]);
    assert_eq!(layout(&d).pages[0].table_fills.len(), 1);
}

#[test]
fn lines_lie_inside_the_cells_as_in_wp() {
    // Read from the PostScript WP prints for a new 3 x 3 table (2600 x 372 WPU cells).
    let got = strokes(&layout(&table(3, 3)), 0);
    for want in [
        (1200, 1200, 1216, 1572),
        (1200, 1200, 3800, 1216),
        (1200, 1572, 3800, 1588),
        (3800, 1200, 3816, 1572),
        (1200, 2300, 3800, 2316),
        (8984, 1200, 9000, 1572),
    ] {
        assert!(got.contains(&want), "{want:?} not in {got:?}");
    }
    assert_eq!(got.len(), 24);
}

#[test]
fn column_count_is_not_written_over_the_table_position() {
    for cols in 1..=5 {
        let mut d = table(cols, 2);
        assert!(d.set_table_cell_style(None, None, TableCellStyle { justify: Some(CellJustify::Center), ..Default::default() }));
        let Some(Token::RawVariable(def)) = d.tokens().iter().find(|t| matches!(t, Token::RawVariable(v) if v.is_table_def_on())) else {
            panic!()
        };
        let (nd, deletable) = def.non_deletable_and_deletable().unwrap();
        assert_eq!((nd[1], usize::from(deletable[0])), (0, cols));
    }
}

#[test]
fn positions_damaged_by_older_versions_are_repaired() {
    let mut good = table(2, 2);
    // What those versions wrote: position byte = column count, first row without a place.
    let mut bytes = good.to_wpd_bytes();
    let def = bytes.windows(2).position(|w| w == [0xD4, 0x2A]).unwrap();
    bytes[def + 4 + 13] = 2;
    let row = bytes.windows(2).position(|w| w == [0xD0, 0x0B]).unwrap();
    assert_eq!(bytes[row + 10..row + 12], 1200u16.to_le_bytes());
    bytes[row + 10..row + 12].fill(0);
    let old = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(strokes(&layout(&old), 0), strokes(&layout(&good), 0));
    // A position the user chose is kept.
    let half = ColumnFormat { width_wpu: 1200, ..Default::default() };
    assert!(good.set_table_column_format(Some(0), &half) && good.set_table_column_format(Some(1), &half));
    assert!(good.set_table_format(&TableFormat { position: Some(TablePosition::Center), ..Default::default() }));
    let left = strokes(&layout(&reload(&good)), 0).iter().map(|s| s.0).min();
    assert_eq!(left, Some(1200 + (7800 - 2400) / 2));
}

#[test]
fn text_kept_for_undo_is_not_part_of_the_table() {
    let mut d = table(2, 2);
    let mark = |sub: u8| Token::RawFixed {
        code: 0xF1,
        payload: Box::new(vec![sub, 1, 0]),
    };
    let find = |d: &Document, f: fn(&RawVariableFunction) -> bool| {
        d.tokens().iter().position(|t| matches!(t, Token::RawVariable(v) if f(v))).unwrap()
    };
    let want = strokes(&layout(&d), 0);
    let col = find(&d, RawVariableFunction::is_table_col_def);
    let old = d.tokens()[col].clone();
    d.set_cursor(col);
    d.insert_tokens(&[mark(0), old, mark(1)]);
    let row = find(&d, RawVariableFunction::is_table_cell);
    let old = d.tokens()[row].clone();
    d.set_cursor(row);
    d.insert_tokens(&[mark(0), old, Token::Char('x'), mark(1)]);
    let mut d = reload(&d);
    assert_eq!(strokes(&layout(&d), 0), want);
    assert_eq!(text(&d), [["A1", "B1"], ["A2", "B2"]]);
    // Editing keeps it.
    d.set_cursor(find(&d, RawVariableFunction::is_table_row) + 1);
    assert!(d.insert_table_row(false));
    assert_eq!(text(&d), [["A1", "B1"], ["", ""], ["A2", "B2"]]);
}

#[test]
fn lines_fill_and_alignment_survive_a_round_trip() {
    let mut d = table(3, 3);
    let style = TableCellStyle {
        border_top: Some(line(BorderLineStyle::None, 0)),
        border_bottom: Some(line(BorderLineStyle::Double, 16)),
        border_left: Some(line(BorderLineStyle::Dashed, 16)),
        border_right: Some(BorderEdgeStyle { style: BorderLineStyle::Thick, thickness_wpu: 80, rgb: [255, 0, 0] }),
        fill_rgb: Some([255, 255, 0]),
        shading_pct: 100,
        justify: Some(CellJustify::Right),
        ..Default::default()
    };
    assert!(d.set_table_cell_style(Some(1), Some(1), style.clone()));
    let mut d = reload(&d);
    d.set_cursor(d.tokens().iter().position(|t| *t == Token::Char('A')).unwrap());
    let back = d.table_cell_style(Some(1), Some(1)).unwrap();
    let styles = |s: &TableCellStyle| [s.border_top, s.border_bottom, s.border_left, s.border_right].map(|e| e.unwrap().style);
    assert_eq!(styles(&back), styles(&style));
    assert_eq!((back.fill_rgb, back.justify), (style.fill_rgb, style.justify));
    let dl = layout(&d);
    assert!(dl.pages[0].table_rules.iter().any(|r| r.rgb == [255, 0, 0] && r.thickness_wpu == 80));
    assert!(dl.pages[0].table_fills.iter().any(|f| f.rgb == [255, 255, 0]));
}

#[test]
fn fixed_rows_are_exact_and_header_rows_repeat() {
    let mut d = table(1, 60);
    assert!(d.set_table_row_format(Some(0), &RowFormat { is_header: true, ..Default::default() }));
    assert!(d.set_table_row_format(Some(1), &RowFormat { fixed_height_wpu: Some(900), ..Default::default() }));
    let dl = layout(&reload(&d));
    assert!(dl.pages.len() > 1);
    for p in &dl.pages {
        assert_eq!(p.lines[0].text(), "A1");
    }
    let y = |s: &str| dl.pages[0].lines.iter().find(|l| l.text() == s).unwrap().y_top_wpu;
    assert_eq!(y("A3") - y("A2"), 900);
}

#[test]
fn rows_and_columns_change_joined_cells_as_in_wp() {
    let widths = |d: &Document| -> Vec<i32> {
        d.tokens().iter().filter_map(|t| match t {
            Token::RawVariable(v) => v.table_col_def().map(|c| c.width_wpu),
            _ => None,
        }).collect()
    };
    let spans = |d: &Document| -> Vec<(u8, u8, bool)> {
        codes(d).iter().map(|c| c.table_cell_meta().span)
            .map(|s: TableCellSpan| (s.col_span, s.row_span, s.covered_from_above)).collect()
    };
    let at = |d: &mut Document, c: char, r: char| {
        let i = (0..d.tokens().len() - 1).find(|&i| d.tokens()[i] == Token::Char(c) && d.tokens()[i + 1] == Token::Char(r));
        d.set_cursor(i.unwrap());
    };
    // First row joined; a column after B, then column B deleted.
    let mut d = table(3, 3);
    assert!(d.merge_table_cells(0, 0, 0, 2));
    assert_eq!(text(&d)[0], ["A1B1C1", "", ""]);
    let mut del = d.clone();
    at(&mut d, 'B', '2');
    assert!(d.insert_table_col(false));
    assert_eq!(widths(&d), [2600, 1300, 1300, 2600]);
    assert_eq!(spans(&d)[0], (4, 1, false));
    assert_eq!(text(&d)[1], ["A2", "B2", "", "C2"]);
    at(&mut del, 'B', '2');
    assert!(del.delete_table_col());
    assert_eq!(widths(&del), [2600, 2600]);
    assert_eq!(spans(&del)[0], (2, 1, false));
    // First column joined; a row before row 2, then row 1 deleted.
    let mut d = table(3, 3);
    assert!(d.merge_table_cells(0, 0, 2, 0));
    let mut del = d.clone();
    at(&mut d, 'B', '2');
    assert!(d.insert_table_row(true));
    assert_eq!(spans(&d)[0], (1, 4, false));
    assert_eq!(spans(&d)[3], (1, 1, true));
    at(&mut del, 'B', '1');
    assert!(del.delete_table_row());
    assert_eq!(spans(&del)[0], (1, 2, false));
    assert_eq!(spans(&del)[3], (1, 1, true));
    // Splitting B2 joins the cells next to it across the new boundary.
    let mut d = table(3, 3);
    at(&mut d, 'B', '2');
    assert!(d.split_table_cell(3, 1));
    assert_eq!(spans(&d)[1], (3, 1, false));
    assert_eq!(text(&d)[1], ["A2", "B2", "", "", "C2"]);
    let mut d = table(3, 3);
    at(&mut d, 'B', '2');
    assert!(d.split_table_cell(1, 2));
    assert_eq!(spans(&d)[3..9], [(1, 2, false), (1, 1, false), (1, 2, false), (1, 1, true), (1, 1, false), (1, 1, true)]);
}

#[test]
fn numbers_and_formulas_are_stored_for_wp() {
    let mut d = table(2, 3);
    d.set_cursor(0);
    let mut d = {
        let mut n = Document::new();
        n.insert_table(2, 3, None, &[chars("2"), chars("3.5"), chars("1,000"), chars("x"), vec![], vec![]], None);
        d = n;
        d
    };
    d.table_move_prev_cell();
    assert!(d.set_table_cell_formula(Some(2), Some(0), "SUM(A1:B2)", CellNumberFormat::Currency(2)));
    d.recalculate_tables();
    let d = reload(&d);
    assert_eq!(text(&d)[2][0], "$1,005.50");
    let cells: Vec<CellCode> = codes(&d).iter().map(|c| CellCode::parse(c).unwrap()).collect();
    assert_eq!(cells[0].value(), Some(2.0));
    assert_eq!(cells[2].value(), Some(1000.0));
    assert_eq!((cells[3].value(), cells[3].has_formula()), (None, false));
    assert_eq!(cells[4].value(), Some(1005.5));
    assert_eq!(cells[4].formula(2, 0).as_deref(), Some("SUM(A1:B2)"));
}

#[test]
fn private_codes_of_older_versions_become_native() {
    let old = include_bytes!("../../../tests/fixtures/phase9_m3_old_boxes.wpd");
    let private = |t: &Token| matches!(t, Token::RawVariable(v) if v.group == 0xDB && (0x82..=0x86).contains(&v.subgroup));
    let d = Document::from_wpd_bytes(old).unwrap();
    assert!(!d.tokens().iter().any(private));
    assert!(codes(&d).iter().filter_map(CellCode::parse).any(|c| c.has_formula()));
    assert!(codes(&d).iter().any(|c| row_format(c).is_header));
    let numbers = codes(&d).iter().filter_map(CellCode::parse).filter(|c| c.value().is_some()).count();
    let define = d.tokens().iter().find_map(|t| match t {
        Token::RawVariable(v) if v.is_table_def_on() => Some(v.clone()),
        _ => None,
    });
    let name = d.wpd_prefix().unwrap().table_name(&define.unwrap());
    assert_eq!(name.as_deref(), Some("TABLE1"), "the floating cells use the name of the table");
    assert!(numbers >= 20, "WP calculates with stored numbers only: {numbers}");
    assert!(d.tokens().iter().any(|t| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xD4, 0x44))));
}

#[test]
fn hostile_sizes_stay_bounded() {
    // 255 columns joined over 255 rows in every cell, and rows taller than any page.
    let mut d = table(40, 20);
    for i in 0..d.tokens().len() {
        let Token::RawVariable(v) = &d.tokens()[i] else { continue };
        if !(v.is_table_row() || v.is_table_cell()) {
            continue;
        }
        let nd = [9, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0x20, 0x80, 2, 0xFF, 0xFF, 0x80, 0x85, 0x7F, 0xFF, 0x85];
        let bad = cell(v.subgroup, &nd);
        d.replace_range_with_tokens(i, i + 1, &[Token::RawVariable(bad)]);
    }
    let start = std::time::Instant::now();
    let dl = layout(&d);
    assert!(dl.pages.len() <= 200, "{}", dl.pages.len());
    d.recalculate_tables();
    assert!(start.elapsed().as_secs() < 20);
}

/// WP keeps typed text that looks like a number without storing it; only an edited cell changes.
#[test]
fn cells_that_were_not_edited_keep_their_stored_numbers() {
    let mut d = Document::new();
    d.insert_table(2, 1, None, &[chars("500"), chars("x")], None);
    // A row code as WP writes it (it has more to say about the cell before) without a number.
    let wp = encoded(&cell(0x0B, &[0x0A, 0, 1, 0xB0, 4, 0, 0, 0, 0, 1, 0, 0x20]));
    let bytes = d.to_wpd_bytes();
    let at = bytes.windows(2).position(|w| w == [0xD0, 0x0B]).unwrap();
    let size = usize::from(u16::from_le_bytes([bytes[at + 2], bytes[at + 3]]));
    let mut file = [&bytes[..at], &wp, &bytes[at + size..]].concat();
    let len = file.len() as u32;
    file[20..24].copy_from_slice(&len.to_le_bytes());

    let mut d = Document::from_wpd_bytes(&file).unwrap();
    let kept = |d: &Document| d.to_wpd_bytes().windows(wp.len()).any(|w| w == wp);
    d.set_cursor(d.tokens().len());
    d.insert_char('y');
    assert!(kept(&d), "an edit elsewhere changed the row code");
    let five = d.tokens().iter().position(|t| *t == Token::Char('5')).unwrap();
    d.set_cursor(five);
    d.insert_char('1');
    assert!(!kept(&d), "the edited cell must store 1500");
}

/// The macro commands that change a table's grid, with the results WP gave for the same macros.
#[test]
fn grid_macros_do_what_wp_does() {
    let run = |commands: &str| {
        let mut d = table(3, 3);
        let mut host = wp_core::HeadlessMacroHost::new(&mut d);
        wp_core::execute_macro(commands, &mut host, 1000).unwrap();
        d
    };
    let first = |d: &Document| codes(d)[0].table_cell_meta().span;
    let d = run("SelectTableRow ()\nTableCellsJoin ()\nPosTableCellDown ()\nTableInsertColumn (1; After!)");
    assert_eq!((text(&d)[0][0].as_str(), first(&d).col_span), ("A1B1C1", 4));
    let d = run("SelectTableColumn ()\nTableCellsJoin ()");
    assert_eq!((text(&d)[0][0].as_str(), first(&d).row_span), ("A1\nA2\nA3", 3));
    let d = run("TableInsertRow (2; After!)");
    assert_eq!((text(&d).len(), text(&d)[3][0].as_str()), (5, "A2"));
    let d = run("TableInsertRow (1; Before!)");
    assert_eq!(text(&d)[1][0], "A1");
    assert_eq!(text(&run("TableDeleteRow (2)")).len(), 1);
}

#[test]
fn an_ignored_cell_does_not_count() {
    let mut d = Document::new();
    d.insert_table(3, 1, None, &[chars("5"), chars("7"), chars("")], None);
    d.table_move_prev_cell();
    let style = TableCellStyle { ignore_calc: true, ..TableCellStyle::default() };
    d.set_table_cell_style(Some(0), Some(0), style);
    d.set_table_cell_formula(Some(0), Some(2), "SUM(A1:B1)", CellNumberFormat::General);
    d.recalculate_tables();
    assert_eq!(text(&reload(&d))[0][2], "7");
}

/// Results that live WP gave for the same formulas.
#[test]
fn loan_functions_have_the_sign_wp_gives_them() {
    let cases = [
        ("PMT(0.1,-1000,12,100)", "142.09"),
        ("PMT(0.1,1000,12,-100)", "142.09"),
        ("PMT(0.1,-1000,12,-100)", "151.44"),
        ("PMT(0.1,1000,12,0,0)", "-146.76"),
        ("PMT(0.1,1000,12,100,1)", "-137.67"),
        ("PV(0.1,-100,12,-50)", "697.30"),
        ("PV(0.1,-100,12,50,0)", "665.44"),
        ("FV(0.1,-1000,-100,12)", "5276.86"),
        ("FV(0.1,1000,-100,12,1)", "-786.16"),
    ];
    let mut d = table(1, 1);
    for (formula, want) in cases {
        d.set_table_cell_formula(Some(0), Some(0), formula, CellNumberFormat::Fixed(2));
        assert_eq!(text(&d)[0][0], want, "{formula}");
    }
}

/// The spaces of a justified line stretch only so far; then all its letters move apart.
#[test]
fn a_justified_line_with_few_spaces_is_spread_between_letters() {
    let mut doc = Document::new();
    doc.insert_justification(wp_core::Justification::All);
    doc.insert_str("ab cd\nabcd\n");
    doc.insert_str(&"word ".repeat(12));
    let out = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    let lines = &out.pages[0].lines;
    let gaps = |i: usize| -> Vec<i32> {
        let l = &lines[i];
        l.glyphs.windows(2).map(|g| g[1].x_wpu - g[0].x_wpu).collect()
    };
    let natural = gaps(2)[0];
    let g = gaps(0);
    // a, b, the space and c: the space is wider by what spaces can stretch.
    assert!(g[0] > 10 * natural && (g[0] - g[3]).abs() < natural, "{g:?}");
    assert!((g[2] - g[0] - 415).abs() < natural, "{g:?}");
    let last = lines[0].glyphs.last().unwrap();
    assert!((last.x_wpu + last.advance_wpu - 9000).abs() <= 2);
    assert_eq!(gaps(1).len(), 3);
    assert!(gaps(1)[0] > g[0]);
}

/// Live WP 8.1 (docs/re/25): `FloatingCellFormula ("Table A.A1+Table A.B2")` stores the names as
/// `TABLE A.A1`, with the space of the table's name. wordexact wrote `TABLE_A.A1`, which WP's
/// `TableCalculateAll` turned into "??".
#[test]
fn a_floating_cell_names_a_table_cell_as_wp_does() {
    let utf16 = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    for typed in ["TABLE_A.A1+TABLE_A.B2", "Table A.A1+Table A.B2", "TABLE A.A1 + table a.b2"] {
        let mut doc = Document::new();
        doc.insert_str("Table doc\n");
        let cells: Vec<Vec<Token>> = ["1", "2", "3", "4"].iter().map(|c| c.chars().map(Token::Char).collect()).collect();
        assert!(doc.insert_table(2, 2, None, &cells, None));
        doc.move_cursor_doc_end();
        doc.insert_str("\nTotal: ");
        doc.insert_floating_cell("", typed, CellNumberFormat::General);
        assert!(doc.plain_text().ends_with("Total: 5"), "{typed}: {:?}", doc.plain_text());
        let bytes = doc.to_wpd_bytes();
        let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        // Name token, length in bytes, the name: as in WP's own file.
        let mut wp_form = vec![0x0A, 0x14, 0x00];
        wp_form.extend(utf16("TABLE A.A1"));
        assert!(has(&wp_form), "{typed}");
        assert!(!has(&utf16("TABLE_A")), "{typed}");
        // Read back, the formula is in the form used here and gives the same value.
        let mut again = Document::from_wpd_bytes(&bytes).unwrap();
        again.recalculate_tables();
        assert!(again.plain_text().ends_with("Total: 5"), "{typed}: {:?}", again.plain_text());
    }
}

/// WP's help gives `"Floating Cell A + Floating Cell B"` as a formula.
#[test]
fn a_floating_cell_names_another_as_wp_does() {
    let mut doc = Document::new();
    doc.insert_str("a ");
    doc.insert_floating_cell("", "2+3", CellNumberFormat::General);
    doc.insert_str(" b ");
    doc.insert_floating_cell("", "Floating Cell A * 4", CellNumberFormat::General);
    assert_eq!(doc.plain_text(), "a 5 b 20");
    let bytes = doc.to_wpd_bytes();
    let name: Vec<u8> = "FLOATING CELL A".encode_utf16().flat_map(u16::to_le_bytes).collect();
    // Once in the name packet, once in the formula.
    assert_eq!(bytes.windows(name.len()).filter(|w| *w == name).count(), 2);
}
