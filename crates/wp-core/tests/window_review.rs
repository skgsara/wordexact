//! Faults found by the review of the window work.
use wp_core::*;
use wp_core::table_looks::TABLE_LOOKS;

fn rect(x: i32) -> VectorShape {
    VectorShape::Rect { x, y: 10, w: 100, h: 100, radius_wpu: 0, fill_rgb: None, stroke_rgb: Some([0; 3]), stroke_wpu: 12, dash: 0 }
}

#[test]
fn deep_groups_lose_no_shape() {
    for depth in [3, 15, 16, 17, 18, 30, 70] {
        let mut g = VectorShape::Group { shapes: vec![rect(0), rect(200)] };
        for i in 0..depth {
            g = VectorShape::Group { shapes: vec![g, rect(300 + 10 * i)] };
        }
        let scene = VectorScene { width_wpu: 4000, height_wpu: 3000, bg_rgb: None, shapes: vec![g] };
        assert_eq!(scene.to_vector_graphic().primitives.len(), depth as usize + 2, "{depth}");
        let again = VectorScene::from_wpg2_bytes(&scene.to_wpg2_bytes()).unwrap();
        assert_eq!(again.to_vector_graphic(), scene.to_vector_graphic());
    }
}

#[test]
fn undo_keeps_its_room_when_the_number_goes_down() {
    let entry = |n: usize| {
        let mut d = Document::new();
        d.begin_undo_capture();
        d.insert_str(&"x".repeat(n));
        d.finish_undo_capture(None, None).unwrap()
    };
    let size = entry(1000).estimated_bytes();
    let mut log = UndoLog::new(100, size * 20);
    (0..19).for_each(|_| log.push(entry(1000)));
    log.set_max_entries(2);
    log.set_max_entries(100);
    (0..15).for_each(|_| log.push(entry(1000)));
    assert_eq!(log.undo_len(), 17);
}

#[test]
fn outline_in_a_table_keeps_the_table() {
    let mut doc = Document::new();
    let cells: Vec<Vec<Token>> = (0..4).map(|_| vec![]).collect();
    doc.insert_table(2, 2, None, &cells, None);
    for c in ["A1", "B1", "A2", "B2"] {
        doc.set_cursor(doc.table_places()[0].cell(c).unwrap());
        doc.insert_outline_item(1, false, "");
        doc.insert_str(c);
        doc.insert_token(Token::HardReturn);
        doc.insert_outline_item(2, false, "");
        doc.insert_str("under");
    }
    let count = |d: &Document| {
        d.tokens().iter().filter(|t| matches!(t, Token::RawVariable(v) if v.is_table_cell() || v.is_table_row() || v.is_table_off())).count()
    };
    let n = count(&doc);
    for c in ["A1", "B1", "A2", "B2"] {
        for what in 0..6 {
            let mut d = doc.clone();
            d.set_cursor(d.table_places()[0].cell(c).unwrap() + 3);
            match what {
                0 => d.move_outline_family(true),
                1 => d.move_outline_family(false),
                2 => d.hide_outline_family(),
                3 => d.show_outline_levels(1),
                4 => d.show_outline_levels(0),
                _ => d.toggle_outline_body_text(),
            };
            assert_eq!(count(&d), n, "{c} {what}");
            for k in ["A1", "B1", "A2", "B2"] {
                let at = d.table_places()[0].cell(k).unwrap();
                let text: String = (at..d.tokens().len()).map_while(|i| match d.tokens()[i].clone() { Token::RawVariable(v) if v.is_table_cell() || v.is_table_row() || v.is_table_off() => None, t => Some(t.to_plain_text().map_or(String::new(), |c| c.to_string())) }).collect();
                if what < 4 || what == 5 { assert!(text.contains(k), "{c} {what} cell {k}: {text:?}\n{}", d.reveal_codes_string()); }
            }
        }
    }
}

#[test]
fn cell_names_as_long_as_one_likes() {
    let mut doc = Document::new();
    doc.insert_table(2, 2, None, &[], None);
    let t = &doc.table_places()[0];
    assert_eq!(t.cell(&format!("{}1", "Z".repeat(50))), t.cell("B1"));
    assert_eq!(t.cell("A99999999999999999999999"), None);
}

#[test]
fn a_link_with_codes_keeps_its_length() {
    let mut doc = Document::new();
    doc.insert_str("see ");
    let a = doc.cursor();
    doc.insert_str("one ");
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str("two");
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str(" three");
    let b = doc.cursor();
    doc.insert_str(" end");
    let def = |b: &str| HyperlinkDef { target: String::new(), bookmark: b.into() };
    doc.apply_hyperlink_to_range(&def("mark"), a, b);
    doc.move_cursor_doc_end();
    doc.insert_bookmark("mark");
    let text = doc.plain_text();
    let before = doc.hyperlinks()[0].3.clone();
    assert!(doc.rename_bookmark("mark", "other"));
    let l = doc.hyperlinks();
    assert_eq!((l.len(), l[0].3.clone(), l[0].2.bookmark.as_str()), (1, before.clone(), "other"));
    doc.set_cursor(l[0].0 + 3);
    assert!(doc.change_hyperlink_at_cursor(&def("third")));
    assert_eq!(doc.hyperlinks()[0].3, before);
    assert_eq!(doc.plain_text(), text);
}

#[test]
fn a_selected_bookmark_with_links_in_front_is_renamed_in_place() {
    let mut doc = Document::new();
    doc.insert_str("link one two three");
    doc.insert_bookmark("x");
    let min = doc.min_cursor();
    doc.insert_selected_bookmark("mark", min + 9, min + 12);
    doc.apply_hyperlink_to_range(&HyperlinkDef { target: String::new(), bookmark: "mark".into() }, min, min + 4);
    assert!(doc.rename_bookmark("mark", "a much longer name"));
    assert_eq!(doc.bookmark_range("a much longer name").map(|(a, b)| doc.plain_text_range(a, b)).as_deref(), Some("two"));
    assert_eq!(doc.hyperlinks()[0].3, "link");
}

#[test]
fn looks_twice_and_on_small_tables() {
    for look in &TABLE_LOOKS {
        for (c, r) in [(1, 1), (1, 3), (3, 1), (2, 2), (5, 6)] {
            let mut doc = Document::new();
            let cells: Vec<Vec<Token>> = (0..c * r).map(|i| vec![Token::Char(char::from(b'a' + i as u8))]).collect();
            doc.insert_table(c, r, None, &cells, None);
            doc.set_cursor(doc.table_places()[0].cell("A1").unwrap());
            let text = doc.plain_text();
            for l in [look, &TABLE_LOOKS[8], look] {
                assert!(doc.set_table_look(l, false), "{} {c} {r}", look.name);
            }
            let letters = |s: &str| s.chars().filter(|c| c.is_alphabetic()).collect::<String>();
            assert_eq!(letters(&doc.plain_text()), letters(&text), "{}", look.name);
            Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        }
    }
}

#[test]
fn hidden_text_keeps_its_letters() {
    let mut doc = Document::new();
    doc.insert_outline_item(1, false, "");
    doc.insert_str("Top");
    doc.insert_token(Token::HardReturn);
    doc.insert_outline_item(2, false, "");
    doc.insert_str("漢字 and 😀");
    doc.move_cursor_doc_start();
    let text = doc.plain_text();
    doc.hide_outline_family();
    doc.show_outline_family();
    assert_eq!(doc.plain_text(), text);
}

#[test]
fn a_style_without_its_end_can_be_deleted() {
    let mut doc = Document::new();
    doc.insert_str("one\ntwo");
    let pid = doc.create_style("Mine", StyleKind::Paragraph, &[Token::AttrOn(Attribute::Bold)], &[]);
    let at = doc.cursor();
    doc.apply_style_to_range(pid, at, at);
    let n = doc.tokens().len();
    for cut in 0..n {
        let mut d = doc.clone();
        d.delete_range(cut, cut + 1);
        for leave in [false, true] {
            let mut e = d.clone();
            let t = e.plain_text();
            e.delete_style(pid, !leave);
            assert_eq!(e.plain_text(), t, "{cut}");
            let b = e.to_wpd_bytes();
            let again = Document::from_wpd_bytes(&b).unwrap();
            assert!(!again.reveal_codes_string().contains("Mine"), "{cut}");
        }
    }
}

/// Every replacement read the whole document again: 30,000 of them took minutes.
#[test]
fn replacing_codes_in_a_long_text_ends_soon() {
    let mut doc = Document::new();
    doc.insert_tokens(&(0..3000).flat_map(|_| [Token::Char('a'), Token::HardReturn]).collect::<Vec<_>>());
    let start = std::time::Instant::now();
    assert_eq!(doc.replace_with_codes("a[HRt]", "b ", FindOptions::default(), None, usize::MAX), 3000);
    assert!(start.elapsed().as_secs() < 30);
    assert_eq!(doc.plain_text(), "b ".repeat(3000));
}

#[test]
fn whole_words_and_limits_count_when_codes_are_replaced() {
    let mut doc = Document::new();
    doc.insert_str("cat\nconcat\ncat\ncats\ncat\n");
    let whole = FindOptions { whole_word: true, ..FindOptions::default() };
    assert_eq!(doc.clone().replace_with_codes("cat[HRt]", "x ", whole, None, 99), 3);
    let end = doc.tokens().len() - 1;
    let min = doc.min_cursor();
    assert_eq!(doc.replace_with_codes("cat[HRt]", "x ", whole, Some(min..end), 99), 2);
    assert_eq!(doc.plain_text(), "x concat\nx cats\ncat\n");
}

/// Measured in live WP 8.1: the lines stand half of the space between the columns outside of the margins, the text
/// one line and 33 WPU below, and 33 WPU are left under it.
#[test]
fn a_border_stands_around_columns() {
    use border_styles::{BorderFill, BORDER_STYLES, FILL_STYLES};
    let page = |border: Option<&str>, fill: Option<&str>| {
        let mut d = Document::new();
        d.insert_str("above\n");
        d.insert_columns_define(ColumnType::Newspaper, 2, 600, None, 65_536);
        d.insert_str("one\ntwo");
        let choice = BorderFill {
            border: border.and_then(|n| BORDER_STYLES.iter().find(|b| b.name == n)),
            fill: fill.and_then(|n| FILL_STYLES.iter().find(|b| b.name == n)),
            ..Default::default()
        };
        d.set_column_border(&choice, true);
        assert_eq!(d.column_border_at_cursor(), choice, "the dialog shows what is there");
        d.insert_columns_off();
        d.insert_str("below");
        let d = Document::from_wpd_bytes(&d.to_wpd_bytes()).unwrap();
        layout::layout_document_pages(&d, &layout::FallbackMetrics::default(), &Default::default()).pages[0].as_ref().clone()
    };
    let y = |p: &layout::PageLayout, c: char| p.lines.iter().find(|l| l.glyphs.first().is_some_and(|g| g.ch == c)).unwrap().y_top_wpu;
    let plain = page(None, None);
    assert!(plain.table_rules.is_empty());
    let single = page(Some("Single"), None);
    let x: Vec<i32> = single.table_rules.iter().flat_map(|r| [r.x0_wpu, r.x1_wpu]).collect();
    let (left, right) = (*x.iter().min().unwrap(), *x.iter().max().unwrap());
    assert!((880..=900).contains(&left) && (9290..=9320).contains(&right), "{left} {right}");
    assert_eq!(single.table_rules.len(), 4);
    let moved = y(&single, 'o') - y(&plain, 'o');
    assert!((45..=49).contains(&moved), "{moved}");
    let below = y(&single, 'b') - y(&plain, 'b');
    assert_eq!(below, 2 * moved);
    let fill = page(None, Some("10% Fill"));
    assert_eq!((y(&fill, 'o'), y(&fill, 'b')), (y(&plain, 'o'), y(&plain, 'b')));
}

#[test]
fn a_moved_first_family_leaves_the_start_of_the_numbers_in_front() {
    let mut doc = Document::new();
    for t in ["One", "Two", "Three"] {
        doc.insert_outline_item(1, false, "");
        doc.insert_str(t);
        doc.insert_token(Token::HardReturn);
    }
    doc.move_cursor_doc_start();
    assert!(doc.move_outline_family(false));
    // An indent stands behind the numbers, as WP puts it there.
    assert_eq!(doc.plain_text(), "1.Two\n2.One\n3.Three\n");
    assert!(doc.move_outline_family(true));
    assert_eq!(doc.plain_text(), "1.One\n2.Two\n3.Three\n");
}

/// Bytes of live WP 8.1: one packet, and a code at each end that names it. wordexact wrote two packets with a bit that
/// real files have on deleted marks, and WP took both codes out when it opened the file.
#[test]
fn a_bookmark_around_text_is_wps() {
    let mut doc = Document::new();
    doc.insert_str("one two three");
    let at = doc.cursor();
    doc.insert_selected_bookmark("sel", at - 9, at - 6);
    let code = |t: &Token| if let Token::RawVariable(v) = t { (v.group, v.subgroup) == (0xD4, 0x25) } else { false };
    let codes: Vec<Vec<u8>> = doc.tokens().iter().filter(|t| code(t)).map(|t| if let Token::RawVariable(v) = t { v.body.clone() } else { vec![] }).collect();
    let pid = doc.bookmarks()[0].1;
    let [a, b] = pid.to_le_bytes();
    assert_eq!(codes, [vec![0x87, 1, a, b, 0, 0], vec![0x86, 1, a, b, 0, 0, 0, 0, 0, 0]]);
    let data = |d: &Document| d.wpd_prefix().unwrap().packets.iter().find(|p| p.packet_type == 9).unwrap().data.clone();
    assert_eq!(data(&doc)[2], 0x18);

    // What WP made of `long name of it`, where byte 3 is 0, and a QuickMark with the bit `80`.
    let mut doc = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
    let mut wps = vec![0, 0, 0x18, 0];
    wps.extend("long name of it\0".encode_utf16().flat_map(u16::to_le_bytes));
    let prefix = doc.ensure_wpd_prefix_mut();
    prefix.packets.iter_mut().find(|p| p.packet_type == 9).unwrap().data = wps;
    assert_eq!(doc.bookmark_range("long name of it").map(|(a, b)| doc.plain_text_range(a, b)).as_deref(), Some("two"));
    let prefix = doc.ensure_wpd_prefix_mut();
    let quick = prefix.append_packet(0, 9, 1, vec![0, 0, 0xC8, 0x81, 0, 0]);
    doc.insert_token(Token::RawVariable(RawVariableFunction::bookmark_ref(quick)));
    assert!(doc.find_quickmark().is_some());
    assert!(doc.delete_bookmark("long name of it"));
    assert_eq!(doc.bookmarks().len(), 1);
}
