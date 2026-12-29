//! Headless core library for `wordexact`.
//!
//! Contains the WordPerfect Units (WPU) coordinate math, linear Reveal Codes
//! token stream, document model, and `.wpd` binary prefix header parser/writer.
//! Strictly free of GUI, FreeType, X11, and OS-specific rendering dependencies.

pub mod codes;
pub mod document;
pub mod units;
pub mod wpd;

pub use codes::{Attribute, Token};
pub use document::{Document, PageGeometry};
pub use units::{
    Wpu, DEFAULT_MARGIN_WPU, PAGE_LETTER_HEIGHT_WPU, PAGE_LETTER_WIDTH_WPU, WPU_PER_INCH,
};
pub use wpd::{parse_header, write_header, WpdError, WpdHeader, WPD_HEADER_LEN, WPD_MAGIC};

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
        assert_eq!(Token::MarginLeft(Wpu(1200)).to_string(), "[Lft Mar:1.00\"]");
        assert_eq!(Token::MarginRight(Wpu(1800)).to_string(), "[Rgt Mar:1.50\"]");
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
        };
        let bytes = write_header(&header);
        assert_eq!(bytes.len(), WPD_HEADER_LEN);
        assert_eq!(&bytes[0..4], &WPD_MAGIC);
        assert_eq!(parse_header(&bytes), Ok(header));

        let mut bad = bytes;
        bad[0] = 0x00;
        assert_eq!(parse_header(&bad), Err(WpdError::InvalidMagic([0x00, b'W', b'P', b'C'])));
        assert_eq!(parse_header(&bytes[..8]), Err(WpdError::TruncatedHeader(8)));
    }
}
