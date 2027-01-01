//! Rules for lines and pages read from live WP 8.1. See `docs/re/27-line-breaking.md`.

use wp_core::*;

fn code(group: u8, subgroup: u8, nd: &[u8]) -> Token {
    let mut body = vec![0u8];
    body.extend_from_slice(&(nd.len() as u16).to_le_bytes());
    body.extend_from_slice(nd);
    Token::RawVariable(RawVariableFunction::new(group, subgroup, body))
}

fn chars(s: &str) -> Vec<Token> {
    s.chars().map(|c| if c == '\n' { Token::HardReturn } else { Token::Char(c) }).collect()
}

fn doc(parts: &[Vec<Token>]) -> Document {
    let mut d = Document::new();
    for part in parts {
        d.insert_tokens(part);
    }
    d
}

fn layout(d: &Document) -> DocumentLayout {
    layout_document_pages(d, &FallbackMetrics, &LayoutOptions::default())
}

fn pages(d: &Document) -> Vec<Vec<String>> {
    let texts = |p: &std::sync::Arc<PageLayout>| p.lines.iter().map(LayoutLine::text).filter(|t| !t.is_empty()).collect();
    layout(d).pages.iter().map(texts).collect()
}

fn tops_and_heights(d: &Document) -> Vec<(i32, i32, i32)> {
    let dl = layout(d);
    dl.pages[0].lines.iter().map(|l| (l.y_top_wpu, l.line_height_wpu, l.baseline_y_wpu - l.y_top_wpu)).collect()
}

#[test]
fn force_page_leaves_pages_of_the_wrong_number() {
    const HPG: Token = Token::HardPage;
    let force = |v: u8| vec![code(0xD3, 0x13, &[v])];
    // Same documents as the WP 8.1 prints: 0 = even page, 1 = odd page, 2 = new page.
    let late = |v| {
        doc(&[chars("one\n"), force(v), chars("two\nx"), vec![HPG], chars("three\n"), force(v), chars("four\n")])
    };
    let expect: [(u8, &[&[&str]]); 3] = [
        (0, &[&["one"], &["two", "x"], &["three"], &["four"]]),
        (1, &[&["one", "two", "x"], &["three"], &["four"]]),
        (2, &[&["one"], &["two", "x"], &["three"], &["four"]]),
    ];
    for (v, wp) in expect {
        assert_eq!(pages(&late(v)), wp, "value {v}");
    }
    let at_top = |v| {
        doc(&[chars("one\n"), vec![HPG], force(v), chars("two\n"), vec![HPG], force(v), chars("three\n")])
    };
    let expect: [(u8, &[&[&str]]); 3] = [
        (0, &[&["one"], &["two"], &[], &["three"]]),
        (1, &[&["one"], &[], &["two"], &[], &["three"]]),
        (2, &[&["one"], &["two"], &["three"]]),
    ];
    for (v, wp) in expect {
        assert_eq!(pages(&at_top(v)), wp, "value {v}");
    }
}

#[test]
fn a_fixed_line_height_does_not_depend_on_the_font() {
    for (height, baseline) in [(300u16, 225), (200, 150), (150, 112)] {
        let d = doc(&[vec![code(0xD3, 0x00, &height.to_le_bytes())], chars("one\ntwo\nthree")]);
        let lines = tops_and_heights(&d);
        let h = i32::from(height);
        assert_eq!(lines[1].0 - lines[0].0, h);
        assert!(lines.iter().all(|l| (l.1, l.2) == (h, baseline)), "{lines:?}");
    }
    let spacing = code(0xD3, 0x01, &[0, 0, 2, 0]);
    let d = doc(&[vec![code(0xD3, 0x00, &200u16.to_le_bytes()), spacing], chars("one\ntwo")]);
    let lines = tops_and_heights(&d);
    assert_eq!((lines[1].0 - lines[0].0, lines[0].2), (400, 150), "the space goes below the line");
}

#[test]
fn a_justified_line_can_be_a_little_too_long() {
    let limits = |just: Option<Justification>, zone: Option<u8>| {
        // Digits are 100 WPU wide, spaces 67.
        (1..=45).rev().find(|&n| {
            let mut d = Document::new();
            if let Some(j) = just {
                d.insert_justification(j);
            }
            if let Some(z) = zone {
                d.insert_tokens(&[code(0xD3, 0x03, &[z])]);
            }
            d.insert_tokens(&chars(&format!("{} {}", "0".repeat(39), "0".repeat(n))));
            layout(&d).pages[0].lines.len() == 1
        })
    };
    // 7800 WPU of text area; 3900 + 67 + n * 100.
    assert_eq!(limits(Some(Justification::Left), None), Some(38));
    assert_eq!(limits(Some(Justification::Full), Some(0)), Some(38));
    assert_eq!(limits(Some(Justification::Full), Some(10)), Some(41));
    assert_eq!(limits(Some(Justification::Full), Some(6)), Some(40));
    assert_eq!(limits(Some(Justification::Full), Some(5)), Some(39));
}

#[test]
fn an_indent_without_room_starts_over_at_the_margin() {
    let indent = || Token::RawVariable(RawVariableFunction::new(0xE0, 0x30, vec![0; 3]));
    let words = "aaaa ".repeat(40);
    let d = doc(&[chars(&"0".repeat(76)), vec![indent(), indent()], chars(&words)]);
    let dl = layout(&d);
    let second = &dl.pages[0].lines[1];
    assert!(second.x_start_wpu < 3000, "{}", second.x_start_wpu);
    assert!(dl.pages[0].lines.len() < 6, "{}", dl.pages[0].lines.len());
}

#[test]
fn dormant_and_temporary_returns_are_returns() {
    for byte in [0x87, 0xB9] {
        let d = doc(&[chars("one"), vec![Token::RawSingleByte(byte)], chars("two")]);
        assert_eq!(pages(&d), [["one", "two"]], "{byte:#X}");
    }
}

#[test]
fn hidden_text_is_not_laid_out() {
    let hidden = [vec![Token::RawSingleByte(0x8D)], chars("hidden\ntext"), vec![Token::RawSingleByte(0x8E)]];
    let d = doc(&[chars("one"), hidden.concat(), chars("two\nthree")]);
    assert_eq!(pages(&d), [["onetwo", "three"]]);
}

#[test]
fn tabs_do_not_raise_a_line() {
    let d = doc(&[chars("one\n"), vec![Token::Tab], chars("two\n"), vec![Token::Tab], chars("\nend")]);
    let heights: Vec<i32> = tops_and_heights(&d).iter().map(|l| l.1).collect();
    assert!(heights.iter().all(|&h| h == heights[0]), "{heights:?}");
}

#[test]
fn footnotes_stand_200_wpu_apart_and_400_below_the_text() {
    let mut d = doc(&[chars("x\n")]);
    for note in ["first", "second"] {
        d.insert_footnote(&chars(note));
        d.insert_str("y\n");
    }
    let dl = layout(&d);
    let notes = &dl.pages[0].footnote_lines;
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[1].y_top_wpu - notes[0].y_top_wpu, notes[0].line_height_wpu + 200);
    assert_eq!(notes[1].y_top_wpu + notes[1].line_height_wpu, dl.pages[0].body_bottom_wpu);
}

#[test]
fn footnotes_of_newspaper_columns_stand_below_their_column() {
    let mut d = Document::new();
    d.insert_columns_define(ColumnType::Newspaper, 2, 600, None, 65_536);
    d.insert_str("left");
    d.insert_footnote(&chars("under left"));
    d.insert_str("\nend");
    d.insert_column_break();
    d.insert_str("right");
    d.insert_footnote(&chars("under right"));
    let dl = layout(&d);
    let page = &dl.pages[0];
    let find = |lines: &[LayoutLine], text: &str| {
        let l = lines.iter().find(|l| l.text().contains(text)).unwrap_or_else(|| panic!("no {text}"));
        (l.x_start_wpu, l.y_top_wpu, l.line_height_wpu)
    };
    // All stand at the foot of the row of columns, however short the text above them is.
    let (x, y, h) = find(&page.lines, "end");
    assert_eq!(find(&page.footnote_lines, "under left"), (x, y + h + 400, h));
    let (x, right_y, _) = find(&page.lines, "right");
    assert_eq!(right_y, y - h);
    assert_eq!(find(&page.footnote_lines, "under right"), (x, y + h + 400, h));
}

#[test]
fn attributes_are_counted() {
    let on = || vec![Token::AttrOn(Attribute::Bold)];
    let off = || vec![Token::AttrOff(Attribute::Bold)];
    let d = doc(&[chars("a"), on(), chars("b"), on(), chars("c"), off(), chars("d"), off(), chars("e")]);
    let dl = layout(&d);
    let bold: Vec<bool> = dl.pages[0].lines[0].glyphs.iter().map(|g| g.style.bold).collect();
    assert_eq!(bold, [false, true, true, true, false]);
}

#[test]
fn the_line_with_the_end_of_a_block_belongs_to_the_block() {
    // 48 lines of 224 WPU fill a page.
    let mut d = doc(&[chars(&"x\n".repeat(46))]);
    d.insert_block_protect(true);
    d.insert_str("first\nsecond\nthird");
    d.insert_block_protect(false);
    d.insert_str("\nafter");
    let pages = pages(&d);
    assert_eq!((pages[0].len(), &pages[1][..]), (46, &["first", "second", "third", "after"].map(String::from)[..]));
}

/// What a column sets holds behind the columns: fonts, but also the numbers of paragraphs.
#[test]
fn codes_and_numbers_in_columns_go_on_behind_them() {
    let mut d = Document::new();
    let level = Token::RawVariable(RawVariableFunction::outline_item_on_code(1, 0));
    let item_end = Token::RawVariable(RawVariableFunction::outline_item_off_code());
    let show = Token::RawVariable(RawVariableFunction::para_number_display_on_code(1));
    let shown = Token::RawVariable(RawVariableFunction::para_number_display_off_code());
    let size = Token::RawVariable(RawVariableFunction::font_size(900));
    d.insert_columns_define(ColumnType::Newspaper, 2, 300, None, 0);
    d.insert_tokens(&[level.clone(), item_end.clone(), size, Token::Char('a')]);
    d.insert_columns_off();
    d.insert_tokens(&[level, show, shown, item_end, Token::Char('b')]);
    let dl = layout(&d);
    let last = dl.pages[0].lines.last().expect("line");
    assert!(last.text().starts_with('2') && last.text().ends_with('b'), "{}", last.text());
    assert_eq!(last.glyphs[0].style.size_50pt, 900);
}

/// WP passes over tabs in centered and right-aligned text. A tab that was just typed must do the
/// same as the code it is saved as, or the text moves when the document is opened again.
#[test]
fn a_typed_tab_does_what_its_saved_code_does() {
    use Justification::{Center, Full, Left, Right};
    let lines = |d: &Document| {
        let of_line = |l: &LayoutLine| l.glyphs.iter().map(|g| (g.ch, g.x_wpu)).filter(|g| g.0 != '\t').collect::<Vec<_>>();
        layout(d).pages[0].lines.iter().map(of_line).collect::<Vec<_>>()
    };
    for (just, ignored) in [(Left, false), (Center, true), (Right, true), (Full, false)] {
        let make = |tab: &[Token]| {
            let mut d = Document::new();
            d.insert_justification(just);
            d.insert_tokens(&[chars("one"), tab.to_vec(), chars("two\n")].concat());
            d
        };
        let typed = make(&[Token::Tab]);
        let opened = Document::from_wpd_bytes(&typed.to_wpd_bytes()).unwrap();
        assert_eq!(lines(&typed), lines(&opened), "{just:?}");
        assert_eq!(lines(&typed) == lines(&make(&[])), ignored, "{just:?}");
    }
}

/// As WP 8.1 prints it: a tab whose stop is at the right margin or beyond starts the next line, and
/// the last word before it does not go with it.
#[test]
fn a_tab_without_room_starts_the_next_line() {
    use wp_core::codes::{TabAlign, TabSetDef, TabStop};
    let wrapped = |align, pos_wpu| {
        let mut d = Document::new();
        let stop = |align, pos_wpu| TabStop { pos_wpu, align, dot_leader: false };
        let stops = vec![stop(TabAlign::Left, 2400), stop(align, pos_wpu)];
        d.insert_tab_set(&TabSetDef { relative: false, stops, ..Default::default() });
        d.insert_tokens(&[chars("a"), vec![Token::Tab], chars("sparrow kettle"), vec![Token::Tab], chars("not")].concat());
        let p = &layout(&d).pages[0];
        let place = |c: char| {
            let line = p.lines.iter().position(|l| l.glyphs.iter().any(|g| g.ch == c)).unwrap();
            (line, p.lines[line].glyphs.iter().find(|g| g.ch == c).unwrap().x_wpu)
        };
        assert_eq!(place('k').0, 0, "{align:?} at {pos_wpu}");
        place('n') == (1, 2400)
    };
    // The right margin is at 9000.
    for align in [TabAlign::Left, TabAlign::Center, TabAlign::Decimal] {
        assert!(wrapped(align, 9000), "{align:?}");
    }
    assert!(!wrapped(TabAlign::Right, 9000));
    for align in [TabAlign::Left, TabAlign::Center, TabAlign::Right, TabAlign::Decimal] {
        assert!(wrapped(align, 9200), "{align:?}");
        assert!(!wrapped(align, 8400), "{align:?}");
    }
}

/// Indents that go to the next line, as WP 8.1 prints them: the text begins where the indents of
/// the paragraph end, not one stop further, and at the margin if there is no stop on the line.
#[test]
fn an_indent_on_the_next_line_counts_once() {
    use wp_core::codes::{TabAlign, TabSetDef, TabStop};
    let indent = || Token::RawVariable(RawVariableFunction::new(0xE0, 0x30, vec![0; 3]));
    let starts = |stops: &[u16], indents: usize| {
        let mut d = Document::new();
        let stops = stops.iter().map(|&pos_wpu| TabStop { pos_wpu, align: TabAlign::Left, dot_leader: false });
        d.insert_tab_set(&TabSetDef { relative: false, stops: stops.collect(), ..Default::default() });
        let first = "aa ".repeat(24);
        d.insert_tokens(&[chars(first.trim_end()), vec![indent(); indents], chars(&"bbbb ".repeat(40))].concat());
        let p = &layout(&d).pages[0];
        let first_b = |l: &LayoutLine| l.glyphs.iter().find(|g| g.ch == 'b').map(|g| g.x_wpu);
        assert!(first_b(&p.lines[0]).is_none());
        p.lines[1..].iter().filter_map(first_b).collect::<Vec<_>>()
    };
    for (stops, indents, x) in [
        (&[2400, 4800][..], 1, 2400),
        (&[2400, 4800], 2, 4800),
        (&[2400, 9000], 1, 2400),
        (&[2400, 9000], 3, 2400),
        (&[9000], 1, 1200),
        (&[9000], 2, 1200),
    ] {
        let found = starts(stops, indents);
        assert!(found.len() < 8 && found.iter().all(|&at| at == x), "{stops:?} {indents}: {found:?}");
    }
}

/// WP 8.1 prints headers, footers and notes one inch from the edges of the page, also when a margin
/// code stands at the very start of the document.
#[test]
fn margins_of_the_document_do_not_move_headers_and_notes() {
    for codes_first in [true, false] {
        let mut d = Document::new();
        let margins = [Token::MarginLeft(Wpu(2400)), Token::MarginRight(Wpu(1800))];
        if codes_first {
            d.insert_tokens(&margins);
        }
        d.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &chars("head"));
        d.insert_header_footer(HeaderFooterKind::FooterA, HeaderFooterOccurrence::Every, &chars("foot"));
        if !codes_first {
            d.insert_tokens(&margins);
        }
        d.insert_tokens(&chars("body"));
        d.insert_footnote(&chars("note"));
        d.insert_endnote(&chars("end"));
        let p = &layout(&d).pages[0];
        assert_eq!(p.lines[0].glyphs[0].x_wpu, 2400);
        for lines in [&p.header_lines, &p.footer_lines, &p.footnote_lines, &p.endnote_lines] {
            assert_eq!((lines[0].margin_left_wpu, lines[0].glyphs[0].x_wpu), (1200, 1200));
        }
    }
}

/// WP 8.1 adds the binding offset to its edge on odd pages and to the opposite edge on even ones,
/// by the number of the page.
#[test]
fn the_binding_offset_changes_sides() {
    let make = |edge: u8, first: Option<u16>| {
        let mut d = Document::new();
        d.insert_tokens(&[code(0xD1, 0x0F, &[edge, 0x58, 0x02])]);
        if let Some(number) = first {
            d.insert_new_page_number(number);
        }
        d.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &chars("head"));
        for page in 0..3 {
            if page > 0 {
                d.insert_token(Token::HardPage);
            }
            d.insert_tokens(&chars("body"));
            d.insert_footnote(&chars("note"));
        }
        d
    };
    let margins = |d: &Document| {
        let of_page = |p: &std::sync::Arc<PageLayout>| {
            let left = p.lines[0].glyphs[0].x_wpu;
            assert_eq!((p.header_lines[0].glyphs[0].x_wpu, p.footnote_lines[0].glyphs[0].x_wpu), (left, left));
            [left, p.margin_right_wpu, p.header_lines[0].y_top_wpu, p.margin_bottom_wpu]
        };
        layout(d).pages.iter().map(of_page).collect::<Vec<_>>()
    };
    let at = |edge: usize| {
        let mut m = [1200; 4];
        m[edge] += 600;
        m
    };
    for edge in 0..4u8 {
        let (this, opposite) = (at(edge.into()), at(usize::from(edge) ^ 1));
        assert_eq!(margins(&make(edge, None)), [this, opposite, this], "edge {edge}");
        assert_eq!(margins(&make(edge, Some(2))), [opposite, this, opposite], "edge {edge}");
    }
}

fn tab_set(relative: bool, stops: &[u16]) -> Token {
    tab_set_from(relative, 0, stops)
}

/// Stops that go with the margin are stored as places on the paper for a margin at `origin_wpu`.
fn tab_set_from(relative: bool, origin_wpu: u16, stops: &[u16]) -> Token {
    use wp_core::codes::{TabAlign, TabSetDef, TabStop};
    let stops = stops.iter().map(|&pos_wpu| TabStop { pos_wpu, align: TabAlign::Left, dot_leader: false }).collect();
    Token::RawVariable(RawVariableFunction::tab_set(&TabSetDef { relative, origin_wpu, stops }))
}

fn tab_action(action: wp_core::codes::TabAction) -> Token {
    Token::RawVariable(RawVariableFunction::tab_action_code(action))
}

/// As live WP 8.1 places the cursor: a Back Tab after text goes to the tab stop before the pen, and
/// what follows is printed over the text. The place a tab set is measured from is a stop too.
/// Nothing goes further left than 348, the edge of what WP's printer reaches.
#[test]
fn a_back_tab_after_text_goes_to_the_stop_before() {
    const TAB: Token = Token::Tab;
    let back = || tab_action(wp_core::codes::TabAction::BackTab);
    let x_of_x = |before: &[Token], text: &str, tabs_after: usize, backs: usize| {
        let mut d = Document::new();
        d.insert_tokens(&[before.to_vec(), chars(text), vec![TAB; tabs_after], vec![back(); backs], chars("x")].concat());
        let l = &layout(&d).pages[0].lines[0];
        l.glyphs.iter().find(|g| g.ch == 'x').unwrap().x_wpu
    };
    // WP's default stops: every 600 from the margin at 1200.
    assert_eq!(x_of_x(&[TAB, TAB], "ab", 0, 1), 2400);
    assert_eq!(x_of_x(&[TAB, TAB], "ab", 0, 2), 1800);
    assert_eq!(x_of_x(&[], "ab", 0, 1), 1200);
    assert_eq!(x_of_x(&[], "ab", 1, 1), 1200, "from a stop to the one before");
    assert_eq!(x_of_x(&[TAB], "ab", 1, 1), 1800);
    assert_eq!(x_of_x(&[], "ab", 0, 2), 600);
    assert_eq!(x_of_x(&[], "ab", 0, 4), 348);
    assert_eq!(x_of_x(&[], "", 0, 1), 600);
    assert_eq!(x_of_x(&[], "", 0, 3), 348);
    // Stops measured from the edge of the paper: the margin at 1200 is not one of them.
    let paper = tab_set(false, &[2000, 3300, 5000]);
    assert_eq!(x_of_x(&[paper.clone(), TAB, TAB], "ab", 0, 1), 3300);
    assert_eq!(x_of_x(&[paper.clone(), TAB, TAB], "ab", 0, 2), 2000);
    assert_eq!(x_of_x(&[paper.clone(), TAB, TAB], "ab", 0, 3), 348);
    assert_eq!(x_of_x(&[paper], "", 0, 1), 348);
    assert_eq!(x_of_x(&[tab_set(false, &[300, 2000])], "", 0, 1), 348);
    assert_eq!(x_of_x(&[tab_set(false, &[700, 2000])], "", 0, 1), 700);
    assert_eq!(x_of_x(&[tab_set(false, &[700, 2000])], "", 0, 2), 348);
    // Stops measured from the margin.
    let margin = tab_set(true, &[800, 2100]);
    assert_eq!(x_of_x(&[margin.clone(), TAB], "ab", 0, 1), 2000);
    assert_eq!(x_of_x(&[margin.clone(), TAB], "ab", 0, 2), 1200);
    assert_eq!(x_of_x(&[margin.clone(), TAB], "ab", 0, 3), 348);
    assert_eq!(x_of_x(&[margin], "", 0, 1), 348);
    let stored = tab_set_from(true, 1200, &[2000, 3300]);
    assert_eq!(x_of_x(&[stored.clone(), TAB], "ab", 0, 1), 2000);
    assert_eq!(x_of_x(&[stored, TAB], "ab", 0, 2), 348);
}

/// The text after a Back Tab is measured from where the pen then is (live WP 8.1: the line
/// `pi rho sigma tau[Hd Back Tab]x` ends 100 WPU after the stop at 2400).
#[test]
fn the_line_ends_where_the_pen_is_after_a_back_tab() {
    let mut d = Document::new();
    d.insert_tokens(&[vec![Token::Tab; 2], chars("ab"), vec![tab_action(wp_core::codes::TabAction::BackTab)], chars("x")].concat());
    let l = &layout(&d).pages[0].lines[0];
    let x = l.glyphs.iter().find(|g| g.ch == 'x').unwrap();
    assert_eq!(x.x_wpu, 2400);
    let lone = {
        let mut d = Document::new();
        d.insert_tokens(&chars("x"));
        layout(&d).pages[0].lines[0].width_wpu
    };
    assert_eq!(l.x_start_wpu + l.width_wpu, 2400 + lone);
}

/// Right ends of double-indented lines as live WP 8.1 breaks them: the right margin moves in by the
/// distance from the stop before the indent to its own stop: the place the stops are measured
/// from if there is no other, and never left of the place 348 from the edge of the paper.
#[test]
fn a_double_indent_moves_the_right_margin_by_one_stop() {
    let double = || tab_action(wp_core::codes::TabAction::DoubleIndent);
    let bounds = |set: Option<Token>, indents: usize| {
        let mut d = Document::new();
        d.insert_tokens(&[set.into_iter().collect(), vec![double(); indents], chars(&"i ".repeat(400))].concat());
        let p = &layout(&d).pages[0];
        let l = &p.lines[1];
        // The last letter of a full line ends within one letter and one space of the right margin.
        let step = p.lines[1].glyphs[2].x_wpu - p.lines[1].glyphs[0].x_wpu;
        let end = l.x_start_wpu + l.width_wpu;
        (l.x_start_wpu, end, step)
    };
    let check = |set: Option<Token>, indents, left: i32, right: i32| {
        let (x, end, step) = bounds(set.clone(), indents);
        assert_eq!(x, left, "{set:?} {indents}");
        assert!(end <= right && end > right - step, "{set:?} {indents}: ends at {end}, margin {right}");
    };
    check(None, 1, 1800, 8400);
    check(None, 6, 4800, 5400);
    check(Some(tab_set(false, &[2400, 4800])), 1, 2400, 9000 - (2400 - 348));
    check(Some(tab_set(false, &[1800, 2400])), 1, 1800, 9000 - (1800 - 348));
    check(Some(tab_set(false, &[1800, 2400])), 2, 2400, 9000 - (2400 - 348));
    check(Some(tab_set(true, &[1200, 2400])), 1, 2400, 7800);
    check(Some(tab_set(true, &[600, 1200, 2400, 4800])), 1, 1800, 8400);
    // As WP stores them: the margin was at 1200 when the stops were set, so they begin at the
    // edge of the paper (file `2830` of the test corpus, with a margin of 1500).
    check(Some(tab_set_from(true, 1200, &[1800, 2400])), 1, 1800, 9000 - (1800 - 348));
    check(Some(tab_set_from(true, 1200, &[1200, 1800, 2400])), 1, 1800, 8400);
}

/// Live WP 8.1 passes over a double indent that would leave no room between the indents.
#[test]
fn a_double_indent_without_room_is_passed_over() {
    let double = || tab_action(wp_core::codes::TabAction::DoubleIndent);
    let lines = |set: Option<Token>, indents: usize| {
        let mut d = Document::new();
        d.insert_tokens(&[set.into_iter().collect(), vec![double(); indents], chars(&"i ".repeat(60))].concat());
        let p = &layout(&d).pages[0];
        p.lines.iter().map(|l| (l.x_start_wpu, l.width_wpu)).collect::<Vec<_>>()
    };
    assert_eq!(lines(None, 7)[1..], lines(None, 6)[1..]);
    assert_eq!(lines(None, 8)[1..], lines(None, 6)[1..]);
    let paper = || Some(tab_set(false, &[2400, 3000, 3600, 4200, 4800, 5400]));
    assert_eq!(lines(paper(), 5)[1..], lines(paper(), 4)[1..]);
    assert_ne!(lines(paper(), 4)[1..], lines(paper(), 3)[1..]);
    let none = lines(Some(tab_set(true, &[3900, 7000])), 0);
    assert_eq!(lines(Some(tab_set(true, &[3900, 7000])), 1), none);
    assert_eq!(lines(Some(tab_set(true, &[3950, 7000])), 1), none);
    // 20 WPU of room are enough.
    assert!(lines(Some(tab_set(true, &[3890, 7000])), 1)[1..].iter().all(|l| l.0 == 5090));
}

/// The fixed-pitch face of WP's printer has two sizes. Live WP 8.1 lays 5.92 to 10.54 point and
/// 3.98 to 4.72 point out with the 10 point one (lines 166 high, letters 100 wide) and other sizes
/// with the 12 point one (200 and 120).
#[test]
fn the_courier_of_the_printer_has_two_sizes() {
    let pitch = |size_50pt: u32| {
        let mut d = Document::new();
        d.insert_font_face(font_choice::PRINTER_COURIER, Some(size_50pt));
        d.insert_tokens(&chars("MM\nx\n"));
        let p = &layout(&d).pages[0];
        let g = &p.lines[0].glyphs;
        (p.lines[1].y_top_wpu - p.lines[0].y_top_wpu, g[1].x_wpu - g[0].x_wpu)
    };
    for size in [199, 205, 225, 236, 296, 297, 299, 300, 350, 425, 500, 510, 527] {
        assert_eq!(pitch(size), (166, 100), "{size}");
    }
    for size in [50, 100, 175, 198, 237, 250, 290, 295, 528, 530, 600, 700, 1200, 3000] {
        assert_eq!(pitch(size), (200, 120), "{size}");
    }
    assert_eq!(font_choice::printer_size(font_choice::LINE_PRINTER, 350), 425);
    assert_eq!(font_choice::printer_size("Courier-WP", 350), 350);
}

/// Dot leaders as WP 8.1 shows them (screen shots of `d1` and `d_m`, 12 point Times, stops at 5000
/// and 8000): the dots stand on a grid of one dot and one space (117) counted from the left edge of
/// the paper, from the end of the text on, as long as a dot fits in front of what follows. In WP
/// the first dots after `a`, `abc`, `alpha` and a tab at the margin are at 1404, 1521, 1638 and 1287,
/// the last ones before `x` at 5000 and `yy` at 7800 at 4914 and 7722, whatever the left margin.
#[test]
fn dot_leaders_stand_on_a_grid_of_the_page() {
    use wp_core::codes::{TabAlign, TabSetDef, TabStop};
    let dots = |margin: Option<i32>, text: &str| {
        let mut d = Document::new();
        if let Some(m) = margin {
            d.insert_tokens(&[Token::MarginLeft(Wpu(m))]);
        }
        let stops = vec![
            TabStop { pos_wpu: 5000, align: TabAlign::Left, dot_leader: true },
            TabStop { pos_wpu: 8000, align: TabAlign::Right, dot_leader: true },
        ];
        d.insert_tab_set(&TabSetDef { relative: false, stops, ..Default::default() });
        d.insert_tokens(&[chars(text), vec![Token::Tab], chars("x"), vec![Token::Tab], chars("yy")].concat());
        let p = &layout(&d).pages[0];
        let line = &p.lines[0];
        let x_of = |c: char| line.glyphs.iter().find(|g| g.ch == c).map(|g| g.x_wpu).unwrap();
        let text_end = line.glyphs.iter().take_while(|g| g.ch != '.').last().map_or(margin.unwrap_or(1200), |g| g.x_wpu + g.advance_wpu);
        assert_eq!(x_of('x'), 5000);
        let found = line.glyphs.iter().filter(|g| g.ch == '.').map(|g| (g.x_wpu, g.advance_wpu)).collect::<Vec<_>>();
        (found, text_end, x_of('y'))
    };
    for (margin, text) in [(None, "a"), (None, "ab"), (None, "abc"), (None, "alpha"), (None, "i"), (None, ""), (Some(1260), "a"), (Some(1260), "ab")] {
        let (found, text_end, y) = dots(margin, text);
        // One dot and one space of the test font (50 and 67 in WP's Times).
        let (dot, step) = (found[0].1, found[1].0 - found[0].0);
        assert!(step > dot && found.iter().all(|d| d.0 % step == 0 && d.1 == dot), "{margin:?} {text:?}: {found:?}");
        let xs: Vec<i32> = found.iter().map(|d| d.0).collect();
        assert_eq!(xs[0], (text_end + step - 1) / step * step, "first dot after {text:?} ending at {text_end}");
        let last_before_x = (5000 - dot) / step * step;
        assert!(xs.contains(&last_before_x) && !xs.contains(&(last_before_x + step)), "{xs:?}");
        assert_eq!(xs.last(), Some(&((y - dot) / step * step)));
        let before_x = xs.iter().filter(|&&x| x < 5000).count() as i32;
        assert_eq!(before_x, (last_before_x - xs[0]) / step + 1, "no place is left out");
    }
    // The grid does not move with the margin.
    let (at_1200, at_1260) = (dots(None, "").0, dots(Some(1260), "").0);
    assert!(at_1260.len() > 40 && at_1260.iter().all(|d| at_1200.contains(d)), "{at_1260:?}");
}

/// Text before a right or decimal tab stop that is wider than the room goes back to the leftmost
/// place WP's printer reaches, 348 from the paper edge, then grows to the right and wraps at the
/// margin (line walk of `ur`: 28 words of `ab` end at 7449, of 36 the first 34 end at 8985).
#[test]
fn text_too_wide_for_a_right_tab_starts_at_the_printer_edge() {
    use wp_core::codes::{TabAlign, TabSetDef, TabStop};
    let lines = |align, words: usize| {
        let mut d = Document::new();
        if let Some(align) = align {
            let stops = vec![TabStop { pos_wpu: 7000, align, dot_leader: false }];
            d.insert_tab_set(&TabSetDef { relative: false, stops, ..Default::default() });
            d.insert_tokens(&[Token::Tab]);
        }
        d.insert_tokens(&chars(vec!["ab"; words].join(" ").as_str()));
        let p = &layout(&d).pages[0];
        let ends = |l: &LayoutLine| (l.glyphs.first().map_or(0, |g| g.x_wpu), l.glyphs.last().map_or(0, |g| g.x_wpu + g.advance_wpu));
        p.lines.iter().map(ends).collect::<Vec<_>>()
    };
    let (one, two) = (lines(None, 1)[0].1 - 1200, lines(None, 2)[0].1 - 1200);
    let width = |words: usize| one + (two - one) * (words as i32 - 1);
    for align in [TabAlign::Right, TabAlign::Decimal] {
        let a = Some(align);
        assert_eq!(lines(a, 14), [(7000 - width(14), 7000)], "{align:?}");
        assert_eq!(lines(a, 26), [(7000 - width(26), 7000)]);
        assert!(7000 - width(28) < 348);
        assert_eq!(lines(a, 28), [(348, 348 + width(28))]);
        assert_eq!(lines(a, 32), [(348, 348 + width(32))]);
        let fit = (1..40).rev().find(|&n| 348 + width(n) <= 9000).unwrap();
        assert_eq!(lines(a, fit + 2), [(348, 348 + width(fit)), (1200, 1200 + width(2))]);
    }
}

fn size_code(size_50pt: u32, flags: u8) -> Token {
    let mut rv = RawVariableFunction::font_size(size_50pt);
    rv.body[0] = flags;
    Token::RawVariable(rv)
}

/// Size codes with flags `0x87` and `0x86` are a pair that WP 8.1 writes itself. The second one
/// brings back the size from before the first, whatever size it holds, and does nothing alone
/// (documents `f_A` to `f_G`: 12 point text, a code for 24 point, text, a code for 6 point, text).
#[test]
fn the_second_of_two_paired_size_codes_restores_the_size() {
    let sizes = |first: u8, second: u8| {
        let d = doc(&[chars("aaa"), vec![size_code(1200, first)], chars("bbb"), vec![size_code(300, second)], chars("ccc\nddd")]);
        let p = &layout(&d).pages[0];
        let of = |c: char| p.lines.iter().flat_map(|l| &l.glyphs).find(|g| g.ch == c).map(|g| g.style.size_50pt).unwrap();
        [of('a'), of('b'), of('c'), of('d')]
    };
    assert_eq!(sizes(0x80, 0x80), [600, 1200, 300, 300]);
    assert_eq!(sizes(0x87, 0x86), [600, 1200, 600, 600], "the size written in the second code does not count");
    assert_eq!(sizes(0x80, 0x86), [600, 1200, 1200, 1200], "alone it does nothing");
    assert_eq!(sizes(0x87, 0x80), [600, 1200, 300, 300]);
    assert_eq!(sizes(0x86, 0x87), [600, 600, 300, 300]);
}

/// The pairs do not nest. After two first codes one second code brings back the size from before
/// the earlier of them, and a further second code does nothing, also after a plain size code
/// (WP 8.1, line heights of six documents: 14 point, `87` 30, `87` 24, `86` gives 14 point again;
/// then a plain code for 18 point and another `86` stay 18 point).
#[test]
fn paired_size_codes_do_not_nest() {
    let d = doc(&[
        vec![size_code(700, 0x80)],
        chars("p"),
        vec![size_code(1500, 0x87)],
        chars("a"),
        vec![size_code(1200, 0x87)],
        chars("b"),
        vec![size_code(400, 0x86)],
        chars("c"),
        vec![size_code(900, 0x80)],
        chars("d"),
        vec![size_code(350, 0x86)],
        chars("e"),
        vec![size_code(1000, 0x87)],
        chars("f"),
        vec![size_code(350, 0x86)],
        chars("g"),
    ]);
    let p = &layout(&d).pages[0];
    let of = |c: char| p.lines.iter().flat_map(|l| &l.glyphs).find(|g| g.ch == c).map(|g| g.style.size_50pt).unwrap();
    assert_eq!("pabcdefg".chars().map(of).collect::<Vec<_>>(), [700, 1500, 1200, 700, 900, 900, 1000, 900]);
}

/// In a footer a Flush Right that only a hard return follows has the height of the font in force:
/// a size code in front of it raises the line (footers `q_SxBFR`, `q_SxLFRzR`, `q_SxLF`, `q_SxLR`
/// and `q_SxFLR` in WP 8.1, read from where the text of the page ends). In the text it does not.
#[test]
fn a_size_code_before_flush_right_raises_a_footer_line() {
    let fr = || Token::RawVariable(RawVariableFunction::tab_action_code(TabAction::FlushRight { dot_leader: false }));
    let (small, big) = (|| size_code(498, 0x80), || size_code(900, 0x80));
    let footer = |tokens: Vec<Token>| {
        let mut d = Document::new();
        d.insert_header_footer(HeaderFooterKind::FooterA, HeaderFooterOccurrence::Every, &tokens);
        d.insert_tokens(&chars("text"));
        let p = &layout(&d).pages[0];
        p.footer_lines.iter().map(|l| l.line_height_wpu).collect::<Vec<_>>()
    };
    let x = Token::Char('x');
    let ret = Token::HardReturn;
    // 9.96 point text is 190 high, an 18 point line 324.
    assert_eq!(footer(vec![small(), x.clone(), big(), fr(), ret.clone()]), [324, 324]);
    assert_eq!(footer(vec![small(), x.clone(), big(), fr(), ret.clone(), Token::Char('z'), ret.clone()]), [324, 324, 324]);
    assert_eq!(footer(vec![small(), x.clone(), big(), fr()]), [190], "without a hard return the line stays");
    assert_eq!(footer(vec![small(), x.clone(), big(), ret.clone()]), [190, 324], "without Flush Right too");
    assert_eq!(footer(vec![small(), x.clone(), fr(), big(), ret.clone()]), [190, 324], "the code must stand in front");
    let d = doc(&[vec![small(), x.clone(), big(), fr(), ret.clone()], chars("next")]);
    assert_eq!(tops_and_heights(&d)[0].1, 190, "in the text of the page the line is not raised");
}

/// Lines of very small type: WP 8.1 gives them a third of the size plus 24 like all others (1, 1.5,
/// 2, 2.28, 2.4, 2.5, 2.6 and 3 point: 40, 49, 57, 62, 64, 65, 67 and 74 in the line walk).
#[test]
fn lines_of_very_small_type_are_as_high_as_wp_makes_them() {
    for (size, height) in [(50, 40), (75, 49), (100, 57), (114, 62), (120, 64), (125, 65), (130, 67), (150, 74), (200, 90)] {
        let d = doc(&[vec![size_code(size, 0x80)], chars("x\ny")]);
        assert_eq!(tops_and_heights(&d)[0].1, height, "size {size}");
    }
}

/// Overstrike (`D4 29`): the characters stand over each other, each centered in the room of the
/// widest one, which is what the code takes on the line (WP 8.1: `x`, the code, `y` end at 1489 with
/// `a/`, 1589 with `W.` and `.W`, 1500 with `a/_`, 1456 with `il`, 1578 with `MMM`; on screen the
/// dot stands under the middle of the `W`).
#[test]
fn overstruck_characters_share_the_room_of_the_widest() {
    let line = |chars: &str| {
        let mut d = Document::new();
        d.insert_str("x");
        d.insert_overstrike(chars);
        d.insert_str("y");
        let again = Document::from_wpd_bytes(&d.to_wpd_bytes()).expect("reload");
        let p = &layout(&again).pages[0];
        p.lines[0].glyphs.iter().map(|g| (g.ch, g.x_wpu, g.advance_wpu)).collect::<Vec<_>>()
    };
    for chars in ["a/", "W.", ".W", "a/_", "il", "MMM", "o"] {
        let found = line(chars);
        let (x, y) = (found[0], *found.last().unwrap());
        let over = &found[1..found.len() - 1];
        assert_eq!(over.iter().map(|g| g.0).collect::<String>(), chars);
        let widest = over.iter().map(|g| g.2).max().unwrap();
        assert_eq!(y.1, x.1 + x.2 + widest, "{chars}: the code is as wide as its widest character");
        for g in over {
            assert_eq!(g.1, x.1 + x.2 + (widest - g.2) / 2, "{chars}: {} is centered", g.0);
        }
    }
    // The bytes WP 8.1 wrote for `a/`, with its measures, give the same characters.
    let wp = [0x00, 0x06, 0x00, 0x61, 0x00, 0x2F, 0x00, 0x00, 0x00, 0x59, 0x00, 0x59, 0x00, 0x01, 0x00, 0xB5, 0x00, 0x2B, 0x00];
    let code = RawVariableFunction::new(0xD4, 0x29, wp.to_vec());
    assert_eq!(code.overstrike_chars(), Some(vec!['a', '/']));
    let ours = RawVariableFunction::overstrike(&wp_core::overstrike::overstrike_parts("a/"));
    assert_eq!(ours.body[..9], wp[..9], "the part that cannot be deleted is WP's");
}
