//! Byte-exact saving of WP files, and the form that WP 8.1 gives to codes in new documents.
//! All byte strings are written for these tests or are the codes of one- or two-word documents.

use wp_core::{
    layout_document_pages, Attribute, Document, DocumentLayout, DocumentSummary, FallbackMetrics,
    LayoutOptions, StyleKind, Token, Wpu,
};

/// Two kinds of tab with their position, margins with the value they replaced.
const TAB: &[u8] = &[0xE0, 0x11, 0x0C, 0, 0, 0, 0, 0x08, 0x07, 0x0C, 0, 0xE0];
const TABLE_TAB: &[u8] = &[0xE0, 0x10, 0x0C, 0, 0, 0, 0, 0x60, 0x09, 0x0C, 0, 0xE0];
const LEFT: &[u8] = &[0xD2, 0x00, 0x0E, 0, 0, 0x02, 0, 0x08, 0x07, 0xB0, 0x04, 0x0E, 0, 0xD2];
const TOP: &[u8] = &[0xD1, 0x00, 0x0E, 0, 0, 0x02, 0, 0x60, 0x09, 0xB0, 0x04, 0x0E, 0, 0xD1];

/// A file with the prefix of a new document and `area` after its two opening codes.
fn file_with(area: &[&[u8]]) -> Vec<u8> {
    let mut bytes = Document::new().to_wpd_bytes();
    bytes.extend(area.concat());
    let len = bytes.len() as u32;
    bytes[20..24].copy_from_slice(&len.to_le_bytes());
    bytes
}

/// Length of the opening Global On and Global Off codes.
const OPENING_LEN: usize = 27;

fn doc_area(bytes: &[u8]) -> &[u8] {
    &bytes[u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize..]
}

fn layout(doc: &Document) -> DocumentLayout {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default())
}

/// Save with layout and return the document area after the two opening codes.
fn saved(doc: &Document) -> Vec<u8> {
    let bytes = doc.to_wpd_bytes_with_layout(&layout(doc));
    doc_area(&bytes)[OPENING_LEN..].to_vec()
}

#[test]
fn tabs_and_margins_keep_their_bytes_and_their_meaning() {
    let bytes = file_with(&[LEFT, TOP, TAB, b"One", TABLE_TAB, b"Two", &[0xCC]]);
    let doc = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(doc.to_wpd_bytes(), bytes);
    assert_eq!(doc.to_wpd_bytes_with_layout(&layout(&doc)), bytes);

    assert_eq!(doc.page().margin_left, Wpu(1800));
    assert_eq!(doc.page().margin_top, Wpu(2400));
    assert_eq!(doc.plain_text(), "\tOne\tTwo\n");
    let page = &layout(&doc).pages[0];
    assert_eq!((page.margin_left_wpu, page.margin_top_wpu), (1800, 2400));
    assert!(page.lines[0].glyphs[0].x_wpu > 1800);
}

#[test]
fn an_edit_leaves_all_other_bytes_alone() {
    let bytes = file_with(&[LEFT, TAB, b"One", TABLE_TAB, b"Two"]);
    let mut doc = Document::from_wpd_bytes(&bytes).unwrap();
    let at = bytes.windows(3).position(|w| w == b"Two").unwrap() + 1;
    let tokens_before_two = doc.tokens().len() - 3;
    doc.set_cursor(tokens_before_two + 1);

    doc.insert_str("word");
    let edited = doc.to_wpd_bytes_with_layout(&layout(&doc));
    let mut expected = bytes.clone();
    expected.splice(at..at, *b"word");
    let len = expected.len() as u32;
    expected[20..24].copy_from_slice(&len.to_le_bytes());
    assert_eq!(edited, expected);

    for _ in 0..4 {
        doc.delete_backward();
    }
    assert_eq!(doc.to_wpd_bytes_with_layout(&layout(&doc)), bytes);
}

#[test]
fn offsets_of_empty_slots_and_bytes_after_the_end_are_kept() {
    let mut bytes = file_with(&[b"Text"]);
    // Make the last two packets empty: one with the previous packet's offset, one with offset 0.
    let count = u16::from_le_bytes([bytes[0x202], bytes[0x203]]) as usize;
    let entry = |i: usize| 0x200 + 14 * i;
    let area = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let previous: [u8; 4] = bytes[entry(count - 3) + 10..][..4].try_into().unwrap();
    let removed: usize = [count - 2, count - 1]
        .map(|i| u32::from_le_bytes(bytes[entry(i) + 6..][..4].try_into().unwrap()) as usize)
        .iter()
        .sum();
    for (i, offset) in [(count - 2, previous), (count - 1, [0; 4])] {
        bytes[entry(i)..entry(i) + 6].fill(0);
        bytes[entry(i) + 6..entry(i) + 10].fill(0);
        bytes[entry(i) + 10..entry(i) + 14].copy_from_slice(&offset);
    }
    bytes.drain(area - removed..area);
    bytes[4..8].copy_from_slice(&((area - removed) as u32).to_le_bytes());
    let len = bytes.len() as u32;
    bytes[20..24].copy_from_slice(&len.to_le_bytes());
    bytes.push(0x0A);

    let doc = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(doc.plain_text(), "Text");
    assert_eq!(doc.to_wpd_bytes(), bytes);
}

#[test]
fn new_documents_use_the_codes_of_wp_81() {
    let mut tabs = Document::new();
    tabs.insert_str("\t\tOne\n\tTwo\n");
    let second_tab: &[u8] = &[0xE0, 0x11, 0x0C, 0, 0, 0, 0, 0x60, 0x09, 0x0C, 0, 0xE0];
    assert_eq!(saved(&tabs), [TAB, second_tab, b"One\xCC", TAB, b"Two\xCC"].concat());

    let mut margins = Document::new();
    margins.insert_token(Token::MarginLeft(Wpu(1800)));
    margins.insert_str("A");
    margins.insert_token(Token::MarginLeft(Wpu(2400)));
    let second: &[u8] = &[0xD2, 0x00, 0x0E, 0, 0, 0x02, 0, 0x60, 0x09, 0x08, 0x07, 0x0E, 0, 0xD2];
    assert_eq!(saved(&margins), [LEFT, b"A", second].concat());

    let mut bold = Document::new();
    bold.toggle_attribute(Attribute::Bold);
    bold.insert_str("B");
    bold.toggle_attribute(Attribute::Bold);
    assert_eq!(saved(&bold), b"\xF2\x0C\xF2B\xF3\x0C\xF3");
}

#[test]
fn hard_pages_record_the_line_they_end() {
    let mut doc = Document::new();
    doc.insert_token(Token::HardPage);
    doc.insert_str("One\nTwo");
    doc.insert_token(Token::HardPage);
    let line = layout(&doc).pages[1].lines[1].y_top_wpu as u16;
    let [y0, y1] = line.to_le_bytes();
    let [below0, below1] = (line - 1200).to_le_bytes();
    let hard_page = |y: [u8; 2], below: [u8; 2], number: u8| {
        vec![
            0xD0, 0x09, 0x15, 0, 0, 0x0B, 0, 0x09, 0, 0x01, y[0], y[1], below[0], below[1], number,
            0, 0x01, 0x20, 0x15, 0, 0xD0,
        ]
    };
    let expected = [
        hard_page([0xB0, 0x04], [0, 0], 0),
        b"One\xCCTwo".to_vec(),
        hard_page([y0, y1], [below0, below1], 1),
    ]
    .concat();
    assert_eq!(saved(&doc), expected);

    let bytes = doc.to_wpd_bytes_with_layout(&layout(&doc));
    let loaded = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(loaded.plain_text(), "\nOne\nTwo\n");
    assert_eq!(layout(&loaded).pages.len(), 3);
    assert_eq!(loaded.to_wpd_bytes_with_layout(&layout(&loaded)), bytes);
}

#[test]
fn font_codes_record_the_replaced_font() {
    let mut doc = Document::new();
    doc.insert_font_face("Courier 10 Pitch", None);
    doc.insert_font_face("ITC Fenice", None);
    doc.insert_font_face("Courier 10 Pitch", None);
    let bytes = doc.to_wpd_bytes_with_layout(&layout(&doc));
    // The checksum (bytes 12..14, and 26..28 of the next code) cannot be derived; see docs/re/21.
    let codes: Vec<Vec<u8>> = doc_area(&bytes)[OPENING_LEN..]
        .chunks(31)
        .map(|c| [&c[..12], &c[14..26], &c[28..]].concat())
        .collect();
    let code = |pid: u8, number: u8, old_number: u8, old_pid: u8| {
        vec![
            0xD4, 0x1A, 0x1F, 0, 0x80, 0x01, pid, 0, 0x08, 0, 0x58, 0x02, number, 0, 0x58, 0x02,
            old_number, 0, 0x58, 0x02, old_pid, 0, 0x58, 0x02, 0x1F, 0, 0xD4,
        ]
    };
    assert_eq!(codes, [code(5, 1, 0, 1), code(6, 2, 1, 5), code(5, 1, 2, 6)]);

    let loaded = Document::from_wpd_bytes(&bytes).unwrap();
    let packets = &loaded.wpd_prefix().unwrap().packets;
    let types: Vec<u8> = packets.iter().map(|p| p.packet_type).collect();
    assert_eq!(types, [0x55, 0x25, 0x30, 0x23, 0x55, 0x55, 0x77, 0x34, 0x02, 0x10, 0x6D]);
    assert_eq!([packets[0].use_count, packets[4].use_count, packets[5].use_count], [1, 2, 1]);
    // Name with eight zero bytes, and upright (byte 16), as WP 8.1 writes `Courier-WP`.
    assert_eq!(packets[4].data.len(), 24 + 2 * "Courier 10 Pitch".len() + 8);
    assert_eq!(packets[4].data[10..22], [1, 0x39, 0x10, 0, 0x70, 0x60, 0, 0x2B, 5, 0, 0, 0x14]);
    assert_eq!(packets[9].data, [1, 0]);
    // Window settings, as every new WP document has them.
    assert_eq!(packets[10].data[13..], [0xFF, 0x55, 0x1A, 0x8B, 0xFF, 0, 0, 0xC0, 0xC0, 0xC0]);
}

#[test]
fn codes_added_to_a_wp_file_are_completed_and_old_short_codes_are_kept() {
    let mut doc = Document::from_wpd_bytes(&file_with(&[LEFT, b"One"])).unwrap();
    doc.set_cursor(doc.tokens().len());
    doc.insert_token(Token::MarginLeft(Wpu(2400)));
    assert_eq!(doc.tokens().len(), 2 + 1 + 3 + 1);
    let new: &[u8] = &[0xD2, 0x00, 0x0E, 0, 0, 0x02, 0, 0x60, 0x09, 0x08, 0x07, 0x0E, 0, 0xD2];
    assert_eq!(saved(&doc), [LEFT, b"One", new].concat());

    // A file written by an earlier wordexact has short codes; opening and saving keeps them.
    let mut old = Document::new();
    old.insert_token(Token::MarginLeft(Wpu(1800)));
    old.insert_str("\tOne");
    old.insert_token(Token::HardPage);
    let bytes = old.to_wpd_bytes();
    let loaded = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(loaded.to_wpd_bytes_with_layout(&layout(&loaded)), bytes);
}

#[test]
fn table_edits_keep_the_codes_of_other_cells() {
    let mut doc = Document::new();
    doc.insert_table(2, 2, None, &[], None);
    let bytes = doc.to_wpd_bytes();
    // Mark the row code of the first row the way WP does with values wordexact does not know.
    let first_row = doc
        .tokens()
        .iter()
        .position(|t| matches!(t, Token::RawVariable(v) if v.group == 0xD0 && v.subgroup == 0x0B))
        .unwrap();
    let mut marked = Document::from_wpd_bytes(&bytes).unwrap();
    let Some(Token::RawVariable(v)) = marked.tokens().get(first_row).cloned() else { panic!() };
    let mut v = v;
    v.body.extend([0xAA, 0xBB, 0xCC]);
    marked.delete_range(first_row, first_row + 1);
    marked.set_cursor(first_row);
    marked.insert_token(Token::RawVariable(v.clone()));

    // Append a row at the end: the marked code stays as it is.
    marked.set_cursor(marked.tokens().len() - 1);
    assert!(marked.insert_table_row(false));
    assert!(marked.tokens().iter().any(|t| *t == Token::RawVariable(v.clone())));
}

#[test]
fn style_and_summary_edits_change_only_what_was_edited() {
    let mut doc = Document::new();
    let style = {
        let prefix = doc.ensure_wpd_prefix_mut();
        let bold = [Token::AttrOn(Attribute::Bold)];
        let (pid, _) = prefix.add_style_data_packet("Mark", StyleKind::Character, &bold, &[], &[], &[]);
        // A flag that wordexact does not know.
        prefix.packets.iter_mut().find(|p| p.id == pid).unwrap().data[27] |= 0x40;
        pid
    };
    let head = |doc: &Document| {
        let data = &doc.wpd_prefix().unwrap().packet_by_id(style).unwrap().data;
        data[26..data[6] as usize].to_vec()
    };
    let before = head(&doc);
    assert!(doc.update_style(style, &[Token::AttrOn(Attribute::Italic)], &[]));
    assert_eq!(head(&doc), before);

    let mut summary = DocumentSummary { author: "Ann".into(), subject: "Tests".into(), ..Default::default() };
    let pid = doc.set_document_summary(&summary);
    let data = |doc: &Document| doc.wpd_prefix().unwrap().packet_by_id(pid).unwrap().data.clone();
    // A record with an unknown tag in front of the others.
    let unknown = [0x0A, 0, 0x77, 0x77, 0, 0, 0, 0, b'x', 0];
    let packet = doc.ensure_wpd_prefix_mut().packets.iter_mut().find(|p| p.id == pid).unwrap();
    packet.data.splice(0..0, unknown);
    let before = data(&doc);
    doc.set_document_summary(&summary);
    assert_eq!(data(&doc), before);
    summary.author = "Eve".into();
    doc.set_document_summary(&summary);
    let after = data(&doc);
    assert_eq!(after.len(), before.len());
    let changed = after.iter().zip(&before).filter(|(a, b)| a != b).count();
    assert_eq!(changed, 3, "only the three letters of the author may change");
}

/// WP 8.1 saves a heading that is being typed at the end of the text without its end codes, so
/// the contents mark in its start codes has no other half. It must stay; the end codes come with
/// the next Enter, as in WP.
#[test]
fn a_heading_without_end_codes_keeps_its_contents_mark() {
    let raw = |bytes: &[u8]| wp_core::wpd::decode_document_area(bytes).unwrap();
    const MARK_ON: &[u8] = &[0xD4, 0x0A, 0x0D, 0, 1, 3, 0, 0, 0, 0, 0x0D, 0, 0xD4];
    const MARK_OFF: &[u8] = &[0xD4, 0x0B, 0x11, 0, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0x11, 0, 0xD4];
    let bold = [Token::AttrOn(Attribute::Bold)];
    let plain = [Token::AttrOff(Attribute::Bold)];
    let mut doc = Document::new();
    let prefix = doc.ensure_wpd_prefix_mut();
    let (pid, _) =
        prefix.add_style_data_packet("Mine", StyleKind::Paragraph, &bold, &raw(MARK_ON), &raw(MARK_OFF), &plain);
    doc.insert_str("One\nTitle");
    let end = doc.tokens().len();
    doc.apply_style_to_range(pid, 0, end);
    let mut bytes = doc.to_wpd_bytes();
    // Take the end codes of the last heading away.
    let cut = bytes.windows(2).rposition(|w| w == [0xDD, 0x08]).unwrap();
    bytes.truncate(cut);
    let len = bytes.len() as u32;
    bytes[20..24].copy_from_slice(&len.to_le_bytes());

    let mut doc = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(doc.to_wpd_bytes(), bytes);
    assert_eq!(doc.to_wpd_bytes_with_layout(&layout(&doc)), bytes);

    let count = |bytes: &[u8], code: [u8; 2]| doc_area(bytes).windows(2).filter(|w| *w == code).count();
    let end = doc.tokens().len();
    doc.set_cursor(end);
    doc.insert_str("\nBody");
    let bytes = doc.to_wpd_bytes();
    // A style of the user's goes on after Enter.
    assert_eq!([count(&bytes, [0xDD, 0x04]), count(&bytes, [0xDD, 0x08])], [3, 3]);
    assert_eq!([count(&bytes, [0xD4, 0x0A]), count(&bytes, [0xD4, 0x0B])], [3, 3]);
}

/// A table made inside a heading leaves the rest of the heading behind it with end codes only, in
/// WP 8.1's own file. The contents mark in them has no other half and must stay too.
#[test]
fn end_codes_without_a_start_keep_their_contents_mark() {
    let mut doc = Document::new();
    doc.insert_str("Title\nrest");
    let pid = doc.ensure_builtin_heading_style(2);
    let at = doc.min_cursor();
    doc.apply_style_to_range(pid, at, at + 1);
    let mut bytes = doc.to_wpd_bytes();
    // Take the start codes of the heading away.
    let from = bytes.windows(2).position(|w| w == [0xDD, 0x04]).unwrap();
    let to = from + bytes[from..].windows(5).position(|w| w == *b"Title").unwrap();
    bytes.drain(from..to);
    let len = bytes.len() as u32;
    bytes[20..24].copy_from_slice(&len.to_le_bytes());
    assert_eq!(doc_area(&bytes).windows(2).filter(|w| *w == [0xD4, 0x0B]).count(), 1);
    assert_eq!(Document::from_wpd_bytes(&bytes).unwrap().to_wpd_bytes(), bytes);
}
