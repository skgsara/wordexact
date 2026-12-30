//! Outlines, bullets, counters, note references and footnote options must be stored as
//! WP 8.1's own codes. See `docs/re/18-native-outline-encoding.md`.

use wp_core::wpd::unpaired_expansion_codes;
use wp_core::{
    collect_layout_index, generate_document, layout_document_pages, CounterAction,
    CounterPacketDef, CrossRefKind, Document, FallbackMetrics, FootnoteOptions, LayoutOptions,
    NoteKind, OutlinePreset, PageNumberMethod, RawVariableFunction, Token,
};

fn reload(doc: &Document) -> Document {
    Document::from_wpd_bytes(&doc.to_wpd_bytes()).expect("valid wpd")
}

fn lines(doc: &Document) -> Vec<String> {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default())
        .pages
        .iter()
        .flat_map(|p| p.lines.iter().map(|l| l.text().replace('\t', "")))
        .collect()
}

fn codes(doc: &Document) -> Vec<(u8, u8)> {
    doc.tokens()
        .iter()
        .filter_map(|t| match t {
            Token::RawVariable(v) => Some((v.group, v.subgroup)),
            _ => None,
        })
        .collect()
}

fn assert_no_private_codes(doc: &Document) {
    for (g, s) in codes(doc) {
        assert!(
            !matches!((g, s), (0xDC, 0x50..=0x55) | (0xD4, 0x60)),
            "private code {g:02X} {s:02X} written"
        );
    }
    for pkt in &doc.wpd_prefix().unwrap().packets {
        assert!(!pkt.data.starts_with(b"WEO1") && !pkt.data.starts_with(b"WEC1"));
    }
}

fn raw(group: u8, subgroup: u8, body: &[u8]) -> Token {
    Token::RawVariable(RawVariableFunction {
        group,
        subgroup,
        body: body.to_vec(),
    })
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// Item as written by wordexact before native encoding.
fn old_item(level: u8, is_bullet: bool, cached: char) -> [Token; 4] {
    [
        raw(0xDC, 0x51, &[0, 2, 0, level, u8::from(is_bullet)]),
        Token::Char(cached),
        raw(0xDC, 0x52, &[3, 0, 0]),
        Token::Tab,
    ]
}

fn old_counter(action: u8, level: u8, value: u8, name: &str) -> Token {
    let mut body = vec![0, 8 + name.len() as u8, 0, action, level, value, 0, 0, 0];
    body.extend([name.len() as u8, 0]);
    body.extend(name.as_bytes());
    raw(0xDC, 0x54, &body)
}

#[test]
fn outline_items_are_native_paragraph_numbers() {
    let mut doc = Document::new();
    doc.insert_outline_define(OutlinePreset::Legal, None);
    for (level, text) in [(1, "Top\n"), (2, "Sub\n"), (2, "Sub\n"), (1, "Next\n")] {
        doc.insert_outline_item(level, false, "ignored");
        doc.insert_str(text);
    }
    let rt = reload(&doc);
    assert_eq!(rt.tokens(), doc.tokens());
    assert_eq!(lines(&rt)[..4], ["1.Top", "1.1.Sub", "1.2.Sub", "2.Next"]);
    // The cached text agrees with the computed numbers.
    assert!(rt.plain_text().contains("1.2."));
    assert_no_private_codes(&rt);
    let c = codes(&rt);
    for native in [(0xD3, 0x0E), (0xD8, 0x06), (0xD4, 0x32), (0xDA, 0x0C), (0xDA, 0x0D), (0xD4, 0x33)] {
        assert!(c.contains(&native), "missing {native:02X?}");
    }
}

#[test]
fn numbering_continues_across_definitions_until_reset() {
    let mut doc = Document::new();
    doc.insert_outline_item(1, false, "");
    doc.insert_str("a\n");
    // Without a definition WP's Paragraph outline is defined first.
    let RawVariableFunction { body, .. } = RawVariableFunction::para_number_set_code(&[4, 0, 0, 0, 0, 0, 0, 0]);
    doc.insert_token(raw(0xD8, 0x06, &body));
    doc.insert_outline_item(1, false, "");
    doc.insert_str("b\n");
    let define = doc
        .tokens()
        .iter()
        .find(|t| matches!(t, Token::RawVariable(v) if v.outline_define().is_some()))
        .cloned()
        .unwrap();
    doc.insert_token(define);
    doc.insert_outline_item(1, false, "");
    doc.insert_str("c\n");
    doc.insert_outline_define(OutlinePreset::Outline, None);
    doc.insert_outline_item(1, false, "");
    doc.insert_str("d\n");
    // One value for the second level only, as WP writes when just that level is set.
    doc.insert_token(raw(0xD8, 0x06, &[0, 4, 0, 1, 1, 1, 0]));
    doc.insert_outline_item(2, false, "");
    doc.insert_str("e\n");
    assert_eq!(lines(&reload(&doc))[..5], ["1.a", "5.b", "6.c", "I.d", "B.e"]);
}

#[test]
fn every_preset_survives_its_packet() {
    for preset in (0..7).map(|i| OutlinePreset::from_u8(i).unwrap()) {
        let mut doc = Document::new();
        doc.insert_outline_define(preset, None);
        let mut counts = [0; 8];
        let mut want = Vec::new();
        for level in 1..=8 {
            doc.insert_outline_item(level, false, "");
            doc.insert_str("x\n");
            wp_core::advance_outline_counts(&mut counts, level);
            want.push(format!("{}x", wp_core::format_outline_marker(preset, level, &counts)));
        }
        assert_eq!(lines(&reload(&doc))[..8], want, "{preset:?}");
    }
}

#[test]
fn bullets_are_paragraph_styles() {
    let mut doc = Document::new();
    for text in ["One\n", "Two\n"] {
        doc.insert_bullet_item(1);
        doc.insert_str(text);
    }
    doc.set_cursor(doc.tokens().len() - 1);
    assert!(doc.demote_outline_at_cursor());
    let mut promoted = doc.clone();
    assert!(promoted.promote_outline_at_cursor());
    assert!(!promoted.promote_outline_at_cursor(), "level 1 is the top");
    assert_eq!(lines(&promoted)[..2], ["•One", "•Two"]);
    doc.set_cursor(doc.tokens().len());
    doc.insert_str("Tail");
    let rt = reload(&doc);
    assert_eq!(lines(&rt), ["•One", "◦Two", "Tail"]);
    assert_no_private_codes(&rt);
    let names: Vec<String> = rt.styles().into_iter().map(|s| s.name).collect();
    assert!(names.contains(&"Bullet 1".to_string()) && names.contains(&"Bullet 2".to_string()));
}

#[test]
fn counters_are_native_and_restart_deeper_levels_at_one() {
    let mut doc = Document::new();
    let name = "A counter name too long";
    doc.define_counter(&CounterPacketDef {
        name: name.to_string(),
        levels: 2,
        methods: [PageNumberMethod::Arabic, PageNumberMethod::UpperAlpha, Default::default(), Default::default(), Default::default()],
        initial_values: [1; 5],
    });
    for (level, action) in [
        (1, CounterAction::Display),
        (2, CounterAction::IncreaseAndDisplay),
        (1, CounterAction::IncreaseAndDisplay),
        (2, CounterAction::Display),
        (1, CounterAction::Set { value: 7 }),
        (1, CounterAction::Display),
        (1, CounterAction::Decrease),
        (1, CounterAction::Display),
    ] {
        doc.insert_counter_op(name, level, action);
    }
    doc.insert_counter_op("New", 1, CounterAction::IncreaseAndDisplay);
    doc.insert_cross_ref_target("here");
    doc.insert_cross_ref(&CrossRefKind::Counter(name.to_string()), "here");
    generate_document(&mut doc, &FallbackMetrics, &LayoutOptions::default());
    let rt = reload(&doc);
    assert_eq!(lines(&rt), ["1B2A7626"]);
    assert!(rt.plain_text().starts_with("1B2A762"));
    assert_no_private_codes(&rt);
    let idx = collect_layout_index(&rt, &FallbackMetrics, &LayoutOptions::default());
    assert_eq!(idx.targets["here"].counter_values["A counter name "], "6");
    assert!(!rt.tokens().iter().any(|t| matches!(t, Token::RawVariable(v) if v.merge_field_name().is_some())));
    let packets = &rt.wpd_prefix().unwrap().packets;
    assert!(packets.iter().filter(|p| p.packet_type == 0x11).all(|p| p.data.len() == 198));
}

#[test]
fn note_references_carry_the_wp_number_style() {
    let mut doc = Document::new();
    doc.insert_footnote(&[Token::Char('f')]);
    doc.insert_endnote(&[Token::Char('e')]);
    let rt = reload(&doc);
    let c = codes(&rt);
    for (kind, on, num) in [(NoteKind::Footnote, 0x00, 0x0E), (NoteKind::Endnote, 0x02, 0x10)] {
        let i = c.iter().position(|&x| x == (0xD7, on)).unwrap();
        assert_eq!(
            c[i..i + 6],
            [(0xD7, on), (0xDD, 0x0A), (0xDA, num), (0xDA, num + 1), (0xDD, 0x0B), (0xD7, on + 1)],
            "{kind:?}"
        );
    }
    assert_eq!(lines(&rt), ["11"]);
}

#[test]
fn footnote_options_are_native_codes() {
    let opts = FootnoteOptions {
        restart_each_page: true,
        separator_width_wpu: 3600,
        space_between_notes_wpu: 300,
    };
    let mut doc = Document::new();
    doc.set_footnote_options(opts);
    let rt = reload(&doc);
    assert_no_private_codes(&rt);
    let mut got = FootnoteOptions::default();
    for t in rt.tokens().iter() {
        if let Token::RawVariable(v) = t {
            if let Some(o) = v.footnote_option() {
                got.apply(o);
            }
        }
    }
    assert_eq!(got, opts);
}

fn sample() -> Document {
    let mut doc = Document::new();
    doc.insert_str("Intro\n");
    doc.insert_bullet_item(1);
    doc.insert_str("b\n");
    doc.insert_outline_define(OutlinePreset::Legal, None);
    doc.insert_outline_item(2, false, "");
    doc.insert_str("n");
    doc.insert_counter_op("Fig", 1, CounterAction::IncreaseAndDisplay);
    doc.insert_footnote(&[Token::Char('f')]);
    doc.insert_str("\nhead");
    let pid = doc.ensure_builtin_heading_style(1);
    let len = doc.tokens().len();
    doc.apply_style_to_range(pid, len - 4, len);
    doc
}

/// WP 8.1 hangs on a file with half of an On/Off pair, whatever edit produced it.
#[test]
fn no_edit_can_save_half_a_code_pair() {
    let doc = sample();
    let min = doc.min_cursor();
    let len = doc.tokens().len();
    let check = |d: &Document, what: &str| {
        let saved = wp_core::parse_wpd(&d.to_wpd_bytes()).unwrap();
        assert!(unpaired_expansion_codes(saved.tokens.iter()).is_empty(), "{what}");
    };
    check(&doc, "sample");
    for pos in min..len {
        let (mut back, mut fwd) = (doc.clone(), doc.clone());
        back.set_cursor(pos + 1);
        fwd.set_cursor(pos);
        assert_eq!(back.delete_backward().as_ref(), doc.tokens().get(pos));
        assert_eq!(fwd.delete_forward().as_ref(), doc.tokens().get(pos));
        // Deleting single tokens removes whole units, not only at save time.
        assert!(unpaired_expansion_codes(back.tokens().iter()).is_empty(), "backspace {pos}");
        assert!(unpaired_expansion_codes(fwd.tokens().iter()).is_empty(), "delete {pos}");
        for end in pos..=len {
            let mut cut = doc.clone();
            cut.delete_range(pos, end);
            check(&cut, &format!("range {pos}..{end}"));
        }
    }
}

#[test]
fn backspace_removes_a_marker_as_one_unit() {
    let mut doc = Document::new();
    doc.insert_bullet_item(1);
    doc.delete_backward();
    doc.insert_outline_item(1, false, "");
    doc.delete_backward();
    doc.delete_backward();
    doc.insert_footnote(&[Token::Char('f')]);
    doc.delete_backward();
    doc.insert_str("x");
    assert_eq!(doc.plain_text().trim(), "x");
    assert_eq!(lines(&reload(&doc)), ["x"]);
}

/// WP 8.1 regenerates the inside of these units and drops text typed there.
#[test]
fn typing_never_lands_inside_a_unit() {
    let doc = sample();
    for pos in doc.min_cursor()..=doc.tokens().len() {
        let mut d = doc.clone();
        d.set_cursor(pos);
        d.insert_str("\n~~");
        d.insert_token(Token::Char('~'));
        let shown = lines(&reload(&d)).concat();
        assert!(shown.contains("~~~"), "text at {pos} lost: {shown}");
        let (mut open, mut depth) = (false, 0i32);
        for t in d.tokens().iter() {
            match t {
                Token::RawVariable(v) => match v.expansion_pair() {
                    Some((0xDD, 0x02 | 0x08 | 0x0A, _)) | None => {}
                    Some((_, _, on)) => depth += if on { 1 } else { -1 },
                },
                Token::Char('~') => open |= depth != 0,
                _ => {}
            }
        }
        assert!(!open, "typed inside a unit at {pos}");
    }
}

/// A file written by wordexact before native encoding opens with the same visible text and is
/// saved without any private code.
#[test]
fn old_private_codes_are_upgraded_on_load() {
    let mut doc = Document::new();
    let prefix = doc.ensure_wpd_prefix_mut();
    let mut weo = b"WEO1\x02\0".to_vec();
    weo.extend(utf16("Legal"));
    let outline = prefix.append_packet(0x08, 0x31, 1, weo) as u8;
    let mut wec = b"WEC1\x02\0\0\0\0\0".to_vec();
    wec.extend([3u32, 1, 1, 1, 1].iter().flat_map(|v| v.to_le_bytes()));
    wec.extend(utf16("Fig"));
    let counter = prefix.append_packet(0x08, 0x11, 1, wec) as u8;
    let note = prefix.add_subdocument_packet(&[Token::Char('n')]);

    let old_note = [
        Token::RawVariable(RawVariableFunction::note_on_code(NoteKind::Footnote, note)),
        Token::AttrOn(wp_core::Attribute::Superscript),
        raw(0xDA, 0x0E, &[3, 1, 0, 0, 0, 0]),
        raw(0xDA, 0x0F, &[3, 0, 0]),
        Token::AttrOff(wp_core::Attribute::Superscript),
        Token::RawVariable(RawVariableFunction::note_off_code(NoteKind::Footnote)),
    ];
    let mut t: Vec<Token> = Vec::new();
    t.extend(old_item(1, true, '•'));
    t.extend("Bul\n".chars().map(tok));
    t.extend(old_item(1, false, 'I'));
    t.extend("Undefined\n".chars().map(tok));
    t.push(raw(0xDC, 0x50, &[0x80, 1, outline, 0, 1, 0, 2]));
    t.extend(old_item(1, false, '9'));
    t.extend("Top\n".chars().map(tok));
    t.extend(old_item(2, false, '9'));
    t.extend("Sub\n".chars().map(tok));
    t.push(raw(0xD4, 0x60, &[0, 5, 0, 1, 0x60, 0x09, 100, 0]));
    t.push(raw(0xDC, 0x53, &[0x80, 1, counter, 0, 1, 0, 2]));
    for (code, shown) in [
        (old_counter(4, 1, 0, "Fig"), true),
        (old_counter(0, 1, 9, "Fig"), false),
        (old_counter(3, 1, 0, "Fig"), true),
        (old_counter(4, 1, 0, "Undefined"), true),
    ] {
        t.push(code);
        if shown {
            t.push(Token::Char('0'));
            t.push(raw(0xDC, 0x55, &[3, 0, 0]));
        }
    }
    t.extend(old_note);
    t.extend("End".chars().map(tok));
    doc.insert_tokens(&t);

    let up = reload(&doc);
    assert_eq!(lines(&up), ["•Bul", "I.Undefined", "1.Top", "1.1.Sub", "4911End"]);
    assert_no_private_codes(&up);
    let saved = up.to_wpd_bytes();
    assert!(reload(&up).to_wpd_bytes() == saved, "upgrade must be stable");
}

fn tok(c: char) -> Token {
    if c == '\n' {
        Token::HardReturn
    } else {
        Token::Char(c)
    }
}
