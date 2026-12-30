//! WordPerfect Units (WPU) coordinate math.
//!
//! WordPerfect uses a device-independent integer coordinate system of
//! 1200 units per inch (WPU) for page geometry, margins, tabs, and line layout.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Number of WordPerfect Units per inch.
pub const WPU_PER_INCH: i32 = 1200;

/// US Letter width (8.5 inches) in WPU.
pub const PAGE_LETTER_WIDTH_WPU: i32 = 10_200;

/// US Letter height (11.0 inches) in WPU.
pub const PAGE_LETTER_HEIGHT_WPU: i32 = 13_200;

/// Default 1.0 inch margin in WPU.
pub const DEFAULT_MARGIN_WPU: i32 = 1_200;

/// Device-independent WordPerfect Unit (1/1200 inch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct Wpu(pub i32);

impl Wpu {
    /// Convert inches to the nearest integer WPU.
    pub fn from_inches(inches: f64) -> Self {
        Self((inches * WPU_PER_INCH as f64).round() as i32)
    }

    /// Convert typographic points (1/72 inch) to the nearest integer WPU.
    pub fn from_points(points: f64) -> Self {
        Self((points * (WPU_PER_INCH as f64 / 72.0)).round() as i32)
    }

    /// Convert WPU to inches.
    pub fn to_inches(self) -> f64 {
        self.0 as f64 / WPU_PER_INCH as f64
    }

    /// Convert WPU to pixel coordinates at the given DPI (rounded to nearest pixel).
    pub fn to_pixels(self, dpi: u32) -> i32 {
        let num = self.0 as i64 * dpi as i64;
        let den = WPU_PER_INCH as i64;
        let q = if num >= 0 {
            (num + den / 2) / den
        } else {
            (num - den / 2) / den
        };
        q.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }
}

impl fmt::Display for Wpu {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2}\"", self.to_inches())
    }
}
