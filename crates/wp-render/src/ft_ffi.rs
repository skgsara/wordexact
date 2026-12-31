//! Minimal safe RAII wrapper around `freetype-sys-nopng` (`FreeType 2.13.2` when bundled).
//!
//! Keeps `FT_Library` alive via `Rc` for every live `FT_Face` so `FT_Done_Face` always executes
//! before `FT_Done_FreeType`, validates NUL-free UTF-8 paths via `CString`, and casts
//! `FT_Bitmap::pixel_mode` (`c_char`) to `u8` so x86 (signed) and ARM (unsigned) match identically.

use crate::RenderError;
use freetype_sys_nopng as ft;
use std::ffi::{c_char, CString};
use std::fmt;
use std::path::Path;
use std::ptr;
use std::rc::Rc;

extern "C" {
    fn FT_Library_Version(
        library: ft::FT_Library,
        amajor: *mut ft::FT_Int,
        aminor: *mut ft::FT_Int,
        apatch: *mut ft::FT_Int,
    );
}

pub(crate) const FT_LOAD_DEFAULT: ft::FT_Int32 = ft::FT_LOAD_DEFAULT;
pub(crate) const FT_LOAD_RENDER: ft::FT_Int32 = ft::FT_LOAD_RENDER;
pub(crate) const FT_LOAD_MONOCHROME: ft::FT_Int32 = ft::FT_LOAD_MONOCHROME;
pub(crate) const FT_LOAD_NO_AUTOHINT: ft::FT_Int32 = ft::FT_LOAD_NO_AUTOHINT;
pub(crate) const FT_LOAD_TARGET_NORMAL: ft::FT_Int32 = ft::FT_LOAD_TARGET_NORMAL;
pub(crate) const FT_LOAD_TARGET_MONO: ft::FT_Int32 = ft::FT_LOAD_TARGET_MONO;

pub(crate) const FT_RENDER_MODE_NORMAL: ft::FT_Render_Mode = ft::FT_RENDER_MODE_NORMAL;
pub(crate) const FT_RENDER_MODE_MONO: ft::FT_Render_Mode = ft::FT_RENDER_MODE_MONO;

pub(crate) const FT_PIXEL_MODE_MONO_U8: u8 = ft::FT_PIXEL_MODE_MONO as u8;
pub(crate) const FT_PIXEL_MODE_GRAY_U8: u8 = ft::FT_PIXEL_MODE_GRAY as u8;

/// Numeric FreeType error code returned by `freetype-sys-nopng`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FtError(pub i32);

impl fmt::Display for FtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FreeType error code {}", self.0)
    }
}

impl std::error::Error for FtError {}

struct FtLibraryInner {
    raw: ft::FT_Library,
}

impl Drop for FtLibraryInner {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // Safety: `self.raw` was initialized by `FT_Init_FreeType` and all `FtFace` handles
            // hold an `Rc<FtLibraryInner>`, so every face is destroyed before this runs.
            unsafe {
                ft::FT_Done_FreeType(self.raw);
            }
        }
    }
}

/// Safe RAII handle to an initialized `FT_Library`.
pub(crate) struct FtLibrary {
    inner: Rc<FtLibraryInner>,
}

impl FtLibrary {
    pub(crate) fn init() -> Result<Self, FtError> {
        let mut raw: ft::FT_Library = ptr::null_mut();
        // Safety: passes a valid mutable pointer to `FT_Library` out-param.
        let err = unsafe { ft::FT_Init_FreeType(&mut raw) };
        if err != 0 || raw.is_null() {
            return Err(FtError(err));
        }
        Ok(Self {
            inner: Rc::new(FtLibraryInner { raw }),
        })
    }

    pub(crate) fn version(&self) -> (i32, i32, i32) {
        let mut major: ft::FT_Int = 0;
        let mut minor: ft::FT_Int = 0;
        let mut patch: ft::FT_Int = 0;
        // Safety: `self.inner.raw` is a live `FT_Library` handle and out-pointers are valid.
        unsafe {
            FT_Library_Version(self.inner.raw, &mut major, &mut minor, &mut patch);
        }
        (major, minor, patch)
    }

    pub(crate) fn new_face(&self, path: &Path, face_index: i32) -> Result<FtFace, RenderError> {
        let c_path = path_to_cstring(path, "font")?;
        let mut face: ft::FT_Face = ptr::null_mut();
        let idx = ft::FT_Long::from(face_index);
        // Safety: `self.inner.raw` is live, `c_path` is NUL-terminated, and `face` is valid.
        let err = unsafe { ft::FT_New_Face(self.inner.raw, c_path.as_ptr(), idx, &mut face) };
        if err != 0 || face.is_null() {
            return Err(FtError(err).into());
        }
        Ok(FtFace {
            raw: face,
            _lib: Rc::clone(&self.inner),
        })
    }

    /// Open a face from font data compiled into the binary.
    pub(crate) fn new_static_face(&self, data: &'static [u8]) -> Result<FtFace, RenderError> {
        let len = ft::FT_Long::try_from(data.len()).map_err(|_| FtError(-1))?;
        let mut face: ft::FT_Face = ptr::null_mut();
        // Safety: `self.inner.raw` is live, and FreeType's borrow of `data` cannot outlive it
        // because `data` is `'static`.
        let err = unsafe {
            ft::FT_New_Memory_Face(self.inner.raw, data.as_ptr(), len, 0, &mut face)
        };
        if err != 0 || face.is_null() {
            return Err(FtError(err).into());
        }
        Ok(FtFace {
            raw: face,
            _lib: Rc::clone(&self.inner),
        })
    }
}

/// Safe RAII handle to an open `FT_Face`.
pub(crate) struct FtFace {
    raw: ft::FT_Face,
    _lib: Rc<FtLibraryInner>,
}

impl Drop for FtFace {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // Safety: `self.raw` is live and `_lib` keeps its owning `FT_Library` alive.
            unsafe {
                ft::FT_Done_Face(self.raw);
            }
        }
    }
}

/// Borrowed view of the rendered bitmap stored in an `FT_Face`'s active glyph slot.
pub(crate) struct FtBitmapView<'a> {
    pub(crate) width: i32,
    pub(crate) rows: i32,
    pub(crate) pitch: i32,
    pub(crate) bitmap_left: i32,
    pub(crate) bitmap_top: i32,
    pub(crate) pixel_mode: u8,
    pub(crate) buffer: &'a [u8],
}

impl FtFace {
    pub(crate) fn attach_file(&self, path: &Path) -> Result<(), RenderError> {
        let c_path = path_to_cstring(path, "AFM font")?;
        // Safety: `self.raw` is live and `c_path` is explicitly NUL-terminated.
        let err = unsafe { ft::FT_Attach_File(self.raw, c_path.as_ptr()) };
        if err != 0 {
            return Err(FtError(err).into());
        }
        Ok(())
    }

    pub(crate) fn set_char_size(
        &self,
        char_width_26_6: ft::FT_F26Dot6,
        char_height_26_6: ft::FT_F26Dot6,
        horz_res: u32,
        vert_res: u32,
    ) -> Result<(), FtError> {
        // Safety: `self.raw` is a live `FT_Face`.
        let err = unsafe {
            ft::FT_Set_Char_Size(
                self.raw,
                char_width_26_6,
                char_height_26_6,
                horz_res,
                vert_res,
            )
        };
        if err != 0 {
            Err(FtError(err))
        } else {
            Ok(())
        }
    }

    pub(crate) fn get_char_index(&self, ch: char) -> Option<u32> {
        // Safety: `self.raw` is a live `FT_Face`.
        let idx = unsafe { ft::FT_Get_Char_Index(self.raw, ft::FT_ULong::from(ch as u32)) };
        (idx != 0).then_some(idx)
    }

    pub(crate) fn get_name_index(&self, name: &str) -> Option<u32> {
        let c_name = CString::new(name).ok()?;
        // Safety: `self.raw` is live; FreeType reads `glyph_name` as read-only NUL-terminated text.
        let idx = unsafe { ft::FT_Get_Name_Index(self.raw, c_name.as_ptr() as *mut c_char) };
        (idx != 0).then_some(idx)
    }

    pub(crate) fn load_glyph(
        &self,
        glyph_index: u32,
        load_flags: ft::FT_Int32,
    ) -> Result<(), FtError> {
        // Safety: `self.raw` is a live `FT_Face`.
        let err = unsafe { ft::FT_Load_Glyph(self.raw, glyph_index, load_flags) };
        if err != 0 {
            Err(FtError(err))
        } else {
            Ok(())
        }
    }

    /// Slant the loaded glyph around its baseline by 15 to 64, as measured in WP 8.1.
    pub(crate) fn slant_glyph(&self) {
        let slant = ft::FT_Matrix { xx: 0x1_0000, xy: 0x3C00, yx: 0, yy: 0x1_0000 };
        // Safety: `self.raw` is live; a glyph slot with an outline owns its points.
        unsafe {
            let slot = (*self.raw).glyph;
            if !slot.is_null() && (*slot).format == ft::FT_GLYPH_FORMAT_OUTLINE {
                ft::FT_Outline_Transform(&(*slot).outline, &slant);
            }
        }
    }

    pub(crate) fn render_glyph(&self, render_mode: ft::FT_Render_Mode) -> Result<(), FtError> {
        // Safety: `self.raw` is live and `(*self.raw).glyph` is populated after `load_glyph`.
        let slot = unsafe { (*self.raw).glyph };
        if slot.is_null() {
            return Err(FtError(-1));
        }
        let err = unsafe { ft::FT_Render_Glyph(slot, render_mode) };
        if err != 0 {
            Err(FtError(err))
        } else {
            Ok(())
        }
    }

    pub(crate) fn glyph_bitmap(&self) -> Option<FtBitmapView<'_>> {
        // Safety: `self.raw` is live; returned slice borrows `self` and stays valid until the
        // next glyph operation on this face.
        let slot = unsafe { (*self.raw).glyph.as_ref()? };
        let bm = &slot.bitmap;
        let rows = bm.rows;
        let pitch = bm.pitch;
        let buffer: &[u8] = if bm.buffer.is_null() || rows <= 0 || pitch == 0 {
            &[]
        } else {
            let rows_u = usize::try_from(rows).ok()?;
            let pitch_u = usize::try_from(pitch.unsigned_abs()).ok()?;
            let byte_len = rows_u.checked_mul(pitch_u)?;
            unsafe { std::slice::from_raw_parts(bm.buffer, byte_len) }
        };
        Some(FtBitmapView {
            width: bm.width,
            rows,
            pitch,
            bitmap_left: slot.bitmap_left,
            bitmap_top: slot.bitmap_top,
            // Normalize `c_char` signedness across x86 (i8) and ARM (u8).
            pixel_mode: bm.pixel_mode as u8,
            buffer,
        })
    }

    pub(crate) fn clamp_size_26_6(size_50pt: u32) -> ft::FT_F26Dot6 {
        let raw = ((i64::from(size_50pt) * 64) + 25) / 50;
        let max_val = i64::from(ft::FT_F26Dot6::MAX);
        let clamped = raw.clamp(64, max_val);
        ft::FT_F26Dot6::try_from(clamped).expect("clamped 26.6 size fits FT_F26Dot6")
    }
}

fn path_to_cstring(path: &Path, label: &str) -> Result<CString, RenderError> {
    let s = path.to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{label} path is not valid UTF-8: {}", path.display()),
        )
    })?;
    CString::new(s).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{label} path contains interior NUL: {}", path.display()),
        )
        .into()
    })
}

#[allow(dead_code)]
pub(crate) const _ASSERT_LOAD_DEFAULT_ZERO: ft::FT_Int32 = FT_LOAD_DEFAULT;
