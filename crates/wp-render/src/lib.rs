//! Pure-Rust software rendering and FreeType Type 1 font loading for `wordexact`.

pub mod buffer;
pub mod font;
pub mod renderer;

pub use buffer::PixelBuffer;
pub use font::{
    FontCatalog, FontEngine, RasterMode, RasterizedGlyph, DETERMINISTIC_LOAD_FLAGS,
    GRAY_LOAD_FLAGS, MONO_LOAD_FLAGS,
};
pub use renderer::{PageRenderer, RenderConfig, ViewMode};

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
    use std::path::PathBuf;
    use wp_core::layout::FontStyle;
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
    fn freetype_font_engine_initializes_and_loads_type1() {
        let _engine = FontEngine::new().expect("FreeType should initialize");
        let sys_type1 = PathBuf::from("/usr/share/fonts/X11/Type1");
        if sys_type1.is_dir() {
            let catalog = FontCatalog::from_dirs(&[sys_type1]);
            assert!(catalog.face_count() > 0, "expected system Type 1 fonts to load");
            let style = FontStyle {
                family: "bitstream charter".to_string(),
                bold: false,
                italic: false,
                size_50pt: 600,
            };
            let g1 = catalog
                .rasterize_glyph(&style, 100, RasterMode::Monochrome, 'A')
                .expect("rasterize A");
            let g2 = catalog
                .rasterize_glyph(&style, 100, RasterMode::Monochrome, 'A')
                .expect("rasterize A again");
            assert_eq!(g1, g2);
            assert!(g1.coverage.iter().any(|&v| v == 255));
            assert!(g1.coverage.iter().all(|&v| v == 0 || v == 255));
        }
    }

    #[test]
    fn page_renderer_is_deterministic_and_draws_text_and_reveal_codes() {
        let mut doc = Document::new();
        doc.insert_token(Token::AttrOn(Attribute::Bold));
        doc.insert_str("Hello");
        doc.insert_token(Token::AttrOff(Attribute::Bold));
        doc.insert_str(" world");

        let renderer = PageRenderer::new();
        let cfg_plain = RenderConfig {
            width_px: 400,
            height_px: 260,
            show_reveal_codes: false,
            view_mode: ViewMode::FitPage,
            ..RenderConfig::default()
        };
        let cfg_split = RenderConfig {
            width_px: 400,
            height_px: 260,
            show_reveal_codes: true,
            view_mode: ViewMode::FitPage,
            ..RenderConfig::default()
        };

        let plain1 = renderer.render(&doc, &cfg_plain);
        let plain2 = renderer.render(&doc, &cfg_plain);
        let split = renderer.render(&doc, &cfg_split);

        assert_eq!(plain1.as_bytes(), plain2.as_bytes());
        assert_eq!(plain1.as_bytes().len(), 400 * 260 * 4);
        assert_ne!(plain1.as_bytes(), split.as_bytes());

        // Reveal codes pane should contain the solid red cursor block (255, 0, 0, 255).
        let has_red_cursor = split
            .as_bytes()
            .chunks_exact(4)
            .any(|px| px == [255, 0, 0, 255]);
        assert!(has_red_cursor, "expected red block cursor in Reveal Codes pane");
    }
}
