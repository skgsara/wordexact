//! FreeType Type 1 (`.pfb`/`.afm`) font metric loader with deterministic flags.

use crate::RenderError;
use freetype::face::LoadFlag;
use freetype::{Face, Library};
use std::path::Path;

/// Fixed FreeType glyph load flags intended to stay identical across OSes.
///
/// NOTE: Placeholder configuration for workspace bring-up; Phase 2 will lock
/// exact hinting/rasterization parameters against the live WP 8.1 oracle.
pub const DETERMINISTIC_LOAD_FLAGS: LoadFlag =
    LoadFlag::from_bits_truncate(LoadFlag::DEFAULT.bits() | LoadFlag::NO_AUTOHINT.bits() | LoadFlag::RENDER.bits());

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
            face.attach_file(afm_str)?;
        }
        Ok(face)
    }
}
