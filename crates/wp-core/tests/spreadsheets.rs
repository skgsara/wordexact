//! Spreadsheets read for Insert > Spreadsheet/Database, and links to them.
//! `tests/exchange/sheet.fods` is our own; LibreOffice made the `.xls` and `.xlsx` from it. The
//! `.wk1` was made byte by byte, and WP 8.1 opens it.

use std::path::Path;

use wp_core::sheet_link::{self, SheetTarget};
use wp_core::spreadsheet::{formatted, general, Book, CellAlign, SheetError};
use wp_core::Document;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/exchange/");

fn book(name: &str) -> Book {
    Book::read(&std::fs::read(format!("{DIR}{name}")).unwrap()).unwrap()
}

fn texts(b: &Book, range: &str) -> Vec<Vec<String>> {
    let r = b.range(range).unwrap();
    (r.top..=r.bottom).map(|y| (r.left..=r.right).map(|x| b.cell(&r, y, x).map_or(String::new(), |c| c.text.clone())).collect()).collect()
}

#[test]
fn excel_files_show_what_excel_shows() {
    for name in ["sheet.xls", "sheet.xlsx"] {
        let b = book(name);
        assert_eq!(
            texts(&b, ""),
            [
                ["Item", "Jan", "Feb", "When"],
                ["Pens", "12", "3.50", "03/14/2026"],
                ["Café äöü", "$1,234.50", "25.6%", "31-Dec-99"],
                ["Total", "1246.50", "-1,234,567.9", "1E+20"],
                ["", "0.1", "1", "ab"],
            ],
            "{name}"
        );
        let r = b.range("").unwrap();
        assert_eq!(b.cell(&r, 0, 2).unwrap().align, CellAlign::Center, "{name}");
        assert_eq!(b.cell(&r, 1, 1).unwrap().align, CellAlign::Right);
        assert_eq!(texts(&b, "Figures"), [["12", "3.50"], ["$1,234.50", "25.6%"]], "{name}");
        assert_eq!(texts(&b, "Other!A1"), [["Second sheet"]]);
        assert_eq!(b.choices()[0].1, "A1:D5");
        assert_eq!(b.choices()[1].1, "Other!A1:A1");
    }
}

#[test]
fn lotus_files_are_read() {
    let b = book("sheet.wk1");
    assert_eq!(texts(&b, "SALES"), [["Item", "Jan", "Feb"], ["Pens", "12", "3.50"], ["Total", "$1,234.50", "2.5E-01"]]);
    assert_eq!(b.choices(), [("<Spreadsheet>".to_string(), "A1:D4".to_string()), ("SALES".into(), "A1:C3".into())]);
}

/// Excel 2, 3 and 4 wrote plain streams of records.
#[test]
fn the_first_versions_of_excel_are_read() {
    let rec = |kind: u16, body: &[u8]| [&kind.to_le_bytes()[..], &(body.len() as u16).to_le_bytes(), body].concat();
    let two = [
        rec(0x0009, &[2, 0, 0x10, 0]),
        rec(0x0004, b"\0\0\0\0\0\0\0\x05Hello"),
        [rec(0x0003, &[&[1u8, 0, 0, 0, 0, 0, 0][..], &2.5f64.to_le_bytes()].concat()), rec(0x000A, &[])].concat(),
    ]
    .concat();
    assert_eq!(texts(&Book::read(&two).unwrap(), ""), [["Hello"], ["2.5"]]);
    let four = [
        rec(0x0409, &[0, 4, 0x10, 0, 0, 0]),
        rec(0x0204, b"\0\0\0\0\0\0\x05\0Hello"),
        rec(0x027E, &[1, 0, 0, 0, 0, 0, 0x0A, 0, 0, 0]),
        // A formula whose result is a text, which stands in the record behind it.
        rec(0x0406, &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0, 0]),
        rec(0x0207, b"\x02\0ab"),
        rec(0x000A, &[]),
    ]
    .concat();
    assert_eq!(texts(&Book::read(&four).unwrap(), ""), [["Hello"], ["2"], ["ab"]]);
}

#[test]
fn text_with_separators_is_read() {
    let b = Book::read("Name;Sum\n\"Ann \"\"A\"\"; B\";1,5\nx;3\n".as_bytes()).unwrap();
    assert_eq!(texts(&b, ""), [["Name", "Sum"], ["Ann \"A\"; B", "1,5"], ["x", "3"]]);
    assert_eq!(Book::read(&[1, 2, 0, 3]), Err(SheetError::Unknown));
}

#[test]
fn numbers_take_their_formats() {
    for (v, f, text) in [
        (1234.5, "#,##0.00_);(#,##0.00)", "1,234.50"),
        (-1234.5, "#,##0.00_);(#,##0.00)", "(1,234.50)"),
        (0.0, "0;-0;\"none\"", "none"),
        (0.5, "#.##", ".5"),
        (1500000.0, "0.0,,\"M\"", "1.5M"),
        (12345.678, "0.00E+00", "1.23E+04"),
        (-3.0, "\"Loss \"0", "-Loss 3"),
        (36526.75, "yyyy-mm-dd hh:mm", "2000-01-01 18:00"),
        (36526.75, "d mmmm yy h:mm AM/PM", "1 January 00 6:00 PM"),
        (1.5, "[$€-407] 0.0", "€ 1.5"),
    ] {
        assert_eq!(formatted(v, f, false), text, "{f}");
    }
    assert_eq!((general(0.1 + 0.2), general(1e20), general(-0.0), general(1234567.0)), ("0.3".into(), "1E+20".into(), "0".into(), "1234567".into()));
}

#[test]
fn a_link_is_kept_in_the_file_and_can_be_read_again() {
    let b = book("sheet.xlsx");
    for target in [SheetTarget::Table, SheetTarget::Text, SheetTarget::MergeData] {
        let mut doc = Document::new();
        doc.insert_str("Before.");
        sheet_link::insert(&mut doc, &b, "Figures", target, Some("/data/s.xlsx")).unwrap();
        doc.insert_str("After.");
        let mut doc = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        let links = sheet_link::links(&doc);
        assert_eq!(links.len(), 1);
        assert_eq!((links[0].path.as_str(), links[0].range.as_str(), links[0].target), ("/data/s.xlsx", "Figures", target));
        assert!(doc.plain_text().contains("25.6%"));
        // The file has changed.
        sheet_link::update(&mut doc, 0, &Book::read(b"1,2\n3,4\n5,6\n").unwrap()).unwrap_err();
        assert!(doc.plain_text().contains("25.6%"), "an update that fails leaves the old cells");
        let new = Book::read(b"a,b,c\nd,NEW,f\ng,h,i\n").unwrap();
        sheet_link::change(&mut doc, 0, &new, "/data/t.csv", "B2:C3", target).unwrap();
        let text = doc.plain_text();
        assert!(text.contains("NEW") && !text.contains("25.6%") && text.contains("Before.") && text.contains("After."), "{text}");
        assert_eq!(sheet_link::links(&doc).len(), 1);
        assert_eq!(doc.reveal_codes_string().matches("[Link]").count(), 2);
    }
}

#[test]
fn a_document_cannot_make_the_program_read_from_odd_places() {
    let refused = ["//server/share/x.xls", "\\\\server\\share\\x.xls", "http://example.com/x.csv", "file:///etc/passwd", "", "/dev/zero", "/proc/self/environ"];
    for name in refused {
        assert!(sheet_link::link_file(name, None).is_err(), "{name}");
    }
    let doc = format!("{DIR}rich.docx");
    assert!(sheet_link::link_file("sheet.xls", Some(Path::new(&doc))).is_ok());
    assert!(sheet_link::load("sheet.xls", Some(Path::new(&doc))).is_ok());
    assert!(sheet_link::link_file("../exchange", Some(Path::new(&doc))).is_err(), "a directory");
}

#[test]
fn damaged_spreadsheets_do_not_panic() {
    for name in ["sheet.xls", "sheet.xlsx", "sheet.wk1"] {
        let good = std::fs::read(format!("{DIR}{name}")).unwrap();
        for n in (0..good.len()).step_by(61) {
            let _ = Book::read(&good[..n]);
        }
        let mut seed = 7u32;
        for _ in 0..600 {
            let mut b = good.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let at = (seed >> 8) as usize % b.len();
                b[at] = (seed >> 3) as u8;
            }
            let _ = Book::read(&b);
        }
    }
}

fn xlsx(sheet: &str, styles: &str, shared: &str, sheets: usize) -> Vec<u8> {
    let mut w = wp_core::exchange::zip::Writer::default();
    let all: String = (0..sheets).map(|i| format!("<sheet name='S{i}' id='r1'/>")).collect();
    w.add("xl/workbook.xml", format!("<workbook><sheets>{all}</sheets></workbook>").as_bytes());
    w.add("xl/_rels/workbook.xml.rels", b"<Relationships><Relationship Id='r1' Target='sheet1.xml'/></Relationships>");
    w.add("xl/sheet1.xml", format!("<worksheet><sheetData>{sheet}</sheetData></worksheet>").as_bytes());
    w.add("xl/styles.xml", format!("<styleSheet>{styles}</styleSheet>").as_bytes());
    w.add("xl/sharedStrings.xml", format!("<sst>{shared}</sst>").as_bytes());
    w.finish()
}

#[test]
fn a_spreadsheet_that_is_too_large_is_refused_and_not_cut() {
    use wp_core::spreadsheet::SheetError;
    // A text of a megabyte in a thousand cells; one sheet under a hundred names; too many lines.
    let text = format!("<si><t>{}</t></si>", "x".repeat(1 << 20));
    assert_eq!(Book::read(&xlsx(&"<row><c t='s'><v>0</v></c></row>".repeat(1000), "", &text, 1)), Err(SheetError::TooLarge));
    assert_eq!(Book::read(&xlsx(&"<row><c><v>1</v></c><c><v>2</v></c></row>".repeat(20_000), "", "", 100)), Err(SheetError::TooLarge));
    assert_eq!(Book::read("1,2,3\n".repeat(400_000).as_bytes()), Err(SheetError::TooLarge));
    assert!(Book::read("1,2,3\n".repeat(200_000).as_bytes()).is_ok());
}

#[test]
fn odd_rows_and_formats_of_xlsx() {
    let format = |f: &str| format!("<numFmts><numFmt numFmtId='200' formatCode='{f}'/></numFmts><cellXfs><xf numFmtId='200'/></cellXfs>");
    // A row number at the end of 32 bits, and formats longer than Excel allows.
    let rows = "<row r='4294967295'><c><v>1</v></c></row><row><c><v>2</v></c></row>";
    assert_eq!(Book::read(&xlsx(rows, "", "", 1)).unwrap().sheets[0].cells.len(), 2);
    let one = "<row><c s='0'><v>1</v></c></row>";
    assert!(Book::read(&xlsx(one, &format(&format!("0.{}E+0", "0".repeat(70_000))), "", 1)).is_ok());
    assert!(Book::read(&xlsx(&one.repeat(20_000), &format(&"y m ".repeat(50_000)), "", 1)).is_ok());
}

/// An update that cannot be done must leave what is there.
#[test]
fn a_link_that_cannot_be_read_again_stays() {
    let small = Book::read(b"1,2\n3,4\n").unwrap();
    let mut doc = Document::new();
    sheet_link::insert(&mut doc, &small, "", SheetTarget::Table, Some("x.csv")).unwrap();
    let before = doc.reveal_codes_string();
    let wide = Book::read(("1,".repeat(80) + "\n").as_bytes()).unwrap();
    assert!(sheet_link::change(&mut doc, 0, &wide, "x.csv", "", SheetTarget::Table).is_err());
    assert!(sheet_link::change(&mut doc, 0, &small, "x.csv", "nowhere", SheetTarget::Table).is_err());
    assert_eq!(doc.reveal_codes_string(), before);
    assert_eq!(sheet_link::links(&doc).len(), 1);
}
