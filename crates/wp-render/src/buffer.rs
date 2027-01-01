//! Tightly packed RGBA8 pixel buffer with primitive drawing, Motif bevels, glyph blitting, and PNG export.

use crate::font::{CachedGlyph, GlyphPixels, RasterizedGlyph};
use crate::RenderError;
use std::path::Path;

/// Pure-Rust in-memory RGBA8 framebuffer (4 bytes per pixel, row-major).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PixelBuffer {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

/// Corners of the polygon that stands for an ellipse on the screen. Either number is no more than a quarter of a
/// pixel off at these sizes. Which one has more pixels in common with WP's window was seen for circles and
/// ellipses of 11, 27, 42 and 50 to 100 pixels; the differences are a dozen pixels.
fn ellipse_corners(rx: i32, ry: i32) -> usize {
    if matches!(rx.max(ry), 20..32 | 50..) { 72 } else { 36 }
}

impl PixelBuffer {
    /// Fallibly allocate a new RGBA8 pixel buffer initialized to opaque white.
    ///
    /// Rejects dimensions exceeding `i32::MAX` or whose `width * height * 4` overflows `usize`.
    pub fn try_new(width: u32, height: u32) -> Option<Self> {
        let len = checked_rgba_len(width, height)?;
        Some(Self {
            width,
            height,
            data: vec![255u8; len],
        })
    }

    /// Allocate a new RGBA8 pixel buffer initialized to opaque white.
    pub fn new(width: u32, height: u32) -> Self {
        Self::try_new(width, height).expect("pixel buffer dimensions overflow")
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

    /// Resize (if dimensions changed) and fill with `rgba`, reusing the backing allocation when possible.
    pub fn resize_clear(&mut self, width: u32, height: u32, rgba: [u8; 4]) {
        let len = checked_rgba_len(width, height).expect("pixel buffer dimensions overflow");
        self.width = width;
        self.height = height;
        if self.data.len() != len {
            self.data.resize(len, 255);
        }
        self.clear(rgba);
    }

    /// Copy pixels inside `[x, y, x+w, y+h)` (clamped to buffer bounds) into `out`.
    pub fn save_rect_rgba(&self, x: i32, y: i32, w: i32, h: i32, out: &mut Vec<u8>) {
        out.clear();
        if w <= 0 || h <= 0 {
            return;
        }
        let bw = self.width as i32;
        let bh = self.height as i32;
        let x0 = x.max(0).min(bw) as usize;
        let y0 = y.max(0).min(bh) as usize;
        let x1 = x.saturating_add(w).max(0).min(bw) as usize;
        let y1 = y.saturating_add(h).max(0).min(bh) as usize;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let row_bytes = (x1 - x0).checked_mul(4).expect("row byte count overflow");
        let stride = (self.width as usize)
            .checked_mul(4)
            .expect("buffer stride overflow");
        let total = row_bytes
            .checked_mul(y1 - y0)
            .expect("saved rect byte count overflow");
        out.reserve(total);
        for py in y0..y1 {
            let start = py
                .checked_mul(stride)
                .and_then(|s| s.checked_add(x0.checked_mul(4)?))
                .expect("buffer offset overflow");
            out.extend_from_slice(&self.data[start..start + row_bytes]);
        }
    }

    /// Restore previously saved pixels into `[x, y, x+w, y+h)` (clamped identically to `save_rect_rgba`).
    pub fn restore_rect_rgba(&mut self, x: i32, y: i32, w: i32, h: i32, src: &[u8]) {
        if w <= 0 || h <= 0 || src.is_empty() {
            return;
        }
        let bw = self.width as i32;
        let bh = self.height as i32;
        let x0 = x.max(0).min(bw) as usize;
        let y0 = y.max(0).min(bh) as usize;
        let x1 = x.saturating_add(w).max(0).min(bw) as usize;
        let y1 = y.saturating_add(h).max(0).min(bh) as usize;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let row_bytes = (x1 - x0).checked_mul(4).expect("row byte count overflow");
        let stride = (self.width as usize)
            .checked_mul(4)
            .expect("buffer stride overflow");
        let mut off = 0usize;
        for py in y0..y1 {
            let Some(next_off) = off.checked_add(row_bytes) else {
                break;
            };
            if next_off > src.len() {
                break;
            }
            let start = py
                .checked_mul(stride)
                .and_then(|s| s.checked_add(x0.checked_mul(4)?))
                .expect("buffer offset overflow");
            self.data[start..start + row_bytes].copy_from_slice(&src[off..next_off]);
            off = next_off;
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

    /// Return the RGBA pixel at `(x, y)`, or `[0, 0, 0, 0]` if out of bounds.
    pub fn get_pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0, 0, 0, 0];
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        [
            self.data[idx],
            self.data[idx + 1],
            self.data[idx + 2],
            self.data[idx + 3],
        ]
    }

    /// Blend `rgba` onto `(x, y)` using `coverage` (`0..=255`).
    pub fn blend_pixel(&mut self, x: i32, y: i32, rgba: [u8; 4], coverage: u8) {
        if coverage == 0 || x < 0 || y < 0 {
            return;
        }
        let ux = x as u32;
        let uy = y as u32;
        if ux >= self.width || uy >= self.height {
            return;
        }
        let idx = ((uy as usize) * (self.width as usize) + (ux as usize)) * 4;
        if coverage == 255 {
            self.data[idx..idx + 4].copy_from_slice(&rgba);
            return;
        }
        let a = coverage as u32;
        let inv = 255 - a;
        self.data[idx] = ((rgba[0] as u32 * a + self.data[idx] as u32 * inv + 127) / 255) as u8;
        self.data[idx + 1] =
            ((rgba[1] as u32 * a + self.data[idx + 1] as u32 * inv + 127) / 255) as u8;
        self.data[idx + 2] =
            ((rgba[2] as u32 * a + self.data[idx + 2] as u32 * inv + 127) / 255) as u8;
        self.data[idx + 3] = 255;
    }

    /// Alpha-composite a rasterized glyph bitmap anchored at top-left `(x, y)`.
    ///
    /// Optional `clip` is `[x0, y0, x1, y1]` (half-open).
    pub fn blit_glyph(
        &mut self,
        x: i32,
        y: i32,
        glyph: &RasterizedGlyph,
        rgba: [u8; 4],
        clip: Option<[i32; 4]>,
    ) {
        let (cx0, cy0, cx1, cy1) = match clip {
            Some([a, b, c, d]) => (
                a.max(0),
                b.max(0),
                c.min(self.width as i32),
                d.min(self.height as i32),
            ),
            None => (0, 0, self.width as i32, self.height as i32),
        };
        let gw = glyph.width as usize;
        for row in 0..glyph.height as i32 {
            let py = y.saturating_add(row);
            if py < cy0 || py >= cy1 {
                continue;
            }
            let Some(src_row) = (row as usize).checked_mul(gw) else {
                break;
            };
            for col in 0..glyph.width as i32 {
                let px = x.saturating_add(col);
                if px < cx0 || px >= cx1 {
                    continue;
                }
                let Some(cov_idx) = src_row.checked_add(col as usize) else {
                    break;
                };
                if let Some(&cov) = glyph.coverage.get(cov_idx) {
                    if cov > 0 {
                        self.blend_pixel(px, py, rgba, cov);
                    }
                }
            }
        }
    }

    /// Alpha-composite a compact cached glyph bitmap (`Mono1Bit` or `Gray8`) anchored at `(x, y)`.
    ///
    /// Produces output pixel-for-pixel identical to `blit_glyph`.
    pub(crate) fn blit_cached_glyph(
        &mut self,
        x: i32,
        y: i32,
        glyph: &CachedGlyph,
        rgba: [u8; 4],
        clip: Option<[i32; 4]>,
    ) {
        let (cx0, cy0, cx1, cy1) = match clip {
            Some([a, b, c, d]) => (
                a.max(0),
                b.max(0),
                c.min(self.width as i32),
                d.min(self.height as i32),
            ),
            None => (0, 0, self.width as i32, self.height as i32),
        };
        let gw = glyph.width as i32;
        let gh = glyph.height as i32;
        if gw <= 0 || gh <= 0 {
            return;
        }
        let col_start = (cx0.saturating_sub(x)).max(0).min(gw);
        let col_end = (cx1.saturating_sub(x)).max(0).min(gw);
        let row_start = (cy0.saturating_sub(y)).max(0).min(gh);
        let row_end = (cy1.saturating_sub(y)).max(0).min(gh);
        if col_start >= col_end || row_start >= row_end {
            return;
        }
        let stride_px = self.width as usize;

        match &glyph.pixels {
            GlyphPixels::Mono1Bit { row_stride, bits } => {
                let rs = *row_stride as usize;
                for row in row_start..row_end {
                    let py = (y + row) as usize;
                    let Some(src_row) = (row as usize).checked_mul(rs) else {
                        break;
                    };
                    let Some(dst_row) = py.checked_mul(stride_px) else {
                        break;
                    };
                    for col in col_start..col_end {
                        let cu = col as usize;
                        let Some(&byte) = bits.get(src_row + (cu >> 3)) else {
                            continue;
                        };
                        if (byte >> (7 - (cu & 7))) & 1 != 0 {
                            let idx = (dst_row + (x + col) as usize) * 4;
                            self.data[idx..idx + 4].copy_from_slice(&rgba);
                        }
                    }
                }
            }
            GlyphPixels::Gray8(gray) => {
                let gwu = glyph.width as usize;
                for row in row_start..row_end {
                    let py = y + row;
                    let Some(src_row) = (row as usize).checked_mul(gwu) else {
                        break;
                    };
                    for col in col_start..col_end {
                        if let Some(&cov) = gray.get(src_row + col as usize) {
                            if cov > 0 {
                                self.blend_pixel(x + col, py, rgba, cov);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Draws a glyph as WP 8.1 does: its whole box is copied, so that it takes away what the glyph
    /// before it left there. The background comes back in the color found in the box.
    pub(crate) fn blit_glyph_over_neighbor(
        &mut self,
        x: i32,
        y: i32,
        glyph: &CachedGlyph,
        rgba: [u8; 4],
        clip: [i32; 4],
    ) {
        if matches!(glyph.pixels, GlyphPixels::Mono1Bit { .. }) {
            let (x0, y0) = (x.max(clip[0]).max(0), y.max(clip[1]).max(0));
            let x1 = (x + i32::from(glyph.width)).min(clip[2]).min(self.width as i32);
            let y1 = (y + i32::from(glyph.height)).min(clip[3]).min(self.height as i32);
            if x0 < x1 && y0 < y1 {
                let at = |px: i32, py: i32| ((py as usize) * (self.width as usize) + px as usize) * 4;
                // What is left of the glyph before stands at the left side of the box.
                let mut taken = Vec::new();
                for py in y0..y1 {
                    let row = &self.data[at(x0, py)..at(x1 - 1, py) + 4];
                    taken.extend(row.chunks_exact(4).enumerate().filter(|(_, p)| **p == rgba).map(|(i, _)| (x0 + i as i32, py)));
                }
                if !taken.is_empty() {
                    let ground = (y0..y1)
                        .flat_map(|py| (x0..x1).rev().map(move |px| (px, py)))
                        .map(|(px, py)| self.get_pixel(px as u32, py as u32))
                        .find(|p| *p != rgba);
                    if let Some(ground) = ground {
                        for (px, py) in taken {
                            self.blend_pixel(px, py, ground, 255);
                        }
                    }
                }
            }
        }
        self.blit_cached_glyph(x, y, glyph, rgba, Some(clip));
    }

    /// Fill an axis-aligned rectangle clipped to buffer bounds.
    pub fn fill_rect(&mut self, x: u32, y: u32, w: u32, h: u32, rgba: [u8; 4]) {
        let x0 = x.min(self.width);
        let y0 = y.min(self.height);
        let x1 = x.saturating_add(w).min(self.width);
        let y1 = y.saturating_add(h).min(self.height);
        let stride = (self.width as usize)
            .checked_mul(4)
            .expect("buffer stride overflow");

        if x1 <= x0 || y1 <= y0 {
            return;
        }
        // The first row pixel by pixel, the others as copies of it.
        let (from, to) = ((x0 as usize) * 4, (x1 as usize) * 4);
        let first = (y0 as usize)
            .checked_mul(stride)
            .expect("buffer offset overflow");
        for px in self.data[first + from..first + to].chunks_exact_mut(4) {
            px.copy_from_slice(&rgba);
        }
        for py in y0 + 1..y1 {
            let row = (py as usize)
                .checked_mul(stride)
                .expect("buffer offset overflow");
            self.data.copy_within(first + from..first + to, row + from);
        }
    }

    /// Move the rows `y0..y1` down by `dy` rows (up if negative) within that band. The rows that
    /// nothing moves into keep what they held.
    pub fn scroll_rows(&mut self, y0: u32, y1: u32, dy: i32) {
        let (y0, y1) = (y0.min(self.height) as usize, y1.min(self.height) as usize);
        let by = dy.unsigned_abs() as usize;
        if by == 0 || y1 <= y0 || by >= y1 - y0 {
            return;
        }
        let stride = self.width as usize * 4;
        if dy > 0 {
            self.data.copy_within(y0 * stride..(y1 - by) * stride, (y0 + by) * stride);
        } else {
            self.data.copy_within((y0 + by) * stride..y1 * stride, y0 * stride);
        }
    }

    /// Fill an axis-aligned rectangle with signed coordinates clipped to `clip` (`[x0, y0, x1, y1]`).
    pub fn fill_rect_clipped(&mut self, x: i32, y: i32, w: i32, h: i32, rgba: [u8; 4], clip: [i32; 4]) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x0 = x.max(clip[0]).max(0);
        let y0 = y.max(clip[1]).max(0);
        let x1 = x.saturating_add(w).min(clip[2]).min(self.width as i32);
        let y1 = y.saturating_add(h).min(clip[3]).min(self.height as i32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.fill_rect(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32, rgba);
    }

    /// Draw a horizontal line segment clipped to buffer bounds.
    pub fn draw_hline(&mut self, x: i32, y: i32, w: i32, rgba: [u8; 4]) {
        self.fill_rect_clipped(x, y, w, 1, rgba, [0, 0, self.width as i32, self.height as i32]);
    }

    /// Draw a vertical line segment clipped to buffer bounds.
    pub fn draw_vline(&mut self, x: i32, y: i32, h: i32, rgba: [u8; 4]) {
        self.fill_rect_clipped(x, y, 1, h, rgba, [0, 0, self.width as i32, self.height as i32]);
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

    /// Draw a classic Motif 3D beveled rectangle.
    pub fn draw_bevel_rect(
        &mut self,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        face: [u8; 4],
        top_left: [u8; 4],
        bottom_right: [u8; 4],
    ) {
        if w == 0 || h == 0 {
            return;
        }
        self.fill_rect(x, y, w, h, face);
        self.fill_rect(x, y, w, 1, top_left);
        self.fill_rect(x, y, 1, h, top_left);
        self.fill_rect(x, y.saturating_add(h - 1), w, 1, bottom_right);
        self.fill_rect(x.saturating_add(w - 1), y, 1, h, bottom_right);
    }

    /// Draw a WP 8.1 Reveal Codes chip with exact Motif border, highlight, fill, and shadow.
    ///
    /// Sampled from live WP 8.1 (`xwp` `Alt+F3`):
    /// - Outer border: `#000000`
    /// - Inner top/left highlight: `#FFFFFF`
    /// - Face fill: `#C1C1C1` (`[193, 193, 193, 255]`)
    /// - Inner bottom/right shadow: `#7F7F7F` (`[127, 127, 127, 255]`)
    /// - `right_pointed`: paired `[Attr On ▶` chip
    /// - `left_pointed`: paired `◀ Attr Off]` chip
    #[allow(clippy::too_many_arguments)]
    pub fn draw_reveal_chip(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        left_pointed: bool,
        right_pointed: bool,
        clip: [i32; 4],
    ) {
        if w < 6 || h < 6 {
            return;
        }
        let border = [0, 0, 0, 255];
        let hi = [255, 255, 255, 255];
        let face = [193, 193, 193, 255];
        let shadow = [127, 127, 127, 255];

        for row in 0..h {
            let py = y + row;
            if py < clip[1] || py >= clip[3] {
                continue;
            }
            let inset = reveal_chip_tip_inset(row, h).min(w / 2);
            let row_l = if left_pointed { x + inset } else { x };
            let row_r = x + w - 1 - if right_pointed { inset } else { 0 };
            self.fill_rect_clipped(row_l, py, row_r - row_l + 1, 1, border, clip);
            if row == 0 || row == h - 1 {
                continue;
            }
            let (from, width) = (row_l + 1, row_r - row_l - 1);
            let inside = if row == 1 { hi } else if row == h - 2 { shadow } else { face };
            self.fill_rect_clipped(from, py, width, 1, inside, clip);
            if row == 1 || row == h - 2 {
                continue;
            }
            // Light falls on the slopes that look up.
            let (upper, lower) = (inset > 0 && row < h / 2, inset > 0 && row > h / 2);
            self.fill_rect_clipped(from, py, 1, 1, if left_pointed && lower { shadow } else { hi }, clip);
            self.fill_rect_clipped(row_r - 1, py, 1, 1, if right_pointed && upper { hi } else { shadow }, clip);
        }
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
        wp_core::atomic_write(path, &self.encode_png()?)?;
        Ok(())
    }

    /// Nearest-neighbor pure-integer scaled RGBA8 blit clipped to `clip` (`[x0, y0, x1, y1]`).
    #[allow(clippy::too_many_arguments)]
    pub fn blit_rgba_scaled_clipped(
        &mut self,
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
        src_w: u32,
        src_h: u32,
        src_rgba: &[u8],
        clip: [i32; 4],
    ) {
        if dw <= 0 || dh <= 0 || src_w == 0 || src_h == 0 {
            return;
        }
        let expected = (src_w as usize)
            .checked_mul(src_h as usize)
            .and_then(|n| n.checked_mul(4));
        if expected.is_none_or(|e| src_rgba.len() < e) {
            return;
        }
        let cx0 = clip[0].max(0).max(dx);
        let cy0 = clip[1].max(0).max(dy);
        let cx1 = clip[2].min(self.width as i32).min(dx.saturating_add(dw));
        let cy1 = clip[3].min(self.height as i32).min(dy.saturating_add(dh));
        if cx1 <= cx0 || cy1 <= cy0 {
            return;
        }
        // As WP does it, a pixel of the picture begins at its place rounded down (note 29, section 9.15).
        let sw = src_w as i64;
        let sh = src_h as i64;
        let dwi = dw as i64;
        let dhi = dh as i64;
        for py in cy0..cy1 {
            let sy = ((((py - dy + 1) as i64) * sh - 1) / dhi).clamp(0, sh - 1) as usize;
            let row_off = sy * (src_w as usize);
            for px in cx0..cx1 {
                let sx = ((((px - dx + 1) as i64) * sw - 1) / dwi).clamp(0, sw - 1) as usize;
                let idx = (row_off + sx) * 4;
                let a = src_rgba[idx + 3];
                if a > 0 {
                    self.blend_pixel(
                        px,
                        py,
                        [src_rgba[idx], src_rgba[idx + 1], src_rgba[idx + 2], 255],
                        a,
                    );
                }
            }
        }
    }

    /// Pure-integer Bresenham line with square brush thickness and optional dash pattern.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_line_thick_clipped(
        &mut self,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        thickness: i32,
        rgba: [u8; 4],
        open_end: bool,
        clip: [i32; 4],
    ) {
        let th = thickness.max(1);
        let half_lo = (th - 1) / 2;
        let mut cx = x0;
        let mut cy = y0;
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let mut guard = (dx.saturating_add(dy.abs()).saturating_add(4)).min(65_536);

        loop {
            let at_end = cx == x1 && cy == y1;
            if !open_end || !at_end || (x0, y0) == (x1, y1) {
                if th == 1 {
                    if cx >= clip[0] && cx < clip[2] && cy >= clip[1] && cy < clip[3] {
                        self.blend_pixel(cx, cy, rgba, rgba[3]);
                    }
                } else {
                    self.fill_rect_clipped(cx - half_lo, cy - half_lo, th, th, rgba, clip);
                }
            }
            if at_end || guard <= 0 {
                break;
            }
            guard -= 1;
            let e2 = err.saturating_mul(2);
            if e2 >= dy {
                err += dy;
                cx += sx;
            }
            if e2 <= dx {
                err += dx;
                cy += sy;
            }
        }
    }

    /// A thick line that ends flat at its two points, as WP draws one.
    pub fn draw_flat_line_clipped(&mut self, from: [i32; 2], to: [i32; 2], thickness: i32, rgba: [u8; 4], clip: [i32; 4]) {
        let (dx, dy) = (i64::from(to[0] - from[0]), i64::from(to[1] - from[1]));
        let length = ((dx * dx + dy * dy) as u64).isqrt() as i64;
        if thickness < 2 || length == 0 {
            return self.draw_line_thick_clipped(from[0], from[1], to[0], to[1], thickness, rgba, false, clip);
        }
        let t = i64::from(thickness);
        // Half the thickness beside the line, rounded to the left and to the right of it.
        let beside = |d: i64, low: i64| (d * (t + low) / (2 * length)) as i32;
        let (lx, ly, hx, hy) = (beside(-dy, 0), beside(dx, 0), beside(dy, 1), beside(-dx, 1));
        let points = [
            [from[0] + lx, from[1] + ly],
            [to[0] + lx, to[1] + ly],
            [to[0] + hx, to[1] + hy],
            [from[0] + hx, from[1] + hy],
        ];
        self.fill_polygon_clipped(&points, rgba, clip);
    }

    /// Stroke an open or closed polyline using pure-integer thick Bresenham segments.
    pub fn stroke_polyline_clipped(
        &mut self,
        points: &[[i32; 2]],
        closed: bool,
        thickness: i32,
        rgba: [u8; 4],
        dashed: bool,
        clip: [i32; 4],
    ) {
        if points.len() < 2 {
            return;
        }
        for pair in points.windows(2) {
            self.draw_line_thick_clipped(
                pair[0][0], pair[0][1], pair[1][0], pair[1][1], thickness, rgba, dashed, clip,
            );
        }
        if closed && points.len() >= 3 {
            let first = points[0];
            let last = points[points.len() - 1];
            self.draw_line_thick_clipped(
                last[0], last[1], first[0], first[1], thickness, rgba, dashed, clip,
            );
        }
    }

    /// Pure-integer scanline even-odd polygon fill clipped to `clip`.
    pub fn fill_polygon_clipped(
        &mut self,
        points: &[[i32; 2]],
        rgba: [u8; 4],
        clip: [i32; 4],
    ) {
        self.polygon_runs(points, clip, |buf, x, y, w| buf.fill_rect_clipped(x, y, w, 1, rgba, clip));
    }

    /// Like [`fill_polygon_clipped`](Self::fill_polygon_clipped), with a color for each pixel.
    pub fn paint_polygon_clipped(
        &mut self,
        points: &[[i32; 2]],
        clip: [i32; 4],
        color: impl Fn(i32, i32) -> [u8; 4],
    ) {
        self.polygon_runs(points, clip, |buf, x, y, w| {
            for x in x..x + w {
                buf.fill_rect_clipped(x, y, 1, 1, color(x, y), clip);
            }
        });
    }

    fn polygon_runs(&mut self, points: &[[i32; 2]], clip: [i32; 4], mut run: impl FnMut(&mut Self, i32, i32, i32)) {
        if points.len() < 3 {
            return;
        }
        let mut min_y = i32::MAX;
        let mut max_y = i32::MIN;
        for p in points {
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
        let y0 = min_y.max(clip[1]).max(0);
        let y1 = max_y.min(clip[3].saturating_sub(1)).min(self.height as i32 - 1);
        if y1 < y0 {
            return;
        }
        let mut xs: Vec<i32> = Vec::with_capacity(points.len());
        let n = points.len();
        for py in y0..=y1 {
            xs.clear();
            let scan_y2 = py as i64 * 2 + 1;
            for i in 0..n {
                let p0 = points[i];
                let p1 = points[(i + 1) % n];
                let ay = p0[1] as i64 * 2;
                let by = p1[1] as i64 * 2;
                if (ay <= scan_y2 && by > scan_y2) || (by <= scan_y2 && ay > scan_y2) {
                    let dy = by - ay;
                    let num = (scan_y2 - ay) * (p1[0] as i64 - p0[0] as i64);
                    let ix = p0[0] as i64 + if dy > 0 {
                        (num + dy / 2) / dy
                    } else {
                        (num - dy.abs() / 2) / dy
                    };
                    xs.push(ix.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
                }
            }
            xs.sort_unstable();
            for pair in xs.chunks_exact(2) {
                let x_start = pair[0].max(clip[0]).max(0);
                let x_end = pair[1].min(clip[2]).min(self.width as i32);
                if x_end > x_start {
                    run(self, x_start, py, x_end - x_start);
                }
            }
        }
    }

    /// Pure-integer filled ellipse clipped to `clip`.
    pub fn fill_ellipse_clipped(
        &mut self,
        cx: i32,
        cy: i32,
        rx: i32,
        ry: i32,
        rgba: [u8; 4],
        clip: [i32; 4],
    ) {
        if rx <= 0 || ry <= 0 {
            return;
        }
        let pts = wp_core::ellipse_polygon_points(cx, cy, rx, ry, ellipse_corners(rx, ry));
        self.fill_polygon_clipped(&pts, rgba, clip);
    }

    /// Pure-integer stroked ellipse clipped to `clip`.
    pub fn stroke_ellipse_clipped(
        &mut self,
        cx: i32,
        cy: i32,
        rx: i32,
        ry: i32,
        thickness: i32,
        rgba: [u8; 4],
        clip: [i32; 4],
    ) {
        if rx <= 0 || ry <= 0 {
            return;
        }
        let pts = wp_core::ellipse_polygon_points(cx, cy, rx, ry, ellipse_corners(rx, ry));
        self.stroke_polyline_clipped(&pts, true, thickness, rgba, false, clip);
    }
}

#[inline]
fn checked_rgba_len(width: u32, height: u32) -> Option<usize> {
    let _ = i32::try_from(width).ok()?;
    let _ = i32::try_from(height).ok()?;
    let w = usize::try_from(width).ok()?;
    let h = usize::try_from(height).ok()?;
    let len = w.checked_mul(h)?.checked_mul(4)?;
    let _ = isize::try_from(len).ok()?;
    Some(len)
}

/// How far the pointed side of a chip of `h` rows is drawn in at `row`: 6 at the first and last row, one
/// less for each row towards the middle (WP 8.1, 18 rows).
#[inline]
pub(crate) fn reveal_chip_tip_inset(row: i32, h: i32) -> i32 {
    (h / 3 - row.min(h - 1 - row)).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_move_within_their_band_only() {
        let row = |b: &PixelBuffer, y: u32| b.get_pixel(1, y)[0];
        for dy in [-9, -3, -1, 0, 1, 4, 9, 30] {
            let mut b = PixelBuffer::new(3, 12);
            for y in 0..12 {
                b.fill_rect(0, y, 3, 1, [y as u8, 0, 0, 255]);
            }
            b.scroll_rows(2, 10, dy);
            for y in 0..12i32 {
                let from = y - dy;
                let moved = (2..10).contains(&y) && (2..10).contains(&from) && dy.abs() < 8;
                let want = if moved { from } else { y };
                assert_eq!(i32::from(row(&b, y as u32)), want, "row {y} moved by {dy}");
            }
        }
    }

    #[test]
    fn a_filled_rectangle_is_the_same_pixels_as_one_set_pixel_by_pixel() {
        let rects = [
            (0, 0, 40, 30),
            (3, 5, 9, 1),
            (7, 2, 1, 20),
            (38, 28, 10, 10),
            (0, 29, 40, 1),
            (39, 0, 1, 30),
            (5, 5, 0, 9),
            (5, 5, 9, 0),
            (60, 3, 4, 4),
            (3, 60, 4, 4),
            (u32::MAX, u32::MAX, 2, 2),
            (2, 2, u32::MAX, u32::MAX),
        ];
        for (i, (x, y, w, h)) in rects.into_iter().enumerate() {
            let colour = [i as u8 + 1, 200, 7 * i as u8, 255];
            let mut filled = PixelBuffer::new(40, 30);
            let mut set = PixelBuffer::new(40, 30);
            filled.clear([9, 9, 9, 255]);
            set.clear([9, 9, 9, 255]);
            filled.fill_rect(x, y, w, h, colour);
            for py in y.min(30)..y.saturating_add(h).min(30) {
                for px in x.min(40)..x.saturating_add(w).min(40) {
                    set.set_pixel(px, py, colour);
                }
            }
            assert!(filled.as_bytes() == set.as_bytes(), "rectangle {i}");
        }
    }
}
