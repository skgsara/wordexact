//! FreeType Type 1 (`.pfb`/`.afm`) font metric loader with deterministic flags.

use crate::RenderError;
use freetype::bitmap::PixelMode;
use freetype::face::LoadFlag;
use freetype::{Face, Library, RenderMode};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use wp_core::afm::{unicode_to_adobe_glyph_name, AfmMetrics};
use wp_core::export::{EmbeddedType1Font, FontEmbedProvider};
use wp_core::layout::{line_metrics_from_afm, FallbackMetrics, FontLineMetrics, FontMetricsProvider, FontStyle};

/// Deterministic monochrome load flags matching live WP 8.1 X11 1-bit rendering.
pub const MONO_LOAD_FLAGS: LoadFlag = LoadFlag::from_bits_truncate(
    LoadFlag::NO_AUTOHINT.bits() | LoadFlag::TARGET_MONO.bits() | LoadFlag::MONOCHROME.bits(),
);

/// Deterministic grayscale load flags (identical hinting rules across OSes).
pub const GRAY_LOAD_FLAGS: LoadFlag = LoadFlag::from_bits_truncate(
    LoadFlag::NO_AUTOHINT.bits() | LoadFlag::TARGET_NORMAL.bits(),
);

/// Locked default FreeType glyph load flags kept identical across macOS, Windows, and Linux.
pub const DETERMINISTIC_LOAD_FLAGS: LoadFlag =
    LoadFlag::from_bits_truncate(MONO_LOAD_FLAGS.bits() | LoadFlag::RENDER.bits());

/// Rasterization mode for glyphs in `wp-render`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RasterMode {
    /// 1-bit monochrome coverage (0 or 255), matching classic WP 8.1 X11 rendering.
    #[default]
    Monochrome,
    /// 8-bit antialiased grayscale coverage (0..=255) with fixed `NO_AUTOHINT` flags.
    Grayscale,
}

/// Owned, cached glyph bitmap ready for alpha-blending into `PixelBuffer`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RasterizedGlyph {
    pub width: u32,
    pub height: u32,
    pub bitmap_left: i32,
    pub bitmap_top: i32,
    /// Row-major coverage bytes (`width * height`), each `0..=255`.
    pub coverage: Vec<u8>,
}

/// Wrapper around a FreeType library handle for loading Corel Type 1 fonts.
pub struct FontEngine {
    library: Library,
}

impl FontEngine {
    /// Initialize FreeType.
    pub fn new() -> Result<Self, RenderError> {
        let library = Library::init()?;
        Ok(Self { library })
    }

    /// Load a Type 1 outline font (`.pfb`) and optionally attach its metrics (`.afm`).
    ///
    /// Note: `freetype-rs 0.39.0`'s `Face::attach_file(&str)` does not append a trailing NUL
    /// byte before calling C `FT_Attach_File`; this wrapper validates against interior NULs
    /// and passes an explicitly NUL-terminated path slice.
    pub fn load_type1_face(
        &self,
        pfb_path: &Path,
        afm_path: Option<&Path>,
    ) -> Result<Face, RenderError> {
        let face = self.library.new_face(pfb_path, 0)?;
        if let Some(afm) = afm_path {
            let afm_str = afm.to_str().ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("AFM font path is not valid UTF-8: {}", afm.display()),
                )
            })?;
            if afm_str.contains('\0') {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("AFM font path contains interior NUL: {}", afm.display()),
                )
                .into());
            }
            let nul_terminated = format!("{afm_str}\0");
            face.attach_file(&nul_terminated)?;
        }
        Ok(face)
    }
}

#[derive(Debug, Clone)]
struct FontEntry {
    pfb_path: PathBuf,
    afm_path: PathBuf,
    afm: AfmMetrics,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct GlyphCacheKey {
    pfb_path: PathBuf,
    size_50pt: u32,
    dpi: u32,
    mode: RasterMode,
    ch: char,
}

/// Discovers, indexes, measures, and deterministically rasterizes Type 1 (`.pfb`/`.afm`) fonts.
pub struct FontCatalog {
    engine: Option<FontEngine>,
    /// Keyed by `(lowercased_family, bold, italic)`.
    entries: BTreeMap<(String, bool, bool), FontEntry>,
    /// Keyed by lowercased `FontName`.
    by_font_name: BTreeMap<String, FontEntry>,
    default_family: Option<String>,
    face_cache: RefCell<HashMap<PathBuf, Face>>,
    glyph_cache: RefCell<HashMap<GlyphCacheKey, Option<RasterizedGlyph>>>,
    pfb_bytes_cache: RefCell<HashMap<PathBuf, Option<Vec<u8>>>>,
}

impl Default for FontCatalog {
    fn default() -> Self {
        Self::discover_default()
    }
}

impl FontCatalog {
    /// Empty catalog that uses pure-Rust `FallbackMetrics` with no disk font dependencies.
    pub fn empty() -> Self {
        Self {
            engine: FontEngine::new().ok(),
            entries: BTreeMap::new(),
            by_font_name: BTreeMap::new(),
            default_family: None,
            face_cache: RefCell::new(HashMap::new()),
            glyph_cache: RefCell::new(HashMap::new()),
            pfb_bytes_cache: RefCell::new(HashMap::new()),
        }
    }

    /// Build a font catalog by scanning the given directories for paired `.pfb`/`.afm` files.
    pub fn from_dirs(dirs: &[PathBuf]) -> Self {
        let mut catalog = Self::empty();
        for dir in dirs {
            catalog.scan_dir(dir);
        }
        catalog.choose_default_family();
        catalog
    }

    /// Discover Type 1 fonts from `WORDEXACT_FONT_DIR`, local `reference/wp81/`, or system X11 Type1.
    pub fn discover_default() -> Self {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Ok(env_dirs) = std::env::var("WORDEXACT_FONT_DIR") {
            let sep = if cfg!(windows) { ';' } else { ':' };
            for part in env_dirs.split(sep) {
                let p = PathBuf::from(part.trim());
                if p.is_dir() {
                    dirs.push(p);
                }
            }
        }

        // Prefer extracted Corel WP 8.1 fonts when available locally (never committed).
        let candidates = [
            PathBuf::from("reference/wp81/usr/X11R6/lib/X11/fonts/Type1"),
            PathBuf::from("reference/wp81/usr/lib/wp8/shlib10"),
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../reference/wp81/usr/X11R6/lib/X11/fonts/Type1"),
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../reference/wp81/usr/lib/wp8/shlib10"),
            PathBuf::from("/usr/share/fonts/X11/Type1"),
        ];
        for cand in candidates {
            if cand.is_dir() && !dirs.iter().any(|d| d == &cand) {
                dirs.push(cand);
            }
        }
        Self::from_dirs(&dirs)
    }

    /// Number of indexed `(family, bold, italic)` face variants.
    pub fn face_count(&self) -> usize {
        self.entries.len()
    }

    /// List all indexed family names (lowercased, deduplicated).
    pub fn families(&self) -> Vec<String> {
        let mut fams: Vec<String> = self.entries.keys().map(|(f, _, _)| f.clone()).collect();
        fams.dedup();
        fams
    }

    /// Return the resolved AFM `FontName` for a `FontStyle`, if a Type 1 face matches.
    pub fn resolved_font_name(&self, style: &FontStyle) -> Option<String> {
        self.resolve_entry(style).map(|e| e.afm.font_name.clone())
    }

    /// Recommended Reveal Codes UI font style (small crisp sans or monospace face).
    pub fn reveal_codes_style(&self) -> FontStyle {
        for cand in ["helve-wp", "bitstream charter", "courier-wp", "courier"] {
            if self.entries.keys().any(|(f, _, _)| f.contains(cand)) {
                return FontStyle {
                    family: cand.to_string(),
                    bold: false,
                    italic: false,
                    // 10.5pt -> ~13-14px tall at 100 DPI, matching live WP 8.1 Reveal Codes.
                    size_50pt: 525,
                };
            }
        }
        FontStyle {
            family: self
                .default_family
                .clone()
                .unwrap_or_else(|| wp_core::DEFAULT_FONT_FAMILY.to_string()),
            bold: false,
            italic: false,
            size_50pt: 525,
        }
    }

    /// Recommended font style for text labels inside Reveal Codes 3D beveled chips.
    pub fn chip_label_style(&self) -> FontStyle {
        let mut st = self.reveal_codes_style();
        st.size_50pt = 450; // 9pt crisp label fitting comfortably inside 18px chip height
        st
    }

    fn scan_dir(&mut self, dir: &Path) {
        let Ok(read_dir) = fs::read_dir(dir) else {
            return;
        };

        // Group `.pfb` and `.afm` files by lowercased stem, preferring lowercase filenames
        // when Corel packages unpack case-duplicate pairs (e.g., `GALIRDN.AFM` vs `galirdn.afm`).
        let mut pfbs: BTreeMap<String, PathBuf> = BTreeMap::new();
        let mut afms: BTreeMap<String, PathBuf> = BTreeMap::new();

        for entry in read_dir.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let stem_lo = stem.to_ascii_lowercase();
            let ext_lo = ext.to_ascii_lowercase();
            let is_lower = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == n.to_ascii_lowercase());

            match ext_lo.as_str() {
                "pfb" => {
                    if !pfbs.contains_key(&stem_lo) || is_lower {
                        pfbs.insert(stem_lo, path);
                    }
                }
                "afm" => {
                    if !afms.contains_key(&stem_lo) || is_lower {
                        afms.insert(stem_lo, path);
                    }
                }
                _ => {}
            }
        }

        for (stem, afm_path) in afms {
            let Some(pfb_path) = pfbs.get(&stem) else {
                continue;
            };
            let Ok(bytes) = fs::read(&afm_path) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let Ok(afm) = AfmMetrics::parse(&text) else {
                continue;
            };
            let bold = afm.is_bold();
            let italic = afm.is_italic();
            let entry = FontEntry {
                pfb_path: pfb_path.clone(),
                afm_path,
                afm,
            };
            let fam_key = entry.afm.family_name.to_ascii_lowercase();
            self.by_font_name
                .entry(entry.afm.font_name.to_ascii_lowercase())
                .or_insert_with(|| entry.clone());
            self.entries
                .entry((fam_key, bold, italic))
                .or_insert(entry);
        }
    }

    fn choose_default_family(&mut self) {
        for pref in ["roman-wp", "itc galliard", "bitstream charter", "courier-wp", "courier"] {
            if self.entries.keys().any(|(f, _, _)| f == pref) {
                self.default_family = Some(pref.to_string());
                return;
            }
        }
        self.default_family = self.entries.keys().next().map(|(f, _, _)| f.clone());
    }

    fn resolve_entry(&self, style: &FontStyle) -> Option<&FontEntry> {
        let raw = style.family.to_ascii_lowercase();
        if let Some(entry) = self.by_font_name.get(&raw) {
            if !style.bold && !style.italic {
                return Some(entry);
            }
        }

        for candidate in family_candidates(&raw) {
            if let Some(entry) = self.lookup_family(candidate, style.bold, style.italic) {
                return Some(entry);
            }
        }

        if let Some(def) = &self.default_family {
            if let Some(entry) = self.lookup_family(def, style.bold, style.italic) {
                return Some(entry);
            }
        }
        self.entries.values().next()
    }

    fn lookup_family(&self, family: &str, bold: bool, italic: bool) -> Option<&FontEntry> {
        let f = family.to_string();
        if let Some(e) = self.entries.get(&(f.clone(), bold, italic)) {
            return Some(e);
        }
        // Fallback chain preserving bold/italic intent as closely as possible.
        if bold && italic {
            if let Some(e) = self.entries.get(&(f.clone(), true, false)) {
                return Some(e);
            }
            if let Some(e) = self.entries.get(&(f.clone(), false, true)) {
                return Some(e);
            }
        } else if bold {
            if let Some(e) = self.entries.get(&(f.clone(), false, false)) {
                return Some(e);
            }
        } else if italic {
            if let Some(e) = self.entries.get(&(f.clone(), false, false)) {
                return Some(e);
            }
        }
        self.entries.get(&(f, false, false)).or_else(|| {
            self.entries
                .iter()
                .find(|((k, _, _), _)| k.contains(family))
                .map(|(_, v)| v)
        })
    }

    /// Rasterize a single glyph with deterministic FreeType flags and internal caching.
    pub fn rasterize_glyph(
        &self,
        style: &FontStyle,
        dpi: u32,
        mode: RasterMode,
        ch: char,
    ) -> Option<RasterizedGlyph> {
        let entry = self.resolve_entry(style)?;
        let key = GlyphCacheKey {
            pfb_path: entry.pfb_path.clone(),
            size_50pt: style.size_50pt,
            dpi,
            mode,
            ch,
        };
        if let Some(cached) = self.glyph_cache.borrow().get(&key) {
            return cached.clone();
        }

        let rendered = self.rasterize_uncached(entry, style, dpi, mode, ch);
        self.glyph_cache.borrow_mut().insert(key, rendered.clone());
        rendered
    }

    fn rasterize_uncached(
        &self,
        entry: &FontEntry,
        style: &FontStyle,
        dpi: u32,
        mode: RasterMode,
        ch: char,
    ) -> Option<RasterizedGlyph> {
        let engine = self.engine.as_ref()?;
        let mut faces = self.face_cache.borrow_mut();
        if !faces.contains_key(&entry.pfb_path) {
            let face = engine
                .load_type1_face(&entry.pfb_path, Some(&entry.afm_path))
                .or_else(|_| engine.load_type1_face(&entry.pfb_path, None))
                .ok()?;
            faces.insert(entry.pfb_path.clone(), face);
        }
        let face = faces.get(&entry.pfb_path)?;

        // Convert WP 1/50pt to FreeType 26.6 fixed-point points.
        let size_26_6 = ((style.size_50pt as i64 * 64 + 25) / 50).max(64) as isize;
        face.set_char_size(size_26_6, 0, dpi, dpi).ok()?;

        // Prefer Unicode cmap lookup, then fall back to Adobe glyph name lookup (Type 1 safe).
        let glyph_index = face
            .get_char_index(ch as usize)
            .filter(|&idx| idx != 0)
            .or_else(|| {
                unicode_to_adobe_glyph_name(ch)
                    .and_then(|name| face.get_name_index(name))
                    .filter(|&idx| idx != 0)
            })?;

        let (load_flags, render_mode) = match mode {
            RasterMode::Monochrome => (MONO_LOAD_FLAGS, RenderMode::Mono),
            RasterMode::Grayscale => (GRAY_LOAD_FLAGS, RenderMode::Normal),
        };
        face.load_glyph(glyph_index, load_flags).ok()?;
        let slot = face.glyph();
        slot.render_glyph(render_mode).ok()?;

        let bm = slot.bitmap();
        let w = bm.width().max(0) as u32;
        let h = bm.rows().max(0) as u32;
        let left = slot.bitmap_left();
        let top = slot.bitmap_top();
        let pitch = bm.pitch();
        let pitch_abs = pitch.unsigned_abs() as usize;
        let raw = bm.buffer();
        let mut coverage = vec![0u8; (w * h) as usize];

        if w > 0 && h > 0 && pitch_abs > 0 {
            let pixel_mode = bm.pixel_mode().ok()?;
            for row in 0..h as usize {
                let src_row = if pitch >= 0 {
                    row * pitch_abs
                } else {
                    (h as usize - 1 - row) * pitch_abs
                };
                match pixel_mode {
                    PixelMode::Mono => {
                        for col in 0..w as usize {
                            let byte_idx = src_row + (col >> 3);
                            if byte_idx < raw.len() {
                                let bit = (raw[byte_idx] >> (7 - (col & 7))) & 1;
                                coverage[row * w as usize + col] = if bit != 0 { 255 } else { 0 };
                            }
                        }
                    }
                    PixelMode::Gray => {
                        for col in 0..w as usize {
                            let byte_idx = src_row + col;
                            if byte_idx < raw.len() {
                                coverage[row * w as usize + col] = raw[byte_idx];
                            }
                        }
                    }
                    _ => return None,
                }
            }
        }

        Some(RasterizedGlyph {
            width: w,
            height: h,
            bitmap_left: left,
            bitmap_top: top,
            coverage,
        })
    }
}

impl FontMetricsProvider for FontCatalog {
    fn char_width_em(&self, style: &FontStyle, ch: char) -> i32 {
        match self.resolve_entry(style) {
            Some(entry) => entry.afm.char_width_em(ch),
            None => FallbackMetrics.char_width_em(style, ch),
        }
    }

    fn kern_em(&self, style: &FontStyle, left: char, right: char) -> i32 {
        match self.resolve_entry(style) {
            Some(entry) => entry.afm.kern_em(left, right),
            None => 0,
        }
    }

    fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32 {
        match self.resolve_entry(style) {
            Some(entry) => entry.afm.char_advance_wpu(ch, style.size_50pt),
            None => FallbackMetrics.char_advance_wpu(style, ch),
        }
    }

    fn kern_wpu(&self, style: &FontStyle, left: char, right: char) -> i32 {
        match self.resolve_entry(style) {
            Some(entry) => entry.afm.kern_wpu(left, right, style.size_50pt),
            None => 0,
        }
    }

    fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics {
        match self.resolve_entry(style) {
            Some(entry) => line_metrics_from_afm(&entry.afm, style.size_50pt),
            None => FallbackMetrics.line_metrics_wpu(style),
        }
    }
}

impl FontEmbedProvider for FontCatalog {
    fn resolve_type1_font(&self, style: &FontStyle) -> Option<EmbeddedType1Font> {
        let entry = self.resolve_entry(style)?;
        let mut cache = self.pfb_bytes_cache.borrow_mut();
        let bytes = if let Some(cached) = cache.get(&entry.pfb_path) {
            cached.clone()?
        } else {
            let loaded = fs::read(&entry.pfb_path).ok();
            cache.insert(entry.pfb_path.clone(), loaded.clone());
            loaded?
        };
        Some(EmbeddedType1Font {
            font_name: entry.afm.font_name.clone(),
            afm: entry.afm.clone(),
            pfb_bytes: bytes,
        })
    }
}

/// Clean-room WP 8.1 Desired Font (`0x55`) -> Corel Type 1 family substitution table.
///
/// Verified against live `xwp` (`"Times New Roman Regular"` -> `Roman-WP`;
/// `"Courier 10cpi"` -> `Courier-WP`; `"Helve-WP"` / `"Swiss 721"`).
fn family_candidates(raw_lower: &str) -> Vec<&str> {
    let trimmed = raw_lower.trim();
    let mut out = vec![trimmed];
    if trimmed.contains("times")
        || trimmed.contains("cg times")
        || trimmed.contains("roman-wp")
        || trimmed.contains("roman")
        || trimmed.contains("dutch")
    {
        out.extend(["roman-wp", "dutch 801", "dutch 823", "bitstream charter"]);
    } else if trimmed.contains("courier") {
        out.extend(["courier-wp", "courier 10 pitch", "courier"]);
    } else if trimmed.contains("helve")
        || trimmed.contains("arial")
        || trimmed.contains("swiss")
        || trimmed.contains("univers")
    {
        out.extend(["helve-wp", "swiss 721", "bitstream charter"]);
    } else if trimmed.contains("galliard") {
        out.extend(["itc galliard", "roman-wp", "bitstream charter"]);
    } else if trimmed.contains("symbol") {
        out.extend(["symbol"]);
    } else if trimmed.contains("garamond") {
        out.extend(["classical garamond", "roman-wp"]);
    } else if trimmed.contains("century") {
        out.extend(["century-wp", "century 725", "roman-wp"]);
    }
    out
}
