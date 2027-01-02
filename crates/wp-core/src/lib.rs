//! Headless core library for `wordexact`.
//!
//! Contains the WordPerfect Units (WPU) coordinate math, linear Reveal Codes
//! token stream, document model, and `.wpd` binary parser/writer.
//! Strictly free of GUI, FreeType, X11, and OS-specific rendering dependencies.

pub mod address_book;
pub mod afm;
pub mod atomic_file;
pub mod bar_code;
pub mod border_styles;
pub mod bullets;
pub mod chart;
pub mod chart_look;
mod code_place;
pub mod codes;
pub mod compare;
pub mod convert;
pub mod dates;
pub mod document;
pub mod document_settings;
pub mod draw_object;
pub mod drawing;
pub mod drop_cap;
pub mod equation;
pub mod exchange;
pub mod export;
pub mod filename;
pub mod find_codes;
pub mod find_format;
mod formula_eval;
pub mod fit;
pub mod format_codes;
pub mod font_choice;
pub mod gap_buffer;
pub mod token_buffer;
pub mod generate;
pub mod grammar;
pub mod graphics;
pub mod graphics_styles;
pub mod hash;
pub mod hyphen;
pub mod language;
pub mod layout;
pub mod line_number;
pub mod line_styles;
mod lexicon;
pub mod macro_commands;
pub mod macro_dialogs;
pub mod macro_engine;
pub mod macro_files;
mod macro_format;
mod macro_graphics;
mod macro_layout;
pub mod macro_measure;
mod macro_more;
mod macro_params;
mod macro_print;
mod macro_undo;
mod macro_wider;
pub mod macro_record;
mod macro_record_codes;
mod macro_nest;
mod macro_styles;
mod style_properties;
mod macro_parts;
mod macro_refs;
mod as_you_go;
mod macro_select;
mod macro_tables;
mod macro_variables;
pub mod merge;
pub mod merge_codes;
pub mod merge_engine;
pub mod merge_data;
pub mod merge_select;
pub mod native_formula;
pub mod native_graphics;
pub mod native_table;
pub mod note_options;
pub mod outline;
pub mod overstrike;
pub mod paper;
pub mod picture_change;
mod portable_math;
pub mod part_text;
pub mod prefs;
pub mod print;
pub mod print_range;
pub mod proofing;
pub mod reference_tools;
pub mod refs;
pub mod selection;
pub mod web_page;
mod table_edit;
pub mod greek_marks;
mod icon_signs;
pub mod stroke_signs;
pub mod style_contents;
mod system_styles;
pub mod table_formula;
pub mod sheet;
pub mod sheet_link;
pub mod spreadsheet;
pub mod templates;
pub mod versions;
pub mod two_sided;
pub mod typesetting;
pub mod undo;
pub mod units;
pub mod fill;
mod wmf;
mod wp5_import;
pub use wp5_import::set_import_date;
mod wp_chart;
mod wpg2;
pub mod wp_charsets;
pub mod wpd;

pub use afm::{
    adobe_glyph_name_to_unicode, unicode_to_adobe_glyph_name, AfmError, AfmHeader, AfmMetrics,
    WP81_AUTO_LEADING_WPU,
};
pub use atomic_file::{atomic_write, atomic_write_private, backup_original};
pub use chart_look::{ChartLegend, ChartLook, SeriesPlaces};
pub use chart::{
    ChartSeries, ChartSpec, ChartType, VectorScene, VectorShape, DEFAULT_CHART_PALETTE,
};
pub use codes::{
    AdvanceKind, Attribute, BorderEdgeStyle, BorderLineStyle, BoxAnchor, BoxHorizAlign,
    BoxVertAlign, BoxWrapType, CaptionPosition, CenterPageMode, ColumnDef, ColumnType,
    ColumnWidthSpec, CrossRefKind, DefList, DefToa, DefToc, DelayCodesSpec, FloatingCellDef,
    FootnoteOptions, GraphicsBoxDef, GraphicsBoxKind, HeaderFooterKind, HeaderFooterOccurrence,
    HyperlinkDef, InlineNumberKind, KeepTogetherKind, NoteKind, NoteNumbering, PageNumberMethod,
    text_with_numbers, NUMBER_NAMES, PartNumber, PartNumberOp,
    PageNumberPosition, RawVariableFunction, StyleMarkerKind, TabAction, TabAlign, TabSetDef,
    TabStop, TableCellMeta, TableCellSpan, TableCellStyle, TableColDef, TableProMeta,
    TableRowMeta, TableVertAlign, TocPageFormat, Token, WatermarkKind, HYPH_CANCEL, HYPH_HARD,
    HYPH_SOFT, HYPH_SOFT_RETURN, SUPPRESS_FOOTER_A, SUPPRESS_FOOTER_B, SUPPRESS_HEADER_A,
    SUPPRESS_HEADER_B, SUPPRESS_PAGE_NUMBER, SUPPRESS_PRINT_BOTTOM_CENTER, SUPPRESS_WATERMARK_A,
    SUPPRESS_WATERMARK_B, WP_INTL_SHORTHANDS,
};
pub use convert::{
    decrypt_wpd_bytes, detect_format, encrypt_wpd_bytes, export_document, export_document_with_layout, export_html,
    export_plain_text, export_rtf, extract_ole2_wpd_stream, import_document, import_html,
    import_plain_text, import_rtf, import_wp42, import_wp5, wp_password_checksum, wp_xor_crypt,
    wrap_ole2_wpd_stream, ConvertError, DocumentFormat, WP42_ENCRYPTED_MAGIC,
};
pub use equation::{layout_equation_wpu, parse_equation, EqLineSegment, EqNode, LaidOutEquation};
pub use graphics::{
    arc_polygon_points, composite_rgba_over_white_rgb888, decode_bmp, decode_eps, decode_graphic,
    decode_jpeg, decode_png, decode_tiff, decode_wpg1, decode_wpg2, detect_image_format,
    ellipse_polygon_points, encode_baseline_jpeg_rgb, encode_wpg1, encode_wpg2,
    integer_sin_cos_1024, rounded_rect_polygon_points, subdivide_cubic_bezier, DecodedGraphic,
    DecodedRaster, GraphicsError, ImageFormat, SharedGraphic, VectorGraphic, VectorPrimitive, MAX_GRAPHIC_DIM,
    WPG_META_MAGIC,
};
pub use native_table::{CellJustify, ColumnFormat, RowFormat, TableFormat, TablePosition};
pub use table_formula::{
    eval_formula, eval_formula_value, format_cell_number, parse_numeric_cell_text, shift_formula_refs, CalcTable,
    CellNumberFormat, FormulaClock, FormulaEnv, FormulaValue, RecalcReport,
};
pub use compare::{
    compare_documents, remove_compare_markings, CompareGranularity, CompareOptions, CompareSummary,
    RemoveMarkingsMode,
};
pub use generate::{
    collapse_page_ranges, condense_master_document, condense_master_document_with, CondenseOptions, expand_master_document, generate_document, note_subdocument_files,
    GenerateReport, MasterDocReport,
};
pub use hyphen::hyphenate_word;
pub use outline::{
    advance_outline_counts, format_outline_marker, CounterAction, CounterState, CounterValue,
    OutlinePreset, MAX_COUNTER_LEVELS,
};
pub use wp_charsets::{
    unicode_to_wp_extended_char, wp_charset_entries, wp_charset_info, wp_extended_char_to_unicode,
    WpCharsetInfo, WP_CHARSET_COUNT,
};
pub use document::table_styles as table_looks;
pub use document::{
    CaseMode, CellBlock, CellCopy, CopiedCells, DeleteTable, CopiedText, DirtyRange, Document, FindOptions, PageGeometry, TableCursorContext,
    TabKeyPlace, DEFAULT_HIGHLIGHT,
};
pub use gap_buffer::GapBuffer;
pub use selection::{delete_words, space_pasted_words, SelectKind, SelectShape};
pub use macro_layout::{move_by_character, step_to_letter, LayoutMemory, MacroLayout};
pub use token_buffer::TokenBuffer;
pub use style_properties::{StyleEnter, StyleProperties};
pub use undo::{PrefixDelta, TokenPatch, UndoEntry, UndoLog};
pub use export::{
    Booklet,
    base14_font_name, char_to_winansi, export_pdf, export_pdf_document, export_pdf_with_options,
    export_postscript, export_postscript_document, export_postscript_with_options, fmt_centipt,
    parse_pfb_segments, pfb_to_pfa, winansi_to_unicode, EmbeddedType1Font, ExportError,
    ExportMetadata, ExportOptions, FontEmbedMode, FontEmbedProvider, PageSubset, PfbSegments,
};
pub use hash::sha256_hex;
pub use layout::{
    collect_layout_index, layout_document, layout_document_pages, AfmMetricsProvider, CaretFormat,
    CrossRefTargetValue, DocumentCursor, DocumentLayout, FallbackMetrics, FontLineMetrics,
    FontMetricsProvider, FontName, FontStyle, IndexMarkEntry, Justification, LayoutBoxContent,
    LayoutComment, LayoutCursor, LayoutGraphicsBox, LayoutHyperlink, LayoutIndexData, LayoutLine,
    LayoutOptions, LayoutRect, LayoutRule, RulePart, dashes, LineBreakKind, OutputDevice, PageLayout, PagedLayout, PositionedGlyph,
    SelectionRectWpu, ToaMarkEntry, TocIndexEntry, DEFAULT_FONT_FAMILY, DEFAULT_FONT_SIZE_50PT,
    DEFAULT_HEADER_FOOTER_DISTANCE_WPU, DEFAULT_TAB_INTERVAL_WPU,
};
pub use macro_engine::{
    decode_wcm_source, encode_wcm_bytes, execute_macro, parse_macro, HeadlessMacroHost, MacroError,
    MacroHost, MacroProgram, MacroRecorder, MacroRunResult, MacroValue, RecordedAction,
    DEFAULT_MAX_MACRO_STEPS, MAX_MACRO_CALL_DEPTH,
};
pub use merge::{
    append_envelope_to_document, build_envelope_document, build_labels_document, labels_document,
    detect_mailing_address, execute_mail_merge, execute_mail_merge_with_host,
    extract_zip_digits,
    sort_document, EnvelopeSize, EnvelopeSpec, LabelPreset, LabelSpec, MergeDataSource,
    MergeError, MergeOptions, MergeRecord, MergeReport, SortKey, SortKeyType, SortOptions,
    SortOrder, SortRecordType,
};
pub use prefs::{
    AppBarPrefs, ColorScheme, ColorsPrefs, ConvertPrefs, DefaultViewPref, DefaultZoomPref,
    DisplayPrefs, EnvironmentPrefs, FilesPrefs, FontPrefs, KeyboardPrefs, KeyboardProfile,
    MeasureUnit, Preferences, PrefsError, PrintPrefs, ProofingPrefs, RedlineMethod,
    SaveWorkspacePref, SizeAttributeRatios, SummaryPrefs,
};
pub use print_range::PrintRange;
pub use print::{
    list_printers, parse_lpstat_output, parse_windows_printer_csv, plan_print_command,
    print_document_layout, DuplexMode, PrintCommandPlan, PrintError, PrintJobOptions,
    PrintJobReport, PrintPayloadFormat, PrintQuality, PrintTargetOs, PrinterInfo,
};
pub use proofing::{
    scan_document_words, QuickCorrectEngine, QuickCorrectEvent, QuickCorrectOptions, SentenceSpaces,
    SpellCheckOptions, SpellDictionary, SpellIssue, SpellIssueKind, Thesaurus, ThesaurusEntry,
};
pub use units::{
    Wpu, DEFAULT_MARGIN_WPU, PAGE_LETTER_HEIGHT_WPU, PAGE_LETTER_WIDTH_WPU, WPU_PER_INCH,
};
pub use wpd::{
    compute_style_hash, decode_document_area, encode_document_area, fixed_function_len,
    parse_header, parse_wpd, system_style_id_for_name, system_style_name, write_header, write_wpd,
    BookmarkPacketData, CounterPacketDef, DocumentSummary, OutlineStylePacket, PrefixPacket,
    SaveLayout, StyleDefinition, StyleKind, SummaryDate, WpdError, WpdFile, WpdHeader, WpdPrefix,
    OLE_COMPOUND_MAGIC, PACKET_BOOKMARK_DATA, PACKET_BORDER_STYLE, PACKET_COMMENT_REF,
    PACKET_COUNTERS_DATA, PACKET_DESIRED_FONT, PACKET_DOCUMENT_DATES, PACKET_DOCUMENT_SETTINGS,
    PACKET_EXTENDED_DOC_SUMMARY, PACKET_FILL_STYLE, PACKET_FORMATTER_UNDO_STATE,
    PACKET_GRAPHICS_BOX_POS, PACKET_GRAPHICS_BOX_STYLE, PACKET_GRAPHICS_DATA, PACKET_INITIAL_FONT,
    PACKET_OUTLINE_STYLE, PACKET_PAGE_COUNT, PACKET_PAGE_NUM_FORMAT, PACKET_PREFIX_TIMESTAMP, PACKET_PRINTER_SELECTION, PACKET_STYLE_DATA, PACKET_SUBDOCUMENT,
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
        assert_eq!(reparsed.prefix.packets.len(), 5 + 5);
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
        // At the start of a word; inside one WP 8.1 toggles the whole word (docs/re/18).
        loaded.insert_str("a b");
        loaded.move_cursor_left();
        loaded.toggle_attribute(Attribute::Italic);
        loaded.insert_char('X');
        assert_eq!(
            loaded
                .tokens()
                .iter_range(loaded.tokens().len() - 8..loaded.tokens().len())
                .cloned()
                .collect::<Vec<_>>(),
            vec![
                Token::AttrOn(Attribute::Italic),
                Token::Char('a'),
                Token::Char(' '),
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

    #[test]
    fn afm_parser_handles_metrics_glyph_names_and_kerning() {
        let sample = "\
StartFontMetrics 2.0
FontName Roman-WP-Test
FullName Roman-WP Test Italic
FamilyName Roman-WP
Weight Normal
ItalicAngle 0
IsFixedPitch false
FontBBox -100 -210 1000 800
Ascender 689
Descender -210
CapHeight 662
XHeight 445
UnderlinePosition -133
UnderlineThickness 20
StartCharMetrics 5
C 32 ; WX 333 ; N space ; B 0 0 0 0 ;
C 65 ; WX 742 ; N A ; B 0 0 700 662 ;
C 86 ; WX 722 ; N V ; B 0 0 700 662 ;
C -1 ; WX 500 ; N emdash ; B 0 200 500 260 ;
C -1 ; WX 444 ; N eacute ; B 0 0 420 680 ;
EndCharMetrics
StartKernData
StartKernPairs 1
KPX A V -80
EndKernPairs
EndKernData
EndFontMetrics
";
        let afm = AfmMetrics::parse(sample).expect("parse AFM");
        assert_eq!(afm.font_name, "Roman-WP-Test");
        assert!(!afm.is_bold());
        assert!(afm.is_italic()); // detected from FullName even when ItalicAngle == 0
        assert_eq!(afm.char_width_em(' '), 333);
        assert_eq!(afm.char_width_em('A'), 742);
        assert_eq!(afm.char_width_em('—'), 500);
        assert_eq!(afm.char_width_em('é'), 444);
        assert_eq!(afm.kern_em('A', 'V'), -80);
        // 12pt = 600 (1/50pt): 742 * 600 / 3000 = 148.4 -> 148 WPU
        assert_eq!(afm.char_advance_wpu('A', 600), 148);
        assert_eq!(afm.auto_line_height_wpu(600), 224);
    }

    #[test]
    fn layout_engine_matches_wp81_line_heights_tabs_and_wrap_rules() {
        let afm_text = "\
StartFontMetrics 2.0
FontName Roman-WP
FamilyName Roman-WP
Weight Normal
Ascender 689
Descender -210
XHeight 445
UnderlinePosition -133
UnderlineThickness 20
StartCharMetrics 4
C 32 ; WX 333 ; N space ;
C 65 ; WX 742 ; N A ;
C 66 ; WX 600 ; N B ;
C 45 ; WX 333 ; N hyphen ;
EndCharMetrics
EndFontMetrics
";
        let afm = AfmMetrics::parse(afm_text).unwrap();
        let mut provider = AfmMetricsProvider::new();
        provider.insert("Roman-WP", false, false, afm);

        // Overlong unbreakable token of 100 'A's wraps at 52 chars (7717 WPU <= 7800 < 7865).
        let mut doc = Document::new();
        doc.insert_str(&"A".repeat(100));
        let layout = layout_document(&doc, &provider, &LayoutOptions::default());
        assert_eq!(layout.lines.len(), 2);
        assert_eq!(layout.lines[0].text().len(), 52);
        assert_eq!(layout.lines[1].text().len(), 48);
        assert_eq!(layout.lines[0].ended_by, LineBreakKind::SoftReturn);

        // Attribute line heights match live WP 8.1 Probe B (224 / 264 / 324 / 424 WPU).
        let mut attr_doc = Document::new();
        attr_doc.insert_str("A\n");
        attr_doc.toggle_attribute(Attribute::Large);
        attr_doc.insert_str("A");
        attr_doc.toggle_attribute(Attribute::Large);
        attr_doc.insert_str("\n");
        attr_doc.toggle_attribute(Attribute::VeryLarge);
        attr_doc.insert_str("A");
        attr_doc.toggle_attribute(Attribute::VeryLarge);
        attr_doc.insert_str("\n");
        attr_doc.toggle_attribute(Attribute::ExtraLarge);
        attr_doc.insert_str("A");
        attr_doc.toggle_attribute(Attribute::ExtraLarge);
        let attr_layout = layout_document(&attr_doc, &provider, &LayoutOptions::default());
        assert_eq!(attr_layout.lines[0].line_height_wpu, 224);
        assert_eq!(attr_layout.lines[1].line_height_wpu, 264);
        assert_eq!(attr_layout.lines[2].line_height_wpu, 324);
        assert_eq!(attr_layout.lines[3].line_height_wpu, 424);

        // Tabs advance to 0.50" (600 WPU) multiples relative to left margin (1200 -> 1800 -> 2400).
        let mut tab_doc = Document::new();
        tab_doc.insert_str("A\tB\tB");
        let tab_layout = layout_document(&tab_doc, &provider, &LayoutOptions::default());
        assert_eq!(tab_layout.lines[0].glyphs[0].x_wpu, 1200);
        assert_eq!(tab_layout.lines[0].glyphs[1].x_wpu, 1800);
        assert_eq!(tab_layout.lines[0].glyphs[2].x_wpu, 2400);

        // Hard space keeps words glued across wrap boundary; trailing spaces suppressed at wrap.
        let mut wrap_doc = Document::new();
        wrap_doc.insert_str(&"A".repeat(48));
        wrap_doc.insert_char(' ');
        wrap_doc.insert_str("BB");
        wrap_doc.insert_token(Token::HardSpace);
        wrap_doc.insert_str("BBB");
        let wrap_layout = layout_document(&wrap_doc, &provider, &LayoutOptions::default());
        assert_eq!(wrap_layout.lines.len(), 2);
        assert_eq!(wrap_layout.lines[0].text(), "A".repeat(48));
        assert_eq!(wrap_layout.lines[1].text(), "BB BBB");

        // ASCII '-' (0x2D) is non-breaking in WP 8.1; RawSingleByte(0x84) is the breakable hyphen.
        let mut nb_hyph_doc = Document::new();
        nb_hyph_doc.insert_str(&"A".repeat(48));
        nb_hyph_doc.insert_char(' ');
        nb_hyph_doc.insert_str("AA-BBB");
        let nb_hyph_layout = layout_document(&nb_hyph_doc, &provider, &LayoutOptions::default());
        assert_eq!(nb_hyph_layout.lines.len(), 2);
        assert_eq!(nb_hyph_layout.lines[0].text(), "A".repeat(48));
        assert_eq!(nb_hyph_layout.lines[1].text(), "AA-BBB");

        let mut hyph_doc = Document::new();
        hyph_doc.insert_str(&"A".repeat(50));
        hyph_doc.insert_token(Token::RawSingleByte(0x84));
        hyph_doc.insert_str("BBBBB");
        let hyph_layout = layout_document(&hyph_doc, &provider, &LayoutOptions::default());
        assert_eq!(hyph_layout.lines.len(), 2);
        assert_eq!(hyph_layout.lines[0].text(), format!("{}-", "A".repeat(50)));
        assert_eq!(hyph_layout.lines[1].text(), "BBBBB");
        assert!(hyph_layout.cursor.is_some());
    }

    #[test]
    fn document_delete_range_preserves_attribute_balance_and_min_cursor() {
        // Inside bold span: keeps surrounding Bold On/Off.
        let mut doc = Document::new();
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("abcd");
        doc.toggle_attribute(Attribute::Bold);
        let removed = doc.delete_range(2, 4); // "bc"
        assert_eq!(removed, vec![Token::Char('b'), Token::Char('c')]);
        assert_eq!(doc.reveal_codes_string(), "[Bold On]ad[Bold Off]");
        assert_eq!(doc.cursor(), 2);

        // Selecting across Bold Off keeps Bold Off for unselected prefix.
        let mut d2 = Document::new();
        d2.toggle_attribute(Attribute::Bold);
        d2.insert_str("ab");
        d2.toggle_attribute(Attribute::Bold);
        d2.insert_str("cd");
        d2.delete_range(2, 5); // "b[Bold Off]c"
        assert_eq!(d2.reveal_codes_string(), "[Bold On]a[Bold Off]d");
        assert_eq!(d2.cursor(), 3); // immediately after kept [Bold Off]

        // Selecting across Bold On keeps Bold On for unselected suffix.
        let mut d3 = Document::new();
        d3.insert_str("ab");
        d3.toggle_attribute(Attribute::Bold);
        d3.insert_str("cd");
        d3.toggle_attribute(Attribute::Bold);
        d3.delete_range(1, 4); // "b[Bold On]c"
        assert_eq!(d3.reveal_codes_string(), "a[Bold On]d[Bold Off]");
        assert_eq!(d3.cursor(), 1); // immediately before kept [Bold On]

        // Selecting across Bold Off..Bold On keeps both boundary codes and parks cursor between.
        let mut d4 = Document::new();
        d4.toggle_attribute(Attribute::Bold);
        d4.insert_str("ab");
        d4.toggle_attribute(Attribute::Bold);
        d4.insert_str("cd");
        d4.toggle_attribute(Attribute::Bold);
        d4.insert_str("ef");
        d4.toggle_attribute(Attribute::Bold);
        d4.delete_range(2, 8); // "b[Bold Off]cd[Bold On]e"
        assert_eq!(
            d4.reveal_codes_string(),
            "[Bold On]a[Bold Off][Bold On]f[Bold Off]"
        );
        assert_eq!(d4.cursor(), 3);

        // Selecting full Bold pair removes both AttrOn and AttrOff together.
        let mut d5 = Document::new();
        d5.insert_str("x");
        d5.toggle_attribute(Attribute::Bold);
        d5.insert_str("yz");
        d5.toggle_attribute(Attribute::Bold);
        d5.insert_str("w");
        d5.delete_range(1, 5);
        assert_eq!(d5.reveal_codes_string(), "xw");
        assert_eq!(d5.cursor(), 1);

        // Open-style prefix protection clamps start to min_cursor().
        let bytes = d5.to_wpd_bytes();
        let mut loaded = Document::from_wpd_bytes(&bytes).unwrap();
        let min = loaded.min_cursor();
        assert!(min > 0);
        loaded.delete_range(0, min + 1);
        assert_eq!(loaded.open_style_prefix_len(), min);
        assert_eq!(loaded.plain_text(), "w");
        assert_eq!(loaded.cursor(), min);
    }

    #[test]
    fn document_tokens_range_balances_and_word_line_bounds() {
        let mut doc = Document::new();
        doc.insert_str("Hello ");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("world foo");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("\nSecond line");

        // Slice strictly inside bold span ("world").
        let slice = doc.tokens_range(7, 12);
        assert_eq!(
            slice,
            vec![
                Token::AttrOn(Attribute::Bold),
                Token::Char('w'),
                Token::Char('o'),
                Token::Char('r'),
                Token::Char('l'),
                Token::Char('d'),
                Token::AttrOff(Attribute::Bold),
            ]
        );
        assert_eq!(doc.plain_text_range(7, 12), "world");

        // Word bounds on "world" (indices 7..12) and at end edge of "Hello" (index 5).
        assert_eq!(doc.word_bounds_at(9), (7, 12));
        assert_eq!(doc.word_bounds_at(5), (0, 5));
        // Double space run selects whitespace when not adjacent to a preceding word token.
        let mut ws_doc = Document::new();
        ws_doc.insert_str("a   b");
        assert_eq!(ws_doc.word_bounds_at(2), (1, 4));
        // Line bounds on second line ("Second line").
        let line_start = doc.tokens().len() - "Second line".len();
        assert_eq!(doc.line_token_bounds(line_start + 3), (line_start, doc.tokens().len()));

        // Insert balanced slice at end.
        doc.move_cursor_doc_end();
        doc.insert_char(' ');
        doc.insert_tokens(&slice);
        assert!(doc.reveal_codes_string().ends_with(" [Bold On]world[Bold Off]"));
    }

    #[test]
    fn page_layout_hit_test_selection_rects_and_soft_wrap_cursor() {
        let afm_text = "\
StartFontMetrics 2.0
FontName Roman-WP
FamilyName Roman-WP
Weight Normal
Ascender 689
Descender -210
XHeight 445
UnderlinePosition -133
UnderlineThickness 20
StartCharMetrics 3
C 32 ; WX 333 ; N space ;
C 65 ; WX 742 ; N A ;
C 66 ; WX 600 ; N B ;
EndCharMetrics
EndFontMetrics
";
        let afm = AfmMetrics::parse(afm_text).unwrap();
        let mut provider = AfmMetricsProvider::new();
        provider.insert("Roman-WP", false, false, afm);

        // 60 'A's wraps into 52 on line 0 and 8 on line 1.
        let mut doc = Document::new();
        doc.insert_str(&"A".repeat(60));
        // Cursor at index 52 (first token of soft-wrapped continuation line) must sit on line 1!
        doc.set_cursor(52);
        let layout = layout_document(&doc, &provider, &LayoutOptions::default());
        assert_eq!(layout.lines.len(), 2);
        let cur = layout.cursor.expect("cursor geometry");
        assert_eq!(cur.line_index, 1);
        assert_eq!(cur.x_wpu, layout.margin_left_wpu);
        assert_eq!(layout.line_index_for_cursor(52), 1);
        assert_eq!(layout.visual_line_bounds(0, 0), (0, 52));
        assert_eq!(layout.visual_line_bounds(52, 0), (52, 60));

        // Vertical navigation preserves horizontal column.
        let (down_tok, down_x) = layout
            .move_cursor_vertical(2, 1, None, 0)
            .expect("should move down from line 0");
        assert!(down_tok >= 52 && down_tok <= 56);
        let (up_tok, _) = layout
            .move_cursor_vertical(down_tok, -1, Some(down_x), 0)
            .expect("should move up from line 1");
        assert_eq!(up_tok, 2);

        // Selection rects span both visual lines cleanly.
        let rects = layout.selection_rects_wpu(50, 55);
        assert_eq!(rects.len(), 2);
        assert!(rects[0].x_end_wpu > rects[0].x_start_wpu);
        assert!(rects[1].x_end_wpu > rects[1].x_start_wpu);
        assert_eq!(rects[0].line_index, 0);
        assert_eq!(rects[1].line_index, 1);

        // Hit-testing line 0 glyph 0 midpoint edges.
        let g0 = &layout.lines[0].glyphs[0];
        let mid_y = layout.lines[0].y_top_wpu + layout.lines[0].line_height_wpu / 2;
        assert_eq!(layout.hit_test_wpu(g0.x_wpu + 10, mid_y, 0), 0);
        assert_eq!(layout.hit_test_wpu(g0.x_wpu + g0.advance_wpu - 10, mid_y, 0), 1);
        // Past end of line 1 hits token 60.
        let mid_y1 = layout.lines[1].y_top_wpu + layout.lines[1].line_height_wpu / 2;
        assert_eq!(layout.hit_test_wpu(9000, mid_y1, 0), 60);
    }

    #[test]
    fn breakable_hyphen_hard_page_and_formatting_builders_work() {
        // 0x84 breakable hyphen renders as '-' in plain_text and '[- Hyphen]' in Reveal Codes.
        let hyph = Token::RawSingleByte(0x84);
        assert_eq!(hyph.to_plain_text(), Some('-'));
        assert_eq!(hyph.to_string(), "[- Hyphen]");

        // Justification and line-spacing builders encode/decode cleanly.
        for j in [
            Justification::Left,
            Justification::Full,
            Justification::Center,
            Justification::Right,
            Justification::All,
        ] {
            let code = j.to_wpd_code();
            assert_eq!(Justification::from_wpd_code(code), Some(j));
            let raw = RawVariableFunction::justification(code);
            assert_eq!(raw.justification_code(), Some(code));
        }
        assert_eq!(
            Token::RawVariable(RawVariableFunction::justification(2)).to_string(),
            "[Just:Center]"
        );
        let ls = RawVariableFunction::line_spacing(0x0001_8000); // 1.50
        assert_eq!(ls.line_spacing_fp16(), Some(0x0001_8000));
        assert_eq!(Token::RawVariable(ls).to_string(), "[Ln Spacing:1.50]");

        // Variable Hard Page (0xD0 0x09) breaks page 1 and displays as [HPg].
        let hpg = RawVariableFunction::new(0xD0, 0x09, vec![0x00, 0x00, 0x00]);
        assert!(hpg.is_hard_page());
        assert!(!hpg.is_hard_eol());
        assert!(Token::RawVariable(hpg.clone()).is_line_break());
        assert_eq!(Token::RawVariable(hpg.clone()).to_plain_text(), Some('\n'));
        assert_eq!(Token::RawVariable(hpg.clone()).to_string(), "[HPg]");

        let mut doc = Document::new();
        doc.insert_str("Page1");
        doc.insert_token(Token::RawVariable(hpg));
        doc.insert_str("Page2");
        let layout = layout_document(&doc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(layout.lines.len(), 1);
        assert_eq!(layout.lines[0].text(), "Page1");
        assert_eq!(layout.lines[0].ended_by, LineBreakKind::HardPage);
    }

    #[test]
    fn bold_spaces_use_regular_width_and_quick_indent_honors_clearance() {
        let reg_afm = AfmMetrics::parse(
            "StartFontMetrics 2.0\nFontName Roman-WP\nFamilyName Roman-WP\nWeight Normal\n\
             Ascender 689\nDescender -210\nStartCharMetrics 4\n\
             C 32 ; WX 333 ; N space ;\nC 65 ; WX 742 ; N A ;\n\
             C 97 ; WX 444 ; N a ;\nC 114 ; WX 333 ; N r ;\nEndCharMetrics\nEndFontMetrics\n",
        )
        .unwrap();
        let bold_afm = AfmMetrics::parse(
            "StartFontMetrics 2.0\nFontName Roman-WP-Bold\nFamilyName Roman-WP\nWeight Bold\n\
             Ascender 689\nDescender -210\nStartCharMetrics 2\n\
             C 32 ; WX 389 ; N space ;\nC 65 ; WX 742 ; N A ;\nEndCharMetrics\nEndFontMetrics\n",
        )
        .unwrap();
        let mut provider = AfmMetricsProvider::new();
        provider.insert("Roman-WP", false, false, reg_afm);
        provider.insert("Roman-WP", true, false, bold_afm);

        // Bold spaces must match regular spaces (333 em = 67 WPU, not 389 em = 78 WPU).
        let mut norm = Document::new();
        norm.insert_str("A     A");
        let mut bold = Document::new();
        bold.insert_str("A");
        bold.toggle_attribute(Attribute::Bold);
        bold.insert_str("     ");
        bold.toggle_attribute(Attribute::Bold);
        bold.insert_str("A");
        let ln = layout_document(&norm, &provider, &LayoutOptions::default());
        let lb = layout_document(&bold, &provider, &LayoutOptions::default());
        assert_eq!(lb.lines[0].width_wpu, ln.lines[0].width_wpu);

        // QuickIndent (0xE0 0x30) clears to 2.50" (3000 WPU) for "aaaaaa" (533 WPU),
        // but stays at 2.00" (2400 WPU) for "aaaaar" (511 WPU).
        let hli = RawVariableFunction::hard_left_indent();
        assert!(hli.is_hard_left_indent());
        assert_eq!(Token::RawVariable(hli.clone()).to_string(), "[Hd Left Ind]");

        let mut d_short = Document::new();
        d_short.insert_token(Token::Tab);
        d_short.insert_str("aaaaar");
        d_short.insert_token(Token::RawVariable(hli.clone()));
        d_short.insert_str("A");
        let ls = layout_document(&d_short, &provider, &LayoutOptions::default());
        assert_eq!(ls.lines[0].glyphs.last().unwrap().x_wpu, 2400);

        let mut d_close = Document::new();
        d_close.insert_token(Token::Tab);
        d_close.insert_str("aaaaaa");
        d_close.insert_token(Token::RawVariable(hli));
        d_close.insert_str("A");
        let lc = layout_document(&d_close, &provider, &LayoutOptions::default());
        assert_eq!(lc.lines[0].glyphs.last().unwrap().x_wpu, 3000);
    }

    #[test]
    fn multipage_pagination_capacities_hoisting_and_hard_page() {
        // Plain US Letter 1" margins at 12pt (224 WPU/line): 48 lines on Page 1.
        let mut d48 = Document::new();
        for i in 1..=52 {
            d48.insert_str(&format!("Line {i:02}"));
            if i < 52 {
                d48.insert_char('\n');
            }
        }
        let dl48 = layout_document_pages(&d48, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl48.page_count(), 2);
        assert_eq!(dl48.pages[0].lines.len(), 48);
        assert_eq!(dl48.pages[1].lines.len(), 4);
        assert_eq!(dl48.pages[0].lines[47].text(), "Line 48");
        assert_eq!(dl48.pages[1].lines[0].text(), "Line 49");
        assert_eq!(dl48.pages[1].lines[0].y_top_wpu, 1200);

        // Mid-page MarginTop(2.0") + MarginBottom(2.0") hoists onto Page 1 -> 37 lines.
        let mut d37 = Document::new();
        for i in 1..=45 {
            d37.insert_str(&format!("M{i:02}\n"));
            if i == 4 {
                d37.insert_token(Token::MarginTop(Wpu(2400)));
                d37.insert_token(Token::MarginBottom(Wpu(2400)));
            }
        }
        d37.insert_str("M46");
        let dl37 = layout_document_pages(&d37, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl37.page_count(), 2);
        assert_eq!(dl37.pages[0].margin_top_wpu, 2400);
        assert_eq!(dl37.pages[0].margin_bottom_wpu, 2400);
        assert_eq!(dl37.pages[0].body_top_wpu, 2400);
        assert_eq!(dl37.pages[0].lines[0].y_top_wpu, 2400);
        assert_eq!(dl37.pages[0].lines.len(), 37);
        assert_eq!(dl37.pages[0].lines[36].text(), "M37");
        assert_eq!(dl37.pages[1].lines[0].text(), "M38");

        // Mid-page MarginTop placed after line 39 gets pushed past shrunk Page 1 -> reverted to Page 2.
        let mut d_rev = Document::new();
        for i in 1..=50 {
            d_rev.insert_str(&format!("R{i:02}"));
            if i < 50 {
                d_rev.insert_char('\n');
            }
            if i == 39 {
                d_rev.insert_token(Token::MarginTop(Wpu(3600))); // 3" top -> only 37 lines fit
            }
        }
        let dl_rev = layout_document_pages(&d_rev, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl_rev.page_count(), 2);
        assert_eq!(dl_rev.pages[0].margin_top_wpu, 1200);
        assert_eq!(dl_rev.pages[0].lines.len(), 48);
        assert_eq!(dl_rev.pages[1].margin_top_wpu, 3600);

        // HardPage at EOF still creates a blank Page 2 so cursor can live on Page 2.
        let mut d_hpg = Document::new();
        d_hpg.insert_str("Only page 1");
        d_hpg.insert_token(Token::HardPage);
        let dl_hpg = layout_document_pages(&d_hpg, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl_hpg.page_count(), 2);
        assert_eq!(dl_hpg.pages[0].lines[0].ended_by, LineBreakKind::HardPage);
        assert_eq!(dl_hpg.pages[1].lines.len(), 1);
        assert_eq!(dl_hpg.pages[1].lines[0].text(), "");
        assert_eq!(dl_hpg.cursor.unwrap().page_index, 1);

        // Cross-page vertical navigation.
        let (down_tok, pref_x) = dl48
            .move_cursor_vertical(dl48.pages[0].lines[47].start_token, 1, None, 0)
            .expect("should step from page 1 line 48 to page 2 line 1");
        assert_eq!(dl48.page_and_line_for_cursor(down_tok), (1, 0));
        let (up_tok, _) = dl48
            .move_cursor_vertical(down_tok, -1, Some(pref_x), 0)
            .expect("should step back to page 1 line 48");
        assert_eq!(dl48.page_and_line_for_cursor(up_tok), (0, 47));
    }

    #[test]
    fn headers_footers_inline_numbers_and_subdocument_roundtrip() {
        let mut doc = Document::new();
        let mut hdr_tokens: Vec<Token> = "Header A - Page ".chars().map(Token::Char).collect();
        hdr_tokens.push(Token::RawVariable(RawVariableFunction::inline_number_on_code(
            InlineNumberKind::PageNumber,
        )));
        hdr_tokens.push(Token::Char('1')); // stale cached text
        hdr_tokens.push(Token::RawVariable(RawVariableFunction::inline_number_off_code(
            InlineNumberKind::PageNumber,
        )));
        hdr_tokens.extend(" of ".chars().map(Token::Char));
        hdr_tokens.push(Token::RawVariable(RawVariableFunction::inline_number_on_code(
            InlineNumberKind::TotalPages,
        )));
        hdr_tokens.push(Token::Char('1')); // stale cached text
        hdr_tokens.push(Token::RawVariable(RawVariableFunction::inline_number_off_code(
            InlineNumberKind::TotalPages,
        )));

        let ftr_tokens: Vec<Token> = "Footer A".chars().map(Token::Char).collect();
        let hdr_pid = doc.insert_header_footer(
            HeaderFooterKind::HeaderA,
            HeaderFooterOccurrence::Every,
            &hdr_tokens,
        );
        doc.insert_header_footer(
            HeaderFooterKind::FooterA,
            HeaderFooterOccurrence::Every,
            &ftr_tokens,
        );

        for i in 1..=52 {
            doc.insert_str(&format!("B{i:02}\n"));
        }
        doc.insert_token(Token::HardPage);
        doc.discontinue_header_footer(HeaderFooterKind::HeaderA);
        doc.insert_str("Page 3 body");

        // Round-trip through .wpd bytes and verify subdocument 0x08 packet survives intact.
        let bytes = doc.to_wpd_bytes();
        let loaded = Document::from_wpd_bytes(&bytes).expect("round-trip load");
        assert!(loaded.subdocument_tokens(hdr_pid).is_some());

        let dl = layout_document_pages(&loaded, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl.page_count(), 3);
        // Header A (224+200=424) + Footer A (224+200=424) leaves 44 body lines on Page 1.
        assert_eq!(dl.pages[0].body_top_wpu, 1624);
        assert_eq!(dl.pages[0].body_bottom_wpu, 11576);
        assert_eq!(dl.pages[0].header_separator_y_wpu, Some(1624));
        assert_eq!(dl.pages[0].footer_separator_y_wpu, Some(11576));
        assert_eq!(dl.pages[0].lines.len(), 44);
        assert_eq!(dl.pages[0].header_lines[0].text(), "Header A - Page 1 of 3");
        assert_eq!(dl.pages[0].footer_lines[0].text(), "Footer A");
        assert_eq!(dl.pages[1].header_lines[0].text(), "Header A - Page 2 of 3");
        assert_eq!(dl.pages[1].footer_lines[0].text(), "Footer A");
        // Discontinued Header A absent on Page 3, Footer A still active.
        assert!(dl.pages[2].header_lines.is_empty());
        assert_eq!(dl.pages[2].footer_lines[0].text(), "Footer A");

        // Unclosed inline number tag does not crash or hang.
        let mut d_unclosed = Document::new();
        d_unclosed.insert_header_footer(
            HeaderFooterKind::HeaderB,
            HeaderFooterOccurrence::Odd,
            &[
                Token::Char('X'),
                Token::RawVariable(RawVariableFunction::inline_number_on_code(
                    InlineNumberKind::PageNumber,
                )),
                Token::Char('9'),
                Token::HardReturn,
                Token::Char('Y'),
            ],
        );
        d_unclosed.insert_str("hi");
        let dlu = layout_document_pages(&d_unclosed, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dlu.pages[0].header_lines[0].text(), "X1");
        assert_eq!(dlu.pages[0].header_lines[1].text(), "Y");
    }

    #[test]
    fn page_numbering_methods_formats_suppress_and_paper_size() {
        // Number formatting methods.
        assert_eq!(PageNumberMethod::Arabic.format_number(12), "12");
        assert_eq!(PageNumberMethod::LowerAlpha.format_number(1), "a");
        assert_eq!(PageNumberMethod::LowerAlpha.format_number(27), "aa");
        assert_eq!(PageNumberMethod::UpperAlpha.format_number(28), "BB");
        // WP 8.1 writes page 80 as four letters.
        assert_eq!(PageNumberMethod::UpperAlpha.format_number(80), "BBBB");
        assert_eq!(PageNumberMethod::LowerRoman.format_number(5), "v");
        assert_eq!(PageNumberMethod::LowerRoman.format_number(14), "xiv");
        assert_eq!(PageNumberMethod::UpperRoman.format_number(1999), "MCMXCIX");

        // Bottom center page number -> 46 body lines.
        let mut d_bc = Document::new();
        d_bc.insert_page_number_position(PageNumberPosition::BottomCenter);
        for i in 1..=50 {
            d_bc.insert_str(&format!("P{i:02}"));
            if i < 50 {
                d_bc.insert_char('\n');
            }
        }
        let dl_bc = layout_document_pages(&d_bc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl_bc.pages[0].lines.len(), 46);
        assert_eq!(
            dl_bc.pages[0].page_number_line.as_ref().unwrap().text(),
            "1"
        );
        assert_eq!(
            dl_bc.pages[0]
                .page_number_line
                .as_ref()
                .unwrap()
                .justification,
            Justification::Center
        );

        // Alternating Top + LowerRoman + NewPageNumber(5) + Format("Page [Pg #]") + Suppress Pg 1.
        let mut d_alt = Document::new();
        d_alt.insert_page_number_method(PageNumberMethod::LowerRoman);
        d_alt.insert_new_page_number(5);
        d_alt.insert_page_number_format("Page [Pg #]");
        d_alt.insert_page_number_position(PageNumberPosition::AlternatingTop);
        d_alt.insert_suppress(SUPPRESS_PAGE_NUMBER);
        d_alt.insert_str("First");
        d_alt.insert_token(Token::HardPage);
        d_alt.insert_str("Second");
        d_alt.insert_token(Token::HardPage);
        d_alt.insert_suppress(SUPPRESS_PRINT_BOTTOM_CENTER | SUPPRESS_PAGE_NUMBER);
        d_alt.insert_str("Third");
        let bytes = d_alt.to_wpd_bytes();
        let loaded = Document::from_wpd_bytes(&bytes).expect("round-trip");
        let dl_alt = layout_document_pages(&loaded, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl_alt.page_count(), 3);
        // Pg 1 (displayed 5) suppressed -> no page number, full body_top=1200.
        assert!(dl_alt.pages[0].page_number_line.is_none());
        assert_eq!(dl_alt.pages[0].body_top_wpu, 1200);
        // Pg 2 (displayed 6, even) -> Left-aligned "Page vi".
        let pn2 = dl_alt.pages[1].page_number_line.as_ref().unwrap();
        assert_eq!(pn2.text(), "Page vi");
        assert_eq!(pn2.justification, Justification::Left);
        // Pg 3 (displayed 7) has SUPPRESS_PRINT_BOTTOM_CENTER -> BottomCenter "Page vii".
        let pn3 = dl_alt.pages[2].page_number_line.as_ref().unwrap();
        assert_eq!(pn3.text(), "Page vii");
        assert_eq!(pn3.justification, Justification::Center);
        assert!(pn3.y_top_wpu > 11_000);

        // 0xD1 0x11 A4 Portrait & Landscape decoding.
        let mut nd = vec![0u8; 82];
        nd[3..5].copy_from_slice(&14031u16.to_le_bytes()); // height
        nd[5..7].copy_from_slice(&9921u16.to_le_bytes()); // width
        let mut body = vec![0x00, nd.len() as u8, 0x00];
        body.extend_from_slice(&nd);
        let a4_raw = RawVariableFunction::new(0xD1, 0x11, body);
        assert_eq!(a4_raw.paper_size_wpu(), Some((9921, 14031)));

        let mut d_a4 = Document::new();
        d_a4.insert_token(Token::RawVariable(a4_raw));
        d_a4.insert_str("A4 text");
        let dla4 = layout_document_pages(&d_a4, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dla4.pages[0].page_width_wpu, 9921);
        assert_eq!(dla4.pages[0].page_height_wpu, 14031);
    }

    #[test]
    fn multipage_ps_and_pdf_export_valid_and_deterministic() {
        let mut doc = Document::new();
        let hdr: Vec<Token> = "RunHdr".chars().map(Token::Char).collect();
        doc.insert_header_footer(
            HeaderFooterKind::HeaderA,
            HeaderFooterOccurrence::Every,
            &hdr,
        );
        doc.insert_page_number_position(PageNumberPosition::BottomRight);
        doc.insert_str("Page one");
        doc.insert_token(Token::HardPage);
        doc.insert_str("Page two");
        doc.insert_token(Token::HardPage);
        doc.insert_str("Page three");

        let dl = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl.page_count(), 3);

        let ps1 = export_postscript_document(&dl);
        let ps2 = export_postscript_document(&dl);
        assert_eq!(ps1, ps2);
        let ps_text = String::from_utf8(ps1).unwrap();
        assert!(ps_text.contains("%%Pages: 3\n"));
        assert!(ps_text.contains("%%Page: 1 1\n"));
        assert!(ps_text.contains("%%Page: 2 2\n"));
        assert!(ps_text.contains("%%Page: 3 3\n"));

        let pdf1 = export_pdf_document(&dl);
        let pdf2 = export_pdf_document(&dl);
        assert_eq!(pdf1, pdf2);
        let pdf_text = String::from_utf8_lossy(&pdf1);
        assert!(pdf_text.contains("/Kids [3 0 R 5 0 R 7 0 R] /Count 3"));

        // Verify every PDF xref offset points directly to "<id> 0 obj\n".
        let sx = pdf1
            .windows(b"startxref\n".len())
            .rposition(|w| w == b"startxref\n")
            .unwrap();
        let xref_off: usize = std::str::from_utf8(&pdf1[sx + 10..])
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let xref_lines: Vec<&str> = std::str::from_utf8(&pdf1[xref_off..sx])
            .unwrap()
            .lines()
            .collect();
        let count: usize = xref_lines[1].split_whitespace().nth(1).unwrap().parse().unwrap();
        for obj_id in 1..count {
            let off: usize = xref_lines[2 + obj_id][..10].parse().unwrap();
            let prefix = format!("{obj_id} 0 obj\n");
            assert!(pdf1[off..].starts_with(prefix.as_bytes()));
        }

        // Single-page export_pdf/export_postscript match *_document for 1-page docs without chrome.
        let mut d1 = Document::new();
        d1.insert_str("Hello single page");
        let dl1 = layout_document_pages(&d1, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(export_postscript(&dl1.pages[0]), export_postscript_document(&dl1));
        assert_eq!(export_pdf(&dl1.pages[0]), export_pdf_document(&dl1));
    }

    #[test]
    fn phase5_m2_table_layout_spans_split_and_vector_export() {
        let mut doc = Document::new();
        let cells = vec![
            "A1".chars().map(Token::Char).collect::<Vec<_>>(),
            "B1".chars().map(Token::Char).collect::<Vec<_>>(),
            "C1".chars().map(Token::Char).collect::<Vec<_>>(),
            "Long wrapped cell text in row two column one to test cell word wrap"
                .chars()
                .map(Token::Char)
                .collect::<Vec<_>>(),
            vec![Token::AttrOn(Attribute::Bold), Token::Char('B'), Token::Char('2'), Token::AttrOff(Attribute::Bold)],
            Vec::new(),
            "A3".chars().map(Token::Char).collect::<Vec<_>>(),
            "B3".chars().map(Token::Char).collect::<Vec<_>>(),
            "C3".chars().map(Token::Char).collect::<Vec<_>>(),
        ];
        doc.insert_table(3, 3, None, &cells, None);
        let bytes = doc.to_wpd_bytes();
        let parsed = Document::from_wpd_bytes(&bytes).expect("round-trip table .wpd");
        assert_eq!(parsed.to_wpd_bytes(), bytes);

        let dl = layout_document_pages(&parsed, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl.page_count(), 1);
        let p = &dl.pages[0];
        assert!(!p.table_rules.is_empty());
        // Columns meet at 3800 and 6400 WPU; WP draws the outer right line (16 WPU) inside 9000.
        let xs: std::collections::BTreeSet<i32> = p
            .table_rules
            .iter()
            .filter(|r| r.x0_wpu == r.x1_wpu)
            .map(|r| r.x0_wpu)
            .collect();
        assert_eq!(xs.into_iter().collect::<Vec<_>>(), vec![1200, 3800, 6400, 9000 - 16]);
        // Row 1 height = 372 WPU (100 + 224 + 48). Row 2 wraps into 3 lines => 820 WPU (100 + 672 + 48).
        let ys: Vec<i32> = p
            .table_rules
            .iter()
            .filter(|r| r.y0_wpu == r.y1_wpu)
            .map(|r| r.y0_wpu)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        assert!(ys.len() >= 4, "expected 4 horizontal borders, got {ys:?}");
        assert_eq!(ys[1] - ys[0], 372);
        assert_eq!(ys[2] - ys[1], 820);
        // The line below the last row lies inside it as well.
        assert_eq!(ys[3] - ys[2], 372 - 16);

        // Vector PS and PDF exports include filled rects and remain valid.
        let ps = String::from_utf8(export_postscript_document(&dl)).unwrap();
        assert!(ps.starts_with("%!PS-Adobe-3.0\n"));
        assert!(ps.contains(" TF\n"));
        let pdf = export_pdf_document(&dl);
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        assert!(String::from_utf8_lossy(&pdf).contains(" re f\n"));

        // Merged cells: col_span=2 on (0,0) and row_span=2 on (1,0).
        let mut merged = Document::new();
        let spans = vec![
            TableCellSpan { col_span: 2, row_span: 1, covered_from_above: false },
            TableCellSpan::default(),
            TableCellSpan::default(),
            TableCellSpan { col_span: 1, row_span: 2, covered_from_above: false },
            TableCellSpan::default(),
            TableCellSpan::default(),
            TableCellSpan::default(),
            TableCellSpan::default(),
            TableCellSpan::default(),
        ];
        let mcells = vec![vec![Token::Char('H')]; 9];
        merged.insert_table(3, 3, None, &mcells, Some(&spans));
        let m_bytes = merged.to_wpd_bytes();
        let m_parsed = Document::from_wpd_bytes(&m_bytes).expect("round-trip merged table");
        let mdl = layout_document_pages(&m_parsed, &FallbackMetrics, &LayoutOptions::default());
        assert!(mdl.pages[0].table_rules.iter().any(|r| r.y0_wpu == r.y1_wpu && r.x0_wpu == 1200 && r.x1_wpu == 6400 - 16));

        // Multi-page split table: 43 blank lines + 5-row table splits cleanly across 2 pages.
        let mut split = Document::new();
        for i in 0..43 {
            split.insert_str(&format!("Line {}", i + 1));
            split.insert_token(Token::HardReturn);
        }
        let scells: Vec<Vec<Token>> = (0..15).map(|i| format!("C{i}").chars().map(Token::Char).collect()).collect();
        split.insert_table(3, 5, None, &scells, None);
        let sdl = layout_document_pages(&split, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(sdl.page_count(), 2);
        assert!(!sdl.pages[0].table_rules.is_empty());
        assert!(!sdl.pages[1].table_rules.is_empty());
        assert_eq!(sdl.pages[1].table_rules[0].y0_wpu, 1200);
    }

    #[test]
    fn phase5_m2_columns_modes_and_soft_column_space() {
        // Newspaper columns with [HCol] and Columns Off.
        let mut news = Document::new();
        news.insert_columns_define(ColumnType::Newspaper, 2, 600, None, 0x0001_0000);
        news.insert_str("Col one text");
        news.insert_column_break();
        news.insert_str("Col two text");
        news.insert_columns_off();
        news.insert_str("Outro");
        let bytes = news.to_wpd_bytes();
        let parsed = Document::from_wpd_bytes(&bytes).expect("round-trip newspaper cols");
        let dl = layout_document_pages(&parsed, &FallbackMetrics, &LayoutOptions::default());
        let l1 = dl.pages[0].lines.iter().find(|l| l.text() == "Col one text").unwrap();
        let l2 = dl.pages[0].lines.iter().find(|l| l.text() == "Col two text").unwrap();
        assert_eq!(l1.x_start_wpu, 1200);
        assert_eq!(l2.x_start_wpu, 5400); // 1200 + 3600 + 600 gutter

        // Balanced newspaper columns: 4 lines split 2+2, and 0xD0 0x02 keeps a soft space.
        let mut bal = Document::new();
        bal.insert_columns_define(ColumnType::BalancedNewspaper, 2, 600, None, 0x0001_0000);
        bal.insert_str("one\ntwo\nthree\nfour");
        bal.insert_columns_off();
        let bdl = layout_document_pages(&bal, &FallbackMetrics, &LayoutOptions::default());
        let left_cnt = bdl.pages[0].lines.iter().filter(|l| l.x_start_wpu == 1200).count();
        let right_cnt = bdl.pages[0].lines.iter().filter(|l| l.x_start_wpu == 5400).count();
        assert_eq!((left_cnt, right_cnt), (2, 2));

        let mut scol = Document::new();
        scol.insert_columns_define(ColumnType::BalancedNewspaper, 2, 600, None, 0x0001_0000);
        scol.insert_str("twelve");
        scol.insert_token(Token::RawVariable(RawVariableFunction::new(
            0xD0,
            0x02,
            vec![0x00, 0x00, 0x00],
        )));
        scol.insert_str("thirteen");
        scol.insert_columns_off();
        let scdl = layout_document_pages(&scol, &FallbackMetrics, &LayoutOptions::default());
        let joined: String = scdl.pages[0].lines.iter().map(|l| l.text()).collect();
        assert!(joined.contains("twelve thirteen"), "expected space across 0xD0 0x02, got {joined:?}");

        // Parallel columns with 1-line row spacing (0x0001_0000 => 224 WPU gap).
        let mut par = Document::new();
        par.insert_columns_define(ColumnType::Parallel, 2, 600, None, 0x0001_0000);
        par.insert_str("R1C1");
        par.insert_column_break();
        par.insert_str("R1C2");
        par.insert_column_break();
        par.insert_str("R2C1");
        par.insert_column_break();
        par.insert_str("R2C2");
        par.insert_columns_off();
        let pdl = layout_document_pages(&par, &FallbackMetrics, &LayoutOptions::default());
        let r1 = pdl.pages[0].lines.iter().find(|l| l.text() == "R1C1").unwrap();
        let r2 = pdl.pages[0].lines.iter().find(|l| l.text() == "R2C1").unwrap();
        assert_eq!(r2.y_top_wpu - (r1.y_top_wpu + r1.line_height_wpu), 224);
    }

    #[test]
    fn phase5_m2_styles_crud_heading1_center_and_round_trip() {
        let mut doc = Document::new();
        doc.insert_str("Main Heading");
        let h1_end = doc.cursor();
        let h1_start = doc.min_cursor();
        let h1_pid = doc.ensure_builtin_heading_style(1);
        assert!(doc.apply_style_to_range(h1_pid, h1_start, h1_end));
        doc.insert_token(Token::HardReturn);
        doc.insert_str("Emph");
        let emph_end = doc.cursor();
        let emph_start = emph_end - 4;
        let emph_pid = doc.create_style(
            "EmphChar",
            StyleKind::Character,
            &[Token::AttrOn(Attribute::Bold), Token::AttrOn(Attribute::Italic)],
            &[],
        );
        assert!(doc.apply_style_to_range(emph_pid, emph_start, emph_end));
        doc.insert_token(Token::HardReturn);
        doc.insert_str("Callout line");
        let co_end = doc.cursor();
        let co_start = co_end - 12;
        let co_pid = doc.create_style(
            "CalloutPara",
            StyleKind::Paragraph,
            &[Token::RawVariable(RawVariableFunction::justification(2))],
            &[],
        );
        assert!(doc.apply_style_to_range(co_pid, co_start, co_end));

        // Round-trip through .wpd and check decoded style definitions & labels.
        let bytes = doc.to_wpd_bytes();
        let parsed = Document::from_wpd_bytes(&bytes).expect("round-trip styled .wpd");
        assert_eq!(parsed.style_name_by_pid(h1_pid).as_deref(), Some("Heading 1"));
        assert_eq!(parsed.style_name_by_pid(emph_pid).as_deref(), Some("EmphChar"));
        assert_eq!(parsed.style_name_by_pid(co_pid).as_deref(), Some("CalloutPara"));
        let labels: Vec<String> = parsed
            .tokens()
            .iter()
            .filter_map(|t| parsed.reveal_label_for_token(t))
            .filter(|s| !s.is_empty())
            .collect();
        assert!(labels.iter().any(|l| l == "[Para Style: Heading 1]"), "labels={labels:?}");
        assert!(labels.iter().any(|l| l == "[Char Style: EmphChar]"), "labels={labels:?}");
        let char_end = parsed
            .tokens()
            .iter()
            .find_map(|t| match t {
                Token::RawVariable(v) => match v.style_marker() {
                    Some((StyleMarkerKind::CharEndOn, _)) => Some(v),
                    _ => None,
                },
                _ => None,
            })
            .expect("CharEndOn (0xDD 0x02) token present");
        let (nd, _) = char_end
            .non_deletable_and_deletable()
            .expect("CharEndOn non-deletable payload");
        assert_eq!(nd.last().copied(), Some(0xFF));

        let dl = layout_document_pages(&parsed, &FallbackMetrics, &LayoutOptions::default());
        let h1_line = &dl.pages[0].lines[0];
        assert_eq!(h1_line.text(), "Main Heading");
        assert_eq!(h1_line.justification, Justification::Center);
        assert!(h1_line.glyphs[0].style.bold);
        assert_eq!(h1_line.glyphs[0].style.size_50pt, 900); // 150% of 600

        // Updating style updates both the 0x30 packet and inline 0xDD spans.
        let mut edited = parsed.clone();
        assert!(edited.update_style(emph_pid, &[Token::AttrOn(Attribute::Underline)], &[]));
        let edl = layout_document_pages(&edited, &FallbackMetrics, &LayoutOptions::default());
        let emph_line = &edl.pages[0].lines[1];
        assert!(emph_line.glyphs[0].underline);
        assert!(!emph_line.glyphs[0].style.bold);
    }

    #[test]
    fn phase5_m4_document_summary_and_strip_macro_packets() {
        let mut doc = Document::new();
        doc.insert_str("Summary test body");
        let sum = DocumentSummary {
            descriptive_name: "Quarterly Plan".to_string(),
            descriptive_type: "Report".to_string(),
            creation_date: Some(SummaryDate {
                year: 2026,
                month: 12,
                day: 29,
                hour: 14,
                minute: 30,
                second: 5,
            }),
            revision_date: None,
            author: "Jane Doe".to_string(),
            typist: "JD".to_string(),
            subject: "RE: Q4".to_string(),
            account: "ACC-42".to_string(),
            keywords: "rust, wp81".to_string(),
            abstract_text: "Clean-room summary packet test.".to_string(),
        };
        let pid = doc.set_document_summary(&sum);
        assert!(pid >= 1);

        // Verify 0x0011 occupies WP 8.1's fixed 520-byte slot (8B header + 512B UTF-16LE).
        let raw_pkt = doc.wpd_prefix().unwrap().packet_by_id(pid).unwrap();
        assert_eq!(raw_pkt.packet_type, PACKET_EXTENDED_DOC_SUMMARY);
        assert_eq!(u16::from_le_bytes([raw_pkt.data[0], raw_pkt.data[1]]), 520);
        assert_eq!(u16::from_le_bytes([raw_pkt.data[2], raw_pkt.data[3]]), 0x0011);

        let bytes = doc.to_wpd_bytes();
        let reloaded = Document::from_wpd_bytes(&bytes).expect("reload with 0x12");
        assert_eq!(reloaded.document_summary(), Some(sum.clone()));

        // Updating overwrites the same 0x12 PID instead of duplicating.
        let mut updated = sum;
        updated.author = "John Smith".to_string();
        let mut doc2 = reloaded;
        assert_eq!(doc2.set_document_summary(&updated), pid);
        assert_eq!(doc2.document_summary(), Some(updated));

        // strip_compiled_macro_packets clears 0x0A, 0x13, 0x15 while preserving other packets.
        let prefix = doc2.ensure_wpd_prefix_mut();
        let p0a = prefix.append_packet(0x00, 0x0A, 1, vec![0x55, 0x58, 0x01, 0x01]);
        let p13 = prefix.append_packet(0x00, 0x13, 1, vec![b'T', 0, b'S', 0]);
        let p15 = prefix.append_packet(0x00, 0x15, 1, vec![0x01, 0x02]);
        prefix.strip_compiled_macro_packets();
        for id in [p0a, p13, p15] {
            let p = prefix.packet_by_id(id).unwrap();
            assert_eq!(p.packet_type, 0x00);
            assert!(p.data.is_empty());
        }
        assert!(prefix.document_summary().is_some());
    }

    #[test]
    fn phase5_m4_find_replace_case_and_size_ratios() {
        let mut doc = Document::new();
        doc.insert_str("Hello ");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("World");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str(" worldly world");

        // Case-insensitive find crosses paired [Bold On]/[Bold Off] cleanly.
        let opts_ci = FindOptions::default();
        assert_eq!(doc.find_text("hello world", doc.min_cursor(), opts_ci), Some((0, 12)));

        // Whole-word skips "worldly" and finds trailing "world".
        let opts_ww = FindOptions {
            whole_word: true,
            ..FindOptions::default()
        };
        let m1 = doc.find_text("world", doc.min_cursor(), opts_ww).unwrap();
        assert_eq!(doc.plain_text_range(m1.0, m1.1), "World");
        let m2 = doc.find_text("world", m1.1, opts_ww).unwrap();
        assert_eq!(doc.plain_text_range(m2.0, m2.1), "world");
        assert!(m2.0 > m1.1);

        // Backward + wrap search.
        let back = doc
            .find_text(
                "world",
                m2.0,
                FindOptions {
                    backward: true,
                    whole_word: true,
                    ..FindOptions::default()
                },
            )
            .unwrap();
        assert_eq!(back, m1);
        let wrapped = doc
            .find_text(
                "world",
                doc.min_cursor(),
                FindOptions {
                    backward: true,
                    whole_word: true,
                    wrap: true,
                    ..FindOptions::default()
                },
            )
            .unwrap();
        assert_eq!(wrapped, m2);

        // Replace range keeps surrounding Bold attributes balanced.
        doc.replace_range_with_text(m1.0, m1.1, "Earth");
        assert!(doc.reveal_codes_string().contains("[Bold On]Earth[Bold Off]"));
        assert_eq!(
            doc.replace_all(
                "world",
                "globe",
                FindOptions {
                    whole_word: true,
                    ..FindOptions::default()
                },
            ),
            1
        );
        assert_eq!(doc.plain_text(), "Hello Earth worldly globe");

        // Case conversion modes.
        let len = doc.tokens().len();
        assert!(doc.convert_case_range(0, len, CaseMode::Upper));
        assert_eq!(doc.plain_text(), "HELLO EARTH WORLDLY GLOBE");
        assert!(doc.convert_case_range(0, len, CaseMode::Lower));
        assert_eq!(doc.plain_text(), "hello earth worldly globe");
        assert!(doc.convert_case_range(0, len, CaseMode::InitialCap));
        assert_eq!(doc.plain_text(), "Hello Earth Worldly Globe");

        // Configurable SizeAttributeRatios scale glyph size & line height.
        let mut sdoc = Document::new();
        sdoc.toggle_attribute(Attribute::Large);
        sdoc.insert_str("Scaled");
        sdoc.toggle_attribute(Attribute::Large);
        let def_layout = layout_document(&sdoc, &FallbackMetrics, &LayoutOptions::default());
        let mut custom_opts = LayoutOptions::default();
        custom_opts.size_ratios.large_pct = 150;
        let big_layout = layout_document(&sdoc, &FallbackMetrics, &custom_opts);
        assert_eq!(def_layout.lines[0].glyphs[0].style.size_50pt, 720);
        assert_eq!(big_layout.lines[0].glyphs[0].style.size_50pt, 900);
        assert!(big_layout.lines[0].line_height_wpu > def_layout.lines[0].line_height_wpu);
    }

    #[test]
    fn afm_header_parser_matches_full_parse_and_validates() {
        let sample = "\
StartFontMetrics 4.1
Comment synthetic test font
FontName TestFont-BoldItalic
FullName Test Font Bold Italic
FamilyName Test Font
Weight Normal
ItalicAngle 0
Ascender 710
Descender -210
CapHeight 690
XHeight 460
UnderlinePosition -120
UnderlineThickness 48
StartCharMetrics 2
C 65 ; WX 650 ; N A ;
C 66 ; WX 600 ; N B ;
EndCharMetrics
EndFontMetrics
";
        let full = AfmMetrics::parse(sample).expect("full AFM parse");
        let header =
            AfmMetrics::parse_header_from_reader(std::io::Cursor::new(sample.as_bytes()))
                .expect("header parse");
        assert_eq!(header.font_name, full.font_name);
        assert_eq!(header.full_name, full.full_name);
        assert_eq!(header.family_name, full.family_name);
        assert_eq!(header.weight, full.weight);
        assert_eq!(header.italic_angle, full.italic_angle);
        assert_eq!(header.is_bold(), full.is_bold());
        assert_eq!(header.is_italic(), full.is_italic());
        assert!(header.is_bold());
        assert!(header.is_italic());
        assert_eq!(full.char_width_em('A'), 650);
        assert_eq!(full.char_width_em('B'), 600);
        assert_eq!(full.kern_em('A', 'B'), 0);

        // Must stop before StartCharMetrics (corrupt tail after it is ignored).
        let corrupt_tail = "\
StartFontMetrics 2.0
FontName EarlyStop
StartCharMetrics 999
NOT VALID AT ALL \x7f\x7f
";
        let early = AfmMetrics::parse_header_from_reader(std::io::Cursor::new(corrupt_tail))
            .expect("stops before StartCharMetrics");
        assert_eq!(early.font_name, "EarlyStop");
        assert_eq!(early.full_name, "EarlyStop");
        assert_eq!(early.family_name, "EarlyStop");

        // Error validation cases.
        assert_eq!(
            AfmMetrics::parse_header_from_reader(std::io::Cursor::new("FontName NoHeader\n")),
            Err(AfmError::MissingHeader)
        );
        assert_eq!(
            AfmMetrics::parse_header_from_reader(std::io::Cursor::new(
                "StartFontMetrics 2.0\nEndFontMetrics\n"
            )),
            Err(AfmError::MissingFontName)
        );
        assert!(matches!(
            AfmMetrics::parse_header_from_reader(std::io::Cursor::new(
                "StartFontMetrics 2.0\nFontName BadAsc\nAscender nope\n"
            )),
            Err(AfmError::InvalidNumber { field: "Ascender", .. })
        ));
    }

    #[test]
    fn paged_layout_matches_cold_layout_and_rebuilds_locally() {
        let metrics = FallbackMetrics;
        let opts = LayoutOptions::default();
        let mut cache = PagedLayout::new();
        let mut doc = Document::new();
        let mut undo = UndoLog::default();
        let mut sel: Option<usize> = None;

        // Build a 10-page document using HardPage breaks.
        for p in 0..10 {
            doc.insert_str(&format!("Page {p} line one.\nPage {p} line two.\n"));
            if p < 9 {
                doc.insert_token(Token::HardPage);
            }
        }

        // The window's pages, then everything. Returns the pages laid out for the window.
        let assert_exact = |doc: &Document, cache: &mut PagedLayout, step: &str| {
            let cold = layout_document_pages(doc, &metrics, &opts);
            let at = cold.cursor.as_ref().unwrap().page_index;
            let before = cache.laid_out();
            let shown = cache.view(doc, &metrics, &opts, at..at + 1);
            let laid_out = cache.laid_out() - before;
            assert_eq!(shown.cursor, cold.cursor, "caret at step: {step}");
            assert_eq!(shown.pages[at], cold.pages[at], "window at step: {step}");
            assert_eq!(
                cache.clone().full(doc, &metrics, &opts),
                cold,
                "mismatch at step: {step}"
            );
            laid_out
        };
        let cached = |doc: &Document, cache: &PagedLayout| cache.clone().full(doc, &metrics, &opts);

        assert_exact(&doc, &mut cache, "initial 10-page doc");
        assert_eq!(cached(&doc, &cache).page_count(), 10);

        // Helper performing an edit wrapped in delta undo capture.
        let do_edit = |doc: &mut Document,
                       undo: &mut UndoLog,
                       sel: &mut Option<usize>,
                       f: &dyn Fn(&mut Document)| {
            let s0 = *sel;
            doc.begin_undo_capture();
            f(doc);
            if let Some(e) = doc.finish_undo_capture(s0, *sel) {
                undo.push(e);
            }
        };

        // 1. Local typing on Page 0 (20 edits): the page and its neighbour, not the document.
        let p0_pos = doc.min_cursor() + 6;
        doc.set_cursor(p0_pos);
        assert_exact(&doc, &mut cache, "cursor to page 0");
        for i in 0..20 {
            let ch = (b'a' + (i % 26) as u8) as char;
            do_edit(&mut doc, &mut undo, &mut sel, &|d| d.insert_char(ch));
            let laid_out = assert_exact(&doc, &mut cache, &format!("page0 type {i}"));
            assert!(laid_out <= 3, "page 0 edit {i}: {laid_out} pages laid out");
        }

        // 2. Local typing on Page 5 (25 edits): the page and one to either side.
        let p5_start = cached(&doc, &cache).pages[5].lines[0].start_token + 4;
        doc.set_cursor(p5_start);
        assert_exact(&doc, &mut cache, "cursor to page 5");
        for i in 0..25 {
            let ch = (b'A' + (i % 26) as u8) as char;
            do_edit(&mut doc, &mut undo, &mut sel, &|d| d.insert_char(ch));
            let laid_out = assert_exact(&doc, &mut cache, &format!("page5 type {i}"));
            assert!(laid_out <= 3, "page 5 edit {i}: {laid_out} pages laid out");
        }

        // 3. Local typing on Page 9 (15 edits).
        let p9_end = doc.tokens().len();
        doc.set_cursor(p9_end);
        assert_exact(&doc, &mut cache, "cursor to EOF page 9");
        for i in 0..15 {
            let ch = (b'0' + (i % 10) as u8) as char;
            do_edit(&mut doc, &mut undo, &mut sel, &|d| d.insert_char(ch));
            assert_exact(&doc, &mut cache, &format!("page9 type {i}"));
        }

        // 4. Cursor sweeps across every page boundary (exact page_start_tok and neighbors).
        let boundary_toks: Vec<usize> = cached(&doc, &cache)
            .pages
            .iter()
            .flat_map(|p| {
                let s = p.lines.first().map_or(0, |l| l.start_token);
                let e = p.lines.last().map_or(s, |l| l.end_token);
                [s.saturating_sub(1), s, s + 1, e.saturating_sub(1), e]
            })
            .collect();
        for (i, tok) in boundary_toks.into_iter().enumerate() {
            doc.set_cursor(tok);
            assert_exact(&doc, &mut cache, &format!("boundary cursor {i} -> {tok}"));
        }

        // 5. Deletes on Page 5 and deleting a HardPage break (merges pages).
        let p5_mid = cached(&doc, &cache).pages[5].lines[0].start_token + 6;
        doc.set_cursor(p5_mid);
        for i in 0..10 {
            do_edit(&mut doc, &mut undo, &mut sel, &|d| {
                let _ = d.delete_backward();
            });
            assert_exact(&doc, &mut cache, &format!("page5 backspace {i}"));
        }
        let hpg_pos = doc
            .tokens()
            .iter()
            .position(|t| matches!(t, Token::HardPage))
            .expect("has HardPage");
        doc.set_cursor(hpg_pos + 1);
        do_edit(&mut doc, &mut undo, &mut sel, &|d| {
            let _ = d.delete_backward();
        });
        assert_exact(&doc, &mut cache, "delete HardPage");

        // 6. Insert HardPage, MarginTop, [Total Pgs] header, table, and columns.
        doc.set_cursor(doc.min_cursor());
        do_edit(&mut doc, &mut undo, &mut sel, &|d| {
            let hdr = vec![
                Token::Char('P'),
                Token::RawVariable(RawVariableFunction::inline_number_on_code(
                    InlineNumberKind::PageNumber,
                )),
                Token::RawVariable(RawVariableFunction::inline_number_off_code(
                    InlineNumberKind::PageNumber,
                )),
                Token::Char('/'),
                Token::RawVariable(RawVariableFunction::inline_number_on_code(
                    InlineNumberKind::TotalPages,
                )),
                Token::RawVariable(RawVariableFunction::inline_number_off_code(
                    InlineNumberKind::TotalPages,
                )),
            ];
            let _ = d.insert_header_footer(
                HeaderFooterKind::HeaderA,
                HeaderFooterOccurrence::Every,
                &hdr,
            );
        });
        assert_exact(&doc, &mut cache, "insert [Total Pgs] header");

        let p3_start = cached(&doc, &cache).pages[3].lines[0].start_token;
        doc.set_cursor(p3_start);
        do_edit(&mut doc, &mut undo, &mut sel, &|d| {
            d.insert_token(Token::HardPage);
        });
        assert_exact(&doc, &mut cache, "insert HardPage (changes Total Pgs)");

        do_edit(&mut doc, &mut undo, &mut sel, &|d| {
            d.insert_token(Token::MarginTop(Wpu(2400)));
        });
        assert_exact(&doc, &mut cache, "insert MarginTop");

        do_edit(&mut doc, &mut undo, &mut sel, &|d| {
            d.insert_table(
                2,
                2,
                None,
                &[
                    vec![Token::Char('A')],
                    vec![Token::Char('B')],
                    vec![Token::Char('C')],
                    vec![Token::Char('D')],
                ],
                None,
            );
        });
        assert_exact(&doc, &mut cache, "insert table");

        do_edit(&mut doc, &mut undo, &mut sel, &|d| {
            d.insert_columns_define(ColumnType::Newspaper, 2, 600, None, 65_536);
            d.insert_str("Col1");
            d.insert_column_break();
            d.insert_str("Col2");
            d.insert_columns_off();
        });
        assert_exact(&doc, &mut cache, "insert columns");

        // 7. Undo everything and redo 15 steps, verifying exact parity after every step.
        let mut step = 0usize;
        while undo.undo(&mut doc, &mut sel) {
            assert_exact(&doc, &mut cache, &format!("undo {step}"));
            step += 1;
        }
        assert!(step >= 50, "expected >= 50 undo steps, got {step}");
        for r in 0..15 {
            assert!(undo.redo(&mut doc, &mut sel));
            assert_exact(&doc, &mut cache, &format!("redo {r}"));
        }

        // 8. Nothing is laid out again when nothing has changed.
        assert_eq!(assert_exact(&doc, &mut cache, "unchanged"), 0);
    }

    #[test]
    fn phase8_32bit_overflow_guards_reject_malformed_wpd_and_extreme_wpu() {
        // 1. Craft a minimal .wpd with doc_area_ptr = u32::MAX.
        let base_doc = Document::new();
        let mut bytes = base_doc.to_wpd_bytes();
        bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Document::from_wpd_bytes(&bytes).is_err());

        // 2. Craft a packet entry with data_offset = u32::MAX - 2 and data_size = 16.
        let mut pkt_bytes = base_doc.to_wpd_bytes();
        let idx_start = u16::from_le_bytes([pkt_bytes[14], pkt_bytes[15]]) as usize;
        let slot1 = idx_start + 14;
        pkt_bytes[slot1 + 6..slot1 + 10].copy_from_slice(&16u32.to_le_bytes());
        pkt_bytes[slot1 + 10..slot1 + 14].copy_from_slice(&(u32::MAX - 2).to_le_bytes());
        assert!(Document::from_wpd_bytes(&pkt_bytes).is_err());

        // 3. Craft a 0x08 Subdocument packet with inner_off = u32::MAX - 1, inner_len = 8.
        let mut sub_data = vec![0u8; 16];
        sub_data[0..2].copy_from_slice(&1u16.to_le_bytes());
        sub_data[2..6].copy_from_slice(&(u32::MAX - 1).to_le_bytes());
        sub_data[6..10].copy_from_slice(&8u32.to_le_bytes());
        let sub_pkt = PrefixPacket {
            id: 99,
            flags: 0x08,
            packet_type: PACKET_SUBDOCUMENT,
            use_count: 1,
            hidden_count: 0,
            data: sub_data,
        };
        assert!(sub_pkt.subdocument_stream_bytes().is_none());

        // 4. Extreme Wpu::to_pixels values clamp cleanly instead of wrapping.
        assert_eq!(Wpu(i32::MAX).to_pixels(12000), i32::MAX);
        assert_eq!(Wpu(i32::MIN).to_pixels(12000), i32::MIN);
        assert_eq!(Wpu(1200).to_pixels(100), 100);
        assert_eq!(Wpu(-1200).to_pixels(100), -100);
    }

    #[test]
    fn phase9_m1_m2_midline_just_and_m3_fixed_pitch_leading() {
        // M2: mid-line justification change on a non-empty line forces an implicit break
        // so the subsequent [HRt] produces a blank line (matching live WP 8.1 m2b vs m2c).
        let mut mid = Document::new();
        mid.insert_justification(Justification::Center);
        mid.insert_str("Centered");
        mid.insert_justification(Justification::Left);
        mid.insert_token(Token::HardReturn);
        mid.insert_str("After");
        let mid_lay = layout_document_pages(&mid, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(mid_lay.pages[0].lines.len(), 3);
        assert_eq!(mid_lay.pages[0].lines[0].text(), "Centered");
        assert_eq!(mid_lay.pages[0].lines[0].justification, Justification::Center);
        assert_eq!(mid_lay.pages[0].lines[1].text(), "");
        assert_eq!(mid_lay.pages[0].lines[2].text(), "After");
        assert_eq!(mid_lay.pages[0].lines[2].justification, Justification::Left);

        // Changing justification after [HRt] (empty current line) does NOT insert a blank line.
        let mut after_hrt = Document::new();
        after_hrt.insert_justification(Justification::Center);
        after_hrt.insert_str("Centered");
        after_hrt.insert_token(Token::HardReturn);
        after_hrt.insert_justification(Justification::Left);
        after_hrt.insert_str("After");
        let a_lay = layout_document_pages(&after_hrt, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(a_lay.pages[0].lines.len(), 2);
        assert_eq!(a_lay.pages[0].lines[0].text(), "Centered");
        assert_eq!(a_lay.pages[0].lines[1].text(), "After");

        // M3: fixed-pitch fonts use 0 WPU auto leading and truncating size_50pt / 3;
        // proportional fonts add 24 WPU to the same truncated third (live WP 8.1: 190 at 10 pt).
        let mut fixed_doc = Document::new();
        fixed_doc.insert_font_face("Courier-WP", Some(500)); // 10pt
        let f10 = layout_document_pages(&fixed_doc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(f10.pages[0].lines[0].line_height_wpu, 166);
        let mut fixed12 = Document::new();
        fixed12.insert_font_face("Courier-WP", Some(600)); // 12pt
        let f12 = layout_document_pages(&fixed12, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(f12.pages[0].lines[0].line_height_wpu, 200);
        let mut prop10 = Document::new();
        prop10.insert_font_face("Roman-WP", Some(500)); // 10pt
        let p10 = layout_document_pages(&prop10, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(p10.pages[0].lines[0].line_height_wpu, 190);
        let mut prop12 = Document::new();
        prop12.insert_font_face("Roman-WP", Some(600)); // 12pt
        let prop12 = layout_document_pages(&prop12, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(prop12.pages[0].lines[0].line_height_wpu, 224);
    }

    #[test]
    fn phase9_m1_charsets_tabs_indents_hyph_keep_adv_delay() {
        // 1. All 15 WP character sets (0..=14) with Set 4 round-trip priority.
        assert_eq!(WP_CHARSET_COUNT, 15);
        assert_eq!(wp_charset_info(0).unwrap().name, "ASCII");
        assert_eq!(wp_charset_info(3).unwrap().name, "Box Drawing");
        assert_eq!(wp_charset_info(14).unwrap().name, "Arabic Script");
        assert!(wp_charset_info(15).is_none());
        assert_eq!(unicode_to_wp_extended_char('•'), Some((4, 0)));
        assert_eq!(unicode_to_wp_extended_char('€'), Some((4, 72)));
        assert_eq!(wp_extended_char_to_unicode(3, 8), Some('─'));
        assert_eq!(wp_extended_char_to_unicode(3, 10), Some('┌'));
        assert_eq!(wp_extended_char_to_unicode(8, 33), Some('π'));
        assert_eq!(wp_extended_char_to_unicode(8, 50), Some('Ω'));
        assert_eq!(wp_extended_char_to_unicode(6, 18), Some('∑'));
        assert_eq!(wp_extended_char_to_unicode(6, 19), Some('∞'));
        assert_eq!(wp_extended_char_to_unicode(7, 6), Some('∑'));
        assert!(!wp_charset_entries(10).is_empty());

        // 2. Tab Set (0xD3 0x04) binary round-trip + custom Center/Right/Decimal tabs + dot leader.
        let mut tdoc = Document::new();
        let ts = TabSetDef {
            relative: true,
            origin_wpu: 0,
            stops: vec![
                TabStop { pos_wpu: 1200, align: TabAlign::Left, dot_leader: false },
                TabStop { pos_wpu: 3300, align: TabAlign::Center, dot_leader: false },
                TabStop { pos_wpu: 5700, align: TabAlign::Right, dot_leader: true },
                TabStop { pos_wpu: 7500, align: TabAlign::Decimal, dot_leader: true },
            ],
        };
        tdoc.insert_tab_set(&ts);
        tdoc.insert_str("Total");
        tdoc.insert_tab_action(TabAction::LeftTab { dot_leader: false });
        tdoc.insert_str("Beta");
        tdoc.insert_tab_action(TabAction::CenterTab { dot_leader: false });
        tdoc.insert_str("Sum");
        tdoc.insert_tab_action(TabAction::RightTab { dot_leader: true });
        tdoc.insert_str("Due");
        tdoc.insert_tab_action(TabAction::DecimalTab { dot_leader: true });
        tdoc.insert_str("1234.50");
        let mut rt = Document::from_wpd_bytes(&tdoc.to_wpd_bytes()).expect("tab wpd roundtrip");
        rt.set_cursor(rt.tokens().len());
        assert_eq!(rt.active_tab_set_at_cursor().stops.len(), 4);
        let tlay = layout_document_pages(&rt, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(tlay.pages[0].lines.len(), 1, "multi-tab Decimal row stays on one line");
        assert!(tlay.pages[0].lines[0].text().contains('.'), "dot leader glyphs emitted");

        // Same-line CenterOnMargins + FlushRight stays on 1 line; standalone CenterOnMargins reports Center.
        let mut mdoc = Document::new();
        mdoc.insert_tab_action(TabAction::CenterOnMargins { dot_leader: false });
        mdoc.insert_str("Title");
        mdoc.insert_tab_action(TabAction::FlushRight { dot_leader: false });
        mdoc.insert_str("Rev 1.0");
        mdoc.insert_token(Token::HardReturn);
        mdoc.insert_tab_action(TabAction::CenterOnMargins { dot_leader: false });
        mdoc.insert_str("Only Centered");
        let mlay = layout_document_pages(&mdoc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(mlay.pages[0].lines.len(), 2);
        assert!(mlay.pages[0].lines[0].text().contains("Title"));
        assert!(mlay.pages[0].lines[0].text().contains("Rev 1.0"));
        assert_eq!(mlay.pages[0].lines[1].justification, Justification::Center);
        let l1_first_x = mlay.pages[0].lines[1].glyphs.first().unwrap().x_wpu;
        let l1_last_x = mlay.pages[0].lines[1].glyphs.last().map(|g| g.x_wpu + g.advance_wpu).unwrap();
        let center_wpu = (l1_first_x + l1_last_x) / 2;
        assert!((center_wpu - 5100).abs() < 120, "standalone CenterOnMargins centered without double-shift ({center_wpu})");

        // Verify Flush Right is live-verified 0xE0 0x80 (not 0x50 Center Tab).
        let fr = RawVariableFunction::flush_right();
        assert_eq!((fr.group, fr.subgroup), (0xE0, 0x80));
        assert!(fr.is_flush_right());
        let ct = RawVariableFunction::tab_action_code(TabAction::CenterTab { dot_leader: false });
        assert_eq!((ct.group, ct.subgroup), (0xE0, 0x50));
        assert!(!ct.is_flush_right());

        // 3. Hanging indent & DoubleIndent line-1 right margin.
        let mut hdoc = Document::new();
        hdoc.insert_hanging_indent();
        hdoc.insert_str("Hanging paragraph text repeated enough times to wrap across the right margin cleanly onto a second line.");
        let hlay = layout_document_pages(&hdoc, &FallbackMetrics, &LayoutOptions::default());
        assert!(hlay.pages[0].lines.len() >= 2);
        assert_eq!(hlay.pages[0].lines[0].margin_left_wpu, 1200);
        assert!(hlay.pages[0].lines[1].margin_left_wpu > 1200);

        let mut dind = Document::new();
        dind.insert_tab_action(TabAction::DoubleIndent);
        dind.insert_str("Double-indented block quoted symmetrically from both the left and right page margins.");
        let dind_lay = layout_document_pages(&dind, &FallbackMetrics, &LayoutOptions::default());
        assert!(dind_lay.pages[0].lines[0].margin_right_wpu > 1200, "DoubleIndent indents line 1 right margin");

        // 4. Advance (all 6 modes) round-trip and move cursor Y / X.
        let mut adoc = Document::new();
        for (kind, amt) in [
            (AdvanceKind::Left, 120),
            (AdvanceKind::Right, 240),
            (AdvanceKind::FromLeftEdge, 2400),
            (AdvanceKind::Up, 60),
            (AdvanceKind::Down, 300),
            (AdvanceKind::FromTopEdge, 3600),
        ] {
            adoc.insert_advance(kind, amt);
        }
        adoc.insert_str("At3in");
        let a_rt = Document::from_wpd_bytes(&adoc.to_wpd_bytes()).expect("adv wpd roundtrip");
        let alay = layout_document_pages(&a_rt, &FallbackMetrics, &LayoutOptions::default());
        let ln = alay.pages[0].lines.iter().find(|l| l.text() == "At3in").unwrap();
        assert_eq!(ln.y_top_wpu, 3600);

        // 5. Center Current Page centers page 1 only (page 2 remains at top margin).
        let mut cdoc = Document::new();
        cdoc.insert_center_page(CenterPageMode::CurrentOn);
        cdoc.insert_str("Centered Page");
        cdoc.insert_token(Token::HardPage);
        cdoc.insert_str("Top of Page 2");
        let clay = layout_document_pages(&cdoc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(clay.pages.len(), 2);
        assert!(clay.pages[0].ended_by_hard_page);
        assert!(clay.pages[0].lines[0].y_top_wpu > 4000);
        assert_eq!(clay.pages[1].lines[0].y_top_wpu, 1200);

        // 6. Delay Codes (0xD1 0x15 + 0x08 subdoc) fires after countdown pages.
        let mut ddoc = Document::new();
        ddoc.insert_delay_codes(1, &[Token::MarginLeft(Wpu(2400))]);
        ddoc.insert_str("P1");
        ddoc.insert_token(Token::HardPage);
        ddoc.insert_str("P2");
        let d_rt = Document::from_wpd_bytes(&ddoc.to_wpd_bytes()).expect("delay wpd roundtrip");
        let dlay = layout_document_pages(&d_rt, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dlay.pages[0].margin_left_wpu, 1200);
        assert_eq!(dlay.pages[1].margin_left_wpu, 2400);

        // 7. Auto H-Zone hyphenation splits a long overflowing word with '-'.
        let mut hyp = Document::new();
        hyp.insert_token(Token::MarginLeft(Wpu(1200)));
        hyp.insert_token(Token::MarginRight(Wpu(7200))); // narrow 1.5" column
        hyp.insert_hyphenation(true);
        hyp.insert_hzone(10, 4);
        hyp.insert_str("AAAA internationalization");
        let hyplay = layout_document_pages(&hyp, &FallbackMetrics, &LayoutOptions::default());
        assert!(
            hyplay.pages[0].lines[0].text().ends_with('-'),
            "expected hyphenated break, got {:?}",
            hyplay.pages[0].lines.iter().map(|l| l.text()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn phase9_m2_longdoc_legal_academic_suite() {
        // 1. Footnotes (options, restart each page, numbering method, overflow) & Endnotes + Endnote Placement
        let mut fdoc = Document::new();
        fdoc.set_footnote_options(FootnoteOptions {
            restart_each_page: true,
            separator_width_wpu: 2400,
            space_between_notes_wpu: 120,
            ..FootnoteOptions::default()
        });
        fdoc.set_note_method(NoteKind::Footnote, PageNumberMethod::LowerRoman);
        fdoc.insert_str("Body1");
        fdoc.insert_footnote(&[Token::Char('F'), Token::Char('N'), Token::Char('1')]);
        fdoc.insert_endnote(&[Token::Char('E'), Token::Char('N'), Token::Char('1')]);
        fdoc.insert_token(Token::HardPage);
        fdoc.insert_str("Body2");
        fdoc.insert_footnote(&[Token::Char('F'), Token::Char('N'), Token::Char('2')]);
        fdoc.insert_endnote(&[Token::Char('E'), Token::Char('N'), Token::Char('2')]);
        fdoc.insert_token(Token::HardReturn);
        fdoc.insert_endnote_placement(false);
        fdoc.insert_token(Token::HardReturn);
        fdoc.insert_str("AfterPlacement");
        fdoc.insert_endnote(&[Token::Char('T'), Token::Char('r'), Token::Char('a'), Token::Char('i'), Token::Char('l')]);

        let f_rt = Document::from_wpd_bytes(&fdoc.to_wpd_bytes()).expect("ftn roundtrip");
        let flay = layout_document_pages(&f_rt, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(flay.pages.len(), 2);
        assert_eq!(flay.pages[0].footnote_rules.len(), 1);
        assert_eq!(flay.pages[1].footnote_rules.len(), 1);
        let p0_fn: String = flay.pages[0].footnote_lines.iter().map(|l| l.text()).collect();
        let p1_fn: String = flay.pages[1].footnote_lines.iter().map(|l| l.text()).collect();
        assert!(p0_fn.contains("i") && p0_fn.contains("FN1"), "got {p0_fn:?}");
        assert!(p1_fn.contains("i") && p1_fn.contains("FN2"), "got {p1_fn:?}");
        let all_en: String = flay.pages.iter().flat_map(|p| p.endnote_lines.iter()).map(|l| l.text()).collect();
        assert!(all_en.contains("EN1") && all_en.contains("EN2") && all_en.contains("Trail"), "got {all_en:?}");

        // Endnote-only trailing continuation page must not emit a blank body line.
        let mut tdoc = Document::new();
        tdoc.insert_token(Token::MarginTop(Wpu(1200)));
        tdoc.insert_token(Token::MarginBottom(Wpu(1200)));
        for i in 0..40 {
            tdoc.insert_str(&format!("Line {i}\n"));
        }
        for i in 0..35 {
            tdoc.insert_endnote(&[Token::Char('E'), Token::Char((b'0' + (i % 10)) as char)]);
        }
        let tlay = layout_document_pages(&tdoc, &FallbackMetrics, &LayoutOptions::default());
        assert!(tlay.pages.len() >= 2, "expected trailing endnote spill");
        let last_p = tlay.pages.last().unwrap();
        assert!(
            last_p.lines.is_empty(),
            "trailing endnote page should have no blank body line: pages={} last_lines={:?} last_en={}",
            tlay.pages.len(),
            last_p.lines.iter().map(|l| l.text()).collect::<Vec<_>>(),
            last_p.endnote_lines.len()
        );
        assert!(!last_p.endnote_lines.is_empty());

        // 2. Watermarks A/B (centered underlay, 25% default shading, suppression)
        let mut wdoc = Document::new();
        wdoc.insert_watermark(
            WatermarkKind::WatermarkA,
            HeaderFooterOccurrence::Every,
            &[Token::Char('D'), Token::Char('R'), Token::Char('A'), Token::Char('F'), Token::Char('T')],
            Some(25),
        );
        wdoc.insert_str("P1");
        wdoc.insert_token(Token::HardPage);
        wdoc.insert_token(Token::RawVariable(RawVariableFunction::suppress(SUPPRESS_WATERMARK_A)));
        wdoc.insert_str("P2");
        let w_rt = Document::from_wpd_bytes(&wdoc.to_wpd_bytes()).expect("wmk roundtrip");
        let wlay = layout_document_pages(&w_rt, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(wlay.pages[0].watermark_lines.len(), 1);
        assert_eq!(wlay.pages[0].watermark_lines[0].glyphs[0].color_rgb, [191, 191, 191]);
        assert!(wlay.pages[1].watermark_lines.is_empty(), "suppressed watermark A on page 2");

        // 3. Comments (0xD4 0x1D -> 0x1B -> 0x08), edit, convert to text
        let mut cdoc = Document::new();
        cdoc.insert_str("Lead ");
        let c_pid = cdoc.insert_comment(&[Token::Char('N'), Token::Char('o'), Token::Char('t'), Token::Char('e')]);
        cdoc.insert_str("End");
        assert_eq!(cdoc.comment_text(c_pid).as_deref(), Some("Note"));
        assert!(cdoc.edit_comment(c_pid, &[Token::Char('E'), Token::Char('d'), Token::Char('i'), Token::Char('t')]));
        let c_rt = Document::from_wpd_bytes(&cdoc.to_wpd_bytes()).expect("comment roundtrip");
        let clay = layout_document_pages(&c_rt, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(clay.pages[0].comments.len(), 1);
        assert_eq!(clay.pages[0].comments[0].preview, "Edit");
        let mut c_conv = c_rt.clone();
        let c_idx = c_conv.comments()[0].0;
        assert!(c_conv.convert_comment_to_text(c_idx));
        assert!(c_conv.comments().is_empty());
        assert!(c_conv.plain_text().contains("Edit"));

        // 4. Bookmarks, Selected Bookmark & QuickMark
        let mut bdoc = Document::new();
        bdoc.insert_str("Alpha Beta Gamma");
        let min = bdoc.min_cursor();
        bdoc.set_cursor(min);
        bdoc.insert_bookmark("pt_mark");
        let s_start = bdoc.cursor();
        bdoc.insert_selected_bookmark("sel_mark", s_start, s_start + 5);
        bdoc.set_cursor(bdoc.tokens().len());
        bdoc.set_quickmark();
        let b_rt = Document::from_wpd_bytes(&bdoc.to_wpd_bytes()).expect("bmk roundtrip");
        assert!(b_rt.find_bookmark("pt_mark").is_some());
        assert!(b_rt.find_bookmark("sel_mark").is_some());
        assert!(b_rt.find_quickmark().is_some());
        let blay = layout_document_pages(&b_rt, &FallbackMetrics, &LayoutOptions::default());
        assert!(blay.pages[0].bookmark_targets.contains_key("pt_mark"));
        assert!(blay.pages[0].bookmark_targets.contains_key("sel_mark"));

        // 5. Hyperlinks (external & internal, wrapped across lines -> per-line boxes)
        let mut hdoc = Document::new();
        hdoc.insert_token(Token::MarginLeft(Wpu(1200)));
        hdoc.insert_token(Token::MarginRight(Wpu(7200)));
        hdoc.insert_hyperlink(
            &HyperlinkDef {
                target: "https://example.org".to_string(),
                bookmark: String::new(),
            },
            "VeryLongClickableHyperlinkLabel TextHere",
        );
        let h_rt = Document::from_wpd_bytes(&hdoc.to_wpd_bytes()).expect("hl roundtrip");
        let hlay = layout_document_pages(&h_rt, &FallbackMetrics, &LayoutOptions::default());
        assert!(hlay.pages[0].hyperlinks.len() >= 1);
        assert!(hlay.pages[0].hyperlinks.iter().all(|h| h.target == "https://example.org"));

        // 6. Outlines, promote/demote, Bullets & multi-level Counters
        let mut odoc = Document::new();
        odoc.insert_outline_define(OutlinePreset::Legal, None);
        odoc.insert_outline_item(1, false, "1.");
        odoc.insert_str("Top\n");
        odoc.insert_outline_item(1, false, "2.");
        assert!(odoc.demote_outline_at_cursor());
        odoc.insert_str("Sub");
        assert!(odoc.promote_outline_at_cursor());
        odoc.insert_str("\n");
        odoc.insert_bullet_item(1);
        odoc.insert_str("Bul\n");
        odoc.define_counter(&CounterPacketDef {
            name: "Fig".to_string(),
            levels: 2,
            methods: [PageNumberMethod::Arabic; 5],
            initial_values: [1, 1, 1, 1, 1],
        });
        odoc.insert_counter_op("Fig", 1, CounterAction::IncreaseAndDisplay);
        odoc.insert_str(".");
        odoc.insert_counter_op("Fig", 2, CounterAction::Display);
        let o_rt = Document::from_wpd_bytes(&odoc.to_wpd_bytes()).expect("outline roundtrip");
        let olay = layout_document_pages(&o_rt, &FallbackMetrics, &LayoutOptions::default());
        let otext: Vec<String> = olay.pages[0].lines.iter().map(|l| l.text()).collect();
        assert!(otext.iter().any(|t| t.contains("1.") && t.contains("Top")), "got {otext:?}");
        assert!(otext.iter().any(|t| t.contains("2.") && t.contains("Sub")), "got {otext:?}");
        assert!(otext.iter().any(|t| t.contains("•")), "got {otext:?}");
        // WP 8.1 restarts deeper counter levels at 1, not 0.
        assert!(otext.iter().any(|t| t.contains("2.1")), "got {otext:?}");

        // 7. Generated Lists (TOC, Index w/ range collapsing 2-4, TOA, Cross-Ref) + idempotency
        assert_eq!(
            collapse_page_ranges(&[2u32, 3, 4, 7].into_iter().collect()),
            "2-4, 7"
        );
        let mut gdoc = Document::new();
        gdoc.insert_str("TOC:\n");
        gdoc.insert_def_toc(&DefToc::default());
        gdoc.insert_str("\nIDX:\n");
        gdoc.insert_def_index(TocPageFormat::FollowsEntry);
        gdoc.insert_str("\nTOA:\n");
        gdoc.insert_def_toa(&DefToa {
            section: "Cases".to_string(),
            format: TocPageFormat::FollowsEntry,
            ..DefToa::default()
        });
        gdoc.insert_str("\nREF: ");
        gdoc.insert_cross_ref(&CrossRefKind::Page, "sec_one");
        gdoc.insert_token(Token::HardPage); // page 2
        let h_start = gdoc.cursor();
        gdoc.insert_str("Heading One");
        let h_end = gdoc.cursor();
        gdoc.mark_toc_range(1, h_start, h_end);
        gdoc.insert_cross_ref_target("sec_one");
        gdoc.insert_index_mark("Topic", "");
        gdoc.insert_toa_full("Cases", "Smith", &[Token::Char('S'), Token::Char('m'), Token::Char('i'), Token::Char('t'), Token::Char('h'), Token::Char(' '), Token::Char('v'), Token::Char('.'), Token::Char(' '), Token::Char('D'), Token::Char('o'), Token::Char('e')]);
        for p in 3..=7u32 {
            gdoc.insert_token(Token::HardPage);
            if p <= 4 {
                gdoc.insert_index_mark("Topic", "");
            }
            gdoc.insert_toa_short("Smith");
            gdoc.insert_str(&format!("Page {p}"));
        }
        let rep1 = generate_document(&mut gdoc, &FallbackMetrics, &LayoutOptions::default());
        assert!(rep1.toc_entries >= 1 && rep1.index_entries >= 1 && rep1.toa_entries >= 1 && rep1.xrefs_resolved >= 1);
        let snap1 = gdoc.plain_text();
        assert!(snap1.contains("Heading One"), "missing TOC entry in {snap1}");
        assert!(snap1.contains("2-4"), "missing collapsed index range in {snap1}");
        assert!(snap1.contains("Smith v. Doe 2-7"), "missing authority in {snap1}");
        assert!(snap1.contains("REF: 2"), "missing xref page 2 in {snap1}");
        let _rep2 = generate_document(&mut gdoc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(gdoc.plain_text(), snap1, "generate_document must be idempotent");

        // 8. Master / Subdocuments (expand w/ PID remapping, condense, cycle guard)
        let tmp_dir = std::env::temp_dir().join(format!("we_m2_subdoc_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let child_path = tmp_dir.join("child.wpd");
        let cyc_path = tmp_dir.join("cycle.wpd");
        let mut child = Document::new();
        child.insert_str("ChildBody");
        child.insert_comment(&[Token::Char('C'), Token::Char('1')]);
        std::fs::write(&child_path, child.to_wpd_bytes()).unwrap();
        let mut cyc = Document::new();
        cyc.insert_subdoc_link(&cyc_path.to_string_lossy());
        std::fs::write(&cyc_path, cyc.to_wpd_bytes()).unwrap();

        let mut master = Document::new();
        master.insert_comment(&[Token::Char('M'), Token::Char('1')]);
        master.insert_subdoc_link(&child_path.to_string_lossy());
        let exp_rep = expand_master_document(&mut master, &tmp_dir).expect("expand master");
        assert_eq!(exp_rep.subdocs_processed, 1);
        assert!(master.plain_text().contains("ChildBody"));
        assert_eq!(master.comments().len(), 2, "PID remap must preserve both comments");
        let cond_rep = condense_master_document(&mut master, &tmp_dir, false).expect("condense master");
        assert_eq!(cond_rep.subdocs_processed, 1);
        assert!(!master.plain_text().contains("ChildBody"));

        let mut cyc_master = Document::new();
        cyc_master.insert_subdoc_link(&cyc_path.to_string_lossy());
        let _ = expand_master_document(&mut cyc_master, &tmp_dir).expect("cycle guard must terminate");
        let _ = std::fs::remove_dir_all(&tmp_dir);

        // 9. Document Compare (Word/Sentence/Paragraph, moved-text banners, Accept/Reject)
        let mut orig = Document::new();
        orig.insert_str("First sentence stays. Alpha beta gamma delta epsilon. Old tail.\n");
        let mut rev = Document::new();
        rev.insert_str("First sentence stays. New tail. Alpha beta gamma delta epsilon.\n");
        let (cmp_doc, summary) = compare_documents(
            &orig,
            &rev,
            CompareOptions {
                granularity: CompareGranularity::Word,
                mark_moved_text: true,
            },
        );
        assert!(summary.insertions > 0 && summary.deletions > 0);
        let mut accepted = cmp_doc.clone();
        remove_compare_markings(&mut accepted, RemoveMarkingsMode::RemoveRedlineAndStrikeout);
        assert!(!accepted.reveal_codes_string().contains("[Redln"));
        assert!(!accepted.reveal_codes_string().contains("[Stkout"));
        let mut rejected = cmp_doc.clone();
        remove_compare_markings(&mut rejected, RemoveMarkingsMode::RejectChanges);
        assert!(rejected.plain_text().contains("Old"));
        for gran in [CompareGranularity::Sentence, CompareGranularity::Paragraph] {
            let (d, _) = compare_documents(
                &orig,
                &rev,
                CompareOptions {
                    granularity: gran,
                    mark_moved_text: false,
                },
            );
            assert!(!d.tokens().is_empty());
        }
    }

    #[test]
    fn phase9_m3_table_pro_floating_cells_and_box_wrap() {
        let mut doc = Document::new();
        // Graphics box with SquareLeft wrap + body text wrapping alongside.
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 4, 4);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![180u8; 4 * 4 * 4]).unwrap();
        }
        doc.insert_image_box(
            &png_bytes,
            GraphicsBoxDef {
                kind: GraphicsBoxKind::Image,
                anchor: BoxAnchor::Paragraph,
                horiz_align: BoxHorizAlign::Left,
                wrap: BoxWrapType::SquareRight,
                width_wpu: 1800,
                height_wpu: 1200,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        doc.insert_str("Wrapping paragraph text beside the box.");
        doc.insert_token(Token::HardReturn);

        // Table Pro: 3 cols x 2 rows, auto-append row via table_move_next_cell(true).
        let cells: Vec<Vec<Token>> = vec![
            "Item".chars().map(Token::Char).collect(),
            "Qty".chars().map(Token::Char).collect(),
            "Total".chars().map(Token::Char).collect(),
            "Widget".chars().map(Token::Char).collect(),
            "4".chars().map(Token::Char).collect(),
            Vec::new(),
        ];
        doc.insert_table(3, 2, None, &cells, None);
        // Move cursor into table (back past 0xD4 0x2B).
        assert!(doc.table_move_prev_cell());
        let ctx = doc.table_context_at_cursor().expect("inside table");
        assert_eq!((ctx.row, ctx.col), (1, 2));
        assert!(doc.set_table_pro_meta(TableProMeta {
            name: "Table1".into(),
            header_rows: 1,
            default_border: BorderEdgeStyle {
                style: BorderLineStyle::Double,
                thickness_wpu: 12,
                rgb: [0, 0, 0],
            },
            header_fill_rgb: Some([210, 220, 235]),
            header_shading_pct: 0,
            alt_row_fill_rgb: Some([242, 245, 250]),
            alt_row_shading_pct: 0,
        }));
        assert!(doc.set_table_cell_formula(
            Some(1),
            Some(2),
            "B2*25",
            CellNumberFormat::Currency(2),
        ));
        assert!(doc.table_move_next_cell(true));
        let ctx2 = doc.table_context_at_cursor().expect("auto-appended row");
        assert_eq!((ctx2.row, ctx2.col), (2, 0));
        // Insert/delete row shifts formula reference cleanly.
        assert!(doc.insert_table_row(true));
        assert!(doc.delete_table_row());
        // Jump to row 0 and mark repeating header row.
        assert!(doc.table_move_prev_cell());
        assert!(doc.table_move_prev_cell());
        assert!(doc.table_move_prev_cell());
        assert!(doc.table_move_prev_cell());
        assert!(doc.set_table_row_header(true));
        // Append floating cell after table referencing Table1.C2.
        doc.move_cursor_doc_end();
        doc.insert_token(Token::HardReturn);
        doc.insert_str("Summary: ");
        doc.insert_floating_cell("GrandTotal", "Table1.C2", CellNumberFormat::Currency(2));
        let rep = doc.recalculate_tables();
        assert!(rep.cells_evaluated >= 1);
        assert!(rep.floating_cells_evaluated >= 1);
        assert!(rep.errors.is_empty(), "recalc errors: {:?}", rep.errors);
        assert!(doc.plain_text().contains("$100.00"), "text={}", doc.plain_text());

        // WPD binary round-trip preserves M3 packets & tokens cleanly.
        let bytes = doc.to_wpd_bytes();
        let reopened = Document::from_wpd_bytes(&bytes).expect("reopen M3 WPD");
        let dl = layout_document_pages(&reopened, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl.pages[0].graphics_boxes.len(), 1);
        assert!(dl.pages[0].lines[0].x_start_wpu > dl.pages[0].margin_left_wpu);
    }
}
