//! Merge codes, automatic dates, labels and subdivided pages must be stored as WP 8.1's own
//! codes. See `docs/re/24-native-merge.md`.

use wp_core::dates::DateTime;
use wp_core::merge_codes::{cmd, merge_command_from_text, MergeDisplay, MergeFileKind};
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
    Token::RawVariable(RawVariableFunction::new(group, subgroup, body.to_vec()))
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
    long.insert_str(&"a ".repeat(40));
    long.insert_merge_field(&"W".repeat(18));
    assert!(lines(&long).iter().any(|l| l.trim_end().ends_with("FIELD(")), "a line can end before the parameters: {:?}", lines(&long));
    // A parameter that is longer than a line begins behind the code (WP's print of the shipped forms).
    let mut long = Document::new();
    long.insert_merge_field(&"W".repeat(60));
    assert!(lines(&long)[0].starts_with("FIELD(WWW"), "{:?}", lines(&long));
    form.set_merge_display(MergeDisplay::Hide);
    let hidden = reload(&form);
    assert_eq!(hidden.merge_display(), MergeDisplay::Hide);
    assert_eq!(lines(&hidden), ["Dear "]);
    form.set_merge_display(MergeDisplay::Marker);
    assert_eq!(lines(&reload(&form)), ["Dear \u{2726}\u{2726}"]);
}

/// Live WP 8.1 ends a line before the closing bracket of a merge command that does not fit: with
/// `FIELD(` and 16 letters that reach the margin, the next line holds the bracket alone.
#[test]
fn a_line_can_end_before_the_closing_bracket_of_a_command() {
    // Find how many letters fill the line up to less than the width of a bracket.
    let line = |letters: usize, after: &str| {
        let mut doc = Document::new();
        doc.insert_str(&"i ".repeat(20));
        doc.insert_merge_field(&"i".repeat(letters));
        doc.insert_str(after);
        lines(&reload(&doc))
    };
    let fits = (1..400).take_while(|&n| line(n, "").len() == 1).last().unwrap();
    for after in ["", "x"] {
        let wrapped = line(fits + 1, after);
        assert_eq!(wrapped.len(), 2, "{wrapped:?}");
        assert!(wrapped[0].ends_with(&"i".repeat(fits + 1)), "{wrapped:?}");
        assert_eq!(wrapped[1], format!("){after}"));
    }
    // And after it (live WP 8.1: `FIELD(abcdefgh)` that ends 41 WPU before the margin, then `, tail`:
    // the next line starts with the comma).
    let wrapped = line(fits, "WWWW");
    assert_eq!(wrapped.len(), 2, "{wrapped:?}");
    assert!(wrapped[0].ends_with(&format!("{})", "i".repeat(fits))), "{wrapped:?}");
    assert_eq!(wrapped[1], "WWWW");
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

/// A file as WP's own label files: an index at 0x200, then the forms after the kind of printer.
fn label_file(forms: &[(&str, [u16; 11])]) -> Vec<u8> {
    let mut file = vec![0; 0x200];
    file[..4].copy_from_slice(&[0xFF, b'W', b'P', b'C']);
    file[8..10].copy_from_slice(&[1, 0x44]);
    let count = forms.len() + 1;
    file.extend([2, 0, count as u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    for i in 0..forms.len() {
        file.extend([0, 2, 1, 0, 0, 0, 102, 0, 0, 0]);
        file.extend((0x200 + 14 * count as u32 + 102 * i as u32).to_le_bytes());
    }
    for (name, [w, h, cols_rows, rest @ ..]) in forms {
        let start = file.len();
        let words = [&[1, *w, *h, *cols_rows], &rest[..], &[0, 0]].concat();
        file.extend(words.iter().flat_map(|n| n.to_le_bytes()));
        file.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        file.resize(start + 102, 0);
    }
    file
}

#[test]
fn label_files_are_read() {
    let form = [10_200, 13_200, 0x0A03, 3150, 1200, 226, 600, 150, 0, 0, 0];
    let file = label_file(&[("Mine 3 x 10", form), ("Broken", [0; 11])]);
    let forms = wp_core::sheet::read_label_file(&file).unwrap();
    assert_eq!(forms.len(), 1);
    let mut want = LabelPreset::Avery5160.spec().form();
    want.name = "Mine 3 x 10".into();
    assert_eq!(forms[0], want);
    for cut in 0..file.len() {
        let _ = wp_core::sheet::read_label_file(&file[..cut]);
    }
    assert!(wp_core::sheet::read_label_file(&Document::new().to_wpd_bytes()).is_none());
}

#[test]
fn page_numbers_count_the_empty_places_of_a_sheet() {
    let mut doc = Document::new();
    doc.insert_subdivided_page(2, 2);
    for _ in 0..5 {
        doc.insert_str("Part");
        doc.insert_token(Token::HardPage);
    }
    doc.insert_subdivided_page(1, 1);
    doc.insert_str("Whole");
    let numbers: Vec<_> = layout(&doc).pages.iter().map(|p| p.displayed_page_number).collect();
    assert_eq!(numbers, [1, 2, 3, 4, 5, 9]);
}

#[test]
fn a_merge_can_change_its_data_file_and_make_merge_codes() {
    let dir = std::env::temp_dir().join(format!("wx_merge_data_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("more.wpd"), people(&[["Xe", "Lima"], ["Yo", "Kiev"]]).to_wpd_bytes()).unwrap();
    let main = MergeDataSource::from_wpd_data_doc(&people(&[["Ann", "Rome"], ["Bob", "Oslo"], ["Cy", "Bern"]]));
    let run = |command: u8, params: &str| {
        let mut form = Document::new();
        form.insert_merge_field("Name");
        // Only once: else WP and wordexact start the other file again for every record.
        form.insert_tokens(&merge_command_from_text(cmd::IFEXISTS, "done"));
        form.insert_merge_command(cmd::ELSE, "");
        form.insert_merge_command(cmd::ASSIGN, "done;1");
        form.insert_merge_command(command, params);
        form.insert_merge_command(cmd::ENDIF, "");
        form.insert_str("-");
        form.insert_merge_field("Name");
        let mut host = wp_core::merge_engine::FolderMergeHost(dir.clone());
        let selected = (0..main.records.len()).collect();
        let options = MergeOptions::default();
        let (out, report) =
            wp_core::merge_engine::run_merge(&form, &main, selected, &options, &mut host).unwrap();
        assert_eq!(report.warnings, Vec::<String>::new());
        assert_eq!((form.merge_file_kind(), out.merge_file_kind()), (Some(MergeFileKind::Form), None));
        out
    };
    let pages = |doc: &Document| -> Vec<String> {
        layout(doc).pages.iter().map(|p| p.lines.iter().map(|l| l.text()).collect()).collect()
    };
    // What WP 8.1 makes of the same files.
    assert_eq!(pages(&run(cmd::SUBSTDATA, "more.wpd")), ["Ann-Xe", "Yo-Yo"]);
    assert_eq!(pages(&run(cmd::CHAINDATA, "more.wpd")), ["Ann-Ann", "Bob-Bob", "Cy-Cy", "Xe-Xe", "Yo-Yo"]);
    let out = run(cmd::MRGCMND, "FIELD(City)");
    assert!(has(&area(&out), &[0xDE, 0x4C]));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The line of a column border is its fifth edge, with the thickness of its line style.
#[test]
fn the_line_between_columns_has_the_style_of_the_border() {
    let border_lines = |mask: u8| {
        let mut doc = Document::new();
        let prefix = doc.ensure_wpd_prefix_mut();
        let line = |width: u16| {
            let mut data = vec![0, 0, 0x19, 0, 4, 0, 0, 0, 0, 0, 0x11, 0, 0, 0x10, 0, 1, 0x0B, 0, 0];
            data.extend(width.to_le_bytes());
            data.extend([0x10, 0, 0, 0, 0xFF, 100, 0, 0]);
            data
        };
        let thin = prefix.append_packet(9, 0x42, 1, line(0x10));
        let thick = prefix.append_packet(9, 0x42, 1, line(0x60));
        let [t, k] = [thin.to_le_bytes(), thick.to_le_bytes()];
        let mut data = vec![2, 0, t[0], t[1], k[0], k[1], 0x27, 0, 4, 0, 0, 0, 0, 0, 0x1F, 0, mask, 0];
        data.extend([0; 29]);
        let border = prefix.append_packet(9, 0x44, 1, data).to_le_bytes();
        doc.insert_columns_define(wp_core::ColumnType::Newspaper, 2, 600, None, 0x10000);
        doc.insert_token(raw(0xD2, 0x03, &[0x80, 1, border[0], border[1], 0, 0]));
        doc.insert_str("text");
        let rules = layout(&reload(&doc)).pages[0].table_rules.clone();
        rules.iter().map(|r| (r.x0_wpu, r.thickness_wpu, r.rgb)).collect::<Vec<_>>()
    };
    // Left edge and between.
    assert_eq!(border_lines(0x11), [(5100, 0x60, [0, 0, 0xFF])]);
    // Left and right edge only.
    assert_eq!(border_lines(0x03), []);
}

/// 17 commands about the screen, the keys and the watching of a merge were skipped without a
/// word; a form that uses one now gets a warning for it.
#[test]
fn skipped_merge_commands_warn() {
    let data = MergeDataSource::from_wpd_data_doc(&reload(&people(&[["Ann", "Rome"]])));
    let names = [
        "BEEP", "CANCELOFF", "CANCELON", "DISPLAYSTOP", "PROCESSON", "PROCESSOFF", "REWRITE", "STEPOFF", "STEPON",
        "FEPOFF", "FEPON", "REPEATROW", "ONCANCEL", "ONERROR", "PROMPT", "STATUSPROMPT", "WAIT",
    ];
    for name in names {
        let command = wp_core::merge_codes::merge_command_by_name(name).unwrap_or_else(|| panic!("{name}"));
        let mut form = Document::new();
        form.insert_str("Dear ");
        form.insert_merge_field("Name");
        form.insert_merge_command(command, "1");
        form.insert_str("!");
        let (merged, report) = execute_mail_merge(&reload(&form), &data, &MergeOptions::default()).unwrap();
        assert_eq!(merged.plain_text().trim_end(), "Dear Ann!", "{name}");
        assert_eq!(report.warnings.len(), 1, "{name}: {:?}", report.warnings);
        assert!(report.warnings[0].starts_with(&format!("{name} is skipped")), "{name}: {:?}", report.warnings);
    }
    // A plain form still merges without a warning.
    let mut form = Document::new();
    form.insert_merge_field("Name");
    let (_, report) = execute_mail_merge(&reload(&form), &data, &MergeOptions::default()).unwrap();
    assert_eq!(report.warnings, Vec::<String>::new());
}

/// Live WP 8.1 (docs/re/24): a form `Top`, a table with a header row, a row `FIELD(Name)` |
/// `FIELD(City)REPEATROW` and a last row gave one table: the header, one row for each record,
/// the last row, and no page break between the records.
#[test]
fn repeatrow_writes_its_row_once_for_each_record() {
    let build = |repeat: bool| {
        let mut form = Document::new();
        form.insert_str("Top\n");
        let text = |s: &str| s.chars().map(Token::Char).collect::<Vec<_>>();
        let mut city = merge_command_from_text(cmd::FIELD, "City");
        if repeat {
            city.extend(merge_command_from_text(0x20, ""));
        }
        let cells =
            [text("Name"), text("City"), merge_command_from_text(cmd::FIELD, "Name"), city, text("last"), text("row")];
        form.insert_table(2, 3, None, &cells, None);
        form
    };
    let data = people(&[["Ann", "Oslo"], ["Bob", "Rome"], ["Cy", "Bern"]]);
    let source = MergeDataSource::from_wpd_data_doc(&reload(&data));
    let (merged, report) = execute_mail_merge(&reload(&build(true)), &source, &MergeOptions::default()).unwrap();
    let rows = merged.tokens().iter().filter(|t| matches!(t, Token::RawVariable(v) if v.is_table_row())).count();
    assert_eq!(rows, 5, "{}", merged.reveal_codes_string());
    assert_eq!(text_of(&merged.tokens().iter().cloned().collect::<Vec<_>>()).matches("Top").count(), 1);
    let text = merged.plain_text();
    for word in ["Ann", "Oslo", "Bob", "Rome", "Cy", "Bern", "last", "row"] {
        assert_eq!(text.matches(word).count(), 1, "{word} in {text:?}");
    }
    assert!(text.find("Bern").unwrap() < text.find("last").unwrap());
    assert!(!merged.tokens().iter().any(|t| matches!(*t.typed(), Token::HardPage)), "no page for each record");
    assert_eq!(report.records_merged, 3);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    // Without the command every record gets the whole form on a page of its own.
    let (merged, _) = execute_mail_merge(&reload(&build(false)), &source, &MergeOptions::default()).unwrap();
    assert_eq!(merged.plain_text().matches("Top").count(), 3);
}

/// Merged in live WP 8.1 with two and three records (docs/re/24): the first REPEATROW uses all of them. What
/// follows has the values of the last record, but the last field of the data file is empty if it is asked for
/// first and the last look for a record comes after it was read. Outside a table row the command changes nothing.
#[test]
fn what_follows_a_repeated_row_has_the_last_record() {
    let field = |name: &str| merge_command_from_text(cmd::FIELD, name);
    let with_repeat = |name: &str| {
        let mut cell = field(name);
        cell.extend(merge_command_from_text(0x20, ""));
        cell
    };
    let data = people(&[["Ann", "Oslo"], ["Bob", "Rome"], ["Cy", "Bern"]]);
    let source = MergeDataSource::from_wpd_data_doc(&reload(&data));
    let merge = |cells: &[Vec<Token>], rows: usize| {
        let mut form = Document::new();
        form.insert_table(2, rows, None, cells, None);
        let (merged, _) = execute_mail_merge(&reload(&form), &source, &MergeOptions::default()).unwrap();
        let mut cells = vec![String::new()];
        for t in merged.tokens().iter().skip(merged.min_cursor()) {
            match t {
                Token::RawVariable(v) if v.is_table_row() || v.is_table_cell() => cells.push(String::new()),
                t => cells.last_mut().unwrap().extend(t.to_plain_text().filter(|c| *c != '\n')),
            }
        }
        cells.split_off(1).join("|")
    };
    let text = |s: &str| s.chars().map(Token::Char).collect::<Vec<_>>();
    let records = "Ann|Oslo|Bob|Rome|Cy|Bern";
    // One row: what follows has the last record.
    let form = [field("Name"), with_repeat("City"), field("City"), field("1")];
    assert_eq!(merge(&form, 2), format!("{records}|Bern|Cy"));
    // Two rows with the command.
    let form = [field("Name"), with_repeat("City"), field("City"), with_repeat("Name"), text("z"), field("City")];
    assert_eq!(merge(&form, 3), format!("{records}||Cy|z|"));
    // Twice in one row.
    let form = [with_repeat("Name"), with_repeat("City"), text("z"), field("City")];
    assert_eq!(merge(&form, 2), format!("{records}|z|"));
    // The last field was not read in the repeated row.
    let form = [with_repeat("Name"), text("-"), field("City"), field("City")];
    assert_eq!(merge(&form, 2), "Ann|-|Bob|-|Cy|-||Bern");
    let form = [with_repeat("Name"), text("-"), field("Name"), field("City")];
    assert_eq!(merge(&form, 2), "Ann|-|Bob|-|Cy|-|Cy|Bern");
    // Outside a table.
    let mut form = Document::new();
    form.insert_merge_field("Name");
    form.insert_merge_command(0x20, "");
    form.insert_str(" end");
    let (merged, report) = execute_mail_merge(&reload(&form), &source, &MergeOptions::default()).unwrap();
    assert_eq!(merged.plain_text(), "Ann end\nBob end\nCy end");
    assert_eq!(report.warnings.len(), 1);
}

/// Live WP 8.1 (docs/re/40): NESTMACRO and EMBEDMACRO play their macro where they stand,
/// CHAINMACRO after the last record, SYSTEM(page) gives the page of the result, and PRINT sends
/// what was made so far and goes on with an empty document.
#[test]
fn a_host_plays_the_macros_of_a_form_and_prints() {
    use wp_core::merge_engine::{play_merge_macro, MergeHost, MergeMacro};
    struct Host {
        printed: Vec<String>,
        allowed: bool,
    }
    impl MergeHost for Host {
        fn play_macro(&mut self, what: &MergeMacro, doc: &mut Document) -> Result<(), String> {
            let MergeMacro::Source(_) = what else {
                // A file: stands for one with this text.
                return play_merge_macro(std::path::Path::new("."), &MergeMacro::Source("Type (\"ZZ\")".into()), doc, None);
            };
            if self.allowed { play_merge_macro(std::path::Path::new("."), what, doc, None) } else { Err("is not allowed".into()) }
        }
        fn print(&mut self, doc: &Document) -> bool {
            self.printed.push(doc.plain_text());
            self.allowed
        }
    }
    let data = MergeDataSource::from_wpd_data_doc(&reload(&people(&[["Ann", "Rome"], ["Bob", "Oslo"]])));
    let run = |command: &str, param: &str, allowed: bool| {
        let command = wp_core::merge_codes::merge_command_by_name(command).unwrap();
        let mut form = Document::new();
        form.insert_str("A ");
        form.insert_merge_command(command, param);
        form.insert_str(" ");
        form.insert_merge_field("Name");
        let mut host = Host { printed: Vec::new(), allowed };
        let (doc, report) =
            wp_core::execute_mail_merge_with_host(&reload(&form), &data, &MergeOptions::default(), &mut host).unwrap();
        (doc.plain_text().replace('\u{c}', "|"), host.printed, report.warnings.len())
    };
    let text = |s: (String, Vec<String>, usize)| (s.0.split_whitespace().collect::<Vec<_>>().join(" "), s.2);
    assert_eq!(text(run("NESTMACRO", "zz", true)).1, 0);
    assert!(run("NESTMACRO", "zz", true).0.matches("A ZZ ").count() == 2, "{:?}", run("NESTMACRO", "zz", true));
    assert!(run("EMBEDMACRO", "Type (\"YY\")", true).0.contains("A YY Bob"));
    let refused = run("EMBEDMACRO", "Type (\"YY\")", false);
    assert!(!refused.0.contains("YY") && refused.2 == 1, "{refused:?}");
    assert!(run("CHAINMACRO", "zz", true).0.trim_end().ends_with("A  BobZZ"), "{:?}", run("CHAINMACRO", "zz", true));
    assert!(run("SYSTEM", "page", true).0.contains("A 2 Bob"), "{:?}", run("SYSTEM", "page", true));
    let (rest, printed, _) = run("PRINT", "", true);
    assert_eq!((rest.trim(), printed.len()), ("Bob", 2));
    assert!(printed[1].contains("Ann") && printed[1].trim_end().ends_with('A'), "{printed:?}");
    let (kept, _, warnings) = run("PRINT", "", false);
    assert!(kept.contains("Ann") && warnings == 1, "{kept}");
}

/// A macro that merges the form which plays it ends instead of filling the stack.
#[test]
fn a_form_and_its_macro_cannot_start_each_other_for_ever() {
    use wp_core::merge_engine::{play_merge_macro, MergeMacro};
    let dir = std::env::temp_dir().join(format!("wx_nest_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut form = Document::new();
    form.insert_str("A");
    form.insert_merge_command(wp_core::merge_codes::merge_command_by_name("NESTMACRO").unwrap(), "again");
    std::fs::write(dir.join("form.wpd"), form.to_wpd_bytes()).unwrap();
    std::fs::write(dir.join("data.wpd"), people(&[["Ann", "Rome"]]).to_wpd_bytes()).unwrap();
    let source = format!("MergeRun (FormFile!; \"{0}/form.wpd\"; DataFile!; \"{0}/data.wpd\"; ToNewDoc!)", dir.display());
    std::fs::write(dir.join("again.wcm"), wp_core::encode_wcm_bytes(&source)).unwrap();
    let mut doc = Document::new();
    play_merge_macro(&dir, &MergeMacro::File("again".into()), &mut doc, None).unwrap();
    assert!(play_merge_macro(std::path::Path::new(""), &MergeMacro::File("again".into()), &mut doc, None).is_err());
    assert!(play_merge_macro(&dir, &MergeMacro::File("..".into()), &mut doc, None).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Live WP 8.1, with the label template `buscard2.wpt` and copies of it with another size in the code.
#[test]
fn a_paper_size_ends_labels_unless_it_is_that_of_their_sheet() {
    let form = LabelPreset::Avery5160.spec().form();
    for (size, label) in [(form.sheet, true), ((8400, 10800), false)] {
        let mut doc = Document::new();
        doc.insert_labels(Some(&form));
        doc.insert_paper_size(wp_core::Wpu(size.0), wp_core::Wpu(size.1));
        doc.insert_str("Text");
        let out = layout(&reload(&doc));
        let page = &out.pages[0];
        assert_eq!((page.sheet.is_some(), page.page_width_wpu), (label, if label { form.label.0 } else { size.0 }));
    }
}

/// Live WP 8.1: a line with an empty field goes, but not if its last field is one that the data file does not have.
#[test]
fn only_fields_of_the_data_file_take_their_line_away() {
    let form = |fields: &[&str]| {
        let mut form = Document::new();
        form.insert_str("a\n");
        fields.iter().for_each(|f| form.insert_merge_field(f));
        form.insert_str("\nb");
        merge(&form, &people(&[["Bob", ""]]))
    };
    assert_eq!(form(&["City"]), "a\nb");
    assert_eq!(form(&["2"]), "a\nb");
    assert_eq!(form(&["Nobody"]), "a\n\nb");
    assert_eq!(form(&["Nobody?"]), "a\n\nb");
    assert_eq!(form(&["City", "Nobody"]), "a\n\nb");
    assert_eq!(form(&["Nobody", "City"]), "a\nb");
}
