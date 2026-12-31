//! Copies of notes, boxes, comments, headers and lines in a saved file. WP 8.1 hangs or ends when
//! two codes name a packet whose use count is 1 and one of them is deleted.

use std::collections::BTreeMap;
use wp_core::native_graphics::LineSpec;
use wp_core::*;

fn chars(s: &str) -> Vec<Token> {
    s.chars().map(Token::Char).collect()
}

fn note_pids(t: &Token) -> Vec<u16> {
    match t {
        Token::RawVariable(v) => v.prefix_ids(),
        _ => Vec::new(),
    }
}

/// Every packet has at least as many uses as codes and packets that name it, and texts have one.
fn assert_counts(bytes: &[u8], what: &str) {
    let doc = Document::from_wpd_bytes(bytes).unwrap();
    let prefix = doc.wpd_prefix().unwrap();
    let mut uses = BTreeMap::<u16, u16>::new();
    let mut add = |pid: u16| *uses.entry(pid).or_default() += 1;
    for i in 0..doc.tokens().len() {
        note_pids(&doc.tokens()[i]).into_iter().for_each(&mut add);
    }
    for p in &prefix.packets {
        match p.comment_subdoc_pid() {
            Some(pid) => add(pid),
            None => p.child_ids().unwrap_or_default().into_iter().for_each(&mut add),
        }
        if let Some(stream) = p.subdocument_stream_bytes() {
            let tokens = decode_document_area(stream).unwrap();
            tokens.iter().flat_map(note_pids).for_each(&mut add);
        }
    }
    for p in &prefix.packets {
        let n = uses.get(&p.id).copied().unwrap_or(0);
        assert!(p.use_count >= n, "{what}: packet {} type {:02X} has {} uses, not {n}", p.id, p.packet_type, p.use_count);
        if matches!(p.packet_type, 0x08 | 0x0C | 0x1B) {
            assert!(n <= 1, "{what}: packet {} is shared", p.id);
        }
    }
}

type Insert = fn(&mut Document);

fn kinds() -> Vec<(&'static str, Insert)> {
    fn image() -> Vec<u8> {
        // A 1x1 BMP.
        let mut b = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
        b.resize(0x3A, 0);
        b
    }
    vec![
        ("footnote", |d| {
            d.insert_footnote(&chars("note"));
        }),
        ("endnote", |d| {
            d.insert_endnote(&chars("note"));
        }),
        ("comment", |d| {
            d.insert_comment(&chars("note"));
        }),
        ("header", |d| {
            d.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &chars("head"));
        }),
        ("watermark", |d| {
            d.insert_watermark(WatermarkKind::WatermarkA, HeaderFooterOccurrence::Every, &chars("draft"), Some(25));
        }),
        ("text box", |d| {
            let def = GraphicsBoxDef { anchor: BoxAnchor::Page, width_wpu: 1800, height_wpu: 900, ..Default::default() };
            d.insert_text_box(&chars("box"), def, Some(&chars("caption")));
        }),
        ("picture", |d| {
            let def = GraphicsBoxDef { width_wpu: 1800, height_wpu: 900, ..Default::default() };
            d.insert_image_box(&image(), def, Some(&chars("caption"))).unwrap();
        }),
        ("equation", |d| {
            d.insert_equation_box("x over y", GraphicsBoxDef { width_wpu: 1800, height_wpu: 900, ..Default::default() }, false, None);
        }),
        ("line", |d| {
            d.insert_graphics_line(&LineSpec::horizontal());
        }),
        ("subdocument link", |d| d.insert_subdoc_link("/part.wpd")),
        ("heading", |d| {
            let style = d.ensure_builtin_heading_style(1);
            d.insert_str("x");
            let at = d.cursor();
            d.apply_style_to_range(style, at - 1, at);
        }),
    ]
}

#[test]
fn copies_have_packets_of_their_own_and_right_use_counts() {
    for (what, insert) in kinds() {
        let mut doc = Document::new();
        doc.insert_str("one ");
        insert(&mut doc);
        doc.move_cursor_doc_end();
        doc.insert_str("two\n");
        assert_counts(&doc.to_wpd_bytes(), what);
        let clip = doc.tokens_range(doc.min_cursor(), doc.tokens().len());
        let own = doc.wpd_prefix().cloned();
        doc.begin_undo_capture();
        for _ in 0..3 {
            doc.move_cursor_doc_end();
            doc.insert_tokens_from(own.as_ref(), &clip);
        }
        let entry = doc.finish_undo_capture(None, None).unwrap();
        let saved = doc.to_wpd_bytes();
        assert_counts(&saved, what);
        // The same in a document that was loaded from a file.
        let mut loaded = Document::from_wpd_bytes(&saved).unwrap();
        assert!(loaded.to_wpd_bytes() == saved, "{what}: changed by loading and saving");
        let own = loaded.wpd_prefix().cloned();
        loaded.move_cursor_doc_end();
        loaded.insert_tokens_from(own.as_ref(), &clip);
        assert_counts(&loaded.to_wpd_bytes(), what);

        let (mut log, mut sel) = (UndoLog::new(10, 1 << 24), None);
        log.push(entry);
        assert!(log.undo(&mut doc, &mut sel) && log.redo(&mut doc, &mut sel));
        assert!(doc.to_wpd_bytes() == saved, "{what}: redo");
    }
}

#[test]
fn moving_a_note_keeps_its_packet() {
    let mut doc = Document::new();
    doc.insert_str("one");
    doc.insert_footnote(&chars("note"));
    let (from, to) = (doc.min_cursor(), doc.tokens().len());
    let clip = doc.tokens_range(from, to);
    let own = doc.wpd_prefix().cloned();
    let packets = own.as_ref().unwrap().packets.len();
    doc.delete_range(from, to);
    doc.insert_tokens_from(own.as_ref(), &clip);
    assert_eq!(doc.wpd_prefix().unwrap().packets.len(), packets);
}

/// Files saved by earlier versions hold two codes for a packet with one use.
#[test]
fn a_file_with_too_low_counts_is_corrected_when_it_is_edited() {
    let mut doc = Document::new();
    doc.insert_str("one");
    doc.insert_footnote(&chars("note"));
    let file = parse_wpd(&doc.to_wpd_bytes()).unwrap();
    let mut double = file.clone();
    let at = file.tokens.iter().position(|t| matches!(t, Token::RawVariable(v) if v.group == 0xD7)).unwrap();
    double.tokens.extend_from_slice(&file.tokens[at..]);
    double.prefix.leftovers.low_counts_area = Some(sha256_hex(&encode_document_area(&double.tokens)));
    let broken = write_wpd(&double);

    let mut old = Document::from_wpd_bytes(&broken).unwrap();
    assert!(old.to_wpd_bytes() == broken, "an unedited file is saved unchanged");
    let pid = note_pids(&file.tokens[at])[0];
    let uses = |b: &[u8]| parse_wpd(b).unwrap().prefix.packet_by_id(pid).unwrap().use_count;
    assert_eq!(uses(&broken), 1);
    old.insert_char('x');
    assert_eq!(uses(&old.to_wpd_bytes()), 2);
}

/// Some files of WP 8.1 count fewer uses of a font than there are. Such a count changes only when
/// an edit adds a use.
#[test]
fn low_counts_of_wp_stay_when_something_else_is_edited() {
    let mut doc = Document::new();
    doc.insert_str("one ");
    doc.insert_font_face("Helvetica", None);
    doc.insert_str("two");
    let mut file = parse_wpd(&doc.to_wpd_bytes()).unwrap();
    let font = file.tokens.iter().find(|t| matches!(t, Token::RawVariable(v) if v.group == 0xD4)).unwrap().clone();
    let pid = note_pids(&font)[0];
    let at = file.prefix.packets.iter().position(|p| p.id == pid).unwrap();
    file.tokens.push(font.clone());
    file.prefix.packets[at].use_count = 1;
    file.prefix.leftovers.low_counts_area = Some(sha256_hex(&encode_document_area(&file.tokens)));
    let bytes = write_wpd(&file);
    let uses = |b: &[u8]| parse_wpd(b).unwrap().prefix.packet_by_id(pid).unwrap().use_count;

    let mut doc = Document::from_wpd_bytes(&bytes).unwrap();
    doc.insert_char('x');
    assert_eq!(uses(&doc.to_wpd_bytes()), 1);
    doc.insert_tokens(&[font]);
    assert_eq!(uses(&doc.to_wpd_bytes()), 3);
}

/// Every record of a merge copies the notes and headers of the form.
#[test]
fn merged_records_have_packets_of_their_own() {
    let mut form = Document::new();
    form.insert_str("Dear ");
    form.insert_merge_command(merge_codes::merge_command_by_name("FIELD").unwrap(), "Name");
    form.insert_footnote(&chars("note"));
    let data = MergeDataSource::from_delimited_text("Name\nAnn\nBob\nEve\n", &ConvertPrefs::default());
    let (out, _) = execute_mail_merge(&form, &data, &MergeOptions::default()).unwrap();
    assert_counts(&out.to_wpd_bytes(), "merge");
}

/// WP 8.1 hangs when it saves a document in which two links to a subdocument share a packet.
#[test]
fn every_link_to_a_subdocument_has_its_own_path_packet() {
    let dir = std::env::temp_dir().join(format!("wx_two_links_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut part = Document::new();
    part.insert_str("part\n");
    std::fs::write(dir.join("part.wpd"), part.to_wpd_bytes()).unwrap();
    let path_packets = |doc: &Document| -> Vec<u16> {
        let is_link = |t: &&Token| matches!(t, Token::RawVariable(v) if v.group == 0xD4 && matches!(v.subgroup, 9 | 0x0E | 0x0F));
        doc.tokens().iter().filter(is_link).map(|t| note_pids(t)[0]).collect()
    };
    let mut doc = Document::new();
    for _ in 0..2 {
        doc.insert_subdoc_link("part.wpd");
        doc.insert_str(" text\n");
    }
    let links = path_packets(&doc);
    assert_ne!(links[0], links[1]);
    // Both codes around the text use the packet of the link, also in a copy.
    assert_eq!(expand_master_document(&mut doc, &dir).unwrap().subdocs_processed, 2);
    assert_eq!(path_packets(&doc), [links[0], links[0], links[1], links[1]]);
    let clip = doc.tokens_range(doc.min_cursor(), doc.tokens().len());
    let own = doc.wpd_prefix().cloned();
    doc.move_cursor_doc_end();
    doc.insert_tokens_from(own.as_ref(), &clip);
    let p = path_packets(&doc);
    assert!(p.chunks(2).all(|c| c[0] == c[1]) && p[4] != p[6] && !links.contains(&p[4]) && !links.contains(&p[6]), "{p:?}");
    condense_master_document(&mut doc, &dir, false).unwrap();
    assert_eq!(path_packets(&doc), [p[0], p[2], p[4], p[6]]);
    std::fs::remove_dir_all(&dir).unwrap();
}
