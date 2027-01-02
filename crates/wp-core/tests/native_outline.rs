//! Outlines, bullets, counters, note references and footnote options must be stored as
//! WP 8.1's own codes. See `docs/re/18-native-outline-encoding.md`.

use wp_core::wpd::unpaired_expansion_codes;
use wp_core::{
    collect_layout_index, execute_macro, generate_document, layout_document_pages, CounterAction,
    CounterPacketDef, CrossRefKind, Document, FallbackMetrics, FindOptions, FootnoteOptions,
    HeadlessMacroHost, LayoutOptions, MacroHost, NoteKind, OutlinePreset, PageNumberMethod,
    RawVariableFunction, StyleKind, Token, UndoLog, DEFAULT_MAX_MACRO_STEPS,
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
    Token::RawVariable(RawVariableFunction::new(group, subgroup, body.to_vec()))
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
    doc.insert_outline_define(OutlinePreset::Paragraph, None);
    doc.insert_outline_item(1, false, "");
    doc.insert_str("a\n");
    let body = RawVariableFunction::para_number_set_code(&[4, 0, 0, 0, 0, 0, 0, 0])
        .body
        .clone();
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
    doc.set_cursor(find(&doc, "Two").1);
    assert!(doc.demote_outline_at_cursor());
    let mut promoted = doc.clone();
    assert!(promoted.promote_outline_at_cursor());
    assert!(!promoted.promote_outline_at_cursor(), "level 1 is the top");
    assert_eq!(lines(&promoted)[..2], ["•One", "•Two"]);
    doc.set_cursor(doc.tokens().len());
    doc.insert_str("Tail");
    let rt = reload(&doc);
    // Return goes on with the bullet, as WP 8.1 does.
    // WP's 4,1, the larger hollow bullet; the small one is 4,45.
    assert_eq!(lines(&rt), ["•One", "⚬Two", "•Tail"]);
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
    assert!(!rt.tokens().iter().any(|t| matches!(t, Token::RawVariable(v) if v.merge_code().is_some())));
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
        ..FootnoteOptions::default()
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
    // The code names the packet of its line style.
    assert!(got.separator_style.is_some_and(|pid| pid != 0));
    assert_eq!(got, FootnoteOptions { separator_style: got.separator_style, ..opts });
}

fn sample() -> Document {
    let mut doc = Document::new();
    doc.insert_str("Intro\n");
    doc.insert_bullet_item(1);
    doc.insert_str("b\n");
    doc.delete_backward(); // the next bullet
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
    let heading_end = 1 + doc.tokens().iter().rposition(|t| *t == Token::Char('d')).unwrap();
    let marker = |sub| move |t: &Token| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, sub));
    let places = |sub| (min..len).filter(|&i| marker(sub)(&doc.tokens()[i])).collect::<Vec<_>>();
    let style_ends: Vec<_> = places(8).into_iter().zip(places(9)).map(|(a, b)| a..=b).collect();
    for pos in min..len {
        let (mut back, mut fwd) = (doc.clone(), doc.clone());
        back.set_cursor(pos + 1);
        fwd.set_cursor(pos);
        let (before, after) = (back.delete_backward(), fwd.delete_forward());
        if let Some(codes) = style_ends.iter().find(|r| r.contains(&pos) && pos < heading_end) {
            // It also steps over the end codes of the bullet, or deletes the Hard Return in them.
            let ret = codes.clone().find(|&i| doc.tokens()[i] == Token::HardReturn).unwrap();
            let back = if pos < ret { Token::Char('b') } else { Token::HardReturn };
            let ahead = if pos <= ret { ret } else { codes.end() + 1 };
            assert_eq!((before, after), (Some(back), doc.tokens().get(ahead).cloned()));
        } else if pos < heading_end {
            assert_eq!(before.as_ref(), doc.tokens().get(pos));
            assert_eq!(after.as_ref(), doc.tokens().get(pos));
        } else {
            // WP 8.1 steps over the end codes of a style: nothing follows them here.
            assert_eq!((before, after), (Some(Token::Char('d')), None));
        }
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

fn find(doc: &Document, text: &str) -> (usize, usize) {
    let opts = FindOptions { case_sensitive: true, ..Default::default() };
    doc.find_text(text, 0, opts).unwrap_or_else(|| panic!("{text:?} not found"))
}

/// Cutting half of a counter display and pasting it further down used to turn everything between
/// into a "number", which WP 8.1 throws away.
#[test]
fn a_block_never_splits_a_unit() {
    let mut doc = Document::new();
    doc.insert_str("Figure ");
    doc.insert_counter_op("Fig", 1, CounterAction::IncreaseAndDisplay);
    doc.insert_str("after words\nplain line");
    let (lo, hi) = find(&doc, "after");
    let clip = doc.tokens_range(lo - 1, hi);
    assert_eq!(doc.delete_range(lo - 1, hi), clip);
    assert!(unpaired_expansion_codes(clip.iter()).is_empty());
    assert!(unpaired_expansion_codes(doc.tokens().iter()).is_empty());
    doc.set_cursor(doc.tokens().len());
    doc.insert_tokens(&clip);
    assert_eq!(lines(&reload(&doc)), ["Figure  words", "plain line2after"]);

    let doc = sample();
    for lo in doc.min_cursor()..doc.tokens().len() {
        for hi in lo + 1..=doc.tokens().len() {
            let (mut cut, clip) = (doc.clone(), doc.tokens_range(lo, hi));
            cut.delete_range(lo, hi);
            for t in [&cut.tokens().to_vec(), &clip] {
                assert!(unpaired_expansion_codes(t.iter()).is_empty(), "{lo}..{hi}");
            }
        }
    }
}

#[test]
fn a_number_stretched_over_paragraphs_is_not_saved() {
    let mut t = RawVariableFunction::counter_display_tokens(1, 1, "2");
    t.splice(2..2, " words\nplain".chars().map(tok));
    let last = t.len() - 1;
    assert_eq!(unpaired_expansion_codes(t.iter()), [0, last]);
    let mut doc = Document::new();
    doc.insert_tokens(&t);
    assert_eq!(lines(&reload(&doc)), ["2 words", "plain"]);
}

fn note_texts(doc: &Document) -> Vec<String> {
    let text = |pid| {
        let toks = doc.subdocument_tokens(pid)?;
        Some(toks.iter().filter_map(Token::to_plain_text).collect::<String>())
    };
    doc.tokens()
        .iter()
        .filter_map(|t| match t {
            Token::RawVariable(v) if (v.group, v.subgroup) == (0xD7, 0) => {
                Some(text(v.prefix_ids()[0]).expect("note packet"))
            }
            _ => None,
        })
        .collect()
}

fn chars(s: &str) -> Vec<Token> {
    s.chars().map(tok).collect()
}

/// Every style and note reference must point at a packet of its own type, with its hash.
fn assert_references_match(doc: &Document) {
    let prefix = doc.wpd_prefix().unwrap();
    for t in doc.tokens().iter() {
        let Token::RawVariable(v) = t else { continue };
        let want = match v.group {
            0xDD => 0x30,
            0xD7 => 0x08,
            0xDA | 0xDB => 0x11,
            _ => continue,
        };
        for pid in v.prefix_ids() {
            let pkt = prefix.packet_by_id(pid).expect("dangling reference");
            assert_eq!(pkt.packet_type, want, "{t:?}");
            if let (0xDD, 0 | 4 | 6 | 8) = (v.group, v.subgroup) {
                assert_eq!(v.body[6..8], pkt.data[28..30], "style hash");
            }
        }
    }
}

/// Pasted codes used to keep the source document's packet numbers: a bullet then pointed at a
/// note (WP 8.1 crashes) and a note at some other note.
#[test]
fn pasting_brings_the_packets_along() {
    let mut src = Document::new();
    src.insert_bullet_item(1);
    src.insert_str("Clause");
    src.insert_counter_op("Fig", 1, CounterAction::IncreaseAndDisplay);
    src.insert_footnote(&chars("citation"));
    let clip = src.tokens_range(0, src.tokens().len());

    let mut dst = Document::new();
    dst.insert_str("hello");
    dst.insert_footnote(&chars("own note"));
    dst.insert_str("\n");
    let before = dst.to_wpd_bytes();
    dst.begin_undo_capture();
    dst.insert_tokens_from(src.wpd_prefix(), &clip);
    let entry = dst.finish_undo_capture(None, None).unwrap();
    let pasted = dst.to_wpd_bytes();
    let mut rt = reload(&dst);
    // Each note starts with its number, as in WP's own files.
    assert_eq!(note_texts(&rt), ["1 own note", "2 citation"]);
    assert_eq!(lines(&rt), ["hello1", "•Clause22"]);
    assert_references_match(&rt);

    // Pasting again reuses the style and counter instead of adding a second one of that name.
    rt.insert_str("\n");
    rt.insert_tokens_from(src.wpd_prefix(), &clip);
    assert_references_match(&rt);
    let names = |d: &Document| {
        let mut n: Vec<_> = d.styles().into_iter().map(|s| s.name).collect();
        n.sort();
        n
    };
    let mut unique = names(&rt);
    unique.dedup();
    assert_eq!(names(&rt), unique);

    let (mut log, mut sel) = (UndoLog::new(10, 1 << 20), None);
    log.push(entry);
    assert!(log.undo(&mut dst, &mut sel));
    assert!(dst.to_wpd_bytes() == before);
    assert!(log.redo(&mut dst, &mut sel));
    assert!(dst.to_wpd_bytes() == pasted);

    // Within the same document only the note's text is copied, as WP 8.1 does.
    let packets = src.wpd_prefix().unwrap().packets.clone();
    let own = src.wpd_prefix().cloned();
    src.insert_tokens_from(own.as_ref(), &clip);
    let now = &src.wpd_prefix().unwrap().packets;
    assert_eq!(now[..packets.len()], packets);
    assert_eq!(now[packets.len()..].iter().map(|p| p.packet_type).collect::<Vec<_>>(), [0x08]);
}

#[test]
fn pasting_after_undo_does_not_reuse_a_recycled_packet_number() {
    let mut src = Document::new();
    src.insert_bullet_item(1);
    src.insert_str("Beta");
    let clip = src.tokens_range(0, src.tokens().len());
    let copied_prefix = src.wpd_prefix().cloned();
    let mut doc = Document::new();
    doc.insert_footnote(&chars("own note"));
    doc.insert_str("\n");
    doc.insert_tokens_from(copied_prefix.as_ref(), &clip);
    assert_references_match(&reload(&doc));
    assert_eq!(lines(&reload(&doc)), ["1", "•Beta"]);
}

/// Packets inside packets: a note whose text has a style with its own font.
#[test]
fn nested_packet_references_are_remapped() {
    let mut src = Document::new();
    let font = src.ensure_wpd_prefix_mut().add_desired_font_packet("Courier");
    let on = raw(0xD4, 0x1A, &[0x80, 1, font as u8, (font >> 8) as u8, 0, 0]);
    let style = src.create_style("Code", StyleKind::Character, &[on], &[Token::Char('.')]);
    let mut inner = Document::new();
    *inner.ensure_wpd_prefix_mut() = src.wpd_prefix().unwrap().clone();
    inner.insert_str("text");
    inner.apply_style_to_range(style, 0, 100);
    let body = inner.tokens_range(0, inner.tokens().len());
    src.insert_footnote(&body);

    let mut dst = Document::new();
    dst.insert_footnote(&chars("a"));
    dst.insert_footnote(&chars("b"));
    dst.insert_tokens_from(src.wpd_prefix(), &src.tokens_range(0, src.tokens().len()));
    let rt = reload(&dst);
    let prefix = rt.wpd_prefix().unwrap();
    let style = rt.styles().into_iter().find(|s| s.name == "Code").unwrap();
    let refs = |t: &[Token]| -> Vec<u16> {
        t.iter()
            .filter_map(|t| match t {
                Token::RawVariable(v) if matches!((v.group, v.subgroup), (0xDD, 0) | (0xD4, 0x1A)) => {
                    v.prefix_ids().first().copied()
                }
                _ => None,
            })
            .collect()
    };
    let font = refs(&style.on_part1)[0];
    assert_eq!(prefix.packet_by_id(font).unwrap().desired_font_name().as_deref(), Some("Courier"));
    let note = prefix.packets.iter().filter(|p| p.packet_type == 0x08).last().unwrap().id;
    assert_eq!(refs(&rt.subdocument_tokens(note).unwrap()), [style.pid, font]);
}

/// Paragraphs as `(style name, visible text)`; panics unless style codes stay in one paragraph.
fn styled(doc: &Document) -> Vec<(String, String)> {
    let mut out = vec![Default::default()];
    let mut open = 0;
    for t in doc.tokens().iter() {
        let para: &mut (String, String) = out.last_mut().unwrap();
        if t.is_paragraph_end() {
            assert_eq!(open, 0, "style runs over a paragraph end");
            out.push(Default::default());
            continue;
        }
        if let Token::RawVariable(v) = t {
            match (v.group, v.subgroup) {
                (0xDD, 4) => {
                    assert!(para.0.is_empty() && para.1.is_empty(), "nested or late style");
                    para.0 = doc.style_name_by_pid(v.prefix_ids()[0]).unwrap();
                    open += 1;
                }
                // The Hard Return of the paragraph stands in the codes that begin here.
                (0xDD, 8) => open -= 1,
                _ => {}
            }
        }
        para.1.extend(t.to_plain_text());
    }
    out
}

/// WP 8.1 hung on files where one Heading 1 enclosed several paragraphs.
#[test]
fn a_heading_over_a_selection_styles_each_paragraph() {
    let mut doc = Document::new();
    doc.insert_bullet_item(1);
    doc.insert_str("Alpha\n");
    doc.delete_backward(); // the next bullet
    doc.insert_str("\nBeta two\nGamma\nlast");
    let pid = doc.ensure_builtin_heading_style(1);
    // From inside the bullet's paragraph up to the very start of "Gamma".
    let (lo, hi) = (find(&doc, "pha").0, find(&doc, "Gamma").0);
    doc.set_cursor(find(&doc, "two").0);
    assert!(doc.apply_style_to_range(pid, lo, hi));
    let (h, p) = ("Heading 1", "");
    let want = [(h, "Alpha"), (p, ""), (h, "Beta two"), (p, "Gamma"), (p, "last")];
    let want: Vec<_> = want.iter().map(|(s, t)| (s.to_string(), t.to_string())).collect();
    assert_eq!(styled(&doc), want);
    assert_eq!(doc.cursor(), find(&doc, "two").0, "cursor stays at its character");
    // Applying it again replaces the style instead of nesting it.
    let tokens = doc.tokens().to_vec();
    let (lo, hi) = (find(&doc, "Alpha").0, find(&doc, "Gamma").0);
    doc.apply_style_to_range(pid, lo, hi);
    assert_eq!(doc.tokens().to_vec(), tokens);
    assert_eq!(styled(&reload(&doc)), want);

    // An outline definition stays in front of the style; WP 8.1 loses text otherwise.
    let mut doc = Document::new();
    doc.insert_token(Token::AttrOn(wp_core::Attribute::Italic));
    doc.insert_outline_define(OutlinePreset::Paragraph, None);
    doc.insert_outline_item(1, false, "");
    doc.insert_str("Gamma");
    let pid = doc.ensure_builtin_heading_style(1);
    doc.apply_style_to_range(pid, 0, 99);
    assert_eq!(codes(&doc)[2..5], [(0xD3, 0x0E), (0xD8, 0x06), (0xDD, 0x04)]);
}

/// Live WP 8.1 hangs without `DD 06`/`DD 07` when a table row limited to one line follows.
#[test]
fn a_heading_starts_with_both_pairs_of_codes() {
    let mut doc = Document::new();
    doc.insert_str("Alpha");
    let pid = doc.ensure_builtin_heading_style(1);
    doc.apply_style_to_range(pid, 0, 99);
    let want: Vec<u8> = (0x04..=0x09).collect();
    for doc in [&doc, &reload(&doc)] {
        let markers = codes(doc).into_iter().filter(|c| c.0 == 0xDD && (4..=9).contains(&c.1));
        assert_eq!(markers.map(|c| c.1).collect::<Vec<_>>(), want);
        assert_eq!(doc.plain_text().trim(), "Alpha");
    }
}

/// WP 8.1 itself stores the paragraph's Hard Return between the two style end codes.
#[test]
fn a_heading_replaces_a_style_as_wp_writes_it() {
    let mut doc = Document::new();
    doc.insert_bullet_item(1);
    doc.insert_str("Alpha\nBeta");
    let wp_like = doc.clone();
    let pid = doc.ensure_builtin_heading_style(1);

    doc.set_cursor(find(&doc, "Beta").0);
    let (a, b) = (find(&doc, "Alpha"), find(&doc, "Beta"));
    doc.apply_style_to_range(pid, a.0, b.1);
    assert_eq!(doc.cursor(), find(&doc, "Beta").0);
    let want = [("Heading 1", "Alpha"), ("Heading 1", "Beta")];
    assert_eq!(styled(&doc), want.map(|(s, t)| (s.to_string(), t.to_string())));
    let ends = doc.tokens().iter().filter(|t| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, 9)));
    assert_eq!(ends.count(), 2);

    // Such a file is written back unchanged, and Enter inside the item splits it once.
    assert!(reload(&wp_like).to_wpd_bytes() == wp_like.to_wpd_bytes());
    assert_eq!(reload(&wp_like).tokens().len(), wp_like.tokens().len());
    let mut split = wp_like;
    split.set_cursor(find(&split, "pha").0);
    split.insert_str("\n");
    assert_eq!(lines(&reload(&split)), ["•Al", "•pha", "•Beta"]);
}

/// Paragraph ends in text that WP keeps for its own undo do not split a paragraph.
#[test]
fn a_heading_leaves_wp_undo_text_alone() {
    let undo = |sub: u8| Token::RawFixed {
        code: 0xF1,
        payload: Box::new(vec![sub, 1, 0, 0xF1]),
    };
    let mut doc = Document::new();
    doc.insert_str("Alpha");
    let deleted: Vec<Token> = [undo(0)].into_iter().chain(chars("old\ntext")).chain([undo(1)]).collect();
    doc.insert_tokens(&deleted);
    doc.insert_str(" words\nplain");
    let pid = doc.ensure_builtin_heading_style(1);
    let at = find(&doc, "Alpha").0;
    doc.apply_style_to_range(pid, at, at);
    let t = doc.tokens().to_vec();
    assert!(t.windows(deleted.len()).any(|w| w == deleted));
    let pos = |g, s| t.iter().position(|t| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (g, s)));
    let end = pos(0xDD, 9).unwrap();
    assert!(pos(0xDD, 4).unwrap() < at + 1);
    // The codes that end the style hold the Hard Return.
    assert!(t[pos(0xDD, 8).unwrap()..end].contains(&Token::HardReturn));
    assert_eq!(doc.plain_text_range(end + 1, t.len()), "plain");
}

/// Pressing Enter inside a heading made WP 8.1 hang on the saved file.
#[test]
fn a_style_stretched_by_enter_is_saved_per_paragraph() {
    let mut doc = Document::new();
    doc.insert_str("One two\nplain");
    let pid = doc.ensure_builtin_heading_style(1);
    let (lo, hi) = find(&doc, "One two");
    doc.apply_style_to_range(pid, lo, hi);
    let split = |at: usize, text: &str| {
        let mut d = doc.clone();
        d.set_cursor(at);
        d.insert_str(text);
        styled(&reload(&d)).into_iter().map(|(s, t)| format!("{s}:{t}")).collect::<Vec<_>>()
    };
    let (_, one) = find(&doc, "One");
    let (_, two) = find(&doc, "two");
    assert_eq!(split(one, "\n\n"), ["Heading 1:One", ":", ": two", ":plain"]);
    assert_eq!(split(two, "\n"), ["Heading 1:One two", ":", ":plain"]);

    let mut doc = Document::new();
    let bullet = doc.ensure_wpd_prefix_mut().ensure_bullet_style(1);
    doc.insert_str("One two");
    doc.apply_style_to_range(bullet.pid, 0, 9);
    doc.set_cursor(find(&doc, "One").1);
    doc.insert_str("\n");
    let rt = reload(&doc);
    assert_eq!(lines(&rt), ["•One", "• two"]);
}

/// The first heading of a new document was placed two tokens too early.
#[test]
fn a_heading_in_a_new_document_covers_its_own_line() {
    let mut doc = Document::new();
    let mut host = HeadlessMacroHost::new(&mut doc);
    let src = "Application (A1; \"WordPerfect\"; Default; \"US\")\nType (\"Alpha\")\nHardReturn\nType (\"closing title\")\nHeading (Level: 1)\n";
    execute_macro(src, &mut host, DEFAULT_MAX_MACRO_STEPS).unwrap();
    let want = [("", "Alpha"), ("Heading 1", "closing title")];
    assert_eq!(styled(host.document()), want.map(|(s, t)| (s.to_string(), t.to_string())));

    let mut doc = Document::new();
    doc.insert_str("one two three");
    doc.insert_selected_bookmark("b", 4, 7);
    let marks: Vec<usize> = doc.bookmarks().iter().map(|b| b.0).collect();
    assert_eq!(doc.plain_text_range(marks[0], marks[1]), "two");
}

#[test]
fn find_and_replace_skips_generated_numbers() {
    let mut doc = Document::new();
    for text in ["First item\n", "Second item, 1 page\n"] {
        doc.insert_outline_item(1, false, "");
        doc.insert_str(text);
    }
    doc.insert_str("see");
    doc.insert_counter_op("Fig", 1, CounterAction::IncreaseAndDisplay);
    doc.insert_str("below");
    let opts = FindOptions::default();
    for needle in ["seebelow", "1.", "e2b"] {
        assert_eq!(doc.find_text(needle, 0, opts), None, "{needle}");
    }
    assert_eq!(doc.replace_all("1", "one", opts), 1);
    assert_eq!(
        lines(&reload(&doc)),
        ["1.First item", "2.Second item, one page", "see2below"]
    );
}

/// The numbers written between the number codes of the notes of `kind`: in the references, and
/// at the start of the notes themselves.
fn note_numbers(doc: &Document, kind: NoteKind) -> (Vec<String>, Vec<String>) {
    let (on, off) = match kind {
        NoteKind::Footnote => (0x0E, 0x0F),
        NoteKind::Endnote => (0x10, 0x11),
    };
    let between = |tokens: &[Token]| -> Vec<String> {
        let mut out = Vec::new();
        let mut open: Option<String> = None;
        for t in tokens {
            match t {
                Token::RawVariable(v) if (v.group, v.subgroup) == (0xDA, on) => open = Some(String::new()),
                Token::RawVariable(v) if (v.group, v.subgroup) == (0xDA, off) => out.extend(open.take()),
                Token::Char(c) => {
                    if let Some(text) = open.as_mut() {
                        text.push(*c);
                    }
                }
                _ => {}
            }
        }
        out
    };
    let main: Vec<Token> = doc.tokens().iter().cloned().collect();
    let bodies = doc
        .list_notes(Some(kind))
        .into_iter()
        .flat_map(|(_, _, pid, _)| between(&doc.subdocument_tokens(pid).unwrap()))
        .collect();
    (between(&main), bodies)
}

/// WP 8.1 writes the number of a note as text between `DA 0E` and `DA 0F`, in the reference and
/// in the note (620 references in the corpus; its own save of a wordexact file added "1", "2").
/// A file without them changes its text the first time WP saves it.
#[test]
fn note_numbers_are_written_between_their_codes() {
    let mut doc = Document::new();
    doc.insert_str("one");
    doc.insert_footnote(&[Token::Char('a')]);
    doc.insert_str(" two");
    doc.insert_footnote(&[Token::Char('b')]);
    doc.insert_str(" three");
    doc.insert_endnote(&[Token::Char('c')]);
    let numbers = |doc: &Document| (note_numbers(doc, NoteKind::Footnote), note_numbers(doc, NoteKind::Endnote));
    let strings = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let expected = ((strings(&["1", "2"]), strings(&["1", "2"])), (strings(&["1"]), strings(&["1"])));
    assert_eq!(numbers(&doc), expected);
    // The form of the code and the digit behind it, as in WP's own files.
    let bytes = doc.to_wpd_bytes();
    let wp_form = [0xDA, 0x0E, 0x0B, 0x00, 0x03, 0x01, 0x00, 0x00, 0x0B, 0x00, 0xDA, b'2', 0xDA, 0x0F];
    assert!(bytes.windows(wp_form.len()).any(|w| w == wp_form));
    let again = reload(&doc);
    assert_eq!(numbers(&again), expected);
    assert_eq!(again.to_wpd_bytes(), bytes);

    // A note in front of the others moves their numbers on; deleting it moves them back.
    let mut doc = again;
    doc.set_cursor(doc.min_cursor());
    doc.insert_footnote(&[Token::Char('z')]);
    assert_eq!(note_numbers(&doc, NoteKind::Footnote).0, strings(&["1", "2", "3"]));
    assert_eq!(note_numbers(&doc, NoteKind::Footnote).1, strings(&["1", "2", "3"]));
    assert!(doc.delete_backward().is_some());
    assert_eq!(numbers(&doc), expected);
    assert_eq!(numbers(&reload(&doc)), expected);
}

#[test]
fn note_numbers_follow_the_numbering_codes() {
    let mut doc = Document::new();
    doc.set_note_method(NoteKind::Footnote, PageNumberMethod::LowerRoman);
    doc.set_note_number(NoteKind::Footnote, 3);
    doc.insert_str("x");
    doc.insert_footnote(&[Token::Char('a')]);
    doc.insert_footnote(&[Token::Char('b')]);
    assert_eq!(note_numbers(&doc, NoteKind::Footnote).0, ["iii", "iv"]);
    assert_eq!(note_numbers(&reload(&doc), NoteKind::Footnote).1, ["iii", "iv"]);
}

/// Numbers that are in a file are not touched by edits that have nothing to do with notes: WP
/// may have written a number this count would not give, as with numbers that restart on a page.
#[test]
fn typing_leaves_the_numbers_of_a_file_alone() {
    let mut doc = Document::new();
    doc.insert_str("one");
    doc.insert_footnote(&[Token::Char('a')]);
    let mut tokens: Vec<Token> = doc.tokens().iter().cloned().collect();
    let digit = tokens.iter().position(|t| *t == Token::Char('1')).unwrap();
    tokens[digit] = Token::Char('7');
    doc.replace_body_tokens_preserving_prefix(tokens);
    let mut doc = reload(&doc);
    doc.move_cursor_doc_end();
    doc.insert_str(" more");
    assert_eq!(note_numbers(&doc, NoteKind::Footnote).0, ["7"]);
}

/// Live WP 8.1 (`OutlineOn`, Type, HardReturn): items in the style `Level 1`, and no definition is written.
#[test]
fn an_item_without_an_outline_is_one_of_wps_paragraph() {
    let mut doc = Document::new();
    doc.insert_outline_item(1, false, "");
    doc.insert_str("one");
    doc.press_enter_key();
    doc.insert_str("two");
    for doc in [&doc, &reload(&doc)] {
        assert!(!codes(doc).contains(&(0xD3, 0x0E)));
        assert_eq!(codes(doc).iter().filter(|c| **c == (0xD4, 0x32)).count(), 2);
        assert_eq!(styled(doc).iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["Level 1", "Level 1"]);
    }
}

/// Live WP 8.1 (`OutlineStyleSelect (BulletsOutlnStyle!)`): the definition goes to the start of the paragraph.
#[test]
fn an_outline_is_chosen_at_the_start_of_the_paragraph() {
    let mut doc = Document::new();
    doc.insert_str("aa");
    let pid = doc.select_outline(OutlinePreset::Bullets);
    doc.insert_str("b");
    assert_eq!(codes(&doc)[2..], [(0xD3, 0x0E)]);
    assert_eq!(doc.plain_text(), "aab");
    assert_eq!(doc.select_outline(OutlinePreset::Bullets), pid, "one definition for each name");
}
