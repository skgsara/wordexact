//! Merge codes, automatic dates, labels and subdivided pages must be stored as WP 8.1's own
//! codes. See `docs/re/24-native-merge.md`.

use wp_core::dates::DateTime;
use wp_core::merge_codes::{cmd, merge_command_from_text, MergeDisplay};
use wp_core::{
    execute_mail_merge, export_pdf_document, layout_document_pages, DocumentLayout,
    Document, FallbackMetrics, LabelPreset, LayoutOptions, MergeDataSource, MergeOptions,
    RawVariableFunction, Token,
};

fn layout(doc: &Document) -> DocumentLayout {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default())
}

fn lines(doc: &Document) -> Vec<String> {
    layout(doc).pages.iter().flat_map(|p| p.lines.iter().map(|l| l.text())).collect()
}

fn area(doc: &Document) -> Vec<u8> {
    let bytes = doc.to_wpd_bytes_laid_out();
    // The file header points to the document area.
    let start = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    bytes[start as usize..].to_vec()
}

fn reload(doc: &Document) -> Document {
    Document::from_wpd_bytes(&doc.to_wpd_bytes_laid_out()).unwrap()
}

fn has(area: &[u8], bytes: &[u8]) -> bool {
    area.windows(bytes.len()).any(|w| w == bytes)
}

fn raw(group: u8, subgroup: u8, body: &[u8]) -> Token {
    Token::RawVariable(RawVariableFunction { group, subgroup, body: body.to_vec() })
}

fn text_of(tokens: &[Token]) -> String {
    tokens.iter().filter_map(|t| t.to_plain_text()).collect()
}

/// A data document with fields Name and City.
fn people(records: &[[&str; 2]]) -> Document {
    let mut doc = Document::new();
    doc.insert_merge_field_names(&["Name", "City"]);
    for record in records {
        for field in record {
            doc.insert_str(field);
            doc.insert_merge_end_field();
        }
        doc.insert_merge_end_record();
    }
    doc
}

fn merge(form: &Document, data: &Document) -> String {
    let data = MergeDataSource::from_wpd_data_doc(&reload(data));
    let options = MergeOptions { fixed_date: Some("June 1, 2026".into()), ..Default::default() };
    let (merged, _) = execute_mail_merge(&reload(form), &data, &options).unwrap();
    merged.plain_text().trim_end().to_string()
}

#[test]
fn merge_codes_are_written_as_wp_writes_them() {
    let mut form = Document::new();
    form.insert_merge_field("Name");
    let bytes = area(&form);
    let on = bytes.windows(4).position(|w| w == [0xDE, 0x4C, 0x0A, 0x00]).unwrap();
    let mut want = vec![0xDE, 0x4C, 0x0A, 0, 1, 0, 0, 0x0A, 0, 0xDE];
    want.extend(b"Name");
    want.extend([0xDE, 0x4D, 0x0E, 0, 1, 0, 0]);
    want.extend((on as u32).to_le_bytes());
    want.extend([0x0E, 0, 0xDE]);
    assert_eq!(&bytes[on..on + want.len()], want);

    let bytes = area(&people(&[["Ann", "Oslo"]]));
    // ENDRECORD holds the number of ENDFIELDs plus one, and nothing after FIELDNAMES.
    assert!(has(&bytes, &[0xDE, 0x0D, 0x0C, 0, 0, 0, 0, 0, 0, 0x0C, 0, 0xDE]));
    assert!(has(&bytes, &[0xDE, 0x0D, 0x0C, 0, 0, 0, 0, 3, 0, 0x0C, 0, 0xDE]));
    assert!(has(&bytes, b"Ann\xDE\x0A\x0A\0\0\0\0\x0A\0\xDE\xCC"));
    assert!(!bytes.contains(&0xDB));
}

#[test]
fn private_codes_of_old_versions_become_wp_codes() {
    let old = |sub: u8, text: &str| {
        let mut body = vec![0, text.len() as u8, 0];
        body.extend(text.as_bytes());
        raw(0xDB, sub, &body)
    };
    let mut doc = Document::new();
    for token in [
        old(0x90, "Name"),
        old(0x94, "Tier=Gold"),
        old(0x95, ""),
        old(0x96, ""),
        old(0x97, "City"),
        old(0x99, r#"["Name","City"]"#),
        old(0x91, ""),
        old(0x92, ""),
        old(0x9A, ""),
    ] {
        doc.insert_token(token);
    }
    let new = reload(&doc);
    let codes: Vec<(u8, u8)> = new
        .tokens()
        .iter()
        .filter_map(|t| match t {
            Token::RawVariable(v) if matches!(v.group, 0xDB | 0xDE) => Some((v.group, v.subgroup)),
            _ => None,
        })
        .collect();
    let subs = [
        0x4C, 0x4D, 0x5A, 0x4C, 0x4D, 0x5B, 0x08, 0x0C, 0x5C, 0x5D, 0x4E, 0x4F, 0x0D, 0x0A, 0x0D, 0x10,
    ];
    assert_eq!(codes, subs.map(|s| (0xDE, s)));
    assert!(new.plain_text().contains("\"Tier\"=\"Gold\""), "{}", new.plain_text());
}

#[test]
fn merge_codes_show_as_in_wp() {
    let mut form = Document::new();
    form.insert_str("Dear ");
    form.insert_merge_field("Name");
    form.insert_merge_command(cmd::DATE, "");
    assert_eq!(lines(&form), ["Dear FIELD(Name)DATE "]);
    let reveal = form.reveal_codes_string();
    assert!(reveal.contains("[MRG: FIELD]Name[MRG: FIELD][MRG: DATE]"), "{reveal}");
    let mut long = Document::new();
    long.insert_merge_field(&"W".repeat(60));
    assert_eq!(lines(&long)[0], "FIELD(", "a line can end before the parameters");
    form.set_merge_display(MergeDisplay::Hide);
    let hidden = reload(&form);
    assert_eq!(hidden.merge_display(), MergeDisplay::Hide);
    assert_eq!(lines(&hidden), ["Dear "]);
    form.set_merge_display(MergeDisplay::Marker);
    assert_eq!(lines(&reload(&form)), ["Dear \u{2726}\u{2726}"]);
}

#[test]
fn a_form_and_a_data_file_are_merged() {
    let mut form = Document::new();
    form.insert_merge_field("Name");
    form.insert_str(" of ");
    form.insert_merge_field("2");
    form.insert_str(": ");
    for (command, params) in [
        (cmd::IFBLANK, "City"),
        (cmd::INSERT, "no city"),
        (cmd::ELSE, ""),
        (cmd::TOUPPER, "SUBSTR(FIELD(City);1;2)"),
        (cmd::ENDIF, ""),
        (cmd::ASSIGN, "n;VARIABLE(n)+1"),
        (cmd::IF, "\"FIELD(Name)\"=\"Bob\""),
    ] {
        form.insert_merge_command(command, params);
    }
    form.insert_str(" *");
    form.insert_merge_command(cmd::ENDIF, "");
    form.insert_str(" ");
    form.insert_merge_command(cmd::DATE, "");
    let out = merge(&form, &people(&[["Ann", "Oslo"], ["Bob", ""]]));
    assert!(out.starts_with("Ann of Oslo: OS June 1, 2026"), "{out}");
    assert!(out.contains("Bob of : no city * June 1, 2026"), "{out}");
}

#[test]
fn nested_parameters_become_codes() {
    let tokens = merge_command_from_text(cmd::IF, "STRLEN(FIELD(City))>3");
    let subs: Vec<u8> = tokens
        .iter()
        .filter_map(|t| if let Token::RawVariable(v) = t { Some(v.subgroup) } else { None })
        .collect();
    assert_eq!(subs, [0x5A, 0x7E, 0x4C, 0x4D, 0x7F, 0x5B]);
    assert_eq!(text_of(&tokens), "City>3");
}

/// Forms come with documents: loops, recursion and growth must end.
#[test]
fn hostile_forms_end() {
    let data = people(&[["Ann", "Oslo"]]);
    for commands in [
        vec![(cmd::WHILE, "1"), (cmd::ENDWHILE, "")],
        vec![(cmd::LABEL, "a"), (cmd::GO, "a")],
        vec![(cmd::LABEL, "a"), (cmd::CALL, "a")],
        vec![(cmd::ASSIGN, "v;xxxxxxxx"), (cmd::WHILE, "1"),
             (cmd::ASSIGN, "v;VARIABLE(v)VARIABLE(v)"), (cmd::ENDWHILE, "")],
    ] {
        let mut form = Document::new();
        for (command, params) in commands {
            form.insert_merge_command(command, params);
        }
        let data = MergeDataSource::from_wpd_data_doc(&data);
        // Whether this is an error or a warning does not matter here.
        let _ = execute_mail_merge(&form, &data, &MergeOptions::default());
    }
    let mut deep = Document::new();
    deep.insert_merge_command(cmd::IF, &format!("{}1{}", "(".repeat(50_000), ")".repeat(50_000)));
    let _ = execute_mail_merge(&deep, &MergeDataSource::from_wpd_data_doc(&data), &MergeOptions::default());
}

#[test]
fn dates_are_wp_codes_and_can_be_refreshed() {
    let mut doc = Document::new();
    doc.insert_str("On ");
    doc.insert_date_code(&DateTime::parse("2026-03-01").unwrap());
    doc.insert_str(".");
    let bytes = area(&doc);
    assert!(has(&bytes, b"March\x801,\x802026\xD4\x21"), "{bytes:02X?}");
    let mut new = reload(&doc);
    assert_eq!(new.plain_text(), "On March 1, 2026.");
    let now = DateTime::parse("2027-12-31").unwrap();
    assert_eq!(new.refresh_dates(&now), 1);
    assert_eq!(new.refresh_dates(&now), 0);
    assert_eq!(new.plain_text(), "On December 31, 2027.");
}

#[test]
fn labels_are_pages_on_a_sheet() {
    let entries: Vec<String> = (1..=31).map(|i| format!("Person {i}\nStreet")).collect();
    let doc = wp_core::build_labels_document(&LabelPreset::Avery5160.spec(), &entries).unwrap();
    let bytes = area(&doc);
    // Sheet, columns and rows, label size, offset and the space between, as in WP's own form.
    let form = [
        0xD1, 0x12, 0xD6, 0, 0, 0x64, 0, 0xD8, 0x27, 0x90, 0x33, 3, 10, 0x4E, 0x0C, 0xB0, 4,
    ];
    assert!(has(&bytes, &form));
    let out = layout(&reload(&doc));
    assert_eq!(out.pages.len(), 31);
    let slot = |i: usize| {
        let s = out.pages[i].sheet.unwrap();
        (s.index, s.x_wpu, s.y_wpu)
    };
    let spec = LabelPreset::Avery5160.spec();
    let across = spec.label_width_wpu + spec.col_gap_wpu;
    assert_eq!(slot(0), (0, spec.margin_left_wpu, spec.margin_top_wpu));
    assert_eq!(slot(4), (4, spec.margin_left_wpu + across, spec.margin_top_wpu + 1200));
    assert_eq!(slot(30), (0, spec.margin_left_wpu, spec.margin_top_wpu));
    assert_eq!((out.pages[4].page_width_wpu, out.pages[4].page_height_wpu), (3150, 1200));
    // 31 labels print on two sheets.
    let pdf = String::from_utf8_lossy(&export_pdf_document(&out)).into_owned();
    assert_eq!(pdf.matches("/Type /Page\n").count() + pdf.matches("/Type /Page ").count(), 2);
}

#[test]
fn a_subdivided_page_ends_with_a_new_sheet() {
    let mut doc = Document::new();
    doc.insert_subdivided_page(2, 2);
    for i in 1..=5 {
        doc.insert_str(&format!("Part {i}"));
        doc.insert_token(Token::HardPage);
    }
    doc.insert_subdivided_page(1, 1);
    doc.insert_str("Whole");
    assert!(has(&area(&doc), &[0xD1, 0x14, 0x10, 0, 0, 2, 0, 2, 2, 1, 1, 0, 0, 0x10, 0, 0xD1]));
    let out = layout(&reload(&doc));
    let places: Vec<_> = out.pages.iter().map(|p| p.sheet.map(|s| (s.index, s.x_wpu, s.y_wpu))).collect();
    let want = [Some((0, 0, 0)), Some((1, 5100, 0)), Some((2, 0, 6600)), Some((3, 5100, 6600)), Some((0, 0, 0)), None];
    assert_eq!(places, want);
    assert_eq!((out.pages[1].page_width_wpu, out.pages[5].page_width_wpu), (5100, 10_200));
    assert_eq!(out.pages[1].margin_left_wpu, 1200);
}

/// Sizes from a file can be anything.
#[test]
fn hostile_label_forms_are_laid_out() {
    for fill in [0x00, 0x01, 0x7F, 0xFF] {
        for sub in [0x12, 0x14] {
            for len in [0u8, 2, 7, 100] {
                let mut doc = Document::new();
                let mut body = vec![0, len, 0];
                body.resize(3 + usize::from(len), fill);
                doc.insert_token(raw(0xD1, sub, &body));
                doc.insert_str("Some text that is longer than one narrow label can hold");
                let out = layout(&reload(&doc));
                assert!(out.pages.len() < 1000, "{} pages", out.pages.len());
                export_pdf_document(&out);
            }
        }
    }
}

/// `0xD2 0x03` is a border between the columns, not a type of column; `0xDB 0x01` to `0x09` raise
/// WP's own numbers and are no merge codes.
#[test]
fn neighbours_of_merge_and_column_codes_keep_their_meaning() {
    let columns = |border: bool| {
        let mut doc = Document::new();
        doc.insert_columns_define(wp_core::ColumnType::Newspaper, 2, 600, None, 0x10000);
        if border {
            doc.insert_token(raw(0xD2, 0x03, &[0x80, 1, 0x11, 0, 0, 0]));
        }
        doc.insert_str("Left\nand more");
        doc.insert_columns_off();
        layout(&doc).pages[0].table_rules.clone()
    };
    assert!(columns(false).is_empty());
    let rules = columns(true);
    assert_eq!(rules.len(), 1);
    assert_eq!((rules[0].x0_wpu, rules[0].x1_wpu), (5100, 5100));
    assert!(rules[0].y1_wpu > rules[0].y0_wpu);

    let mut doc = Document::new();
    doc.insert_token(raw(0xDB, 0x01, &[0, 1, 0, 0]));
    doc.insert_token(raw(0xDC, 0x02, &[0, 1, 0, 0]));
    assert!(doc.reveal_codes_string().contains("[Box Num Inc][Pg Num Dec]"));
    assert!(!MergeDataSource::is_wpd_data_doc(&doc));
}

/// A form with a table: City and Zip in the cells, and City on a line after it.
fn table_form() -> Document {
    let mut form = Document::new();
    form.insert_str("x\n");
    let cell = |parts: &[&str]| {
        let mut out = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                out.push(Token::HardReturn);
            }
            match part.strip_prefix('$') {
                Some(field) => out.extend(merge_command_from_text(cmd::FIELD, field)),
                None => out.extend(part.chars().map(Token::Char)),
            }
        }
        out
    };
    let cells = [cell(&["$City", "$Name"]), cell(&["a", "$City", "b"])];
    form.insert_table(2, 1, None, &cells, None);
    form.move_cursor_doc_end();
    form.insert_str("\n");
    form.insert_merge_field("City");
    form.insert_str("\nend");
    form
}

/// WP removes the lines left empty by a field in ordinary text but not in a cell.
#[test]
fn lines_with_empty_fields_stay_in_table_cells() {
    assert_eq!(merge(&table_form(), &people(&[["Bob", ""]])), "x\n\nBoba\n\nb\nend");
    assert_eq!(merge(&table_form(), &people(&[["Ann", "Oslo"]])), "x\nOslo\nAnna\nOslo\nb\nOslo\nend");
}

/// WP 8.1 stops responding when a field puts a table into a cell; the table becomes text here.
#[test]
fn a_merge_never_nests_tables() {
    let mut data = Document::new();
    data.insert_merge_field_names(&["Name", "City"]);
    data.insert_str("Ann");
    data.insert_merge_end_field();
    let cell = |s: &str| s.chars().map(Token::Char).collect::<Vec<_>>();
    data.insert_table(2, 1, None, &[cell("p"), cell("q")], None);
    data.move_cursor_doc_end();
    data.insert_merge_end_field();
    data.insert_merge_end_record();
    let source = MergeDataSource::from_wpd_data_doc(&reload(&data));
    let (merged, _) = execute_mail_merge(&table_form(), &source, &MergeOptions::default()).unwrap();
    let (mut depth, mut tables) = (0, 0);
    for t in merged.tokens().iter() {
        if let Token::RawVariable(v) = t {
            if v.is_table_def_on() {
                tables += 1;
                depth += 1;
                assert_eq!(depth, 1);
            } else if v.is_table_off() {
                depth -= 1;
            }
        }
    }
    // The form's own table, and the one the field puts after it.
    assert_eq!((depth, tables), (0, 2));
    assert!(merged.plain_text().contains("p\tq"));
}

/// Merge commands in cells show their names in red, and a table goes on on the next label.
#[test]
fn tables_and_merge_codes_work_on_labels() {
    let mut doc = Document::new();
    doc.insert_labels(Some(&LabelPreset::Avery5160.spec().form()));
    let cell = merge_command_from_text(cmd::FIELD, "Name");
    doc.insert_table(1, 9, None, &vec![cell; 9], None);
    let out = layout(&reload(&doc));
    let slots: Vec<_> = out.pages.iter().filter_map(|p| Some(p.sheet?.index)).collect();
    assert!(out.pages.len() > 2, "{} pages", out.pages.len());
    assert_eq!(slots, (0..out.pages.len() as u16).collect::<Vec<_>>());
    let shown: Vec<_> = out.pages.iter().flat_map(|p| &p.lines).filter(|l| !l.text().trim().is_empty()).collect();
    assert_eq!(shown.len(), 9);
    for line in shown {
        assert_eq!(line.text(), "FIELD(Name)");
        assert_eq!(line.glyphs[0].color_rgb, [0xFF, 0, 0]);
        assert_eq!(line.glyphs[7].color_rgb, [0, 0, 0]);
    }
    for page in &out.pages {
        let right = page.table_rules.iter().map(|r| r.x1_wpu).max().unwrap();
        assert!(right <= page.page_width_wpu, "{right} > {}", page.page_width_wpu);
    }
}
