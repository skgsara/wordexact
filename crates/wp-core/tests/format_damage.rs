//! Documents with the codes of the Format menu (docs/re/37-format-commands.md) whose bytes are
//! damaged or whose settings are extreme must be laid out, printed and saved without a panic and
//! without an endless number of pages.
//!
//! Longer run: `WE_FUZZ_CASES=3000 cargo test --release -p wp-core --test format_damage`

#[path = "support/malformed.rs"]
#[allow(dead_code)]
mod malformed;

use malformed::Rng;
use std::sync::mpsc;
use std::time::Duration;
use wp_core::border_styles::{BorderFill, BORDER_STYLES, FILL_STYLES};
use wp_core::drop_cap::DropCap;
use wp_core::line_number::LineNumbering;
use wp_core::note_options::SeparatorPlace;
use wp_core::print::DuplexMode;
use wp_core::two_sided::TwoSided;
use wp_core::typesetting::PrinterCommand;
use wp_core::*;

/// What is done with a document that was opened: pages, print, file.
fn use_document(doc: &Document) -> usize {
    let layout = layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default());
    export_postscript_document(&layout);
    export_pdf_document(&layout);
    doc.reveal_codes_string();
    Document::from_wpd_bytes(&doc.to_wpd_bytes()).expect("the saved file can be read");
    layout.pages.len()
}

/// Run `what`, and fail instead of waiting for ever.
fn in_time<T: Send + 'static>(name: &str, what: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, wait) = mpsc::channel();
    let work = std::thread::Builder::new().stack_size(8 << 20);
    let work = work.spawn(move || done.send(what()).unwrap_or(())).unwrap();
    match wait.recv_timeout(Duration::from_secs(60)) {
        Ok(out) => out,
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("{name}: no end after a minute"),
        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("{name}: {:?}", work.join().err().and_then(|e| {
            e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        })),
    }
}

fn text(words: &str) -> Vec<Token> {
    words.chars().map(Token::Char).collect()
}

/// A document with every code of the note, in text, columns, a table and a header.
fn everything() -> Document {
    let mut doc = Document::new();
    for part in 0..6u8 {
        doc.insert_str("Opening words of a paragraph that goes on for more than a single line of text. ".repeat(3).as_str());
        doc.insert_str("\n\nSecond paragraph, which the codes below are for.");
        let border = Some(&BORDER_STYLES[usize::from(part) * 5]);
        let fill = Some(&FILL_STYLES[usize::from(part) * 5 + 3]);
        let looks = BorderFill { border, fill, border_color: Some([255, 0, 0, 50]), fill_colors: Some([[0, 0, 255, 50]; 2]), ..Default::default() };
        doc.set_paragraph_border(&looks, part % 2 == 0);
        let start = doc.hard_page_start();
        doc.set_page_border(&looks, start, part % 2 == 1);
        let (border_pid, fill_pid) = looks.packets(&mut doc);
        let mut cap = DropCap { characters: part, lines: 2 + part, text_down: part % 3, border_pid, fill_pid, ..DropCap::default() };
        cap.set_margin_percent(20 * part);
        cap.set_attribute(Attribute::Italic, true);
        doc.set_drop_cap(Some(&cap));
        doc.set_line_numbering(&LineNumbering { on: part != 3, from_margin: part > 2, all_columns: true, ..LineNumbering::default() });
        doc.set_line_number_method(PageNumberMethod::from_wpd_code(part % 5).unwrap());
        doc.set_line_number(500 * u16::from(part) + 1);
        doc.set_leading(i16::from(part) * 40 - 60);
        doc.set_kerning(part % 2 == 0);
        doc.set_justification_limits(50 + u16::from(part), 300);
        doc.insert_overstrike("a/");
        doc.insert_printer_command(&PrinterCommand::Text("%x<13>".into()));
        doc.set_two_sided(TwoSided { edge: part % 4, offset_wpu: 300, duplex: DuplexMode::LongEdge }, start);
        for kind in [NoteKind::Footnote, NoteKind::Endnote] {
            let mut options = doc.note_options_at_cursor(kind);
            options.below_text = part % 2 == 0;
            options.continued_message = part % 2 == 0;
            options.restart_each_page = part % 3 == 0;
            options.keep_together_wpu = 300 * i32::from(part);
            options.separator.style = line_styles::names().nth(usize::from(part) * 5);
            options.separator.place = SeparatorPlace::from_code(part, 2000);
            doc.set_note_options(kind, &options, start);
            doc.step_note_number(kind, true);
            let words = text(&"Words of the note. ".repeat(20));
            if kind == NoteKind::Footnote { doc.insert_footnote(&words) } else { doc.insert_endnote(&words) };
        }
        let end = doc.cursor();
        doc.toggle_hidden_text(end.saturating_sub(30), end.saturating_sub(10));
        doc.set_cursor(doc.tokens().len());
        doc.insert_token(Token::HardPage);
    }
    doc.set_redline_method(RedlineMethod::MarkAlternatingMargins, '#');
    doc.set_baseline_placement(true);
    doc
}

#[test]
fn damaged_codes_of_the_format_menu_do_no_harm() {
    let seed = everything().to_wpd_bytes();
    let pages = use_document(&Document::from_wpd_bytes(&seed).unwrap());
    assert!(pages >= 6, "{pages} pages");
    let cases = std::env::var("WE_FUZZ_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(if cfg!(debug_assertions) { 20u64 } else { 60 });
    for case in 0..cases {
        let mut rng = Rng::new(case + 1);
        let mut bytes = seed.clone();
        for _ in 0..1 + rng.below(40) {
            let at = 16 + rng.below(bytes.len() - 16);
            bytes[at] = match rng.below(3) {
                0 => rng.below(256) as u8,
                1 => [0, 0xFF, 0x7F, 0x80][rng.below(4)],
                _ => bytes[at] ^ 1 << rng.below(8),
            };
        }
        let name = format!("case {case}");
        in_time(&name, move || Document::from_wpd_bytes(&bytes).ok().map(|doc| use_document(&doc)));
    }
}

/// Pages with room for one, two or three lines: a note with (continued...) messages must still end.
#[test]
fn notes_with_messages_end_on_very_short_pages() {
    for room in [1, 150, 400, 600, 800, 1000, 1300, 2000, 3000] {
        for below_text in [false, true] {
            let mut doc = Document::new();
            doc.insert_token(Token::MarginTop(Wpu(6000)));
            doc.insert_token(Token::MarginBottom(Wpu(13200 - 6000 - room)));
            let mut options = doc.note_options_at_cursor(NoteKind::Footnote);
            (options.continued_message, options.below_text) = (true, below_text);
            let start = doc.hard_page_start();
            doc.set_note_options(NoteKind::Footnote, &options, start);
            doc.insert_str("Text");
            doc.insert_footnote(&text(&"Words of a long note on a short page. ".repeat(30)));
            let pages = in_time(&format!("room {room}"), move || use_document(&doc));
            assert!(pages < 60, "room {room}: {pages} pages");
        }
    }
}

#[test]
fn extreme_drop_caps_end() {
    for (lines, characters, text_down) in [(99, 0, 99), (99, 255, 0), (1, 0, 0), (50, 3, 60)] {
        let mut doc = Document::new();
        doc.insert_str(&"Unbroken".repeat(4_000));
        doc.insert_str("\nnext");
        doc.set_cursor(doc.min_cursor());
        doc.set_drop_cap(Some(&DropCap { lines, characters, text_down, ..DropCap::default() }));
        let pages = in_time(&format!("{lines} lines, {characters} letters"), move || use_document(&doc));
        assert!(pages < 200, "{pages} pages");
    }
}
