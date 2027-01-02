//! Rules about pages read from live probes and WP's print on 2027-01-02 (docs/re/23, 24 and 27).

use wp_core::codes::RawVariableFunction;
use wp_core::*;

fn lay(doc: &Document) -> DocumentLayout {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default())
}

fn lines(page: &PageLayout) -> Vec<String> {
    page.lines.iter().map(|l| l.text()).collect()
}

/// A code with `nd` as its data.
fn code(group: u8, sub: u8, nd: &[u8]) -> Token {
    let mut body = vec![0];
    body.extend((nd.len() as u16).to_le_bytes());
    body.extend_from_slice(nd);
    Token::RawVariable(RawVariableFunction::new(group, sub, body))
}

/// How many full lines stand on a page, and the height of one.
fn full_page() -> (usize, i32) {
    let mut doc = Document::new();
    doc.insert_str(&"line\n".repeat(80));
    let page = &lay(&doc).pages[0];
    (page.lines.len(), page.lines[1].y_top_wpu - page.lines[0].y_top_wpu)
}

/// There is room for a line in the smaller font, but not for one in the font in front of its code.
#[test]
fn a_line_must_fit_with_the_font_it_begins_in() {
    let (rows, height) = full_page();
    let free = 10_800 - rows as i32 * height;
    // Leave three quarters of a line.
    let top = 1200 + free - height * 3 / 4;
    let top = if top < 1200 { top + height } else { top };
    let rows = ((12_000 - top) / height) as usize;
    let at_end = |small: bool| {
        let mut doc = Document::new();
        doc.insert_tokens(&[Token::MarginTop(Wpu(top))]);
        doc.insert_str(&"line\n".repeat(rows));
        if small {
            doc.insert_font_size(300);
        }
        doc.insert_str("last\n");
        lines(&lay(&doc).pages[0])
    };
    assert_eq!(at_end(false).len(), rows);
    assert_eq!(at_end(true).len(), rows, "small text behind a font code goes to the next page as well");
}

/// Codes between `D1 16` and `D1 17` repeat delayed ones at a page end of WP's own. They say nothing here.
#[test]
fn repeated_delayed_codes_do_not_count() {
    let plain = |with: &[Token]| {
        let mut doc = Document::new();
        doc.insert_str("one ");
        doc.insert_tokens(with);
        doc.insert_str("two\n");
        let page = &lay(&doc).pages[0];
        (page.margin_bottom_wpu, page.lines[0].y_top_wpu, page.lines[0].text())
    };
    let run = [code(0xD1, 0x16, &[0; 7]), Token::MarginTop(Wpu(2400)), Token::MarginBottom(Wpu(600)), code(0xD1, 0x17, &[])];
    assert_eq!(plain(&run), plain(&[]));
    assert_ne!(plain(&run[1..3]), plain(&[]));
}

/// With double spacing the notes may begin in the second half of the last line of text.
#[test]
fn footnotes_may_begin_in_the_spacing_of_the_last_line() {
    for rows in 1..30 {
        let mut doc = Document::new();
        doc.insert_line_spacing(2.0);
        for n in 0..rows {
            doc.insert_str(&format!("row {n}\n"));
        }
        doc.insert_footnote(&"a note".chars().map(Token::Char).collect::<Vec<_>>());
        doc.insert_str("end");
        let layout = lay(&doc);
        let Some(page) = layout.pages.iter().find(|p| !p.footnote_lines.is_empty()) else { continue };
        let text = page.lines.iter().map(|l| l.baseline_y_wpu).max().unwrap();
        let note = page.footnote_lines.iter().map(|l| l.y_top_wpu).min().unwrap();
        assert!(note > text, "{rows}: {note} {text}");
        assert!(page.footnote_lines.iter().all(|l| l.y_top_wpu + l.line_height_wpu <= page.body_bottom_wpu));
    }
}

/// Text that runs by itself into the last of two newspaper columns, and a hard page behind it: the page ends there,
/// though the first column reaches the foot of the page. With both columns full a new page comes first (live WP 8.1).
#[test]
fn a_hard_page_in_the_last_column_ends_the_page() {
    let (rows, _) = full_page();
    let pages = |text: String| {
        let mut doc = Document::new();
        doc.insert_columns_define(ColumnType::Newspaper, 2, 600, None, 65_536);
        doc.insert_str(&text);
        doc.insert_token(Token::HardPage);
        doc.insert_str("after");
        lay(&doc).pages.len()
    };
    assert_eq!(pages("line\n".repeat(rows + 5)), 2);
    assert_eq!(pages("line\n".repeat(2 * rows - 1) + "last"), 2);
    assert_eq!(pages("line\n".repeat(2 * rows)), 3);
}

/// A box of WP's style "Equation" has a space of 100 above and below the formula as well as beside it.
#[test]
fn an_equation_box_has_space_on_all_sides() {
    let mut doc = Document::new();
    let at = doc.insert_box_named("Equation").unwrap();
    doc.set_box_source(at, &"x".chars().map(Token::Char).collect::<Vec<_>>(), true);
    let page = lay(&doc).pages.remove(0);
    let b = &page.graphics_boxes[0];
    let LayoutBoxContent::Equation(eq) = &b.content else { panic!("no equation") };
    assert_eq!(b.height_wpu, eq.height_wpu + 200);
}

/// WP does nothing with the vertical offset of a box that stands in the line like a letter.
#[test]
fn a_character_box_ignores_its_vertical_offset() {
    let placed = |offset: i32| {
        let mut doc = Document::new();
        doc.insert_str("left ");
        let def = GraphicsBoxDef {
            anchor: BoxAnchor::Character,
            vert_align: BoxVertAlign::Baseline,
            y_offset_wpu: offset,
            width_wpu: 900,
            height_wpu: 400,
            ..GraphicsBoxDef::default()
        };
        doc.insert_text_box(&[Token::Char('b')], def, None);
        doc.insert_str(" right\nbelow");
        let page = lay(&doc).pages.remove(0);
        (page.graphics_boxes[0].y_wpu, page.lines.iter().map(|l| l.y_top_wpu).collect::<Vec<_>>())
    };
    assert_eq!(placed(119), placed(0));
    assert_eq!(placed(-200), placed(0));
}

/// A table that is wider than its room begins at the left margin, wherever it should stand.
#[test]
fn a_table_wider_than_its_room_begins_at_the_margin() {
    for position in [TablePosition::Left, TablePosition::Center, TablePosition::Right] {
        let mut doc = Document::new();
        doc.insert_table(2, 1, Some(&[6000, 6000]), &[], None);
        let inside = (0..doc.tokens().len()).find(|&i| { doc.set_cursor(i); doc.set_table_format(&TableFormat::default()) });
        assert!(inside.is_some());
        doc.set_table_format(&TableFormat { position: Some(position), ..TableFormat::default() });
        let page = lay(&doc).pages.remove(0);
        assert_eq!(page.table_rules.iter().map(|r| r.x0_wpu).min(), Some(1200), "{position:?}");
    }
}

/// The dots of two leaders in a row are one row; behind text, and behind a tab without dots, a space comes
/// first (24 documents printed by live WP).
#[test]
fn two_leaders_in_a_row_have_no_gap() {
    let dots = |text: &str, leader: bool| {
        let mut doc = Document::new();
        let stop = |pos_wpu, dot_leader| TabStop { pos_wpu, align: TabAlign::Left, dot_leader };
        doc.insert_tab_set(&TabSetDef { stops: vec![stop(1840, leader), stop(6000, true)], ..TabSetDef::default() });
        doc.insert_str(text);
        doc.insert_str("\tend");
        let options = LayoutOptions { device: OutputDevice::PostScriptPrinter, ..LayoutOptions::default() };
        let layout = layout_document_pages(&doc, &FallbackMetrics, &options);
        let dots = layout.pages[0].lines[0].glyphs.iter().filter(|g| g.ch == '.').map(|g| g.x_wpu);
        dots.filter(|x| (2900..3400).contains(x)).collect::<Vec<_>>()
    };
    // Places for dots are 124 apart. The first tab ends at 3040, a dot is 50 wide and a space 67.
    assert_eq!(dots("\t", true), [2936, 3060, 3184, 3308]);
    assert_eq!(dots("\tx", true), [3308]);
    assert_eq!(dots("\t", false), [3184, 3308]);
}

/// `e` in WP's Univers is 89 wide at 10 points though 537/1000 of the size is half a unit more.
#[test]
fn letters_of_univers_at_ten_points_are_rounded_down() {
    struct Wide;
    impl FontMetricsProvider for Wide {
        fn char_width_em(&self, _: &FontStyle, _: char) -> i32 {
            537
        }
        fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32 {
            FallbackMetrics.char_advance_wpu(style, ch)
        }
        fn kern_em(&self, _: &FontStyle, _: char, _: char) -> i32 {
            0
        }
        fn kern_wpu(&self, _: &FontStyle, _: char, _: char) -> i32 {
            0
        }
        fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics {
            FallbackMetrics.line_metrics_wpu(style)
        }
    }
    let advance = |family: &str, size: f64| {
        let mut doc = Document::new();
        doc.insert_font_face(family, Some((size * 50.0) as u32));
        doc.insert_str("eee");
        let glyphs = layout_document_pages(&doc, &Wide, &LayoutOptions::default()).pages[0].lines[0].glyphs.clone();
        glyphs[2].x_wpu - glyphs[1].x_wpu
    };
    assert_eq!([9.0, 10.0, 24.0].map(|size| advance("Printer Univers", size)), [81, 89, 215]);
    assert_eq!(advance("Arrus", 10.0), 90);
}

/// A paper size behind text begins a new page, also one of the same size; margins in front of it count for the
/// page they stand on. Without anything behind it no page follows (live WP 8.1).
#[test]
fn a_paper_size_behind_text_begins_a_page() {
    let pages = |before: &[Token], after: &str| {
        let mut doc = Document::new();
        doc.insert_str("one\ntwo");
        doc.insert_tokens(before);
        doc.insert_token(Token::RawVariable(RawVariableFunction::paper_size(10_200, 16_800)));
        doc.insert_str(after);
        let out = lay(&doc);
        out.pages.iter().map(|p| (p.page_height_wpu, p.margin_top_wpu, lines(p))).collect::<Vec<_>>()
    };
    let text = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(pages(&[], "three"), [(13_200, 1200, text(&["one", "two"])), (16_800, 1200, text(&["three"]))]);
    assert_eq!(pages(&[Token::MarginTop(Wpu(2400))], "three").iter().map(|p| p.1).collect::<Vec<_>>(), [2400, 2400]);
    assert_eq!(pages(&[], "").len(), 1);
}

/// The space behind a full line and a code that changes something: the return goes to a line of its own
/// (18 kinds of code in live WP 8.1).
#[test]
fn a_code_behind_a_space_at_the_margin_gives_the_return_a_line() {
    // Letters are 100 wide and the room is 7800.
    let count = |codes: &[Token], letters: usize| {
        let mut doc = Document::new();
        doc.insert_font_face("Courier", Some(500));
        doc.insert_str(&"x".repeat(letters));
        doc.insert_str(" ");
        doc.insert_tokens(codes);
        doc.insert_str("\nnext");
        lay(&doc).pages[0].lines.len()
    };
    let wide = (1..100).find(|&n| count(&[], n) > 2).unwrap() - 1;
    for changed in [
        code(0xD3, 0x0A, &[0, 0, 2, 0]),
        code(0xD3, 0x01, &[0, 0, 2, 0]),
        code(0xD4, 0x18, &[255, 0, 0]),
        code(0xD4, 0x1F, &[2]),
        Token::AttrOn(Attribute::Bold),
    ] {
        assert_eq!(count(std::slice::from_ref(&changed), wide), 3, "{changed}");
        assert_eq!(count(std::slice::from_ref(&changed), wide - 1), 2, "{changed}");
    }
    assert_eq!(count(&[code(0xD3, 0x01, &[0, 0, 1, 0])], wide), 2, "what is set already");
    assert_eq!(count(&[Token::AttrOff(Attribute::Bold)], wide), 2);
}
