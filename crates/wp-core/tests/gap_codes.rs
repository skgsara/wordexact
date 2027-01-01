//! Codes about the gaps in a line: underlined spaces and tabs, the end of centred or aligned
//! text, centring on a position, codes that do nothing behind flush-right text, and the
//! characters of numbers in tables. Each rule was seen in live WP 8.1 (docs/re/32).

use wp_core::{
    layout_document_pages, Attribute, CellNumberFormat, Document, FallbackMetrics, LayoutLine, LayoutOptions,
    RawVariableFunction, TabAction, Token,
};

const CENTER: TabAction = TabAction::CenterOnMargins { dot_leader: false };
const RIGHT: TabAction = TabAction::FlushRight { dot_leader: false };

fn lines(doc: &Document) -> Vec<LayoutLine> {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default()).pages[0].lines.clone()
}

/// Where each letter that is not a blank stands.
fn places(doc: &Document) -> Vec<(char, i32)> {
    lines(doc).iter().flat_map(|l| &l.glyphs).filter(|g| g.ch != ' ').map(|g| (g.ch, g.x_wpu)).collect()
}

fn place(doc: &Document, ch: char) -> i32 {
    places(doc).into_iter().find(|p| p.0 == ch).unwrap_or_else(|| panic!("no {ch}")).1
}

fn code(subgroup: u8, flags: u8) -> Token {
    Token::RawVariable(RawVariableFunction::new(0xE0, subgroup, vec![flags, 0, 0]))
}

#[test]
fn spaces_and_tabs_are_underlined_as_the_codes_say() {
    let mut doc = Document::new();
    doc.toggle_attribute(Attribute::Underline);
    let line = |doc: &mut Document| {
        doc.insert_str("a b");
        doc.insert_token(Token::HardSpace);
        doc.insert_token(Token::Tab);
        doc.insert_str("c");
        doc.insert_tab_action(RIGHT);
        doc.insert_str("d\n");
    };
    line(&mut doc);
    doc.insert_underline_gaps(false, false);
    line(&mut doc);
    doc.insert_underline_gaps(true, true);
    line(&mut doc);
    doc.insert_underline_gaps(false, true);
    line(&mut doc);
    // The underlined width of each line, the letters a, b, c and d taken out.
    let gaps = |l: &LayoutLine| -> i32 {
        l.glyphs.iter().filter(|g| g.ch == ' ' && g.underline).map(|g| g.advance_wpu).sum()
    };
    let all = lines(&doc);
    assert!(all[..4].iter().flat_map(|l| &l.glyphs).all(|g| g.ch == ' ' || g.underline));
    let spaces = gaps(&all[0]);
    let tabs = gaps(&all[2]);
    assert!(spaces > 0 && tabs > 5000, "{spaces} {tabs}");
    assert_eq!(gaps(&all[1]), 0);
    assert_eq!(gaps(&all[3]), spaces + tabs);
    // The line is without a break from the first letter to the last.
    let mut at = all[3].glyphs[0].x_wpu;
    for g in &all[3].glyphs {
        assert!((g.x_wpu - at).abs() <= 1, "{} at {at}", g.x_wpu);
        at = g.x_wpu + g.advance_wpu;
    }
    // The codes carry the value in force before them, as WP writes them.
    let codes: Vec<Vec<u8>> = doc
        .tokens()
        .iter()
        .filter_map(|t| match t {
            Token::RawVariable(v) if v.group == 0xD4 => Some(v.body[3..].to_vec()),
            _ => None,
        })
        .collect();
    assert_eq!(codes, [[0, 1], [1, 0], [1, 0]]);
}

#[test]
fn text_behind_the_end_of_alignment_follows_without_moving_what_is_aligned() {
    let typed = |before: TabAction, text: &str| {
        let mut doc = Document::new();
        doc.insert_tab_action(before);
        for c in text.chars() {
            match c {
                '~' => doc.insert_token(Token::RawSingleByte(0x89)),
                c => doc.insert_char(c),
            }
        }
        doc
    };
    for action in [CENTER, TabAction::CenterTab { dot_leader: false }, TabAction::RightTab { dot_leader: false }] {
        let (alone, with) = (typed(action, "mid"), typed(action, "mid~after"));
        assert_eq!(place(&with, 'm'), place(&alone, 'm'), "{action:?}");
        assert!(place(&with, 'a') > place(&with, 'd'));
    }
    // A number that ends before its decimal point.
    let dec = TabAction::DecimalTab { dot_leader: false };
    assert_eq!(place(&typed(dec, "a12~3.4"), 'a'), place(&typed(dec, "a12"), 'a'));
    // A tab stop behind it counts from the end of the text.
    let mut doc = typed(CENTER, "mid~");
    doc.insert_tab_action(RIGHT);
    doc.insert_str("z");
    assert!(place(&doc, 'z') > 8800);
}

#[test]
fn soft_hyphens_overstrike_and_advance_do_not_end_centred_text() {
    let centred = |middle: &dyn Fn(&mut Document)| {
        let mut doc = Document::new();
        doc.insert_tab_action(CENTER);
        doc.insert_str("Mid");
        middle(&mut doc);
        doc.insert_str("part");
        place(&doc, 'M')
    };
    let plain = centred(&|_| {});
    assert_eq!(centred(&|d| d.insert_soft_hyphen()), plain);
    assert_eq!(centred(&|d| d.insert_hyphenation_soft_return()), plain);
    let with_letter = centred(&|d| d.insert_str("a"));
    let over = centred(&|d| d.insert_overstrike("a/"));
    assert!((over - with_letter).abs() <= 2, "{over} {with_letter}");
    let moved = centred(&|d| d.insert_advance(wp_core::AdvanceKind::Right, 600));
    assert!((moved - (plain - 300)).abs() <= 1, "{moved} {plain}");
}

#[test]
fn tabs_behind_flush_right_text_do_nothing() {
    let right = |middle: Option<Token>| {
        let mut doc = Document::new();
        doc.insert_tab_action(RIGHT);
        doc.insert_str("Ri");
        doc.insert_tokens(&middle.into_iter().collect::<Vec<_>>());
        doc.insert_str("xx");
        place(&doc, 'R')
    };
    let plain = right(None);
    for sub in [0x11, 0x30, 0x40, 0x90, 0xD0] {
        assert_eq!(right(Some(code(sub, 0))), plain, "{sub:02X}");
        // WP sets this flag when it saves such a line.
        assert_eq!(right(Some(code(sub, 0x40))), plain, "{sub:02X} with the flag");
    }
}

#[test]
fn center_on_position_centres_text_where_the_code_stands() {
    let mut doc = Document::new();
    doc.insert_token(Token::Tab);
    doc.insert_str("a");
    let pen = place(&doc, 'a') + lines(&doc)[0].glyphs[0].advance_wpu;
    doc.insert_tokens(&[code(0x48, 0)]);
    doc.insert_str("MMMM");
    let m: Vec<i32> = places(&doc).into_iter().filter(|p| p.0 == 'M').map(|p| p.1).collect();
    let width = m[1] - m[0];
    assert!((m[0] + 2 * width - pen).abs() <= 1, "{m:?} {pen}");
}

/// The two codes work from their place on. WP 8.1 differs in one case: a Thousands Separator that
/// is the first code of the document changed nothing there.
#[test]
fn numbers_of_tables_are_written_with_the_characters_set_before_them() {
    let table = |thousands: Option<char>, decimal: Option<char>| {
        let mut doc = Document::new();
        if let Some(c) = decimal {
            doc.insert_decimal_align_char(c);
        }
        if let Some(c) = thousands {
            doc.insert_thousands_separator(c);
        }
        let cell = "1234567".chars().map(Token::Char).collect();
        doc.insert_table(2, 1, None, &[cell, Vec::new()], None);
        let at = doc.tokens().iter().position(|t| *t == Token::Char('1')).unwrap();
        doc.set_cursor(at);
        assert!(doc.set_table_cell_formula(Some(0), Some(1), "A1*2", CellNumberFormat::Commas(2)));
        let text = doc.plain_text();
        // Calculating again reads the numbers as they are written.
        doc.recalculate_tables();
        assert_eq!(doc.plain_text(), text);
        text.trim().strip_prefix("1234567").unwrap().trim().to_string()
    };
    assert_eq!(table(None, None), "2,469,134.00");
    assert_eq!(table(Some('.'), Some(',')), "2.469.134,00");
    assert_eq!(table(Some(' '), None), "2 469 134.00");
}
