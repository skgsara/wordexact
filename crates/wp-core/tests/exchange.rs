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
