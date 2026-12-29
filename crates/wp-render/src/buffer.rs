//! Tightly packed RGBA8 pixel buffer with primitive drawing and PNG export.

use crate::RenderError;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

/// Pure-Rust in-memory RGBA8 framebuffer (4 bytes per pixel, row-major).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PixelBuffer {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl PixelBuffer {
    /// Allocate a new RGBA8 pixel buffer initialized to opaque white.
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .expect("PixelBuffer dimensions overflow usize");
        Self {
            width,
            height,
            data: vec![255u8; len],
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Raw tightly packed RGBA8 bytes (`width * height * 4`).
    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// Fill the entire buffer with a single RGBA color.
    pub fn clear(&mut self, rgba: [u8; 4]) {
        for px in self.data.chunks_exact_mut(4) {
            px.copy_from_slice(&rgba);
        }
    }

    /// Set a single pixel if `(x, y)` lies within bounds.
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x >= self.width || y >= self.height {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        self.data[idx..idx + 4].copy_from_slice(&rgba);
    }

    /// Fill an axis-aligned rectangle clipped to buffer bounds.
    pub fn fill_rect(&mut self, x: u32, y: u32, w: u32, h: u32, rgba: [u8; 4]) {
        let x0 = x.min(self.width);
        let y0 = y.min(self.height);
        let x1 = x.saturating_add(w).min(self.width);
        let y1 = y.saturating_add(h).min(self.height);
        let stride = self.width as usize;

        for py in y0..y1 {
            let row_start = (py as usize) * stride * 4;
            for px in x0..x1 {
                let idx = row_start + (px as usize) * 4;
                self.data[idx..idx + 4].copy_from_slice(&rgba);
            }
        }
    }

    /// Draw a 1-pixel axis-aligned rectangle outline clipped to buffer bounds.
    pub fn draw_rect_outline(&mut self, x: u32, y: u32, w: u32, h: u32, rgba: [u8; 4]) {
        if w == 0 || h == 0 {
            return;
        }
        let right = x.saturating_add(w - 1);
        let bottom = y.saturating_add(h - 1);
        self.fill_rect(x, y, w, 1, rgba);
        self.fill_rect(x, bottom, w, 1, rgba);
        self.fill_rect(x, y, 1, h, rgba);
        self.fill_rect(right, y, 1, h, rgba);
    }

    /// Encode this RGBA8 buffer into PNG bytes.
    pub fn encode_png(&self) -> Result<Vec<u8>, RenderError> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header()?;
            writer.write_image_data(&self.data)?;
        }
        Ok(out)
    }

    /// Encode and write this RGBA8 buffer as a PNG file on disk.
    pub fn save_png(&self, path: &Path) -> Result<(), RenderError> {
        let file = File::create(path)?;
        let buf_writer = BufWriter::new(file);
        let mut encoder = png::Encoder::new(buf_writer, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.data)?;
        Ok(())
    }
}
