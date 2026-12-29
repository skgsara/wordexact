//! Headless core library for `wordexact`.
//!
//! Contains the WordPerfect Units (WPU) coordinate math, linear Reveal Codes
//! token stream, document model, and `.wpd` binary parser/writer.
//! Strictly free of GUI, FreeType, X11, and OS-specific rendering dependencies.

pub mod codes;
pub mod document;
pub mod units;
pub mod wpd;

pub use codes::{
    unicode_to_wp_extended_char, wp_extended_char_to_unicode, Attribute, RawVariableFunction,
    Token, WP_INTL_SHORTHANDS,
};
pub use document::{Document, PageGeometry};
pub use units::{
    Wpu, DEFAULT_MARGIN_WPU, PAGE_LETTER_HEIGHT_WPU, PAGE_LETTER_WIDTH_WPU, WPU_PER_INCH,
};
pub use wpd::{
    decode_document_area, encode_document_area, fixed_function_len, parse_header, parse_wpd,
    write_header, write_wpd, PrefixPacket, WpdError, WpdFile, WpdHeader, WpdPrefix,
    OLE_COMPOUND_MAGIC, PACKET_DESIRED_FONT, PACKET_DOCUMENT_DATES, PACKET_DOCUMENT_SETTINGS,
    PACKET_EXTENDED_DOC_SUMMARY, PACKET_FORMATTER_UNDO_STATE, PACKET_INITIAL_FONT,
    PACKET_PREFIX_TIMESTAMP, PACKET_PRINTER_SELECTION, PACKET_STYLE_DATA,
    WPD_DEFAULT_INDEX_AREA_PTR, WPD_FILE_SIZE_OFFSET, WPD_HEADER_LEN, WPD_INDEX_ENTRY_LEN,
    WPD_MAGIC,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wpu_conversions_are_exact_at_standard_dpi() {
        assert_eq!(Wpu::from_inches(1.0), Wpu(1200));
        assert_eq!(Wpu::from_inches(8.5), Wpu(PAGE_LETTER_WIDTH_WPU));
        assert_eq!(Wpu::from_inches(11.0), Wpu(PAGE_LETTER_HEIGHT_WPU));
        assert_eq!(Wpu::from_points(72.0), Wpu(1200));
        assert_eq!(Wpu(1200).to_pixels(96), 96);
        assert_eq!(Wpu(600).to_pixels(96), 48);
        assert_eq!(Wpu(-600).to_pixels(96), -48);
    }

    #[test]
    fn reveal_codes_display_matches_wp_notation() {
        assert_eq!(Token::AttrOn(Attribute::Bold).to_string(), "[Bold On]");
        assert_eq!(Token::AttrOff(Attribute::Bold).to_string(), "[Bold Off]");
        assert_eq!(Token::HardReturn.to_string(), "[HRt]");
        assert_eq!(Token::SoftReturn.to_string(), "[SRt]");
        assert_eq!(Token::Tab.to_string(), "[Tab]");
        assert_eq!(Token::HardSpace.to_string(), "[HSpc]");
        assert_eq!(Token::HardPage.to_string(), "[HPg]");
        assert_eq!(Token::MarginLeft(Wpu(1200)).to_string(), "[Lft Mar:1.00\"]");
        assert_eq!(Token::MarginRight(Wpu(1800)).to_string(), "[Rgt Mar:1.50\"]");
        assert_eq!(Token::MarginTop(Wpu(1200)).to_string(), "[Top Mar:1.00\"]");
        assert_eq!(Token::MarginBottom(Wpu(1800)).to_string(), "[Bot Mar:1.50\"]");
    }

    #[test]
    fn all_18_attributes_round_trip_wpd_codes() {
        for code in 0..=17u8 {
            let attr = Attribute::from_wpd_code(code).expect("valid attribute code");
            assert_eq!(attr.to_wpd_code(), code);
        }
        assert_eq!(Attribute::from_wpd_code(18), None);
        assert_eq!(Attribute::Bold.to_wpd_code(), 12);
        assert_eq!(Attribute::Italic.to_wpd_code(), 8);
        assert_eq!(Attribute::Underline.to_wpd_code(), 14);
    }

    #[test]
    fn document_cursor_insert_move_and_delete() {
        let mut doc = Document::new();
        doc.insert_token(Token::AttrOn(Attribute::Bold));
        doc.insert_str("Hi");
        doc.insert_token(Token::AttrOff(Attribute::Bold));
        doc.insert_char('\n');

        assert_eq!(doc.plain_text(), "Hi\n");
        assert_eq!(doc.reveal_codes_string(), "[Bold On]Hi[Bold Off][HRt]");

        assert!(doc.move_cursor_left()); // before [HRt]
        assert!(doc.move_cursor_left()); // before [Bold Off]
        doc.insert_char('!');
        assert_eq!(doc.plain_text(), "Hi!\n");
        assert_eq!(doc.delete_backward(), Some(Token::Char('!')));
        assert_eq!(doc.plain_text(), "Hi\n");
    }

    #[test]
    fn wpd_header_round_trips_and_rejects_bad_magic() {
        let header = WpdHeader {
            doc_area_ptr: 0x0000_0240,
            product_type: 1,
            file_type: 10,
            major_version: 2,
            minor_version: 1,
            encryption_key: 0x1234,
            index_area_ptr: WPD_DEFAULT_INDEX_AREA_PTR,
        };
        let bytes = write_header(&header);
        assert_eq!(bytes.len(), WPD_HEADER_LEN);
        assert_eq!(&bytes[0..4], &WPD_MAGIC);
        assert_eq!(&bytes[14..16], &[0x00, 0x02]);
        assert_eq!(parse_header(&bytes), Ok(header));

        let mut bad = bytes;
        bad[0] = 0x00;
        assert_eq!(
            parse_header(&bad),
            Err(WpdError::InvalidMagic([0x00, b'W', b'P', b'C']))
        );
        assert_eq!(parse_header(&bytes[..8]), Err(WpdError::TruncatedHeader(8)));
    }

    #[test]
    fn stream_codec_handles_space_intl_extended_attrs_tabs_and_margins() {
        let tokens = vec![
            Token::MarginLeft(Wpu(1500)),
            Token::MarginRight(Wpu(1200)),
            Token::MarginTop(Wpu(900)),
            Token::MarginBottom(Wpu(1800)),
            Token::Tab,
            Token::Char('A'),
            Token::Char(' '),
            Token::Char('ß'),
            Token::Char('é'),
            Token::HardSpace,
            Token::AttrOn(Attribute::Bold),
            Token::Char('B'),
            Token::AttrOff(Attribute::Bold),
            Token::ExtendedChar { set: 4, char_num: 34 }, // '—'
            Token::HardReturn,
            Token::HardPage,
        ];
        let encoded = encode_document_area(&tokens);
        // Ensure space is 0x80 and 'ß' is 0x20 (never raw ASCII space).
        assert!(encoded.contains(&0x80));
        assert!(encoded.contains(&0x20));
        // Ensure extended character uses <0xF0> <char_num> <set> <0xF0> order.
        assert!(encoded.windows(4).any(|w| w == [0xF0, 34, 4, 0xF0]));

        let decoded = decode_document_area(&encoded).expect("decode should succeed");
        assert_eq!(decoded, tokens);
    }

    #[test]
    fn stream_codec_rejects_bad_codes_and_mismatched_gates() {
        assert!(matches!(
            decode_document_area(&[0xFF]),
            Err(WpdError::InvalidDocumentCode { offset: 0, code: 0xFF })
        ));
        assert!(matches!(
            decode_document_area(&[0xF2, 0x0C, 0xF3]),
            Err(WpdError::MismatchedGate {
                offset: 0,
                open_code: 0xF2,
                close_code: 0xF3,
                ..
            })
        ));
        assert!(matches!(
            decode_document_area(&[0xD2, 0x00, 0x0C, 0x00]),
            Err(WpdError::TruncatedFunction { offset: 0, code: 0xD2 })
        ));
    }

    #[test]
    fn prefix_preserves_empty_slots_and_updates_file_size() {
        let (mut prefix, open_style) = WpdPrefix::minimal_wp81();
        prefix.packets.insert(
            2,
            PrefixPacket {
                id: 3,
                flags: 0,
                packet_type: 0,
                use_count: 0,
                hidden_count: 0,
                data: Vec::new(),
            },
        );
        // Renumber slot IDs cleanly for the test fixture.
        for (i, p) in prefix.packets.iter_mut().enumerate() {
            p.id = (i + 1) as u16;
        }
        let doc_area = encode_document_area(&open_style);
        let bytes = prefix.serialize_with_doc_area(&doc_area);

        let file_size_field =
            u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]) as usize;
        assert_eq!(file_size_field, bytes.len());
        assert_eq!(&bytes[14..16], &[0x00, 0x02]);

        let reparsed = parse_wpd(&bytes).expect("reparsing should succeed");
        assert_eq!(reparsed.prefix.packets.len(), 5);
        assert!(reparsed.prefix.packet_by_id(3).unwrap().data.is_empty());
        assert_eq!(reparsed.prefix.packet_by_id(4).unwrap().packet_type, PACKET_STYLE_DATA);
        assert_eq!(reparsed.tokens, open_style);
    }

    #[test]
    fn prefix_rejects_ole_and_encrypted_files() {
        let ole = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        assert!(matches!(
            WpdPrefix::parse(&ole),
            Err(WpdError::UnsupportedContainer(_))
        ));

        let hdr = WpdHeader {
            encryption_key: 0x0042,
            ..WpdHeader::default()
        };
        let bytes = write_header(&hdr);
        assert_eq!(WpdPrefix::parse(&bytes), Err(WpdError::EncryptedDocument(0x0042)));
    }

    #[test]
    fn document_open_style_cursor_lock_and_paired_attr_editing() {
        let mut doc = Document::new();
        doc.insert_str("Hello world");
        doc.insert_char('\n');
        doc.insert_str("Second line");

        let bytes = doc.to_wpd_bytes();
        let mut loaded = Document::from_wpd_bytes(&bytes).expect("round-trip load failed");
        assert_eq!(loaded.open_style_prefix_len(), 2);
        assert_eq!(loaded.cursor(), 2);
        assert!(!loaded.move_cursor_left());
        assert_eq!(loaded.delete_backward(), None);
        assert_eq!(loaded.plain_text(), "Hello world\nSecond line");

        // Word/line/vertical navigation.
        assert!(loaded.move_cursor_word_right());
        assert!(loaded.move_cursor_down());
        loaded.move_cursor_line_end();
        assert_eq!(loaded.cursor(), loaded.tokens().len());
        loaded.move_cursor_line_start();
        loaded.move_cursor_up();
        loaded.move_cursor_line_start();
        assert_eq!(loaded.cursor(), loaded.min_cursor());

        // Toggle bold on, type, step out past [Bold Off].
        loaded.toggle_attribute(Attribute::Bold);
        assert!(loaded.is_attribute_active(Attribute::Bold));
        loaded.insert_str("Yo");
        loaded.toggle_attribute(Attribute::Bold); // steps past [Bold Off]
        assert!(!loaded.is_attribute_active(Attribute::Bold));

        // Paired delete backward of [Bold Off] removes matching [Bold On] too.
        assert_eq!(loaded.delete_backward(), Some(Token::AttrOff(Attribute::Bold)));
        assert!(!loaded.tokens().contains(&Token::AttrOn(Attribute::Bold)));
        assert!(!loaded.tokens().contains(&Token::AttrOff(Attribute::Bold)));

        // Toggle italic, split span, and delete forward on [Italic On].
        loaded.move_cursor_doc_end();
        loaded.toggle_attribute(Attribute::Italic);
        loaded.insert_str("ab");
        loaded.move_cursor_left();
        loaded.toggle_attribute(Attribute::Italic);
        loaded.insert_char('X');
        assert_eq!(
            loaded.tokens()[loaded.tokens().len() - 7..],
            [
                Token::AttrOn(Attribute::Italic),
                Token::Char('a'),
                Token::AttrOff(Attribute::Italic),
                Token::Char('X'),
                Token::AttrOn(Attribute::Italic),
                Token::Char('b'),
                Token::AttrOff(Attribute::Italic),
            ]
        );
    }

    #[test]
    fn document_apply_attribute_to_range_and_delete_forward_partner() {
        let mut doc = Document::new();
        doc.insert_str("abcd");
        doc.apply_attribute_to_range(Attribute::Underline, 1, 3);
        assert_eq!(doc.reveal_codes_string(), "a[Und On]bc[Und Off]d");

        doc.set_cursor(1);
        assert_eq!(doc.delete_forward(), Some(Token::AttrOn(Attribute::Underline)));
        assert_eq!(doc.reveal_codes_string(), "abcd");
    }
}
