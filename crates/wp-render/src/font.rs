//! FreeType Type 1 (`.pfb`/`.afm`) font metric loader with lazy AFM indexing,
//! bounded face caching, and a packed 1-bit monochrome glyph LRU cache.

use crate::bundled_fonts::{self, BundledFace};
use crate::ft_ffi::{
    FtFace, FtLibrary, FT_LOAD_MONOCHROME, FT_LOAD_NO_AUTOHINT, FT_LOAD_RENDER,
    FT_LOAD_TARGET_MONO, FT_LOAD_TARGET_NORMAL, FT_PIXEL_MODE_GRAY_U8, FT_PIXEL_MODE_MONO_U8,
    FT_RENDER_MODE_MONO, FT_RENDER_MODE_NORMAL,
};
use crate::metrics_table::{variants, FaceWidths, MetricsTable};
use crate::RenderError;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::afm::{unicode_to_adobe_glyph_name, AfmHeader, AfmMetrics};
use wp_core::export::{EmbeddedType1Font, FontEmbedProvider};
use wp_core::font_choice::{LINE_PRINTER, PRINTER_COURIER, PRINTER_TIMES, PRINTER_UNIVERS};
use wp_core::layout::{
    line_metrics_from_afm, line_metrics_from_em, FaceMarks, FallbackMetrics, FontLineMetrics,
    FontMetricsProvider, FontName, FontStyle, OutputDevice,
};

/// Deterministic monochrome load flags matching live WP 8.1 X11 1-bit rendering.
pub const MONO_LOAD_FLAGS: i32 = FT_LOAD_NO_AUTOHINT | FT_LOAD_TARGET_MONO | FT_LOAD_MONOCHROME;

/// Deterministic grayscale load flags (identical hinting rules across OSes).
pub const GRAY_LOAD_FLAGS: i32 = FT_LOAD_NO_AUTOHINT | FT_LOAD_TARGET_NORMAL;

/// Locked default FreeType glyph load flags kept identical across macOS, Windows, and Linux.
pub const DETERMINISTIC_LOAD_FLAGS: i32 = MONO_LOAD_FLAGS | FT_LOAD_RENDER;

/// Maximum number of live FreeType `Face` handles retained concurrently.
const MAX_CACHED_FACES: usize = 8;

/// Maximum number of entries cached in `resolve_cache`.
const MAX_RESOLVE_CACHE: usize = 256;

/// Default maximum number of entries in the glyph LRU cache.
pub const DEFAULT_GLYPH_CACHE_MAX_ENTRIES: usize = 4096;

/// Default maximum approximate bitmap bytes in the glyph LRU cache (`512 KiB`).
pub const DEFAULT_GLYPH_CACHE_MAX_BYTES: usize = 512 * 1024;

/// Rasterization mode for glyphs in `wp-render`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RasterMode {
    /// 1-bit monochrome coverage (0 or 255), matching classic WP 8.1 X11 rendering.
    #[default]
    Monochrome,
    /// 8-bit antialiased grayscale coverage (0..=255) with fixed `NO_AUTOHINT` flags.
    Grayscale,
}

/// Owned, expanded glyph bitmap ready for alpha-blending into `PixelBuffer`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RasterizedGlyph {
    pub width: u32,
    pub height: u32,
    pub bitmap_left: i32,
    pub bitmap_top: i32,
    /// Row-major coverage bytes (`width * height`), each `0..=255`.
    pub coverage: Vec<u8>,
}

/// Compact glyph bitmap storage avoiding `8x` expansion for monochrome glyphs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GlyphPixels {
    /// MSB-first packed 1-bit rows (`row_stride = ceil(width / 8)`).
    Mono1Bit { row_stride: u16, bits: Box<[u8]> },
    /// 8-bit row-major grayscale coverage (`width * height`).
    Gray8(Box<[u8]>),
}

/// Cached glyph bitmap stored inside the bounded LRU cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CachedGlyph {
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) bitmap_left: i16,
    pub(crate) bitmap_top: i16,
    pub(crate) pixels: GlyphPixels,
}

impl CachedGlyph {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + match &self.pixels {
                GlyphPixels::Mono1Bit { bits, .. } => bits.len(),
                GlyphPixels::Gray8(bytes) => bytes.len(),
            }
    }

    fn to_rasterized(&self) -> RasterizedGlyph {
        let w = self.width as usize;
        let h = self.height as usize;
        let coverage = match &self.pixels {
            GlyphPixels::Mono1Bit { row_stride, bits } => {
                let rs = *row_stride as usize;
                let total = w.checked_mul(h).expect("glyph bitmap size overflow");
                let mut out = vec![0u8; total];
                for row in 0..h {
                    let src = row.checked_mul(rs).expect("glyph row offset overflow");
                    for col in 0..w {
                        if let Some(&b) = bits.get(src + (col >> 3)) {
                            if (b >> (7 - (col & 7))) & 1 != 0 {
                                out[row * w + col] = 255;
                            }
                        }
                    }
                }
                out
            }
            GlyphPixels::Gray8(bytes) => bytes.to_vec(),
        };
        RasterizedGlyph {
            width: self.width as u32,
            height: self.height as u32,
            bitmap_left: self.bitmap_left as i32,
            bitmap_top: self.bitmap_top as i32,
            coverage,
        }
    }
}

/// Runtime telemetry snapshot for `FontCatalog`'s bounded glyph LRU cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GlyphCacheStats {
    pub entries: usize,
    pub bytes: usize,
    pub max_entries: usize,
    pub max_bytes: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}

/// Wrapper around a FreeType library handle for loading Corel Type 1 fonts.
pub struct FontEngine {
    library: FtLibrary,
}

impl FontEngine {
    /// Initialize FreeType.
    pub fn new() -> Result<Self, RenderError> {
        let library = FtLibrary::init()?;
        Ok(Self { library })
    }

    /// Return the linked FreeType `(major, minor, patch)` version.
    pub fn freetype_version(&self) -> (i32, i32, i32) {
        self.library.version()
    }

    /// Load a Type 1 outline font (`.pfb`) and optionally attach its metrics (`.afm`).
    pub(crate) fn load_type1_face(
        &self,
        pfb_path: &Path,
        afm_path: Option<&Path>,
    ) -> Result<FtFace, RenderError> {
        let face = self.library.new_face(pfb_path, 0)?;
        if let Some(afm) = afm_path {
            face.attach_file(afm)?;
        }
        Ok(face)
    }
}

/// Where a font slot's outlines and metrics come from.
enum FontSource {
    Files { pfb: PathBuf, afm: PathBuf },
    Bundled(&'static BundledFace),
}

impl FontSource {
    fn load_face(&self, engine: &FontEngine) -> Result<FtFace, RenderError> {
        match self {
            Self::Files { pfb, afm } => engine
                .load_type1_face(pfb, Some(afm))
                .or_else(|_| engine.load_type1_face(pfb, None)),
            Self::Bundled(face) => engine.library.new_static_face(face.pfb),
        }
    }

    fn load_metrics(&self) -> Option<AfmMetrics> {
        match self {
            Self::Files { afm, .. } => {
                let bytes = fs::read(afm).ok()?;
                AfmMetrics::parse(&String::from_utf8_lossy(&bytes)).ok()
            }
            Self::Bundled(face) => face.metrics(),
        }
    }

    fn pfb_bytes(&self) -> Option<Vec<u8>> {
        match self {
            Self::Files { pfb, .. } => fs::read(pfb).ok(),
            Self::Bundled(face) => Some(face.pfb.to_vec()),
        }
    }
}

struct FontSlot {
    #[allow(dead_code)]
    header: AfmHeader,
    source: FontSource,
    /// Lazily loaded full AFM metrics (`None` = unparsed, `Some(None)` = parse failed).
    afm: RefCell<Option<Option<Rc<AfmMetrics>>>>,
}

impl FontSlot {
    fn metrics(&self) -> Option<Rc<AfmMetrics>> {
        let mut cell = self.afm.borrow_mut();
        if let Some(ref cached) = *cell {
            return cached.clone();
        }
        let parsed = self.source.load_metrics().map(Rc::new);
        *cell = Some(parsed.clone());
        parsed
    }

    fn is_loaded(&self) -> bool {
        self.afm.borrow().is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphCacheKey {
    slot_id: u32,
    size_50pt: u32,
    dpi: u16,
    mode: RasterMode,
    slanted: bool,
    /// Bold text of a font that has no bold version.
    smeared: bool,
    ch: char,
    /// Thousandths of a pixel per em across and up, for the letters of a picture.
    stretched: [u32; 2],
}

/// Below this many pixels per em WP 8.1's window draws bold letters of a face of one width twice.
const DOUBLED_BELOW_PPEM: u32 = 22;

const LRU_NONE: usize = usize::MAX;

struct LruNode {
    key: GlyphCacheKey,
    value: Option<CachedGlyph>,
    bytes: usize,
    prev: usize,
    next: usize,
}

/// Pure-Rust `O(1)` intrusive doubly-linked arena LRU bounded by both entry count and bytes.
struct BoundedGlyphLru {
    nodes: Vec<LruNode>,
    free: Vec<usize>,
    index: HashMap<GlyphCacheKey, usize>,
    head: usize,
    tail: usize,
    current_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl BoundedGlyphLru {
    fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            nodes: Vec::new(),
            free: Vec::new(),
            index: HashMap::new(),
            head: LRU_NONE,
            tail: LRU_NONE,
            current_bytes: 0,
            max_entries,
            max_bytes,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    fn unlink(&mut self, id: usize) {
        let prev = self.nodes[id].prev;
        let next = self.nodes[id].next;
        if prev != LRU_NONE {
            self.nodes[prev].next = next;
        } else if self.head == id {
            self.head = next;
        }
        if next != LRU_NONE {
            self.nodes[next].prev = prev;
        } else if self.tail == id {
            self.tail = prev;
        }
        self.nodes[id].prev = LRU_NONE;
        self.nodes[id].next = LRU_NONE;
    }

    fn push_front(&mut self, id: usize) {
        self.nodes[id].prev = LRU_NONE;
        self.nodes[id].next = self.head;
        if self.head != LRU_NONE {
            self.nodes[self.head].prev = id;
        } else {
            self.tail = id;
        }
        self.head = id;
    }

    fn touch(&mut self, id: usize) {
        if self.head != id {
            self.unlink(id);
            self.push_front(id);
        }
    }

    fn pop_tail(&mut self) -> bool {
        let id = self.tail;
        if id == LRU_NONE {
            return false;
        }
        self.unlink(id);
        let key = self.nodes[id].key;
        self.index.remove(&key);
        self.current_bytes = self.current_bytes.saturating_sub(self.nodes[id].bytes);
        self.nodes[id].value = None;
        self.nodes[id].bytes = 0;
        self.free.push(id);
        self.evictions = self.evictions.saturating_add(1);
        true
    }

    fn evict_to_limits(&mut self, incoming_bytes: usize, incoming_new_entry: bool) {
        let needed_entries = usize::from(incoming_new_entry);
        while !self.index.is_empty()
            && (self.index.len() + needed_entries > self.max_entries
                || self.current_bytes.saturating_add(incoming_bytes) > self.max_bytes)
        {
            if !self.pop_tail() {
                break;
            }
        }
    }

    fn get_hit(&mut self, key: &GlyphCacheKey) -> Option<Option<&CachedGlyph>> {
        let Some(&id) = self.index.get(key) else {
            self.misses = self.misses.saturating_add(1);
            return None;
        };
        self.hits = self.hits.saturating_add(1);
        self.touch(id);
        Some(self.nodes[id].value.as_ref())
    }

    fn insert(&mut self, key: GlyphCacheKey, value: Option<CachedGlyph>) {
        let bytes = value.as_ref().map_or(0, CachedGlyph::approx_bytes);
        if self.max_entries == 0 || bytes > self.max_bytes {
            return;
        }
        if let Some(&id) = self.index.get(&key) {
            let old_bytes = self.nodes[id].bytes;
            self.current_bytes = self.current_bytes.saturating_sub(old_bytes);
            self.nodes[id].value = value;
            self.nodes[id].bytes = bytes;
            self.current_bytes = self.current_bytes.saturating_add(bytes);
            self.touch(id);
            self.evict_to_limits(0, false);
            return;
        }

        self.evict_to_limits(bytes, true);
        let id = if let Some(recycled) = self.free.pop() {
            self.nodes[recycled] = LruNode {
                key,
                value,
                bytes,
                prev: LRU_NONE,
                next: LRU_NONE,
            };
            recycled
        } else {
            let new_id = self.nodes.len();
            self.nodes.push(LruNode {
                key,
                value,
                bytes,
                prev: LRU_NONE,
                next: LRU_NONE,
            });
            new_id
        };
        self.index.insert(key, id);
        self.current_bytes = self.current_bytes.saturating_add(bytes);
        self.push_front(id);
    }

    fn set_limits(&mut self, max_entries: usize, max_bytes: usize) {
        self.max_entries = max_entries;
        self.max_bytes = max_bytes;
        self.evict_to_limits(0, false);
    }

    fn stats(&self) -> GlyphCacheStats {
        GlyphCacheStats {
            entries: self.index.len(),
            bytes: self.current_bytes,
            max_entries: self.max_entries,
            max_bytes: self.max_bytes,
            hits: self.hits,
            misses: self.misses,
            evictions: self.evictions,
        }
    }
}

/// Discovers, lazily measures, and deterministically rasterizes Type 1 (`.pfb`/`.afm`) fonts.
pub struct FontCatalog {
    /// Bounded LRU of live FreeType `FtFace` handles (`MAX_CACHED_FACES`).
    /// Declared before `engine` as defense-in-depth drop ordering alongside `Rc<FtLibraryInner>`.
    face_cache: RefCell<Vec<(usize, FtFace)>>,
    engine: Option<FontEngine>,
    /// Flat indexed font slots with lazily parsed full `AfmMetrics`.
    slots: Vec<FontSlot>,
    /// Keyed by `(lowercased_family, bold, italic)` -> `slot_id`.
    entries: BTreeMap<(String, bool, bool), usize>,
    /// Keyed by lowercased `FontName` -> `slot_id`.
    by_font_name: BTreeMap<String, usize>,
    /// Keyed by lowercased `FullName` -> `slot_id`.
    by_full_name: BTreeMap<String, usize>,
    /// First slot of the bundled fonts, which follow those found on disk.
    first_bundled: usize,
    /// Widths used instead of those of the drawing font.
    metrics_table: MetricsTable,
    /// Deterministically sorted Corel `WP-*` / `Symbol` fallback slot IDs for missing non-ASCII glyphs.
    fallback_slots: Vec<usize>,
    default_family: Option<String>,
    /// `true` when no font was found on disk and the slots are `bundled_fonts::FACES`.
    uses_bundled: bool,
    /// Single-entry MRU lookup cache for consecutive identical `FontStyle` queries.
    last_resolve: RefCell<Option<(FontName, bool, bool, Option<usize>)>>,
    last_line: std::cell::Cell<Option<(FontStyle, OutputDevice, FontLineMetrics)>>,
    /// Metrics of the fonts of a PostScript printer, by index in `bundled_fonts::FACES`.
    core_fonts: RefCell<HashMap<usize, Option<Rc<AfmMetrics>>>>,
    /// Bounded `(family, bold, italic) -> Option<slot_id>` cache.
    resolve_cache: RefCell<HashMap<(FontName, bool, bool), Option<usize>>>,
    /// Bounded `O(1)` packed glyph bitmap LRU cache.
    glyph_cache: RefCell<BoundedGlyphLru>,
    /// Draw monochrome glyphs of Type 1 fonts with `crate::t1` (WP 8.1's rasterizer after
    /// note 29). On by default; `WORDEXACT_RASTERIZER=freetype` turns it off. FreeType still
    /// draws what `crate::t1` cannot: other font formats, glyphs a Type 1 font lacks, grey
    /// glyphs and sizes above 400 pixels per em.
    wp_rasterizer: std::cell::Cell<bool>,
    /// Fonts parsed for `crate::t1`, by slot (`None` = not a readable Type 1 font).
    t1_fonts: RefCell<HashMap<usize, Option<Rc<crate::t1::Font>>>>,
}

/// Environment variable that chooses the rasterizer of monochrome Type 1 glyphs: `freetype`
/// for FreeType, anything else (or unset) for `crate::t1`.
pub const WP_RASTERIZER_ENV: &str = "WORDEXACT_RASTERIZER";

/// Whether `crate::t1` draws monochrome Type 1 glyphs, given the value of `WP_RASTERIZER_ENV`.
fn wp_rasterizer_chosen(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.trim().eq_ignore_ascii_case("freetype"))
}

/// Parsed fonts kept for `crate::t1`.
const MAX_T1_FONTS: usize = 16;

impl Default for FontCatalog {
    fn default() -> Self {
        Self::discover_default()
    }
}

impl FontCatalog {
    /// Empty catalog (not even the bundled fonts) that uses pure-Rust `FallbackMetrics` with no disk font dependencies.
    pub fn empty() -> Self {
        Self {
            face_cache: RefCell::new(Vec::with_capacity(MAX_CACHED_FACES)),
            engine: FontEngine::new().ok(),
            slots: Vec::new(),
            entries: BTreeMap::new(),
            by_font_name: BTreeMap::new(),
            by_full_name: BTreeMap::new(),
            first_bundled: 0,
            metrics_table: MetricsTable::default(),
            fallback_slots: Vec::new(),
            default_family: None,
            uses_bundled: false,
            last_resolve: RefCell::new(None),
            last_line: Default::default(),
            core_fonts: Default::default(),
            resolve_cache: RefCell::new(HashMap::new()),
            glyph_cache: RefCell::new(BoundedGlyphLru::new(
                DEFAULT_GLYPH_CACHE_MAX_ENTRIES,
                DEFAULT_GLYPH_CACHE_MAX_BYTES,
            )),
            wp_rasterizer: std::cell::Cell::new(wp_rasterizer_chosen(std::env::var(WP_RASTERIZER_ENV).ok().as_deref())),
            t1_fonts: RefCell::new(HashMap::new()),
        }
    }

    /// Whether monochrome glyphs of Type 1 fonts are drawn with `crate::t1`.
    pub fn uses_wp_rasterizer(&self) -> bool {
        self.wp_rasterizer.get()
    }

    /// Choose between `crate::t1` and FreeType for monochrome glyphs; cached glyphs are dropped.
    pub fn set_wp_rasterizer(&self, on: bool) {
        if self.wp_rasterizer.replace(on) != on {
            let (entries, bytes) = {
                let cache = self.glyph_cache.borrow();
                (cache.max_entries, cache.max_bytes)
            };
            *self.glyph_cache.borrow_mut() = BoundedGlyphLru::new(entries, bytes);
        }
    }

    /// The glyph from `crate::t1`, or `None` where that rasterizer does not apply: the font is
    /// not Type 1, has no such glyph, or the size is above 400 pixels per em.
    fn rasterize_t1(&self, slot_id: usize, style: &FontStyle, dpi: u32, ch: char) -> Option<CachedGlyph> {
        let (font, name, ppem) = self.t1_glyph(slot_id, style.size_50pt, dpi, ch)?;
        let (slanted, smeared) = self.synthetic(slot_id, style, ch);
        let glyph = crate::t1::SizedFont::new(&font, ppem, slanted)?.rasterize(&name)?;
        if smeared {
            return mono_glyph(&crate::t1::synth::smear_bold(&glyph));
        }
        // Small bold letters of a face of one width are drawn twice, a pixel apart (live: 10 to 15.5 point, not 16 to 20;
        // the bold faces with other widths from 6 point on are not).
        if style.bold && !slanted && ppem < DOUBLED_BELOW_PPEM && self.slots[slot_id].header.is_bold() && self.is_fixed_pitch(style) {
            return mono_glyph(&glyph.union(&glyph, -1, 0));
        }
        mono_glyph(&glyph)
    }

    /// The glyph of text with the Outline attribute: a line one pixel thick along its contours, as in
    /// WP 8.1's window. `None` where `crate::t1` does not apply.
    pub(crate) fn contour_glyph(&self, style: &FontStyle, dpi: u32, ch: char) -> Option<CachedGlyph> {
        let slot_id = self.resolve_slot(style)?;
        let (font, name, _) = self.t1_glyph(slot_id, style.size_50pt, dpi, ch)?;
        // 95 % of the size in WPU, and only the whole pixels of it. The room left of the letter counts twice.
        let size_wpu = (u64::from(style.size_50pt) + 1) / 3;
        let ppem = u32::try_from((size_wpu * 95 + 50) / 100 * u64::from(dpi) / 1200).ok()?;
        let sized = crate::t1::SizedFont::new(&font, ppem, self.is_slanted(slot_id, style))?;
        let mut line = sized.contour(&name)?;
        line.left = line.left.saturating_mul(2);
        mono_glyph(&line)
    }

    /// A letter of a picture, which is drawn at the exact size the picture gives it: `em` thousandths of a pixel
    /// per em across and up. `f` gets the bitmap. `None` for what only the other ways to draw can show.
    pub(crate) fn with_picture_glyph<R>(&self, style: &FontStyle, em: [u32; 2], ch: char, f: impl FnOnce(&CachedGlyph) -> R) -> Option<R> {
        let slot_id = self.resolve_slot(style).filter(|&id| !self.is_slanted(id, style))?;
        let key = GlyphCacheKey {
            slot_id: u32::try_from(slot_id).ok()?, size_50pt: 0, dpi: 0, mode: RasterMode::Monochrome, slanted: false, smeared: false, ch, stretched: em,
        };
        if let Some(hit) = self.glyph_cache.borrow_mut().get_hit(&key) {
            return hit.map(f);
        }
        let draw = || {
            let (font, name, _) = self.t1_glyph(slot_id, 600, 100, ch)?;
            mono_glyph(&crate::t1::SizedFont::stretched(&font, em[0], em[1])?.rasterize(&name)?)
        };
        let drawn = draw();
        let result = drawn.as_ref().map(f);
        self.glyph_cache.borrow_mut().insert(key, drawn);
        result
    }

    /// The line around such a letter.
    pub(crate) fn picture_contour(&self, style: &FontStyle, em: [u32; 2], ch: char) -> Option<CachedGlyph> {
        let (font, name, _) = self.t1_glyph(self.resolve_slot(style)?, 600, 100, ch)?;
        mono_glyph(&crate::t1::SizedFont::stretched(&font, em[0], em[1])?.contour(&name)?)
    }

    /// What `crate::t1` needs for a character: the font, the name of the glyph and the pixels per em.
    fn t1_glyph(&self, slot_id: usize, size_50pt: u32, dpi: u32, ch: char) -> Option<(Rc<crate::t1::Font>, String, u32)> {
        use crate::t1;
        let ppem = t1::hints::Scale::ppem_for(size_50pt, dpi);
        if ppem == 0 || ppem > t1::MAX_PPEM {
            return None;
        }
        if let Some((font, name)) = self.symbol_glyph(ch) {
            return Some((font, name, ppem));
        }
        // WP's symbol fonts are upright and regular, whatever the text is: so is the face that stands in for them.
        let symbol = || crate::symbols::symbol(ch).filter(|_| self.first_bundled < self.slots.len());
        let like_wp = symbol().and_then(|_| self.glyph_in(self.first_bundled, ch));
        let (font, name) = like_wp.or_else(|| self.glyph_in(slot_id, ch)).or_else(|| self.stand_in_glyph(slot_id, ch))?;
        Some((font, name, ppem))
    }

    /// A character the font of the text does not have, from the free face nearest to that font or the one with serifs.
    fn stand_in_glyph(&self, slot_id: usize, ch: char) -> Option<(Rc<crate::t1::Font>, String)> {
        if ch.is_ascii() || self.first_bundled >= self.slots.len() {
            return None;
        }
        let header = &self.slots[slot_id].header;
        let style = FontStyle { family: header.font_name.as_str().into(), bold: header.is_bold(), italic: header.is_italic(), ..FontStyle::default() };
        let near = self.first_bundled + bundled_fonts::face_index(&style);
        self.glyph_in(near, ch).or_else(|| self.glyph_in(self.first_bundled, ch))
    }

    /// The glyph of a character in the font of a slot.
    fn glyph_in(&self, slot_id: usize, ch: char) -> Option<(Rc<crate::t1::Font>, String)> {
        let font = self.t1_font(slot_id)?;
        // WP's names for the two ASCII quotes are those of Adobe's StandardEncoding.
        let wp_name = match ch {
            '\'' => Some("quoteright"),
            '`' => Some("quoteleft"),
            '∙' => Some("bullet"),
            _ => None,
        };
        let name = wp_name
            .filter(|n| font.charstrings.contains_key(*n))
            .or_else(|| unicode_to_adobe_glyph_name(ch).filter(|n| font.charstrings.contains_key(*n)))
            .or_else(|| bundled_fonts::extra_glyph_name(ch).filter(|n| font.charstrings.contains_key(*n)))?;
        Some((font, name.to_string()))
    }

    fn t1_font(&self, slot_id: usize) -> Option<Rc<crate::t1::Font>> {
        {
            let mut fonts = self.t1_fonts.borrow_mut();
            if !fonts.contains_key(&slot_id) {
                if fonts.len() >= MAX_T1_FONTS {
                    fonts.clear();
                }
                let parsed = self.slots[slot_id].source.pfb_bytes().and_then(|b| crate::t1::Font::parse(&b)).map(Rc::new);
                fonts.insert(slot_id, parsed);
            }
            fonts.get(&slot_id).cloned().flatten()
        }
    }

    /// A character from WP's own symbol fonts, where they are installed: the font and the name of the glyph.
    /// The place in the font follows from the number in WP's set.
    fn symbol_glyph(&self, ch: char) -> Option<(Rc<crate::t1::Font>, String)> {
        let symbol = crate::symbols::symbol(ch)?;
        let (name, first) = match symbol.set {
            1 => ("wp-romanmultinational", 1),
            2 => ("wp-phonetic", 1),
            3 => ("wp-boxdrawing", 1),
            4 => ("wp-typographicsymbols", 1),
            5 => ("wp-iconicsymbols", 1),
            6 => ("wp-math", 1),
            7 => ("wp-mathextended", 0),
            8 => ("wp-greekcentury", 0),
            9 => ("wp-hebrewdavid", 0),
            _ => ("wp-cyrillicroman", 1),
        };
        let font = self.t1_font(*self.by_font_name.get(name)?)?;
        let glyph = font.encoding.get(usize::from(symbol.number) + first)?.clone()?;
        font.charstrings.contains_key(&glyph).then_some((font, glyph))
    }

    /// Return the linked FreeType `(major, minor, patch)` version, if initialized.
    pub fn freetype_version(&self) -> Option<(i32, i32, i32)> {
        self.engine.as_ref().map(FontEngine::freetype_version)
    }

    /// Build a font catalog by scanning the given directories for paired `.pfb`/`.afm` files,
    /// falling back to the fonts bundled in the binary when the directories hold none.
    ///
    /// Parses only lightweight AFM headers during startup; full character/kerning metrics are
    /// loaded lazily on first use of each resolved font face.
    pub fn from_dirs(dirs: &[PathBuf]) -> Self {
        let mut catalog = Self::empty();
        for dir in dirs {
            catalog.scan_dir(dir);
        }
        catalog.uses_bundled = catalog.slots.is_empty();
        catalog.choose_default_family();
        catalog.build_fallback_slots();
        catalog.add_bundled_faces();
        catalog
    }

    /// Index the bundled fallback faces, keeping slot order equal to `bundled_fonts::FACES`.
    fn add_bundled_faces(&mut self) {
        self.first_bundled = self.slots.len();
        for face in &bundled_fonts::FACES {
            let header = face.header().expect("bundled AFM header is valid");
            self.add_slot(header, FontSource::Bundled(face));
        }
    }

    /// Whether text is drawn with the bundled fallback fonts because none were found on disk.
    pub fn uses_bundled_fonts(&self) -> bool {
        self.uses_bundled
    }

    /// Discover Type 1 fonts from `WORDEXACT_FONT_DIR`, local `reference/wp81/`, or system X11
    /// Type1, falling back to the bundled fonts.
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
            PathBuf::from("/usr/share/fonts/X11/Type1"),
        ];
        for cand in candidates {
            if cand.is_dir() && !dirs.iter().any(|d| d == &cand) {
                dirs.push(cand);
            }
        }
        let mut catalog = Self::from_dirs(&dirs);
        catalog.metrics_table = MetricsTable::discover();
        catalog
    }

    /// Number of indexed `(family, bold, italic)` face variants.
    pub fn face_count(&self) -> usize {
        self.entries.len()
    }

    /// Number of font slots whose full `.afm` metrics have been lazily parsed so far.
    pub fn loaded_afm_count(&self) -> usize {
        self.slots.iter().filter(|s| s.is_loaded()).count()
    }

    /// Number of currently open FreeType `Face` handles in the bounded face LRU.
    pub fn face_cache_len(&self) -> usize {
        self.face_cache.borrow().len()
    }

    /// Return current statistics for the bounded glyph LRU cache.
    pub fn glyph_cache_stats(&self) -> GlyphCacheStats {
        self.glyph_cache.borrow().stats()
    }

    /// Override the glyph LRU cache entry and byte caps (evicting excess entries immediately).
    pub fn set_glyph_cache_limits(&self, max_entries: usize, max_bytes: usize) {
        self.glyph_cache
            .borrow_mut()
            .set_limits(max_entries, max_bytes);
    }

    /// List all indexed family names (lowercased, deduplicated).
    pub fn families(&self) -> Vec<String> {
        let mut fams: Vec<String> = self.entries.keys().map(|(f, _, _)| f.clone()).collect();
        fams.dedup();
        fams
    }

    /// Return the resolved AFM `FontName` for a `FontStyle`, if a Type 1 face matches.
    pub fn resolved_font_name(&self, style: &FontStyle) -> Option<String> {
        let slot_id = self.resolve_slot(style)?;
        Some(self.slots[slot_id].header.font_name.clone())
    }

    /// The font of the Reveal Codes pane.
    pub fn reveal_codes_style(&self) -> FontStyle {
        // Helvetica as in WP: its own where it is installed, else the free one, also where other fonts are found.
        let has_own = !self.uses_bundled && self.entries.keys().any(|(f, _, _)| f.contains("helve-wp"));
        let family = if has_own { "helve-wp" } else { bundled_fonts::SANS_FAMILY };
        FontStyle { family: family.into(), bold: false, italic: false, size_50pt: REVEAL_CODES_SIZE_50PT }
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
            let Ok(file) = File::open(&afm_path) else {
                continue;
            };
            let reader = BufReader::with_capacity(1024, file);
            let Ok(header) = AfmMetrics::parse_header_from_reader(reader) else {
                continue;
            };
            self.add_slot(
                header,
                FontSource::Files {
                    pfb: pfb_path.clone(),
                    afm: afm_path,
                },
            );
        }
    }

    /// Index one font unless its name and `(family, bold, italic)` variant are already present.
    fn add_slot(&mut self, header: AfmHeader, source: FontSource) {
        let bold = header.is_bold();
        let italic = header.is_italic();
        let fn_key = header.font_name.to_ascii_lowercase();
        let fam_key = header.family_name.to_ascii_lowercase();
        let full_key = header.full_name.to_ascii_lowercase();
        if self.by_font_name.contains_key(&fn_key)
            && self.entries.contains_key(&(fam_key.clone(), bold, italic))
        {
            return;
        }
        let slot_id = self.slots.len();
        self.slots.push(FontSlot {
            header,
            source,
            afm: RefCell::new(None),
        });
        self.by_font_name.entry(fn_key).or_insert(slot_id);
        self.by_full_name.entry(full_key).or_insert(slot_id);
        self.entries
            .entry((fam_key, bold, italic))
            .or_insert(slot_id);
    }

    fn choose_default_family(&mut self) {
        if self.entries.keys().any(|(f, _, _)| f == "roman-wp") {
            self.default_family = Some("roman-wp".to_string());
        }
    }

    fn build_fallback_slots(&mut self) {
        let mut cands: Vec<(String, usize)> = Vec::new();
        for (slot_id, slot) in self.slots.iter().enumerate() {
            let fam = slot.header.family_name.to_ascii_lowercase();
            let fname = slot.header.font_name.to_ascii_lowercase();
            let is_wp_fallback = fam.starts_with("wp ")
                || fam.starts_with("wp-")
                || fname.starts_with("wp ")
                || fname.starts_with("wp-")
                || fam == "symbol-wp"
                || fam == "symbol"
                || fname == "symbol-wp"
                || fname == "symbol"
                || fname.contains("boxdrawing")
                || fname.contains("iconic")
                || fname.contains("math")
                || fname.contains("greek");
            if is_wp_fallback {
                cands.push((fname, slot_id));
            }
        }
        cands.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        self.fallback_slots = cands.into_iter().map(|(_, id)| id).collect();
    }

    fn resolve_slot(&self, style: &FontStyle) -> Option<usize> {
        if let Some((ref fam, b, it, res)) = *self.last_resolve.borrow() {
            if b == style.bold && it == style.italic && fam == &style.family {
                return res;
            }
        }
        if let Some(&cached) =
            self.resolve_cache
                .borrow()
                .get(&(style.family, style.bold, style.italic))
        {
            *self.last_resolve.borrow_mut() =
                Some((style.family, style.bold, style.italic, cached));
            return cached;
        }

        let resolved = self.resolve_slot_uncached(style);
        {
            let mut rc = self.resolve_cache.borrow_mut();
            if rc.len() >= MAX_RESOLVE_CACHE {
                rc.clear();
            }
            rc.insert((style.family, style.bold, style.italic), resolved);
        }
        *self.last_resolve.borrow_mut() = Some((style.family, style.bold, style.italic, resolved));
        resolved
    }

    fn resolve_slot_uncached(&self, style: &FontStyle) -> Option<usize> {
        if self.uses_bundled {
            // The bundled families' own names first; anything else gets the closest stand-in.
            let own = (style.family.to_ascii_lowercase(), style.bold, style.italic);
            return self
                .entries
                .get(&own)
                .copied()
                .or_else(|| Some(self.first_bundled + bundled_fonts::face_index(style)));
        }
        let raw = style.family.to_ascii_lowercase();
        if let Some(&slot_id) = self.by_font_name.get(&raw) {
            if !style.bold && !style.italic {
                return Some(slot_id);
            }
        }

        if self.by_full_name.contains_key(&raw) {
            let mut names = variants(&raw, style.bold, style.italic);
            return names.find_map(|name| self.by_full_name.get(&name).copied());
        }

        let bold = style.bold || raw.contains("bold");
        let italic = style.italic || raw.contains("italic") || raw.contains("oblique");
        for candidate in family_candidates(&raw) {
            if let Some(slot_id) = self.lookup_family_slot(candidate, bold, italic) {
                return Some(slot_id);
            }
        }

        // An unknown face without serifs is not drawn with the default one.
        let stand_in = bundled_fonts::face_index(style);
        if bundled_fonts::is_serif(stand_in) {
            if let Some(def) = &self.default_family {
                if let Some(slot_id) = self.lookup_family_slot(def, bold, italic) {
                    return Some(slot_id);
                }
            }
        }
        (!self.slots.is_empty()).then_some(self.first_bundled + stand_in)
    }

    fn lookup_family_slot(&self, family: &str, bold: bool, italic: bool) -> Option<usize> {
        let f = family.to_string();
        if let Some(&id) = self.entries.get(&(f.clone(), bold, italic)) {
            return Some(id);
        }
        // Fallback chain preserving bold/italic intent as closely as possible.
        if bold && italic {
            if let Some(&id) = self.entries.get(&(f.clone(), true, false)) {
                return Some(id);
            }
            if let Some(&id) = self.entries.get(&(f.clone(), false, true)) {
                return Some(id);
            }
        } else if bold || italic {
            if let Some(&id) = self.entries.get(&(f.clone(), false, false)) {
                return Some(id);
            }
        }
        self.entries.get(&(f, false, false)).copied().or_else(|| {
            self.entries
                .iter()
                .find(|((k, _, _), _)| k.contains(family))
                .map(|(_, &v)| v)
        })
    }

    /// Whether WP 8.1 slants the letters: the text is italic and its font has no italic version.
    fn is_slanted(&self, slot_id: usize, style: &FontStyle) -> bool {
        style.italic && !self.slots[slot_id].header.is_italic()
    }

    /// Whether the letters of `style` are thickened, as its font has no bold version.
    pub(crate) fn is_smeared(&self, style: &FontStyle, ch: char) -> bool {
        style.bold && self.resolve_slot(style).is_some_and(|slot| self.synthetic(slot, style, ch).1)
    }

    /// Whether WP 8.1's window slants a character and whether it thickens it: the text is italic or bold and the
    /// font of the character has no such version. The symbol fonts have only upright regular ones.
    fn synthetic(&self, slot_id: usize, style: &FontStyle, ch: char) -> (bool, bool) {
        if crate::symbols::symbol(ch).is_some() {
            return (style.italic, style.bold);
        }
        (self.is_slanted(slot_id, style), style.bold && !self.slots[slot_id].header.is_bold())
    }

    fn metrics_for(&self, style: &FontStyle) -> Option<Rc<AfmMetrics>> {
        if is_postscript_font(style) {
            let index = bundled_fonts::face_index(style);
            let mut fonts = self.core_fonts.borrow_mut();
            return fonts.entry(index).or_insert_with(|| bundled_fonts::FACES[index].metrics().map(Rc::new)).clone();
        }
        let slot_id = self.resolve_slot(style)?;
        self.slots[slot_id].metrics()
    }

    fn line_metrics_uncached(&self, style: &FontStyle) -> FontLineMetrics {
        let Some(afm) = self.metrics_for(style) else {
            return FallbackMetrics.line_metrics_wpu(style);
        };
        // Attributes do not move the baseline of a face: only its own measures count.
        let table = self.table_face(&FontStyle { bold: false, italic: false, ..*style });
        let vertical = printer_vertical(style).or_else(|| table.as_ref().and_then(|face| face.vertical));
        if vertical.is_none() && table.is_none() {
            return line_metrics_from_afm(&afm, style.size_50pt);
        }
        let (cap, depth) = vertical.unwrap_or((afm.cap_height, afm.descender.abs()));
        line_metrics_from_em(
            style.size_50pt,
            cap,
            -depth,
            afm.x_height,
            afm.underline_position,
            afm.underline_thickness,
            self.is_fixed_pitch(style),
        )
    }

    /// Ascents for the baseline row in the window: of the face `style` is laid out with and of that its letters
    /// come from. The attributes bold and italic do not count, but the faces they bring for a printer's font do. Unlike
    /// in the layout, a face of one width counts by its own measures.
    pub(crate) fn ascents(&self, style: &FontStyle) -> [i32; 2] {
        let of = |style: &FontStyle| {
            let marks = printer_vertical(style).or_else(|| self.table_face(style).and_then(|face| face.vertical));
            let marks = marks.or_else(|| self.metrics_for(style).map(|afm| (afm.cap_height, afm.descender.abs())));
            crate::baseline::ascent(style.size_50pt, marks.unwrap_or((662, 210)), self.is_fixed_pitch(style))
        };
        let own = match times_marks(style) {
            Some(marks) => crate::baseline::ascent(style.size_50pt, marks, false),
            None => of(&line_face(style)),
        };
        [own, screen_style(style).map_or(own, |drawn| of(&drawn))]
    }

    /// Widths and line height of a style that do not come from the font it is drawn with.
    fn table_face(&self, style: &FontStyle) -> Option<Rc<FaceWidths>> {
        if is_postscript_font(style) {
            return None;
        }
        self.metrics_table.face(style)
    }

    /// Borrow a cached compact glyph bitmap directly without expanding 1-bit glyphs.
    pub(crate) fn with_cached_glyph<R>(
        &self,
        style: &FontStyle,
        dpi: u32,
        mode: RasterMode,
        ch: char,
        f: impl FnOnce(&CachedGlyph) -> R,
    ) -> Option<R> {
        let primary_slot = self.resolve_slot(style);
        let cache_slot_id = match primary_slot {
            Some(slot_id) => u32::try_from(slot_id).ok()?,
            None if !ch.is_ascii() => u32::MAX,
            None => return None,
        };
        let (slanted, smeared) = match primary_slot {
            Some(slot_id) => self.synthetic(slot_id, style, ch),
            None => (style.italic, style.bold),
        };
        let key = GlyphCacheKey {
            slot_id: cache_slot_id,
            size_50pt: style.size_50pt,
            dpi: dpi.min(u16::MAX as u32) as u16,
            mode,
            slanted,
            smeared,
            ch,
            stretched: [0; 2],
        };
        {
            let mut cache = self.glyph_cache.borrow_mut();
            if let Some(hit) = cache.get_hit(&key) {
                return hit.map(f);
            }
        }

        let rendered = match primary_slot {
            Some(slot_id) => self.rasterize_uncached_compact(slot_id, style, dpi, mode, ch),
            None => procedural_to_cached(ch, style, dpi, mode),
        };
        let result = rendered.as_ref().map(f);
        self.glyph_cache.borrow_mut().insert(key, rendered);
        result
    }

    /// Rasterize a single glyph with deterministic FreeType flags and bounded LRU caching.
    pub fn rasterize_glyph(
        &self,
        style: &FontStyle,
        dpi: u32,
        mode: RasterMode,
        ch: char,
    ) -> Option<RasterizedGlyph> {
        self.with_cached_glyph(style, dpi, mode, ch, CachedGlyph::to_rasterized)
    }

    fn rasterize_from_slot_compact(
        engine: &FontEngine,
        slots: &[FontSlot],
        faces: &mut Vec<(usize, FtFace)>,
        slot_id: usize,
        size_50pt: u32,
        dpi: u32,
        mode: RasterMode,
        slanted: bool,
        ch: char,
    ) -> Option<CachedGlyph> {
        let slot_entry = &slots[slot_id];
        let face_pos = faces.iter().position(|(id, _)| *id == slot_id);
        let idx = if let Some(pos) = face_pos {
            if pos != 0 {
                faces[..=pos].rotate_right(1);
            }
            0
        } else {
            let face = slot_entry.source.load_face(engine).ok()?;
            if faces.len() >= MAX_CACHED_FACES {
                faces.pop();
            }
            faces.insert(0, (slot_id, face));
            0
        };
        let face = &faces[idx].1;

        // Convert WP 1/50pt to FreeType 26.6 fixed-point points safely across LP64/LLP64/ILP32.
        let size_26_6 = FtFace::clamp_size_26_6(size_50pt);
        face.set_char_size(size_26_6, 0, dpi, dpi).ok()?;

        // Prefer Unicode cmap lookup, then fall back to Adobe glyph name lookup (Type 1 safe).
        let glyph_index = face.get_char_index(ch).or_else(|| {
            unicode_to_adobe_glyph_name(ch).and_then(|name| face.get_name_index(name))
        });
        let glyph_index = match (glyph_index, &slot_entry.source) {
            (None, FontSource::Bundled(_)) => {
                bundled_fonts::extra_glyph_name(ch).and_then(|name| face.get_name_index(name))
            }
            (found, _) => found,
        }?;

        let (load_flags, render_mode) = match mode {
            RasterMode::Monochrome => (MONO_LOAD_FLAGS, FT_RENDER_MODE_MONO),
            RasterMode::Grayscale => (GRAY_LOAD_FLAGS, FT_RENDER_MODE_NORMAL),
        };
        face.load_glyph(glyph_index, load_flags).ok()?;
        if slanted {
            face.slant_glyph();
        }
        face.render_glyph(render_mode).ok()?;

        let bm = face.glyph_bitmap()?;
        let w = bm.width.max(0) as u32;
        let h = bm.rows.max(0) as u32;
        let left = bm.bitmap_left.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        let top = bm.bitmap_top.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        let pitch = bm.pitch;
        let pitch_abs = usize::try_from(pitch.unsigned_abs()).ok()?;
        let raw = bm.buffer;

        if w == 0 || h == 0 || pitch_abs == 0 {
            let pixels = match mode {
                RasterMode::Monochrome => GlyphPixels::Mono1Bit {
                    row_stride: 0,
                    bits: Box::new([]),
                },
                RasterMode::Grayscale => GlyphPixels::Gray8(Box::new([])),
            };
            return Some(CachedGlyph {
                width: w.min(u16::MAX as u32) as u16,
                height: h.min(u16::MAX as u32) as u16,
                bitmap_left: left,
                bitmap_top: top,
                pixels,
            });
        }

        let wu = usize::try_from(w).ok()?;
        let hu = usize::try_from(h).ok()?;
        let pixels = match bm.pixel_mode {
            FT_PIXEL_MODE_MONO_U8 => {
                let row_stride = wu.div_ceil(8);
                let total = row_stride.checked_mul(hu)?;
                let mut bits = vec![0u8; total];
                let trailing_bits = w & 7;
                let tail_mask = if trailing_bits == 0 {
                    0xFFu8
                } else {
                    0xFFu8 << (8 - trailing_bits)
                };
                for row in 0..hu {
                    let src_idx = if pitch >= 0 { row } else { hu - 1 - row };
                    let src_row = src_idx.checked_mul(pitch_abs)?;
                    let dst_row = row.checked_mul(row_stride)?;
                    if src_row < raw.len() {
                        let copy_n = row_stride.min(pitch_abs).min(raw.len() - src_row);
                        bits[dst_row..dst_row + copy_n]
                            .copy_from_slice(&raw[src_row..src_row + copy_n]);
                        bits[dst_row + row_stride - 1] &= tail_mask;
                    }
                }
                GlyphPixels::Mono1Bit {
                    row_stride: u16::try_from(row_stride).ok()?,
                    bits: bits.into_boxed_slice(),
                }
            }
            FT_PIXEL_MODE_GRAY_U8 => {
                let total = wu.checked_mul(hu)?;
                let mut gray = vec![0u8; total];
                for row in 0..hu {
                    let src_idx = if pitch >= 0 { row } else { hu - 1 - row };
                    let src_row = src_idx.checked_mul(pitch_abs)?;
                    let dst_row = row.checked_mul(wu)?;
                    if src_row < raw.len() {
                        let copy_n = wu.min(pitch_abs).min(raw.len() - src_row);
                        gray[dst_row..dst_row + copy_n]
                            .copy_from_slice(&raw[src_row..src_row + copy_n]);
                    }
                }
                GlyphPixels::Gray8(gray.into_boxed_slice())
            }
            _ => return None,
        };

        Some(CachedGlyph {
            width: w.min(u16::MAX as u32) as u16,
            height: h.min(u16::MAX as u32) as u16,
            bitmap_left: left,
            bitmap_top: top,
            pixels,
        })
    }

    fn rasterize_uncached_compact(
        &self,
        slot_id: usize,
        style: &FontStyle,
        dpi: u32,
        mode: RasterMode,
        ch: char,
    ) -> Option<CachedGlyph> {
        // A sign of the text font that has less room in WP than it needs would reach into the next letter.
        if let Some(symbol) = crate::symbols::symbol(ch).filter(|_| self.symbol_glyph(ch).is_none()) {
            let own = self.metrics_for(style).map(|m| m.char_width_em(ch));
            if (own.is_some_and(|w| w > symbol.width + 40) || ('←'..='↓').contains(&ch)) && wp_core::stroke_signs::stroke_sign(ch).is_some() {
                return procedural_to_cached(ch, style, dpi, mode);
            }
        }
        if mode == RasterMode::Monochrome && self.wp_rasterizer.get() {
            if let Some(bmp) = self.rasterize_t1(slot_id, style, dpi, ch) {
                return Some(bmp);
            }
        }
        if let Some(engine) = self.engine.as_ref() {
            let mut faces = self.face_cache.borrow_mut();
            if let Some(bmp) = Self::rasterize_from_slot_compact(
                engine,
                &self.slots,
                &mut faces,
                slot_id,
                style.size_50pt,
                dpi,
                mode,
                self.is_slanted(slot_id, style),
                ch,
            ) {
                return Some(bmp);
            }
            if !ch.is_ascii() {
                for &fb_slot in &self.fallback_slots {
                    if fb_slot == slot_id {
                        continue;
                    }
                    if let Some(bmp) = Self::rasterize_from_slot_compact(
                        engine,
                        &self.slots,
                        &mut faces,
                        fb_slot,
                        style.size_50pt,
                        dpi,
                        mode,
                        self.is_slanted(fb_slot, style),
                        ch,
                    ) {
                        return Some(bmp);
                    }
                }
            }
        }
        if let Some(latin) = wp_core::stroke_signs::latin_look_alike(ch) {
            return self.rasterize_uncached_compact(slot_id, style, dpi, mode, latin);
        }
        if !ch.is_ascii() {
            return procedural_to_cached(ch, style, dpi, mode);
        }
        None
    }
}

/// Convert a pure-integer procedural fallback glyph into the compact LRU bitmap representation.
fn procedural_to_cached(
    ch: char,
    style: &FontStyle,
    dpi: u32,
    mode: RasterMode,
) -> Option<CachedGlyph> {
    let pg = crate::fallback_glyphs::rasterize_fallback_glyph(ch, style.size_50pt, dpi)?;
    if mode == RasterMode::Monochrome && (style.bold || style.italic) {
        let mut glyph = crate::t1::Bitmap::blank(pg.bitmap_left, pg.bitmap_top, pg.width, pg.height);
        for (i, _) in pg.coverage.iter().enumerate().filter(|(_, c)| **c >= 128) {
            glyph.set(i as u32 % pg.width.max(1), i as u32 / pg.width.max(1));
        }
        if style.italic {
            glyph = crate::t1::synth::slant(&glyph);
        }
        return mono_glyph(&if style.bold { crate::t1::synth::smear_bold(&glyph) } else { glyph });
    }
    let wu = usize::try_from(pg.width).ok()?;
    let hu = usize::try_from(pg.height).ok()?;
    let pixels = match mode {
        RasterMode::Monochrome => {
            let row_stride = wu.div_ceil(8);
            let total = row_stride.checked_mul(hu)?;
            let mut bits = vec![0u8; total];
            for row in 0..hu {
                let src_row = row.checked_mul(wu)?;
                let dst_row = row.checked_mul(row_stride)?;
                for col in 0..wu {
                    if pg.coverage.get(src_row + col).copied().unwrap_or(0) >= 128 {
                        bits[dst_row + (col >> 3)] |= 0x80u8 >> (col & 7);
                    }
                }
            }
            GlyphPixels::Mono1Bit {
                row_stride: u16::try_from(row_stride).ok()?,
                bits: bits.into_boxed_slice(),
            }
        }
        RasterMode::Grayscale => GlyphPixels::Gray8(pg.coverage.into_boxed_slice()),
    };
    Some(CachedGlyph {
        width: pg.width.min(u16::MAX as u32) as u16,
        height: pg.height.min(u16::MAX as u32) as u16,
        bitmap_left: pg.bitmap_left.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
        bitmap_top: pg.bitmap_top.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
        pixels,
    })
}

fn mono_glyph(bm: &crate::t1::Bitmap) -> Option<CachedGlyph> {
    Some(CachedGlyph {
        width: u16::try_from(bm.width).ok()?,
        height: u16::try_from(bm.height).ok()?,
        bitmap_left: i16::try_from(bm.left).ok()?,
        bitmap_top: i16::try_from(bm.top).ok()?,
        pixels: GlyphPixels::Mono1Bit {
            row_stride: u16::try_from(bm.stride()).ok()?,
            bits: bm.bits.clone().into_boxed_slice(),
        },
    })
}

/// Width of the em dash in every proportional face of WP 8.1, whatever the font says: measured in its
/// window in 37 faces.
const WP_EM_DASH_EM: i32 = 754;

/// Text and code names in Reveal Codes are 16 pixels per em at 100 dpi in WP 8.1.
const REVEAL_CODES_SIZE_50PT: u32 = 576;

fn is_printer_family(style: &FontStyle) -> bool {
    style.family.starts_with("Printer ") || is_line_printer(style)
}

/// Width of all characters of a line printer: 16.67 to the inch (72 WPU) at its size of 8.5 pt.
const LINE_PRINTER_WIDTH_EM: i32 = 508;

fn is_line_printer(style: &FontStyle) -> bool {
    &*style.family == LINE_PRINTER
}

/// The style in which WP's window draws text whose letters are not those of the face it is laid out with.
pub(crate) fn screen_style(style: &FontStyle) -> Option<FontStyle> {
    thread_local!(static LAST: std::cell::Cell<Option<(FontStyle, Option<FontStyle>)>> = const { std::cell::Cell::new(None) });
    let face = style.family.screen()?;
    if let Some((_, drawn)) = LAST.get().filter(|(s, _)| s == style) {
        return drawn;
    }
    let bold = style.bold || style.family.contains("Bold");
    let italic = style.italic || style.family.contains("Italic");
    let face = wp_core::font_choice::screen_variant(face, bold, italic);
    let drawn = face.map(|face| FontStyle { family: face.into(), bold: false, italic: false, ..*style });
    LAST.set(Some((*style, drawn)));
    drawn
}

/// Whether the style is a font of the PostScript printer that the present layout is for. Times,
/// Helvetica and Courier have the widths of the bundled fonts.
fn is_postscript_font(style: &FontStyle) -> bool {
    OutputDevice::postscript_fonts()
        && [PRINTER_TIMES, PRINTER_UNIVERS, PRINTER_COURIER].iter().any(|face| style.family.starts_with(face))
}

/// The face whose measures place a line of `style`. Attributes do not move the baseline, except that bold italic text
/// stands as its italic face says: in lines of 45 sizes from 6 to 28.5 point that mix it with upright text, this gives
/// WP 8.1's height for all in Roman-WP, Bitstream Arrus and Helve-WP.
fn line_face(style: &FontStyle) -> FontStyle {
    FontStyle { bold: false, italic: style.bold && style.italic, ..*style }
}

/// Height of the capitals in WP's own faces, in thousandths of the size.
const WP_CAP_HEIGHTS: [(&str, i32); 4] =
    [("Roman-WP", 660), ("Times New Roman", 660), ("Helve-WP", 720), ("Arial", 720)];

/// The same for bold and italic text in the Times of a printer, for the window: from the rows of 120 lines in 69 sizes
/// for each, at 100 and 150 %. Two rows of italic and of bold italic text differ.
fn times_marks(style: &FontStyle) -> Option<(i32, i32)> {
    let name = style.family.strip_prefix(PRINTER_TIMES).filter(|_| !is_postscript_font(style))?;
    match (style.bold || name.contains("Bold"), style.italic || name.contains("Italic")) {
        (false, false) => None,
        (true, false) => Some((665, 214)),
        (false, true) => Some((678, 215)),
        (true, true) => Some((687, 202)),
    }
}

/// Cap height and descender depth that give the baselines WP uses for the fonts of a printer.
fn printer_vertical(style: &FontStyle) -> Option<(i32, i32)> {
    if is_postscript_font(style) {
        // Found from the first baseline of pages WP printed in 18 sizes from 6 to 48 point; they
        // give all 216 of them.
        let bold = style.bold || style.family.contains("Bold");
        let italic = style.italic || style.family.contains("Italic");
        return Some(if style.family.starts_with(PRINTER_TIMES) {
            match (bold, italic) {
                (_, false) => (691, 233),
                (false, true) => (750, 275),
                (true, true) => (690, 228),
            }
        } else if style.family.starts_with(PRINTER_UNIVERS) {
            if bold { (718, 186) } else { (714, 198) }
        } else {
            (633, 258)
        });
    }
    if style.family.starts_with(PRINTER_TIMES) {
        Some((661, 222))
    } else if style.family.starts_with(PRINTER_UNIVERS) {
        Some((718, 218))
    } else {
        None
    }
}

impl FontMetricsProvider for FontCatalog {
    fn cap_height_em(&self, style: &FontStyle) -> i32 {
        // Measured in WP's PostScript: the height of a drop cap divided by the size of its letters.
        if let Some((_, height)) = WP_CAP_HEIGHTS.iter().find(|(name, _)| style.family.starts_with(name)) {
            return *height;
        }
        let Some(afm) = self.metrics_for(style) else { return 662 };
        let table = self.table_face(style).and_then(|face| face.vertical);
        printer_vertical(style).or(table).map_or(afm.cap_height, |v| v.0)
    }

    fn char_width_em(&self, style: &FontStyle, ch: char) -> i32 {
        if let Some(symbol) = crate::symbols::symbol(ch).filter(|_| !is_postscript_font(style)) {
            return symbol.width;
        }
        let ch = match ch {
            '∙' if is_postscript_font(style) => '·',
            '∙' => '•',
            _ => ch,
        };
        if let Some(width) = self.table_face(style).and_then(|face| face.width(ch)) {
            return width;
        }
        let lacks = || wp_core::export::unicode_to_winansi_opt(ch).is_none() && wp_core::export::unicode_to_adobe_symbol(ch).is_none();
        if is_postscript_font(style) && (ch == '‘' || !ch.is_ascii() && lacks()) {
            // In no font of the printer, its Symbol included: WP prints such a character from its own symbol fonts.
            let family = match wp_core::base14_font_name(style).as_bytes()[0] {
                b'H' => "Helve-WP",
                b'C' => "Courier-WP",
                _ => "Roman-WP",
            };
            let face = self.metrics_table.face(&FontStyle { family: family.into(), ..*style });
            if let Some(width) = face.and_then(|face| face.width(ch)) {
                return width;
            }
        }
        if is_line_printer(style) {
            return LINE_PRINTER_WIDTH_EM;
        }
        if ch == 'ʼ' && !self.is_fixed_pitch(style) {
            return 340; // character 1,9 in WP's print, from its own symbols
        }
        // The ASCII quotes are the curly ones of Adobe's StandardEncoding; the typographic apostrophe is
        // printed as the straight one.
        let ch = match ch {
            _ if !is_postscript_font(style) => ch,
            '\'' => '’',
            '’' => '\'',
            '`' => '‘',
            _ => ch,
        };
        if ch == '—' && !is_printer_family(style) && !self.is_fixed_pitch(style) {
            return WP_EM_DASH_EM;
        }
        match self.metrics_for(style) {
            Some(afm) => afm.char_width_em(ch),
            None => FallbackMetrics.char_width_em(style, ch),
        }
    }

    fn kern_em(&self, style: &FontStyle, left: char, right: char) -> i32 {
        match self.metrics_for(style) {
            Some(afm) => afm.kern_em(left, right),
            None => 0,
        }
    }

    fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32 {
        let sub = i64::from(self.char_width_em(style, ch)) * i64::from(style.size_50pt);
        ((sub + 1500) / 3000) as i32
    }

    fn kern_wpu(&self, style: &FontStyle, left: char, right: char) -> i32 {
        match self.metrics_for(style) {
            Some(afm) => afm.kern_wpu(left, right, style.size_50pt),
            None => 0,
        }
    }

    fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics {
        let device = OutputDevice::current();
        if let Some((.., lm)) = self.last_line.get().filter(|(s, d, _)| s == style && *d == device) {
            return lm;
        }
        let mut lm = self.line_metrics_uncached(style);
        if is_line_printer(style) {
            // The line printer face has one size and one line height.
            let more = wp_core::font_choice::LINE_PRINTER_LINE_WPU - lm.line_height_wpu;
            lm.ascender_wpu += more;
            lm.line_height_wpu += more;
        }
        self.last_line.set(Some((*style, device, lm)));
        lm
    }

    fn drawn_width_em(&self, style: &FontStyle, ch: char) -> Option<i32> {
        self.table_face(&screen_style(style)?)?.width(ch)
    }

    fn face_marks(&self, style: &FontStyle) -> FaceMarks {
        let face = self.table_face(style);
        // The printer's own fonts at 12 point in WP's print; the others by kind.
        let raise = || match wp_core::base14_font_name(style) {
            name if is_postscript_font(style) => match name.as_bytes()[0] {
                b'H' => 450,
                b'C' => 365,
                _ => 410,
            },
            name if name.starts_with("Helvetica") => 458,
            name if name.starts_with("Courier") => 380,
            _ => FaceMarks::default().raise_em,
        };
        FaceMarks {
            raise_em: face.as_ref().and_then(|f| f.raise).unwrap_or_else(raise),
            dash_em: face.and_then(|f| f.dash).unwrap_or(FaceMarks::default().dash_em),
        }
    }

    fn is_fixed_pitch(&self, style: &FontStyle) -> bool {
        if let Some(face) = self.table_face(style) {
            return face.fixed;
        }
        match self.metrics_for(style) {
            Some(afm) => afm.is_fixed_pitch,
            None => FallbackMetrics.is_fixed_pitch(style),
        }
    }
}

impl FontEmbedProvider for FontCatalog {
    fn resolve_type1_font(&self, style: &FontStyle) -> Option<EmbeddedType1Font> {
        let slot_id = self.resolve_slot(style)?;
        let slot = &self.slots[slot_id];
        let afm = slot.metrics()?;
        // Read `.pfb` directly on demand so interactive editing retains zero raw outline blobs.
        let pfb_bytes = slot.source.pfb_bytes()?;
        Some(EmbeddedType1Font {
            font_name: afm.font_name.clone(),
            afm: (*afm).clone(),
            pfb_bytes,
            slanted: self.is_slanted(slot_id, style),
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
        out.extend(["roman-wp", "dutch 801", "dutch 823"]);
    } else if trimmed.contains("courier") || trimmed == "line printer" {
        out.extend(["courier-wp", "courier 10 pitch", "courier"]);
    } else if trimmed.contains("helve")
        || trimmed.contains("arial")
        || trimmed.contains("swiss")
        || trimmed.contains("univers")
    {
        out.extend(["helve-wp", "swiss 721"]);
    } else if trimmed.contains("galliard") {
        out.extend(["itc galliard", "roman-wp"]);
    } else if trimmed.contains("symbol") {
        out.extend(["symbol"]);
    } else if trimmed.contains("garamond") {
        out.extend(["classical garamond", "roman-wp"]);
    } else if trimmed.contains("century") {
        out.extend(["century-wp", "century 725", "roman-wp"]);
    }
    out
}

#[cfg(test)]
mod wp_rasterizer_tests {
    use super::*;

    #[test]
    fn wordperfects_rasterizer_is_the_default_and_freetype_is_asked_for_by_name() {
        assert!(wp_rasterizer_chosen(None));
        assert!(wp_rasterizer_chosen(Some("wp")));
        assert!(wp_rasterizer_chosen(Some("")));
        assert!(!wp_rasterizer_chosen(Some("freetype")));
        assert!(!wp_rasterizer_chosen(Some(" FreeType ")));
        if std::env::var_os(WP_RASTERIZER_ENV).is_none() {
            assert!(FontCatalog::from_dirs(&[]).uses_wp_rasterizer());
        }
    }

    #[test]
    fn the_switch_selects_the_note_29_rasterizer_for_monochrome_type_1_glyphs() {
        let catalog = FontCatalog::from_dirs(&[]);
        let style = FontStyle { family: "roman-wp".into(), bold: false, italic: false, size_50pt: 600 };
        let font = crate::t1::Font::parse(bundled_fonts::FACES[0].pfb).unwrap();
        // 12 pt at 100 dpi is 16 pixels per em.
        let sized = crate::t1::SizedFont::new(&font, 16, false).unwrap();
        let mut differ = 0;
        for (ch, name) in [('H', "H"), ('o', "o"), ('g', "g"), ('S', "S"), ('@', "at"), ('\'', "quoteright")] {
            catalog.set_wp_rasterizer(false);
            let ft = catalog.rasterize_glyph(&style, 100, RasterMode::Monochrome, ch).unwrap();
            catalog.set_wp_rasterizer(true);
            assert!(catalog.uses_wp_rasterizer());
            let wp = catalog.rasterize_glyph(&style, 100, RasterMode::Monochrome, ch).unwrap();
            let want = sized.rasterize(name).unwrap();
            assert_eq!((wp.width, wp.height, wp.bitmap_left, wp.bitmap_top), (want.width, want.height, want.left, want.top), "{ch}");
            for r in 0..want.height {
                for c in 0..want.width {
                    assert_eq!(wp.coverage[(r * want.width + c) as usize] == 255, want.get(c, r), "{ch} at ({c}, {r})");
                }
            }
            differ += usize::from(wp != ft);
            // The cache keeps the two apart: asking again gives the same bitmap.
            assert_eq!(catalog.rasterize_glyph(&style, 100, RasterMode::Monochrome, ch).unwrap(), wp);
            // Grey glyphs still come from FreeType.
            let grey = catalog.rasterize_glyph(&style, 100, RasterMode::Grayscale, ch).unwrap();
            assert!(grey.coverage.iter().any(|&v| v != 0 && v != 255), "{ch}");
        }
        assert!(differ > 0, "the two rasterizers gave the same bitmaps throughout");
        // Above 400 pixels per em the other path stays in use.
        let huge = FontStyle { size_50pt: 50 * 150, ..style };
        assert!(catalog.rasterize_glyph(&huge, 300, RasterMode::Monochrome, 'H').is_some());
    }
}
