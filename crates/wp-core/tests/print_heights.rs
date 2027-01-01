//! Heights that were wrong until they were compared with live WP 8.1's print: text behind placed endnotes,
//! rows of columns with a line spacing, a line spacing in the middle of a line, and boxes of a footer
//! (docs/re/39-editing-selections.md, section 13).

use wp_core::{
    layout_document_pages, BoxAnchor, ColumnType, Document, DocumentLayout, FallbackMetrics, GraphicsBoxDef,
    HeaderFooterKind, HeaderFooterOccurrence, InlineNumberKind, LayoutLine, LayoutOptions, NoteKind, RawVariableFunction, Token,
};

fn lay(doc: &Document) -> DocumentLayout {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default())
}

fn chars(text: &str) -> Vec<Token> {
    text.chars().map(Token::Char).collect()
}

fn top(lines: &[LayoutLine], text: &str) -> i32 {
    lines.iter().find(|l| l.text().ends_with(text)).unwrap_or_else(|| panic!("no {text}")).y_top_wpu
}

#[test]
fn text_goes_on_right_below_placed_endnotes() {
    let mut doc = Document::new();
    let mut options = doc.note_options_at_cursor(NoteKind::Footnote);
    options.below_text = true;
    doc.set_note_options(NoteKind::Footnote, &options, doc.hard_page_start());
    doc.insert_str("one");
    doc.insert_footnote(&chars("foot"));
    doc.insert_endnote(&chars("end"));
    doc.insert_str(" x\ntwo\n");
    doc.insert_endnote_placement(false);
    doc.insert_str("after\nmore");
    let page = lay(&doc).pages[0].clone();
    let line = page.lines[0].line_height_wpu;
    assert_eq!(top(&page.lines, "after") - top(&page.endnote_lines, "end"), line);
    // 624 below the text in WP with lines of 224: no line is left free for the endnotes above it.
    assert_eq!(top(&page.footnote_lines, "foot") - top(&page.lines, "more"), 400 + line);
}

#[test]
fn the_space_between_rows_of_columns_follows_the_line_spacing() {
    let second = |spacing: f64| {
        let mut doc = Document::new();
        doc.insert_line_spacing(spacing);
        doc.insert_columns_define(ColumnType::Parallel, 2, 600, None, 65_536);
        for (i, text) in ["left", "right", "second", "last"].iter().enumerate() {
            if i > 0 {
                doc.insert_column_break();
            }
            doc.insert_str(text);
        }
        let page = lay(&doc).pages[0].clone();
        top(&page.lines, "second") - top(&page.lines, "left")
    };
    let line = second(1.0) / 2;
    assert_eq!(second(1.5), 3 * line);
    assert_eq!(second(2.0), 4 * line);
}

#[test]
fn a_line_spacing_holds_for_the_line_it_stands_in() {
    let mut doc = Document::new();
    doc.insert_str("a\nb");
    let code = {
        let mut other = Document::new();
        other.insert_line_spacing(2.0);
        other.tokens().iter().find(|t| matches!(t, Token::RawVariable(v) if v.group == 0xD3)).unwrap().clone()
    };
    doc.insert_token(code);
    doc.insert_str(" c\nd\ne");
    let tops: Vec<i32> = lay(&doc).pages[0].lines.iter().map(|l| l.y_top_wpu).collect();
    let line = tops[1] - tops[0];
    assert_eq!(tops, [1200, 1200 + line, 1200 + 3 * line, 1200 + 5 * line]);
}

#[test]
fn a_page_box_in_a_footer_stands_at_the_foot_with_the_number_of_its_page() {
    let mut doc = Document::new();
    let def = GraphicsBoxDef { anchor: BoxAnchor::Page, width_wpu: 3000, height_wpu: 400, y_offset_wpu: 700, ..GraphicsBoxDef::default() };
    let mut body = vec![Token::RawVariable(RawVariableFunction::inline_number_on_code(InlineNumberKind::PageNumber))];
    body.extend(chars("9"));
    body.push(Token::RawVariable(RawVariableFunction::inline_number_off_code(InlineNumberKind::PageNumber)));
    doc.insert_text_box(&body, def, None);
    let at = (0..doc.tokens().len()).find(|&i| matches!(&doc.tokens()[i], Token::RawVariable(v) if v.group == 0xDF)).unwrap();
    let code = doc.tokens()[at].clone();
    doc.delete_range(at, at + 1);
    doc.insert_header_footer(HeaderFooterKind::FooterA, HeaderFooterOccurrence::Every, &[code]);
    doc.insert_str("one");
    doc.insert_token(Token::HardPage);
    doc.insert_str("two");
    for (i, page) in lay(&doc).pages.iter().enumerate() {
        let b = &page.graphics_boxes[0];
        assert!(b.y_wpu > 10_000 && b.y_wpu + b.height_wpu <= 12_000, "{}", b.y_wpu);
        let wp_core::LayoutBoxContent::TextBox { lines } = &b.content else { panic!("no text") };
        assert_eq!(lines[0].text(), (i + 1).to_string());
    }
}

#[test]
fn a_block_protect_start_without_an_end_does_nothing() {
    let pages = |starts: usize| {
        let mut doc = Document::new();
        doc.insert_str(&"x\n".repeat(40));
        for _ in 0..starts {
            doc.insert_block_protect(true);
            doc.insert_str(&"block\n".repeat(20));
        }
        doc.insert_block_protect(false);
        lay(&doc).pages[0].lines.len()
    };
    // Twenty lines do not fit any more: one block goes to the next page, and only the last of two is one.
    assert_eq!(pages(1), 40);
    assert_eq!(pages(2), 48);
}

#[test]
fn a_tab_into_the_room_of_a_double_indent_does_nothing() {
    use wp_core::TabAction;
    let mut doc = Document::new();
    let stop = |pos_wpu| wp_core::TabStop { pos_wpu, align: wp_core::TabAlign::Left, dot_leader: false };
    doc.insert_tab_set(&wp_core::TabSetDef { relative: true, origin_wpu: 1200, stops: vec![stop(1800), stop(8700)] });
    doc.insert_tab_action(TabAction::DoubleIndent);
    doc.insert_str("intro\t2");
    let lines = lay(&doc).pages[0].lines.clone();
    assert_eq!((lines.len(), lines[0].text()), (1, "intro2".to_string()));
}

#[test]
fn a_formatted_page_number_hides_the_number_cached_in_it() {
    let on = |k| Token::RawVariable(RawVariableFunction::inline_number_on_code(k));
    let off = |k| Token::RawVariable(RawVariableFunction::inline_number_off_code(k));
    let (formatted, page) = (InlineNumberKind::FormattedPage, InlineNumberKind::PageNumber);
    let number: Vec<Token> =
        [chars("No "), vec![on(formatted), on(page)], chars("7"), vec![off(page)], chars("x"), vec![off(formatted)], chars("!")].concat();
    let mut doc = Document::new();
    doc.insert_header_footer(HeaderFooterKind::FooterA, HeaderFooterOccurrence::Every, &number);
    doc.insert_table(1, 1, None, std::slice::from_ref(&number), None);
    doc.set_cursor(doc.tokens().len());
    number.iter().for_each(|t| doc.insert_token(t.clone()));
    let page = lay(&doc).pages[0].clone();
    let texts: Vec<String> = page.lines.iter().chain(&page.footer_lines).map(LayoutLine::text).collect();
    assert_eq!(texts, ["No 1!"; 3]);
}

/// WP prints Header A and B over each other, and so Footer A and B: both headers begin at the top margin, both
/// footers end at the bottom margin, and the text begins below the higher one.
#[test]
fn two_headers_share_the_top_and_two_footers_the_foot() {
    use HeaderFooterKind::*;
    let page = |parts: &[(HeaderFooterKind, &str)]| {
        let mut doc = Document::new();
        for &(kind, text) in parts {
            let tokens: Vec<Token> =
                text.chars().map(|c| if c == '\n' { Token::HardReturn } else { Token::Char(c) }).collect();
            doc.insert_header_footer(kind, HeaderFooterOccurrence::Every, &tokens);
        }
        doc.insert_str("body");
        lay(&doc).pages[0].clone()
    };
    let one = page(&[(HeaderB, "a\nb"), (FooterA, "c\nd")]);
    let two = page(&[(HeaderA, "x"), (HeaderB, "a\nb"), (FooterA, "c\nd"), (FooterB, "y")]);
    assert_eq!(top(&two.header_lines, "x"), top(&two.header_lines, "a"));
    assert_eq!(top(&two.footer_lines, "y"), top(&two.footer_lines, "d"));
    assert_eq!(top(&one.footer_lines, "d"), top(&two.footer_lines, "d"));
    assert_eq!((one.body_top_wpu, one.body_bottom_wpu), (two.body_top_wpu, two.body_bottom_wpu));
}

#[test]
fn an_advance_in_the_second_header_counts_from_the_top_of_the_page() {
    let mut doc = Document::new();
    let advance = Token::RawVariable(RawVariableFunction::advance_code(wp_core::AdvanceKind::FromTopEdge, 2160));
    doc.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &chars("a"));
    doc.insert_header_footer(HeaderFooterKind::HeaderB, HeaderFooterOccurrence::Every, &[advance, Token::Char('b')]);
    assert_eq!(top(&lay(&doc).pages[0].header_lines, "b"), 2160);
}

/// Footnotes below the text begin one line below it, whatever the line spacing of the text.
#[test]
fn notes_below_the_text_do_not_follow_its_line_spacing() {
    let gap = |spacing: f64| {
        let mut doc = Document::new();
        let mut options = doc.note_options_at_cursor(NoteKind::Footnote);
        options.below_text = true;
        doc.set_note_options(NoteKind::Footnote, &options, doc.hard_page_start());
        doc.insert_line_spacing(spacing);
        doc.insert_str("one");
        doc.insert_footnote(&chars("foot"));
        doc.insert_str("\ntail");
        let page = lay(&doc).pages[0].clone();
        top(&page.footnote_lines, "foot") - top(&page.lines, "tail")
    };
    assert_eq!(gap(2.0), gap(1.0));
    assert_eq!(gap(1.5), gap(1.0));
}

/// WP restarts the endnotes with a code that sets their number; the placement code is the same with and without.
#[test]
fn endnotes_restart_by_a_number_of_their_own() {
    let mut doc = Document::new();
    doc.insert_endnote_placement(true);
    let bytes: Vec<Vec<u8>> = doc
        .tokens()
        .iter()
        .filter_map(|t| match t {
            Token::RawVariable(v) if matches!(v.group, 0xD3 | 0xD8) => Some([&[v.group, v.subgroup], v.body.as_slice()].concat()),
            _ => None,
        })
        .collect();
    assert_eq!(bytes[0][..8], [0xD3, 0x14, 3, 0, 0, 1, 0, 0]);
    assert_eq!(bytes.last().unwrap()[..2], [0xD8, 0x08]);
}
