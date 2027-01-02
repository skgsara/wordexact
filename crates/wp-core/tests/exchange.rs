//! Files of other word processors: what comes in, what goes out, and both after each other.
//! `tests/exchange/rich.fodt` is our own text; LibreOffice made the other files from it.

use wp_core::codes::Token;
use wp_core::{export_document, import_document, Document, DocumentFormat};

fn fixture(ext: &str) -> Vec<u8> {
    let at = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/exchange/rich.");
    std::fs::read(format!("{at}{ext}")).expect("fixture")
}

fn read(bytes: &[u8], format: DocumentFormat) -> Document {
    import_document(bytes, Some(format), None, None).expect("import").0
}

/// Reveal Codes of the document, notes and headers included.
fn codes(doc: &Document) -> String {
    doc.reveal_codes_string()
}

fn notes(doc: &Document) -> usize {
    doc.tokens().iter().filter(|t| matches!(t, Token::RawVariable(f) if f.group == 0xD7 && f.subgroup % 2 == 0)).count()
}

#[test]
fn every_reader_finds_the_whole_text() {
    for ext in ["doc", "docx", "rtf", "html"] {
        let bytes = fixture(ext);
        assert_eq!(wp_core::detect_format(&bytes, None), DocumentFormat::from_name(ext).unwrap());
        let doc = read(&bytes, DocumentFormat::from_name(ext).unwrap());
        let (text, shown) = (doc.plain_text(), codes(&doc));
        for part in ["First Heading", "Small Caps", "Second Level", "Hanging indent", "\u{201C}curly\u{201D}", "caf\u{e9}", "αβγ", "Inner bullet", "Wide head", "second paragraph", "Column text two", "Landscape page text."] {
            assert!(text.contains(part), "{ext}: {part} is missing in {text}");
        }
        for code in ["[Bold On]bold[Bold Off]", "[Italic On]italic[Italic Off]", "[Suprscpt On]2", "[Just:Center]", "[Just:Right]", "[Tbl Def"] {
            assert!(shown.contains(code), "{ext}: {code} is missing in {shown}");
        }
        assert_eq!(notes(&doc), 2, "{ext}");
    }
}

#[test]
fn word_and_rtf_come_back_as_they_went_out() {
    let doc = read(&fixture("doc"), DocumentFormat::Doc);
    for format in [DocumentFormat::Docx, DocumentFormat::Rtf] {
        let again = read(&export_document(&doc, format, None).unwrap(), format);
        assert_eq!(codes(&again), codes(&doc), "{format:?}");
        assert_eq!(again.tokens().len(), doc.tokens().len());
    }
    // And the same bytes for the same document.
    assert_eq!(export_document(&doc, DocumentFormat::Docx, None), export_document(&doc, DocumentFormat::Docx, None));
}

#[test]
fn files_for_old_wordperfect_are_read_again() {
    let doc = read(&fixture("docx"), DocumentFormat::Docx);
    for format in [DocumentFormat::Wp51, DocumentFormat::Wp50, DocumentFormat::Wp42] {
        let bytes = export_document(&doc, format, None).unwrap();
        assert_eq!(wp_core::detect_format(&bytes, None), format);
        let again = read(&bytes, format);
        let (text, shown) = (again.plain_text(), codes(&again));
        for part in ["First Heading", "Justified text", "caf\u{e9}", "Bullet two", "Number three", "Wide head", "second paragraph", "After the columns."] {
            assert!(text.contains(part), "{format:?}: {part} is missing in {text}");
        }
        assert!(shown.contains("[Bold On]bold[Bold Off]") && shown.contains("[Italic On]italic"), "{format:?}: {shown}");
        assert_eq!(notes(&again), 2, "{format:?}");
        assert_eq!(shown.contains("[Tbl Def"), format == DocumentFormat::Wp51);
    }
}

#[test]
fn text_has_an_end_for_every_line_or_every_paragraph() {
    let doc = read(b"<p>One paragraph that is long enough to need more than a single line of sixty-five letters.</p><p align=center>Mitte \xC3\xA9</p>", DocumentFormat::Html);
    let out = |f| String::from_utf8_lossy(&export_document(&doc, f, None).unwrap()).to_string();
    let lines = out(DocumentFormat::AsciiText);
    assert!(lines.lines().all(|l| l.len() <= 65) && lines.lines().filter(|l| !l.is_empty()).count() == 3, "{lines}");
    assert!(lines.contains("                             Mitte e"), "{lines}");
    let generic = out(DocumentFormat::AsciiGeneric);
    assert!(generic.contains("more than a single line of sixty-five letters.\n"), "{generic}");
    let latin = export_document(&doc, DocumentFormat::LatinText, None).unwrap();
    assert!(latin.contains(&0xE9));
}

#[test]
fn delimited_text_becomes_merge_data_and_goes_back() {
    let text = b"\"Name\",\"City\"\n\"Ann \"\"A\"\" B\",\"Oslo\"\n";
    let doc = read(text, DocumentFormat::AsciiDelimited);
    assert!(codes(&doc).contains("ENDFIELD") && codes(&doc).contains("ENDRECORD"), "{}", codes(&doc));
    assert_eq!(export_document(&doc, DocumentFormat::AsciiDelimited, None).unwrap(), text);
}

#[test]
fn line_ends_may_belong_to_the_lines() {
    let doc = read(b"first line\nsecond line\n\nnew paragraph\n  another\n", DocumentFormat::JoinedText);
    let text = doc.plain_text();
    assert!(text.starts_with("first line second line\n") && text.contains("new paragraph\n"), "{text:?}");
}

#[test]
fn wordstar_files_are_read() {
    let file = b".he Title #\x0D\x0A.lm 11\x0D\x0A\x02Bol\xE4\x02 \x13lin\xE5\x13 tha\xF4\x8D\x0Agoe\xF3\xA0\xA0o\xEE\x0D\x0A.pa\x0D\x0A\x1B\x82\x1C las\xF4 wor\xE4\x8D\x0A\x0D\x0A\x1A\x1A";
    assert_eq!(wp_core::detect_format(file, Some(std::path::Path::new("letter.ws"))), DocumentFormat::WordStar);
    let doc = read(file, DocumentFormat::WordStar);
    let (text, shown) = (doc.plain_text(), codes(&doc));
    assert!(text.contains("Bold line that goes on\n"), "{text:?}");
    assert!(text.contains("\u{e9} last word"), "{text:?}");
    assert!(shown.contains("[Bold On]Bold[Bold Off]") && shown.contains("[Header A]") && shown.contains("[HPg]"), "{shown}");
}

/// A zip file of a few kilobytes that unpacks to gigabytes is refused or cut, not unpacked.
#[test]
fn a_zip_bomb_does_not_fill_the_memory() {
    use wp_core::exchange::zip::Writer;
    let mut w = Writer::default();
    w.add("[Content_Types].xml", b"<Types/>");
    w.add("word/document.xml", &vec![b' '; 300 << 20]);
    let bytes = w.finish();
    assert!(bytes.len() < 1 << 20);
    let _ = import_document(&bytes, Some(DocumentFormat::Docx), None, None);
}

fn through(doc: &Document, format: DocumentFormat) -> Document {
    read(&export_document(doc, format, None).unwrap(), format)
}

/// In WP 4.2 a letter stands between two bytes E1, a note between E2 and a header between D1. The
/// letters \u{e1}, \u{e2} and \u{d1} have the same numbers, and WP 8.1 writes them all the same.
#[test]
fn letters_of_wp42_with_the_number_of_their_own_code() {
    let mut doc = Document::new();
    doc.insert_str("A\u{f1}os \u{e1} \u{e2} \u{d1} \u{c0} end");
    doc.insert_footnote(&[Token::Char('\u{e2}'), Token::Char('\u{d1}'), Token::Char('\u{e1}'), Token::Char('x')]);
    doc.insert_str(" after");
    let again = through(&doc, DocumentFormat::Wp42);
    assert_eq!(again.plain_text(), "A\u{f1}os \u{e1} \u{e2} \u{d1} \u{c0} end after");
    let flow = wp_core::exchange::flow::of_document(&again);
    let note = format!("{:?}", flow.blocks);
    assert!(note.contains("\u{e2}\u{d1}\u{e1}x"), "{note}");
}

/// Text outside the table was left out. WP writes all of it.
#[test]
fn delimited_text_has_the_whole_document() {
    let html = "<p>Before</p><table><tr><td>a</td><td>b \"c\"</td></tr></table><p>After</p>";
    let doc = read(html.as_bytes(), DocumentFormat::Html);
    let out = String::from_utf8(export_document(&doc, DocumentFormat::AsciiDelimited, None).unwrap()).unwrap();
    assert_eq!(out, "\"Before\"\n\"a\",\"b \"\"c\"\"\"\n\"After\"\n");
}

/// Cell edges out of order, and more cells than edges: no panic, and no text goes.
#[test]
fn rtf_tables_with_damaged_edges_keep_their_text() {
    let joined = b"{\\rtf1\\trowd\\cellx2000\\clvmrg\\cellx1000\\clvmrg\\cellx3000 one\\cell two\\cell three\\cell four\\cell\\row after\\par}";
    let text = read(joined, DocumentFormat::Rtf).plain_text();
    for word in ["one", "two", "three", "four", "after"] {
        assert!(text.contains(word), "{word} in {text}");
    }
}

/// A few bytes that stand for very many cells, paragraphs, elements or letters.
#[test]
fn small_files_do_not_become_huge() {
    let mut rows = b"{\\rtf1\\trowd".to_vec();
    (1..=64).for_each(|k| rows.extend(format!("\\cellx{}", k * 100).bytes()));
    rows.extend(b"\\cell\\row".repeat(100_000));
    let flow = wp_core::exchange::rtf_in::read(&rows).unwrap();
    let cells: usize = flow.blocks.iter().map(|b| match b {
        wp_core::exchange::Block::Table(t) => t.rows.iter().map(|r| r.cells.len()).sum(),
        _ => 0,
    }).sum();
    assert!(cells < 1_200_000, "{cells}");

    use wp_core::exchange::zip::Writer;
    let mut w = Writer::default();
    w.add("word/document.xml", format!("<document><body>{}</body></document>", "<p/>".repeat(6_000_000)).as_bytes());
    assert!(import_document(&w.finish(), Some(DocumentFormat::Docx), None, None).is_err(), "half of it would look like the whole");
}

/// Each of these took time by the square of its length.
#[test]
fn html_with_many_scripts() {
    let page = format!("<p>start{}<p>end", "<script>x</SCRIPT ><svg><path/></svg>".repeat(60_000));
    assert_eq!(read(page.as_bytes(), DocumentFormat::Html).plain_text().trim_end(), "start\nend");
}

/// Old pages have FONT elements that never end. After 400 of them a table took the text with it.
#[test]
fn html_with_many_open_elements_keeps_its_text() {
    let page = format!("<p>start {}<table><tr><td>cell<td>two</table><p>after", "<p><font color=red>t ".repeat(600));
    let text = read(page.as_bytes(), DocumentFormat::Html).plain_text();
    assert_eq!(text.matches('t').count() - "start cell two after".matches('t').count(), 600);
    assert!(text.starts_with("start") && text.contains("cell") && text.contains("two") && text.contains("after"));
}

#[test]
fn an_address_keeps_what_looks_like_an_entity() {
    let doc = read(b"<p>&copy <a href=\"http://example.com/?a=1&copy=2&amp;sect=3\">x</a>", DocumentFormat::Html);
    let out = String::from_utf8(export_document(&doc, DocumentFormat::Html, None).unwrap()).unwrap();
    assert!(out.contains("?a=1&amp;copy=2&amp;sect=3") && out.contains('\u{a9}'), "{out}");
}

/// A comment of the document is one of the page; no hyphens in it may end it.
#[test]
fn comments_cannot_leave_their_place_in_html() {
    let page = "<?xml version='1.0'?><document><body><p><r><t>text</t></r><r><commentReference id='1'/></r></p></body></document>";
    let mut w = wp_core::exchange::zip::Writer::default();
    w.add("word/document.xml", page.as_bytes());
    w.add("word/comments.xml", b"<comments><comment id='1'><p><r><t>a---&gt;&lt;script&gt;b--&gt;c-d</t></r></p></comment></comments>");
    let doc = read(&w.finish(), DocumentFormat::Docx);
    let out = String::from_utf8(export_document(&doc, DocumentFormat::Html, None).unwrap()).unwrap();
    let inside = out.split("<!-- ").nth(1).unwrap().split(" -->").next().unwrap();
    assert!(!inside.contains("--") && inside.contains("c-d") && inside.contains("script"), "{out}");
}

/// Links in notes went out without their address.
#[test]
fn links_in_notes_are_written_to_docx() {
    let page = "<p>text<a href=\"#fn1\">1</a></p><section class=\"notes\"><div id=\"fn1\">See <a href=\"http://example.com/\">there</a></div></section>";
    let doc = read(page.as_bytes(), DocumentFormat::Html);
    let bytes = export_document(&doc, DocumentFormat::Docx, None).unwrap();
    let zip = wp_core::exchange::zip::Archive::open(&bytes).unwrap();
    let rels = String::from_utf8(zip.file("word/_rels/footnotes.xml.rels").expect("relations of the notes")).unwrap();
    assert!(rels.contains("http://example.com/"), "{rels}");
}

/// The page number stood only in the headers of right pages.
#[test]
fn page_numbers_beside_headers_of_left_pages() {
    use wp_core::codes::{HeaderFooterKind, HeaderFooterOccurrence, PageNumberPosition};
    let mut doc = Document::new();
    doc.insert_page_number_position(PageNumberPosition::BottomCenter);
    doc.insert_header_footer(HeaderFooterKind::FooterA, HeaderFooterOccurrence::Even, &[Token::Char('L')]);
    doc.insert_str("text");
    let flow = wp_core::exchange::flow::of_document(&doc);
    let even = flow.blocks.iter().find_map(|b| match b {
        wp_core::exchange::Block::Section(s) => s.footers.even.clone(),
        _ => None,
    });
    assert!(format!("{even:?}").contains("PageNumber"), "{even:?}");
}

/// `Page 3` in the format of the page numbers keeps its words.
#[test]
fn formatted_page_numbers_keep_their_text() {
    let mut doc = Document::new();
    doc.insert_page_number_format("Page [Pg #] of [Tot Pages #]");
    doc.insert_tokens(&wp_core::InlineNumberKind::FormattedPage.tokens());
    doc.insert_str(" end");
    let text = format!("{:?}", wp_core::exchange::flow::of_document(&doc).blocks);
    for part in ["Page ", "PageNumber", " of ", "PageCount", " end"] {
        assert!(text.contains(part), "{part:?} in {text}");
    }
    assert!(!text.contains('1') || !text.contains("\"1"), "the cached number is not used: {text}");
}

/// A section with a first page of its own and no header for it has that of the section before.
#[test]
fn docx_sections_go_on_with_the_first_header() {
    let header = |t: &str| format!("<hdr><p><r><t>{t}</t></r></p></hdr>");
    let mut w = wp_core::exchange::zip::Writer::default();
    w.add("word/document.xml", b"<document><body><p><pPr><sectPr><headerReference type='default' id='r1'/><headerReference type='first' id='r2'/><titlePg/></sectPr></pPr><r><t>one</t></r></p><p><r><t>two</t></r></p><sectPr><titlePg/></sectPr></body></document>");
    w.add("word/_rels/document.xml.rels", b"<Relationships><Relationship Id='r1' Target='h1.xml'/><Relationship Id='r2' Target='h2.xml'/></Relationships>");
    w.add("word/h1.xml", header("usual").as_bytes());
    w.add("word/h2.xml", header("first").as_bytes());
    let flow = wp_core::exchange::docx_in::read(&w.finish()).unwrap();
    let firsts: Vec<String> = flow.blocks.iter().filter_map(|b| match b {
        wp_core::exchange::Block::Section(s) => Some(wp_core::exchange::Block::plain_text(s.headers.first.as_ref()?)),
        _ => None,
    }).collect();
    assert_eq!(firsts, ["first\n", "first\n"]);
}

/// Letters of modern Greek were saved as question marks.
#[test]
fn greek_letters_with_accents_are_kept_in_files_of_wordperfect() {
    let mut doc = Document::new();
    doc.insert_str("Ελλάδα Ώρα ϊ ΰ");
    let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap().plain_text();
    assert!(again.starts_with("Ελλάδα Ώρα ϊ"), "{again}");
}

/// WP 8.1 writes a date into a WP 4.2 file as a format of 30 bytes between two bytes EB.
#[test]
fn dates_of_wp42_are_read() {
    let mut file = b"\xCB\x0A\x01\xF1\x01\xCBDate: \xEB3 1, 4".to_vec();
    file.resize(file.len() + 24, 0);
    file.extend(b"\xEB end\n");
    let doc = read(&file, DocumentFormat::Wp42);
    let text = doc.plain_text();
    let words: Vec<&str> = text.split_whitespace().collect();
    assert!(words.len() == 5 && words[1].starts_with(char::is_uppercase) && words[3].parse::<u32>().is_ok_and(|y| y > 2000), "{text:?}");
    assert!(codes(&doc).contains("[Date"), "{}", codes(&doc));
}

/// Page numbers in a Word file that are beyond the end of the memory of a 32-bit machine.
#[test]
fn places_at_the_end_of_32_bits_are_not_read() {
    let good = fixture("doc");
    let ole = wp_core::exchange::ole::Ole::open(&good).unwrap();
    let main = ole.stream("WordDocument").unwrap();
    let table = ole.stream("1Table").or_else(|| ole.stream("0Table")).unwrap();
    let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as usize;
    // The tables of pages with the properties of characters and paragraphs, whose last four bytes are a page.
    for pair in [12, 13] {
        let (at, len) = (word(&main, 154 + 8 * pair), word(&main, 158 + 8 * pair));
        let entry = &table[at..at + len];
        let place = good.windows(len).position(|w| w == entry).unwrap() + len - 4;
        for page in [0x7F_FFFFu32, 0xFF_FFFF, u32::MAX] {
            let mut bad = good.clone();
            bad[place..place + 4].copy_from_slice(&page.to_le_bytes());
            assert!(read(&bad, DocumentFormat::Doc).plain_text().contains("First Heading"));
        }
    }
}
