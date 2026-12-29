//! Headless GUI state backing the FLTK shell (testable without an X11 display).

use wp_core::Document;
use wp_render::{PageRenderer, PixelBuffer, RenderConfig};

/// Owns the active document, render configuration, and latest RGBA framebuffer.
pub struct AppState {
    document: Document,
    config: RenderConfig,
    renderer: PageRenderer,
    framebuffer: PixelBuffer,
}

impl AppState {
    pub fn new(document: Document, config: RenderConfig) -> Self {
        let renderer = PageRenderer::new();
        let framebuffer = renderer.render(&document, &config);
        Self {
            document,
            config,
            renderer,
            framebuffer,
        }
    }

    #[cfg(test)]
    pub fn config(&self) -> &RenderConfig {
        &self.config
    }

    pub fn framebuffer(&self) -> &PixelBuffer {
        &self.framebuffer
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32) {
        self.config.width_px = width_px.max(1);
        self.config.height_px = height_px.max(1);
        self.re_render();
    }

    pub fn toggle_reveal_codes(&mut self) {
        self.config.show_reveal_codes = !self.config.show_reveal_codes;
        self.re_render();
    }

    pub fn re_render(&mut self) {
        self.framebuffer = self.renderer.render(&self.document, &self.config);
    }

    pub fn status_text(&self) -> String {
        let reveal = if self.config.show_reveal_codes {
            "On"
        } else {
            "Off"
        };
        format!(
            "Doc 1  Pg 1  Pos {}  Reveal Codes: {}",
            self.document.cursor(),
            reveal
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_reveal_codes_updates_state_and_framebuffer() {
        let mut doc = Document::new();
        doc.insert_str("WordPerfect 8.1");
        let cfg = RenderConfig {
            width_px: 320,
            height_px: 200,
            show_reveal_codes: false,
            ..RenderConfig::default()
        };
        let mut state = AppState::new(doc, cfg);
        let initial_bytes = state.framebuffer().as_bytes().to_vec();
        assert!(state.status_text().contains("Reveal Codes: Off"));

        state.toggle_reveal_codes();
        assert!(state.config().show_reveal_codes);
        assert!(state.status_text().contains("Reveal Codes: On"));
        assert_ne!(state.framebuffer().as_bytes(), initial_bytes.as_slice());
    }
}
