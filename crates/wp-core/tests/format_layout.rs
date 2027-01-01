//! Layout of the codes of the Format menu in cells, columns, headers and notes. The distances are
//! those of pages printed by WP 8.1 (docs/re/35-format-commands.md): a frame of the style Single
//! takes 16 for its line and 33 for space above and below its text.

use wp_core::border_styles::{BorderFill, BorderStyle, FillStyle};
use wp_core::drop_cap::DropCap;
use wp_core::line_number::LineNumbering;
use wp_core::*;

const FRAME: i32 = 49;

fn pages(doc: &Document) -> Vec<PageLayout> {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default()).pages.iter().map(|p| PageLayout::clone(p)).collect()
}

fn looks(border: &str, fill: &str) -> BorderFill {
    BorderFill { border: BorderStyle::by_name(border), fill: FillStyle::by_name(fill), ..BorderFill::default() }
}

fn chars(text: &str) -> Vec<Token> {
    text.chars().map(Token::Char).collect()
}

/// Put the cursor before the first letter `c`.
fn to(doc: &mut Document, c: char) {
    let at = (0..doc.tokens().len()).find(|&i| doc.tokens()[i] == Token::Char(c)).unwrap();
    doc.set_cursor(at);
}

/// Top of the line with the letter `c`, and its left end.
fn place(page: &PageLayout, c: char) -> (i32, i32) {
    let lines = page.lines.iter().find(|l| l.glyphs.iter().any(|g| g.ch == c)).unwrap();
    (lines.y_top_wpu, lines.glyphs[0].x_wpu)
}

/// A Paragraph Border code, whose styles are in `doc`.
fn border_token(doc: &mut Document, border: &str) -> Token {
    let mut other = doc.clone();
    other.set_paragraph_border(&looks(border, ""), false);
    *doc = other;
    let at = (0..doc.tokens().len())
        .find(|&i| matches!(&doc.tokens()[i], Token::RawVariable(rv) if (rv.group, rv.subgroup) == (0xD3, 0x0F)));
    let at = at.unwrap();
    let token = doc.tokens()[at].clone();
    doc.remove_code(at);
    token
}

#[test]
fn a_frame_in_a_cell_makes_room_and_goes_on_in_the_cells_and_text_behind_it() {
    let build = |framed: bool| {
        let mut doc = Document::new();
        doc.insert_table(2, 2, None, &[chars("a"), chars("b"), chars("c"), chars("d")], None);
        doc.insert_str("z");
        to(&mut doc, 'a');
        if framed {
            doc.set_paragraph_border(&looks("Single", "10% Fill"), false);
        }
        pages(&doc).remove(0)
    };
    let (plain, framed) = (build(false), build(true));
    for (c, more) in [('a', FRAME), ('b', FRAME), ('c', 3 * FRAME), ('d', 3 * FRAME), ('z', 5 * FRAME)] {
        assert_eq!(place(&framed, c).0 - place(&plain, c).0, more, "{c}");
    }
    assert_eq!(framed.table_fills.len(), 5);
}

#[test]
fn a_frame_ends_above_a_table_and_starts_again_below() {
    let build = |border: &str| {
        let mut doc = Document::new();
        doc.insert_str("x\n");
        doc.insert_table(1, 1, None, &[chars("a")], None);
        doc.insert_str("z");
        to(&mut doc, 'x');
        if !border.is_empty() {
            doc.set_paragraph_border(&looks(border, ""), false);
        }
        pages(&doc).remove(0)
    };
    let (plain, framed) = (build(""), build("Single"));
    for (c, more) in [('x', FRAME), ('a', 3 * FRAME), ('z', 5 * FRAME)] {
        assert_eq!(place(&framed, c).0 - place(&plain, c).0, more, "{c}");
    }
}

#[test]
fn frames_in_headers_and_notes() {
    let mut doc = Document::new();
    let code = border_token(&mut doc, "Single");
    let framed: Vec<Token> = std::iter::once(code).chain(chars("words")).collect();
    let text_top = |body: &[Token]| {
        let mut doc = doc.clone();
        doc.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, body);
        doc.insert_str("z");
        pages(&doc).remove(0)
    };
    let (plain, with) = (text_top(&chars("words")), text_top(&framed));
    assert_eq!(place(&with, 'z').0 - place(&plain, 'z').0, 2 * FRAME);
    let boxes = |p: &PageLayout| p.graphics_boxes.iter().map(|b| b.border_rules.len()).sum::<usize>();
    assert_eq!((boxes(&with), boxes(&plain)), (4, 0));
    doc.insert_str("z");
    // In a note WP ends the line with the number in front of the code.
    doc.insert_footnote(&[&[Token::HardReturn], &framed[..]].concat());
    assert_eq!(boxes(&pages(&doc)[0]), 4);
}

#[test]
fn balanced_columns_have_their_own_frames() {
    let mut doc = Document::new();
    doc.insert_columns_define(ColumnType::BalancedNewspaper, 2, 600, None, 0x1_0000);
    doc.insert_str("a\nb\nc\nd");
    to(&mut doc, 'a');
    doc.set_paragraph_border(&looks("Single", "10% Fill"), false);
    let page = pages(&doc).remove(0);
    let tops: Vec<(i32, i32)> = page.table_fills.iter().map(|f| (f.x_wpu, f.y_wpu)).collect();
    assert_eq!((tops.len(), tops[0].1, tops[1].1), (2, 1200, 1200), "{tops:?}");
    assert_eq!((place(&page, 'a').0, place(&page, 'c').0), (1200 + FRAME, 1200 + FRAME));
    assert!(tops[1].0 > 5000);
}

#[test]
fn each_paragraph_in_a_frame_has_its_own_margins() {
    let mut doc = Document::new();
    doc.insert_str("a\nb");
    doc.set_paragraph_format(&format_codes::ParagraphFormatSpec { left_adjust_wpu: 600, ..Default::default() });
    to(&mut doc, 'a');
    doc.set_paragraph_border(&looks("Single", "10% Fill"), false);
    let lefts: Vec<i32> = pages(&doc)[0].table_fills.iter().map(|f| f.x_wpu).collect();
    assert_eq!(lefts, [1200 - FRAME, 1800 - FRAME]);
}

#[test]
fn notes_in_hidden_text_do_not_count() {
    let mut doc = Document::new();
    doc.insert_str("a");
    doc.insert_footnote(&chars("hidden"));
    let end = doc.cursor();
    doc.insert_str("b");
    doc.insert_footnote(&chars("seen"));
    doc.set_hidden_text(0, end, true);
    let numbers = |doc: &Document| -> String {
        let page = pages(doc).remove(0);
        page.lines.iter().chain(&page.footnote_lines).map(|l| l.text() + "|").collect()
    };
    assert_eq!(numbers(&doc), "b1|1 seen|");
    // The same number stands in the file, behind the code of the note.
    let digits = |doc: &Document| -> String {
        doc.tokens().iter().filter_map(|t| if let Token::Char(c @ '0'..='9') = t { Some(*c) } else { None }).collect()
    };
    assert!(digits(&doc).ends_with('1'), "{}", digits(&doc));
    doc.show_hidden_text(true);
    assert_eq!(numbers(&doc), "a1b2|1 hidden|2 seen|");
    assert_eq!(digits(&doc), "12");
}

#[test]
fn hiding_text_that_starts_at_a_hidden_code_shows_it_again() {
    let mut doc = Document::new();
    doc.insert_str("one two");
    doc.set_hidden_text(0, 3, true);
    let start = doc.min_cursor();
    // The selection takes in both codes.
    doc.set_hidden_text(start, start + 5, false);
    assert_eq!(doc.reveal_codes_string(), "one two");
}

#[test]
fn endnotes_have_no_line_numbers() {
    let build = |empty_end: bool, count_blank_lines: bool| {
        let mut doc = Document::new();
        doc.set_line_numbering(&LineNumbering { on: true, count_blank_lines, ..LineNumbering::default() });
        doc.insert_str("a");
        doc.insert_endnote(&chars(&"words of the note ".repeat(20)));
        doc.insert_str(if empty_end { "\nb\n" } else { "\nb" });
        pages(&doc)[0].line_numbers.iter().map(|l| l.text()).collect::<Vec<_>>()
    };
    assert_eq!(build(false, true), ["1", "2"]);
    // The empty line that the notes start on has one.
    assert_eq!(build(true, true), ["1", "2", "3"]);
    assert_eq!(build(true, false), ["1", "2"]);
}

#[test]
fn the_last_leading_of_a_cell_or_page_takes_no_room() {
    let table = |leading: i16| {
        let mut doc = Document::new();
        doc.set_leading(leading);
        doc.insert_table(1, 2, None, &[chars("a"), chars("b")], None);
        doc.insert_str("z");
        place(&pages(&doc)[0], 'z').0
    };
    assert_eq!(table(0), table(150));
    // 27 lines end 60 below the foot of the page with their leading, 120 above it without.
    let line = FallbackMetrics.line_metrics_wpu(&FontStyle::default()).line_height_wpu;
    let leading = (10_860 - 27 * line) / 27;
    let mut doc = Document::new();
    doc.set_leading(leading as i16);
    doc.insert_str(&"x\n".repeat(40));
    assert_eq!(pages(&doc)[0].lines.len(), 27);
}

#[test]
fn the_part_of_a_drop_cap_in_the_margin_counts_from_its_first_letter() {
    let left = |characters: u8, percent: u8, border: &str, lines: u8| {
        let mut doc = Document::new();
        doc.insert_token(Token::MarginLeft(Wpu(3600)));
        doc.insert_str(&"Theme of the text here ".repeat(20));
        let mut cap = DropCap { characters, lines, ..DropCap::default() };
        cap.set_margin_percent(percent);
        cap.set_looks(&mut doc, &looks(border, ""));
        doc.set_drop_cap(Some(&cap));
        pages(&doc)[0].lines[0].glyphs[0].x_wpu
    };
    assert_eq!(left(1, 50, "", 3), left(3, 50, "", 3));
    assert_eq!(left(1, 50, "Single", 3), left(0, 50, "Single", 3));
    // The space in the frame is a tenth of its height: 5 lines are 1077 high in WP, 3 are 629.
    let metrics = FallbackMetrics.line_metrics_wpu(&FontStyle::default());
    let side = |n: i32| ((metrics.ascender_wpu + (n - 1) * metrics.line_height_wpu) + 20) / 40 * 4;
    assert_eq!(left(1, 0, "Single", 3) - 3600, 16 + side(3));
    assert_eq!(left(1, 0, "Single", 5) - 3600, 16 + side(5));
    // No letter stands left of the place the printer reaches.
    assert_eq!(left(1, 100, "", 40), 360);
}

#[test]
fn a_page_has_one_border_and_other_styles_stay() {
    let mut doc = Document::new();
    doc.insert_str("a");
    doc.insert_token(Token::HardPage);
    doc.insert_str("b");
    to(&mut doc, 'a');
    let start = doc.hard_page_start();
    doc.set_page_border(&looks("Single", ""), start, true);
    doc.set_page_border(&looks("Double", "10% Fill"), start, false);
    assert_eq!(doc.page_border_at_cursor(), looks("Double", "10% Fill"));
    // The Delay code of the first one is gone too, so that the second page has the border.
    for page in pages(&doc) {
        assert_eq!(page.graphics_boxes.iter().map(|b| b.border_rules.len()).sum::<usize>(), 8);
    }
    assert_eq!(doc.reveal_codes_string().matches("Pg Border").count(), 1, "{}", doc.reveal_codes_string());
    // A border WP's list does not have stays when something else of a drop cap changes.
    let mut cap = DropCap { border_pid: 77, fill_pid: 78, ..DropCap::default() };
    cap.set_looks(&mut doc, &BorderFill::default());
    assert_eq!((cap.border_pid, cap.fill_pid), (77, 78));
    cap.set_looks(&mut doc, &looks("Single", ""));
    assert!(cap.border_pid != 77 && cap.fill_pid == 78);
}

#[test]
fn a_printer_command_reads_only_ordinary_files_and_only_for_the_printer() {
    use wp_core::typesetting::PrinterCommand;
    for name in ["/dev/zero", "/dev/stdin", "/", "no such file"] {
        assert_eq!(PrinterCommand::File(name.into()).bytes(), None, "{name}");
    }
    let mut doc = Document::new();
    let command = PrinterCommand::File("no such file".into());
    doc.insert_printer_command(&command);
    doc.insert_str("a");
    assert_eq!(pages(&doc)[0].printer_commands.iter().map(|c| &c.1).collect::<Vec<_>>(), [&command]);
}

#[test]
fn the_page_break_wp_notes_in_an_endnote_is_no_line() {
    // Headers and notes are laid out by the same code.
    let note = |with: bool| {
        let mut doc = Document::new();
        let mark = Token::RawVariable(RawVariableFunction::new(0xD0, 0x1C, vec![0, 15, 0]));
        let body: Vec<Token> = with.then_some(mark).into_iter().chain(chars("words")).collect();
        doc.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &body);
        pages(&doc)[0].header_lines.iter().map(|l| (l.y_top_wpu, l.text())).collect::<Vec<_>>()
    };
    assert_eq!(note(true), note(false));
}

#[test]
fn a_centered_page_takes_its_fills_along() {
    let mut doc = Document::new();
    doc.insert_center_page(CenterPageMode::CurrentOn);
    doc.insert_str("a");
    doc.set_paragraph_border(&looks("Single", "Waves"), false);
    let page = pages(&doc).remove(0);
    let fill = page.graphics_boxes.iter().find(|b| b.fill_pattern.is_some()).unwrap();
    assert_eq!(fill.y_wpu, page.lines[0].y_top_wpu - FRAME);
}

#[test]
fn options_of_notes_go_to_the_page_also_in_a_document_never_saved() {
    let mut doc = Document::new();
    doc.insert_str("one");
    doc.insert_token(Token::HardPage);
    doc.insert_str("two");
    let mut options = doc.note_options_at_cursor(NoteKind::Footnote);
    options.separator.style = Some("Double");
    let start = doc.hard_page_start();
    doc.set_note_options(NoteKind::Footnote, &options, start);
    assert!(doc.reveal_codes_string().ends_with("one[HPg][Footnote Sep Ln]two"), "{}", doc.reveal_codes_string());
}

#[test]
fn every_command_can_be_undone() {
    type Edit = fn(&mut Document);
    let edits: [(&str, Edit); 12] = [
        ("hidden text shown", |d| d.show_hidden_text(true)),
        ("redline method", |d| d.set_redline_method(RedlineMethod::MarkLeftMargin, '#')),
        ("default font", |d| d.set_initial_font("Helve-WP", 900)),
        ("baseline", |d| d.set_baseline_placement(true)),
        ("hide", |d| d.set_hidden_text(0, 6, true)),
        ("initial codes", |d| {
            d.set_initial_codes(&[Token::MarginLeft(Wpu(2400))]);
        }),
        ("page border", |d| d.set_page_border(&looks("Triple", "Waves"), 0, true)),
        ("paragraph border", |d| d.set_paragraph_border(&looks("Shadow", "5% Fill"), true)),
        ("drop cap", |d| d.set_drop_cap(Some(&DropCap::default()))),
        ("line numbers", |d| d.set_line_numbering(&LineNumbering { on: true, ..LineNumbering::default() })),
        ("note options", |d| {
            let mut options = d.note_options_at_cursor(NoteKind::Footnote);
            (options.below_text, options.separator.style) = (true, Some("Triple 1"));
            d.set_note_options(NoteKind::Footnote, &options, 0);
        }),
        ("printer command", |d| d.insert_printer_command(&typesetting::PrinterCommand::Text("x".into()))),
    ];
    for saved in [false, true] {
        for (name, edit) in &edits {
            let mut doc = Document::new();
            doc.insert_str("words\nof the text");
            doc.insert_footnote(&chars("note"));
            if saved {
                doc = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
            }
            to(&mut doc, 'f');
            let before = (doc.reveal_codes_string(), pages(&doc), doc.to_wpd_bytes());
            let mut undo = UndoLog::new(10, 1 << 20);
            doc.begin_undo_capture();
            edit(&mut doc);
            undo.push(doc.finish_undo_capture(None, None).unwrap_or_else(|| panic!("{name}: nothing to undo")));
            let after = (doc.reveal_codes_string(), pages(&doc), doc.to_wpd_bytes());
            assert!(before.2 != after.2, "{name} changes nothing");
            undo.undo(&mut doc, &mut None);
            assert!((doc.reveal_codes_string(), pages(&doc), doc.to_wpd_bytes()) == before, "{name}, saved {saved}: undo");
            undo.redo(&mut doc, &mut None);
            assert!((doc.reveal_codes_string(), pages(&doc), doc.to_wpd_bytes()) == after, "{name}, saved {saved}: redo");
        }
    }
}

#[test]
fn the_caret_at_the_end_of_a_cell_is_as_high_as_its_line() {
    let mut doc = Document::new();
    doc.set_leading(150);
    doc.insert_table(1, 2, None, &[chars("a"), chars("b")], None);
    to(&mut doc, 'b');
    let options = LayoutOptions::default();
    let full = layout_document_pages(&doc, &FallbackMetrics, &options);
    let caret = full.cursor.unwrap().cursor;
    assert_eq!(caret.line_height_wpu, full.pages[0].lines[caret.line_index].line_height_wpu);
}
