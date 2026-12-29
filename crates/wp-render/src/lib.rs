//! Pure-Rust software rendering and FreeType Type 1 font loading for `wordexact`.

pub mod buffer;
pub mod font;
pub mod renderer;

pub use buffer::PixelBuffer;
pub use font::{FontEngine, DETERMINISTIC_LOAD_FLAGS};
pub use renderer::{PageRenderer, RenderConfig};

use thiserror::Error;

/// Errors produced by font loading or image export in `wp-render`.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("FreeType error: {0}")]
    FreeType(#[from] freetype::Error),
    #[error("PNG encoding error: {0}")]
    Png(#[from] png::EncodingError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_core::{Attribute, Document, Token};

    #[test]
    fn pixel_buffer_draws_and_encodes_valid_png() {
        let mut buf = PixelBuffer::new(16, 12);
        buf.clear([10, 20, 30, 255]);
        buf.set_pixel(2, 3, [200, 100, 50, 255]);
        let idx = (3 * 16 + 2) * 4;
        assert_eq!(&buf.as_bytes()[idx..idx + 4], &[200, 100, 50, 255]);

        buf.fill_rect(4, 4, 3, 2, [255, 0, 0, 255]);
        let png_bytes = buf.encode_png().expect("PNG encode should succeed");
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn freetype_font_engine_initializes() {
        let _engine = FontEngine::new().expect("FreeType should initialize");
    }

    #[test]
    fn page_renderer_renders_with_and_without_reveal_codes() {
        let mut doc = Document::new();
        doc.insert_token(Token::AttrOn(Attribute::Bold));
        doc.insert_str("Hello");
        doc.insert_token(Token::AttrOff(Attribute::Bold));

        let renderer = PageRenderer::new();
        let plain = renderer.render(
            &doc,
            &RenderConfig {
                width_px: 320,
                height_px: 240,
                show_reveal_codes: false,
                ..RenderConfig::default()
            },
        );
        let split = renderer.render(
            &doc,
            &RenderConfig {
                width_px: 320,
                height_px: 240,
                show_reveal_codes: true,
                ..RenderConfig::default()
            },
        );

        assert_eq!(plain.as_bytes().len(), 320 * 240 * 4);
        assert_eq!(split.as_bytes().len(), 320 * 240 * 4);
        assert_ne!(plain.as_bytes(), split.as_bytes());
    }
}
