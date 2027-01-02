//! Pure-Rust user preferences modeled on WordPerfect 8.1's 10-category Preferences hub.
//!
//! Serializes deterministically as `LF`-only INI (`key = value`) with zero GUI/OS dependencies.
//! Default values match `wordexact`'s existing layout and rendering defaults bit-for-bit.

use std::collections::BTreeMap;
use crate::units::Wpu;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Error returned while parsing a preferences INI string.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PrefsError {
    #[error("invalid preferences line {line}: {message}")]
    InvalidLine { line: usize, message: String },
    #[error("invalid value for '{key}': {value}")]
    InvalidValue { key: String, value: String },
}

/// Measurement unit for dialogs, margins, and the `Ln`/`Pos` status bar readout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeasureUnit {
    #[default]
    Inches,
    Centimeters,
    Millimeters,
    Points,
    Wpu1200,
}

impl MeasureUnit {
    pub fn suffix(self) -> &'static str {
        match self {
            MeasureUnit::Inches => "\"",
            MeasureUnit::Centimeters => " cm",
            MeasureUnit::Millimeters => " mm",
            MeasureUnit::Points => " pt",
            MeasureUnit::Wpu1200 => " wpu",
        }
    }

    pub fn from_unit(self, value: f64) -> Wpu {
        let wpu = match self {
            MeasureUnit::Inches => value * 1200.0,
            MeasureUnit::Centimeters => (value / 2.54) * 1200.0,
            MeasureUnit::Millimeters => (value / 25.4) * 1200.0,
            MeasureUnit::Points => (value / 72.0) * 1200.0,
            MeasureUnit::Wpu1200 => value,
        };
        Wpu(wpu.round() as i32)
    }

    pub fn to_unit(self, wpu: Wpu) -> f64 {
        match self {
            MeasureUnit::Inches => wpu.0 as f64 / 1200.0,
            MeasureUnit::Centimeters => (wpu.0 as f64 / 1200.0) * 2.54,
            MeasureUnit::Millimeters => (wpu.0 as f64 / 1200.0) * 25.4,
            MeasureUnit::Points => (wpu.0 as f64 / 1200.0) * 72.0,
            MeasureUnit::Wpu1200 => wpu.0 as f64,
        }
    }

    pub fn format_wpu(self, wpu: Wpu) -> String {
        match self {
            MeasureUnit::Inches => format!("{:.2}\"", self.to_unit(wpu)),
            MeasureUnit::Centimeters => format!("{:.2} cm", self.to_unit(wpu)),
            MeasureUnit::Millimeters => format!("{:.1} mm", self.to_unit(wpu)),
            MeasureUnit::Points => format!("{:.1} pt", self.to_unit(wpu)),
            MeasureUnit::Wpu1200 => format!("{} wpu", wpu.0),
        }
    }

    fn as_ini(self) -> &'static str {
        match self {
            MeasureUnit::Inches => "inches",
            MeasureUnit::Centimeters => "cm",
            MeasureUnit::Millimeters => "mm",
            MeasureUnit::Points => "pt",
            MeasureUnit::Wpu1200 => "wpu",
        }
    }

    fn from_ini(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "inches" | "in" | "\"" => Some(MeasureUnit::Inches),
            "centimeters" | "cm" => Some(MeasureUnit::Centimeters),
            "millimeters" | "mm" => Some(MeasureUnit::Millimeters),
            "points" | "pt" => Some(MeasureUnit::Points),
            "wpu1200" | "wpu" => Some(MeasureUnit::Wpu1200),
            _ => None,
        }
    }
}

/// Default view mode preference (`Display -> View/Zoom`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultViewPref {
    #[default]
    Page,
    Draft,
    FitPage,
    TwoPage,
}

impl DefaultViewPref {
    fn as_ini(self) -> &'static str {
        match self {
            DefaultViewPref::Page => "page",
            DefaultViewPref::Draft => "draft",
            DefaultViewPref::FitPage => "fit_page",
            DefaultViewPref::TwoPage => "two_page",
        }
    }

    fn from_ini(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "page" => Some(DefaultViewPref::Page),
            "draft" => Some(DefaultViewPref::Draft),
            "fit_page" | "fitpage" => Some(DefaultViewPref::FitPage),
            "two_page" | "twopage" => Some(DefaultViewPref::TwoPage),
            _ => None,
        }
    }
}

/// Default zoom preference (`Display -> View/Zoom`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultZoomPref {
    Pct50,
    Pct75,
    #[default]
    Pct100,
    Pct150,
    Pct200,
    FullPage,
    Custom(u16),
}

impl DefaultZoomPref {
    pub fn percent(self) -> u16 {
        match self {
            DefaultZoomPref::Pct50 => 50,
            DefaultZoomPref::Pct75 => 75,
            DefaultZoomPref::Pct100 => 100,
            DefaultZoomPref::Pct150 => 150,
            DefaultZoomPref::Pct200 => 200,
            DefaultZoomPref::FullPage => 100,
            DefaultZoomPref::Custom(p) => p.clamp(25, 400),
        }
    }

    fn as_ini(self) -> String {
        match self {
            DefaultZoomPref::Pct50 => "50".to_string(),
            DefaultZoomPref::Pct75 => "75".to_string(),
            DefaultZoomPref::Pct100 => "100".to_string(),
            DefaultZoomPref::Pct150 => "150".to_string(),
            DefaultZoomPref::Pct200 => "200".to_string(),
            DefaultZoomPref::FullPage => "full_page".to_string(),
            DefaultZoomPref::Custom(p) => p.clamp(25, 400).to_string(),
        }
    }

    fn from_ini(s: &str) -> Option<Self> {
        let low = s.trim().to_ascii_lowercase();
        match low.as_str() {
            "50" => Some(DefaultZoomPref::Pct50),
            "75" => Some(DefaultZoomPref::Pct75),
            "100" => Some(DefaultZoomPref::Pct100),
            "150" => Some(DefaultZoomPref::Pct150),
            "200" => Some(DefaultZoomPref::Pct200),
            "full_page" | "fullpage" => Some(DefaultZoomPref::FullPage),
            other => other
                .trim_end_matches('%')
                .parse::<u16>()
                .ok()
                .map(|p| DefaultZoomPref::Custom(p.clamp(25, 400))),
        }
    }
}

/// WP 8.1 Font Size Attribute Ratios (`Preferences -> Font`, defaults empirically verified).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeAttributeRatios {
    pub fine_pct: u16,
    pub small_pct: u16,
    pub large_pct: u16,
    pub very_large_pct: u16,
    pub extra_large_pct: u16,
    pub super_sub_pct: u16,
}

impl Default for SizeAttributeRatios {
    fn default() -> Self {
        Self {
            fine_pct: 60,
            small_pct: 80,
            large_pct: 120,
            very_large_pct: 150,
            extra_large_pct: 200,
            super_sub_pct: 60,
        }
    }
}

/// Redline margin marking mode (`Preferences -> Font`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedlineMethod {
    #[default]
    PrinterDependent,
    MarkLeftMargin,
    MarkAlternatingMargins,
    MarkRightMargin,
}

impl RedlineMethod {
    fn as_ini(self) -> &'static str {
        match self {
            RedlineMethod::PrinterDependent => "printer_dependent",
            RedlineMethod::MarkLeftMargin => "left",
            RedlineMethod::MarkAlternatingMargins => "alternating",
            RedlineMethod::MarkRightMargin => "right",
        }
    }

    pub fn from_ini(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "printer_dependent" | "printer" => Some(RedlineMethod::PrinterDependent),
            "left" | "mark_left_margin" => Some(RedlineMethod::MarkLeftMargin),
            "alternating" | "mark_alternating_margins" => {
                Some(RedlineMethod::MarkAlternatingMargins)
            }
            "right" | "mark_right_margin" => Some(RedlineMethod::MarkRightMargin),
            _ => None,
        }
    }
}

/// Workspace save policy (`Preferences -> Environment`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveWorkspacePref {
    Always,
    #[default]
    Never,
    PromptOnExit,
}

impl SaveWorkspacePref {
    fn as_ini(self) -> &'static str {
        match self {
            SaveWorkspacePref::Always => "always",
            SaveWorkspacePref::Never => "never",
            SaveWorkspacePref::PromptOnExit => "prompt",
        }
    }

    fn from_ini(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "always" => Some(SaveWorkspacePref::Always),
            "never" => Some(SaveWorkspacePref::Never),
            "prompt" | "prompt_on_exit" => Some(SaveWorkspacePref::PromptOnExit),
            _ => None,
        }
    }
}

/// Keyboard mapping profile (`Preferences -> Keyboard`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardProfile {
    #[default]
    Xwp8,
    WpWin8,
    Wp60Dos,
}

impl KeyboardProfile {
    fn as_ini(self) -> &'static str {
        match self {
            KeyboardProfile::Xwp8 => "xwp8",
            KeyboardProfile::WpWin8 => "wpwin8",
            KeyboardProfile::Wp60Dos => "wp60dos",
        }
    }

    fn from_ini(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "xwp8" | "_xwp8" => Some(KeyboardProfile::Xwp8),
            "wpwin8" | "_wpwin8_" => Some(KeyboardProfile::WpWin8),
            "wp60dos" | "_wp60dos_" => Some(KeyboardProfile::Wp60Dos),
            _ => None,
        }
    }
}

/// Color scheme presets (`Preferences -> Colors`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorScheme {
    #[default]
    WpGrey,
    WpBlue,
    ClassicPaper,
}

impl ColorScheme {
    pub fn apply_to(self, colors: &mut ColorsPrefs) {
        match self {
            ColorScheme::WpGrey => {
                colors.doc_bg_rgb = [255, 255, 255];
                colors.doc_fg_rgb = [0, 0, 0];
                colors.reveal_bg_rgb = [255, 255, 255];
                colors.reveal_fg_rgb = [0, 0, 0];
                colors.reveal_chip_rgb = [211, 211, 211];
                colors.margin_guide_rgb = [204, 204, 204];
            }
            ColorScheme::WpBlue => {
                colors.doc_bg_rgb = [0, 0, 128];
                colors.doc_fg_rgb = [255, 255, 255];
                colors.reveal_bg_rgb = [0, 0, 102];
                colors.reveal_fg_rgb = [255, 255, 204];
                colors.reveal_chip_rgb = [51, 51, 153];
                colors.margin_guide_rgb = [102, 102, 204];
            }
            ColorScheme::ClassicPaper => {
                colors.doc_bg_rgb = [252, 248, 234];
                colors.doc_fg_rgb = [32, 28, 20];
                colors.reveal_bg_rgb = [242, 238, 224];
                colors.reveal_fg_rgb = [32, 28, 20];
                colors.reveal_chip_rgb = [216, 208, 188];
                colors.margin_guide_rgb = [196, 188, 168];
            }
        }
        colors.scheme = self;
    }

    fn as_ini(self) -> &'static str {
        match self {
            ColorScheme::WpGrey => "wp_grey",
            ColorScheme::WpBlue => "wp_blue",
            ColorScheme::ClassicPaper => "classic_paper",
        }
    }

    fn from_ini(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "wp_grey" | "wpgrey" | "grey" => Some(ColorScheme::WpGrey),
            "wp_blue" | "wpblue" | "blue" => Some(ColorScheme::WpBlue),
            "classic_paper" | "paper" => Some(ColorScheme::ClassicPaper),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayPrefs {
    pub show_margin_guides: bool,
    pub show_table_gridlines: bool,
    pub table_guides: bool,
    pub column_guides: bool,
    pub header_footer_guides: bool,
    /// The place where a click in empty space would put the cursor is shown.
    pub shadow_cursor: bool,
    /// View > Web Page warns that formatting can be lost.
    pub web_page_warning: bool,
    /// Names of the toolbars shown below the usual one.
    pub toolbars: Vec<String>,
    pub blinking_cursor: bool,
    pub show_reveal_codes_on_new: bool,
    /// The ruler, and the signs of Show ¶, are there from the start.
    #[serde(default)]
    pub show_ruler: bool,
    #[serde(default)]
    pub show_symbols: bool,
    pub reveal_codes_ratio_pct: u8,
    pub reveal_wrap_lines: bool,
    pub reveal_show_spaces_as_diamonds: bool,
    pub units_of_measure: MeasureUnit,
    pub status_bar_units: MeasureUnit,
    pub default_view: DefaultViewPref,
    pub default_zoom: DefaultZoomPref,
}

impl Default for DisplayPrefs {
    fn default() -> Self {
        Self {
            show_margin_guides: true,
            show_table_gridlines: true,
            table_guides: true,
            column_guides: true,
            header_footer_guides: true,
            shadow_cursor: true,
            web_page_warning: true,
            toolbars: Vec::new(),
            blinking_cursor: true,
            show_reveal_codes_on_new: false,
            show_ruler: false,
            show_symbols: false,
            reveal_codes_ratio_pct: 28,
            reveal_wrap_lines: false,
            reveal_show_spaces_as_diamonds: true,
            units_of_measure: MeasureUnit::Inches,
            status_bar_units: MeasureUnit::Inches,
            default_view: DefaultViewPref::Page,
            default_zoom: DefaultZoomPref::Pct100,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentPrefs {
    pub user_name: String,
    pub user_initials: String,
    pub beep_on_error: bool,
    pub beep_on_find_failure: bool,
    pub confirm_code_delete: bool,
    pub select_whole_words: bool,
    pub display_shortcut_keys: bool,
    pub save_workspace: SaveWorkspacePref,
}

impl Default for EnvironmentPrefs {
    fn default() -> Self {
        Self {
            user_name: String::new(),
            user_initials: String::new(),
            beep_on_error: false,
            beep_on_find_failure: false,
            confirm_code_delete: false,
            select_whole_words: true,
            display_shortcut_keys: true,
            save_workspace: SaveWorkspacePref::Never,
        }
    }
}

/// What the dialogs of the File menu and of Insert > Spreadsheet/Database remember.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileMenuPrefs {
    /// Version Control: how many temporary versions are kept.
    pub versions_most: u16,
    /// All version files in one directory, or each beside its document.
    pub versions_single: bool,
    /// That directory; empty for one beside the settings.
    pub versions_dir: String,
    /// Directory of the user's own ExpressDocs templates; empty for one beside the settings.
    pub templates_dir: String,
    /// Read linked spreadsheets again when a document is opened.
    pub links_on_open: bool,
    pub link_icons: bool,
    /// QuickList of the file dialogs: `path` or `path|description`, one in a line.
    pub quicklist: String,
    /// How often Repeat Next Action offers to repeat.
    pub repeat_times: u32,
    /// The QuickMark is set when a document is saved, and gone to when it is opened.
    pub quickmark_on_save: bool,
    pub quickmark_on_open: bool,
    /// A click on a link goes to its target.
    pub links_active: bool,
    /// Paper sizes the user made, one in a line: see [`crate::paper::Paper::to_line`].
    pub paper_sizes: String,
    /// Directories with the user's own Type 1 fonts, one in a line.
    pub font_dirs: String,
    /// Font Map: `face=face used in print`, one in a line.
    pub font_map: String,
    /// Fields of the Document Summary dialog in their order, one in a line; empty for WP's ten.
    pub summary_fields: String,
    /// Labels the user made, one in a line.
    pub labels: String,
    /// The Style List shows the styles of the personal library.
    pub style_library: bool,
    /// How many actions Undo can take back.
    pub undo_items: u32,
    /// Outline Define > Options > Setup: whether definitions of the document, the personal library and WP's own are
    /// listed, and whether new ones go to the personal library.
    #[serde(default = "all_outlines")]
    pub outlines_shown: [bool; 3],
    #[serde(default)]
    pub outlines_personal: bool,
    /// Personal Info of ExpressDocs: name, title, company, address, city, phone, fax.
    pub personal: [String; 7],
}

fn all_outlines() -> [bool; 3] {
    [true; 3]
}

impl Default for FileMenuPrefs {
    fn default() -> Self {
        Self {
            versions_most: 10,
            versions_single: true,
            versions_dir: String::new(),
            templates_dir: String::new(),
            links_on_open: false,
            link_icons: true,
            quicklist: String::new(),
            repeat_times: 8,
            quickmark_on_save: false,
            quickmark_on_open: false,
            links_active: true,
            paper_sizes: String::new(),
            font_dirs: String::new(),
            font_map: String::new(),
            summary_fields: String::new(),
            labels: String::new(),
            style_library: true,
            undo_items: 256,
            outlines_shown: [true; 3],
            outlines_personal: false,
            personal: Default::default(),
        }
    }
}

impl FileMenuPrefs {
    const PERSONAL: [&'static str; 7] = ["name", "title", "company", "address", "city", "phone", "fax"];

    fn fields(&self) -> Vec<(String, String)> {
        let mut out = vec![
            ("versions_most".to_string(), self.versions_most.to_string()),
            ("versions_single".into(), self.versions_single.to_string()),
            ("versions_dir".into(), self.versions_dir.clone()),
            ("templates_dir".into(), self.templates_dir.clone()),
            ("links_on_open".into(), self.links_on_open.to_string()),
            ("link_icons".into(), self.link_icons.to_string()),
            ("quicklist".into(), self.quicklist.clone()),
            ("repeat_times".into(), self.repeat_times.to_string()),
            ("quickmark_on_save".into(), self.quickmark_on_save.to_string()),
            ("quickmark_on_open".into(), self.quickmark_on_open.to_string()),
            ("links_active".into(), self.links_active.to_string()),
            ("paper_sizes".into(), self.paper_sizes.clone()),
            ("font_dirs".into(), self.font_dirs.clone()),
            ("font_map".into(), self.font_map.clone()),
            ("summary_fields".into(), self.summary_fields.clone()),
            ("labels".into(), self.labels.clone()),
            ("style_library".into(), self.style_library.to_string()),
            ("undo_items".into(), self.undo_items.to_string()),
            ("outlines_shown".into(), self.outlines_shown.map(|on| if on { "1" } else { "0" }).concat()),
            ("outlines_personal".into(), self.outlines_personal.to_string()),
        ];
        out.extend(Self::PERSONAL.iter().zip(&self.personal).map(|(k, v)| (format!("personal_{k}"), v.clone())));
        out
    }

    /// `None` if the value is wrong; keys of a later version are passed over.
    fn set(&mut self, key: &str, val: &str) -> Option<()> {
        match key {
            "versions_most" => self.versions_most = val.parse::<u16>().ok()?.clamp(1, 999),
            "versions_single" => self.versions_single = parse_bool_val(val)?,
            "versions_dir" => self.versions_dir = val.into(),
            "templates_dir" => self.templates_dir = val.into(),
            "links_on_open" => self.links_on_open = parse_bool_val(val)?,
            "quicklist" => self.quicklist = val.into(),
            "repeat_times" => self.repeat_times = val.parse::<u32>().ok()?.clamp(1, 9999),
            "quickmark_on_save" => self.quickmark_on_save = parse_bool_val(val)?,
            "quickmark_on_open" => self.quickmark_on_open = parse_bool_val(val)?,
            "links_active" => self.links_active = parse_bool_val(val)?,
            "paper_sizes" => self.paper_sizes = val.into(),
            "font_dirs" => self.font_dirs = val.into(),
            "font_map" => self.font_map = val.into(),
            "summary_fields" => self.summary_fields = val.into(),
            "labels" => self.labels = val.into(),
            "style_library" => self.style_library = parse_bool_val(val)?,
            "undo_items" => self.undo_items = val.parse::<u32>().ok()?.clamp(1, 9999),
            "outlines_shown" => {
                let shown: Vec<bool> = val.chars().map(|c| c != '0').collect();
                self.outlines_shown = shown.try_into().ok()?;
            }
            "outlines_personal" => self.outlines_personal = parse_bool_val(val)?,
            "link_icons" => self.link_icons = parse_bool_val(val)?,
            _ => {
                let at = key.strip_prefix("personal_").and_then(|k| Self::PERSONAL.iter().position(|p| *p == k));
                if let Some(i) = at {
                    self.personal[i] = val.into();
                }
            }
        }
        Some(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilesPrefs {
    pub default_dir: String,
    pub default_extension: String,
    pub backup_dir: String,
    pub timed_backup_minutes: u16,
    pub original_doc_backup: bool,
    pub macros_dir: String,
    pub supplemental_macros_dir: String,
    pub styles_dir: String,
}

impl Default for FilesPrefs {
    fn default() -> Self {
        Self {
            default_dir: String::new(),
            default_extension: "wpd".to_string(),
            backup_dir: String::new(),
            timed_backup_minutes: 10,
            original_doc_backup: false,
            macros_dir: String::new(),
            supplemental_macros_dir: String::new(),
            styles_dir: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryPrefs {
    pub default_subject_text: String,
    pub default_descriptive_type: String,
    pub use_descriptive_names: bool,
    pub create_summary_on_save: bool,
}

impl Default for SummaryPrefs {
    fn default() -> Self {
        Self {
            default_subject_text: "RE:".to_string(),
            default_descriptive_type: String::new(),
            use_descriptive_names: false,
            create_summary_on_save: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontPrefs {
    pub size_ratios: SizeAttributeRatios,
    pub redline_method: RedlineMethod,
    pub redline_char: char,
}

impl Default for FontPrefs {
    fn default() -> Self {
        Self {
            size_ratios: SizeAttributeRatios::default(),
            redline_method: RedlineMethod::PrinterDependent,
            redline_char: '|',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertPrefs {
    pub field_delimiter: String,
    pub record_delimiter: String,
    pub encapsulated_char: String,
    pub strip_chars: String,
}

impl Default for ConvertPrefs {
    fn default() -> Self {
        Self {
            field_delimiter: ",".to_string(),
            record_delimiter: "[LF]".to_string(),
            encapsulated_char: "\"".to_string(),
            strip_chars: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppBarPrefs {
    pub show_font: bool,
    pub show_mode: bool,
    pub show_position: bool,
    pub show_macro_status: bool,
}

impl Default for AppBarPrefs {
    fn default() -> Self {
        Self {
            show_font: true,
            show_mode: true,
            show_position: true,
            show_macro_status: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyboardPrefs {
    pub profile: KeyboardProfile,
}

impl Default for KeyboardPrefs {
    fn default() -> Self {
        Self {
            profile: KeyboardProfile::Xwp8,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorsPrefs {
    pub scheme: ColorScheme,
    pub doc_bg_rgb: [u8; 3],
    pub doc_fg_rgb: [u8; 3],
    pub reveal_bg_rgb: [u8; 3],
    pub reveal_fg_rgb: [u8; 3],
    pub reveal_chip_rgb: [u8; 3],
    pub margin_guide_rgb: [u8; 3],
}

impl Default for ColorsPrefs {
    fn default() -> Self {
        Self {
            scheme: ColorScheme::WpGrey,
            doc_bg_rgb: [255, 255, 255],
            doc_fg_rgb: [0, 0, 0],
            reveal_bg_rgb: [255, 255, 255],
            reveal_fg_rgb: [0, 0, 0],
            reveal_chip_rgb: [211, 211, 211],
            margin_guide_rgb: [204, 204, 204],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofingPrefs {
    pub spell_as_you_go: bool,
    pub grammar_as_you_go: bool,
    pub prompt_as_you_go: bool,
    /// One of [`crate::grammar::WRITING_STYLES`].
    pub writing_style: String,
    /// `standard`, `formal` or `informal`.
    pub writing_formality: String,
    /// Rule classes of Grammatik that are switched off besides those of the style, or on (`+`).
    pub grammar_classes: String,
    pub quick_correct_enabled: bool,
    pub quick_correct_caps_sentence: bool,
    pub quick_correct_two_caps: bool,
    pub quick_correct_smart_quotes: bool,
    pub quick_correct_double_space: bool,
    /// Names of the other QuickCorrect choices that are switched off (`QuickCorrectOptions::named`).
    pub quick_correct_off: Vec<String>,
    /// `any`, `one` or `two` spaces behind a sentence.
    pub quick_correct_sentence_spaces: String,
    /// The double and the single quotation marks, each pair as opening and closing mark.
    pub quick_correct_quotes: String,
    /// The words the user added or changed, with what replaces them, and `None` for those taken out of the list.
    pub quick_correct_words: Vec<(String, Option<String>)>,
    pub check_duplicate_words: bool,
    pub check_irregular_caps: bool,
    pub ignore_words_with_numbers: bool,
    pub ignore_all_caps: bool,
    pub user_dictionary_path: String,
}

impl ProofingPrefs {
    /// What Grammatik checks: the chosen style with the person's own changes to it.
    pub fn grammar_options(&self) -> crate::grammar::GrammarOptions {
        use crate::grammar::{Formality, GrammarOptions, RuleClass};
        let formality = match &self.writing_formality[..] {
            "formal" => Formality::Formal,
            "informal" => Formality::Informal,
            _ => Formality::Standard,
        };
        let mut options = GrammarOptions::for_style(&self.writing_style, formality);
        for word in self.grammar_classes.split(',').map(str::trim) {
            let (on, name) = match word.strip_prefix('+') {
                Some(name) => (true, name),
                None => (false, word),
            };
            let Some(class) = RuleClass::ALL.into_iter().find(|c| c.name() == name) else { continue };
            options.off.retain(|c| *c != class);
            if !on {
                options.off.push(class);
            }
        }
        options
    }

    /// What the speller reports.
    pub fn spell_options(&self) -> crate::SpellCheckOptions {
        crate::SpellCheckOptions {
            check_duplicate_words: self.check_duplicate_words,
            check_irregular_caps: self.check_irregular_caps,
            ignore_words_with_numbers: self.ignore_words_with_numbers,
            ignore_all_caps: self.ignore_all_caps,
        }
    }

    pub fn quick_correct_options(&self) -> crate::QuickCorrectOptions {
        use crate::SentenceSpaces;
        let mut options = crate::QuickCorrectOptions {
            enabled: self.quick_correct_enabled,
            capitalize_sentence: self.quick_correct_caps_sentence,
            correct_two_caps: self.quick_correct_two_caps,
            smart_quotes: self.quick_correct_smart_quotes,
            double_space_to_single: self.quick_correct_double_space,
            sentence_spaces: match self.quick_correct_sentence_spaces.as_str() {
                "one" => SentenceSpaces::One,
                "two" => SentenceSpaces::Two,
                _ => SentenceSpaces::Any,
            },
            ..Default::default()
        };
        if let Ok([a, b, c, d]) = <[char; 4]>::try_from(self.quick_correct_quotes.chars().collect::<Vec<_>>()) {
            (options.double_marks, options.single_marks) = ([a, b], [c, d]);
        }
        for (name, on) in options.named() {
            *on = !self.quick_correct_off.iter().any(|off| off == name);
        }
        options
    }

    /// Keep `options` as changes to the chosen style.
    pub fn set_grammar_classes(&mut self, options: &crate::grammar::GrammarOptions) {
        self.grammar_classes.clear();
        let style = self.grammar_options();
        let changed = crate::grammar::RuleClass::ALL.into_iter().filter(|c| style.checks(*c) != options.checks(*c));
        let words: Vec<String> = changed.map(|c| format!("{}{}", if options.checks(c) { "+" } else { "" }, c.name())).collect();
        self.grammar_classes = words.join(",");
    }

    /// Keep the words in which the list of `engine` differs from the one the program brings along.
    pub fn set_quick_correct_words(&mut self, engine: &crate::QuickCorrectEngine) {
        let builtin = crate::QuickCorrectEngine::new();
        let (now, then) = (engine.all_lists(), builtin.all_lists());
        let gone = then.keys().filter(|w| !now.contains_key(*w)).map(|w| (w.clone(), None));
        let new = now.iter().filter(|(w, with)| then.get(*w) != Some(with)).map(|(w, with)| (w.clone(), Some(with.clone())));
        self.quick_correct_words = gone.chain(new).collect();
    }

    /// Put the words of the user into the list of `engine`.
    pub fn apply_quick_correct_words(&self, engine: &mut crate::QuickCorrectEngine) {
        for (word, with) in &self.quick_correct_words {
            engine.change_list(word, with.as_deref());
        }
    }

    pub fn set_quick_correct_options(&mut self, mut options: crate::QuickCorrectOptions) {
        use crate::SentenceSpaces;
        self.quick_correct_enabled = options.enabled;
        self.quick_correct_caps_sentence = options.capitalize_sentence;
        self.quick_correct_two_caps = options.correct_two_caps;
        self.quick_correct_smart_quotes = options.smart_quotes;
        self.quick_correct_double_space = options.double_space_to_single;
        self.quick_correct_sentence_spaces = match options.sentence_spaces {
            SentenceSpaces::Any => "any",
            SentenceSpaces::One => "one",
            SentenceSpaces::Two => "two",
        }
        .to_string();
        self.quick_correct_quotes = options.double_marks.iter().chain(&options.single_marks).collect();
        self.quick_correct_off = options.named().iter().filter(|(_, on)| !**on).map(|(n, _)| n.to_string()).collect();
    }
}

impl Default for ProofingPrefs {
    fn default() -> Self {
        Self {
            // All three are on in a fresh WP 8.1 (live, 2027-01-01).
            spell_as_you_go: true,
            grammar_as_you_go: true,
            prompt_as_you_go: true,
            writing_style: "General".to_string(),
            writing_formality: "standard".to_string(),
            grammar_classes: String::new(),
            quick_correct_enabled: true,
            quick_correct_caps_sentence: true,
            quick_correct_two_caps: true,
            quick_correct_smart_quotes: true,
            quick_correct_double_space: true,
            quick_correct_off: Vec::new(),
            quick_correct_sentence_spaces: "any".to_string(),
            quick_correct_quotes: "\u{201C}\u{201D}\u{2018}\u{2019}".to_string(),
            quick_correct_words: Vec::new(),
            check_duplicate_words: true,
            check_irregular_caps: true,
            ignore_words_with_numbers: false,
            ignore_all_caps: true,
            user_dictionary_path: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintPrefs {
    pub default_embed_fonts: bool,
    pub default_emit_page_labels: bool,
    pub default_reverse_order: bool,
    pub default_printer: String,
    pub default_copies: u16,
}

impl Default for PrintPrefs {
    fn default() -> Self {
        Self {
            default_embed_fonts: true,
            default_emit_page_labels: true,
            default_reverse_order: false,
            default_printer: String::new(),
            default_copies: 1,
        }
    }
}

/// Complete preferences state across all WordPerfect 8.1 categories plus Proofing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    pub display: DisplayPrefs,
    pub environment: EnvironmentPrefs,
    pub files: FilesPrefs,
    pub summary: SummaryPrefs,
    pub font: FontPrefs,
    pub convert: ConvertPrefs,
    pub app_bar: AppBarPrefs,
    pub keyboard: KeyboardPrefs,
    pub colors: ColorsPrefs,
    pub print: PrintPrefs,
    pub proofing: ProofingPrefs,
    pub file_menu: FileMenuPrefs,
}

fn fmt_rgb_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

fn parse_rgb_hex(s: &str) -> Option<[u8; 3]> {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

fn parse_bool_val(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn escape_ini_val(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "")
}

fn unescape_ini_val(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

impl Preferences {
    /// Serialize preferences to deterministic `LF`-only INI format.
    pub fn to_ini_string(&self) -> String {
        let mut out = String::new();
        out.push_str("# wordexact preferences (clean-room INI format)\n");

        out.push_str("[display]\n");
        out.push_str(&format!("show_margin_guides = {}\n", self.display.show_margin_guides));
        out.push_str(&format!("show_table_gridlines = {}\n", self.display.show_table_gridlines));
        out.push_str(&format!("table_guides = {}\n", self.display.table_guides));
        out.push_str(&format!("column_guides = {}\n", self.display.column_guides));
        out.push_str(&format!("header_footer_guides = {}\n", self.display.header_footer_guides));
        out.push_str(&format!("shadow_cursor = {}\n", self.display.shadow_cursor));
        out.push_str(&format!("web_page_warning = {}\n", self.display.web_page_warning));
        out.push_str(&format!("toolbars = {}\n", self.display.toolbars.join(", ")));
        out.push_str(&format!("blinking_cursor = {}\n", self.display.blinking_cursor));
        out.push_str(&format!("show_ruler = {}\n", self.display.show_ruler));
        out.push_str(&format!("show_symbols = {}\n", self.display.show_symbols));
        out.push_str(&format!(
            "show_reveal_codes_on_new = {}\n",
            self.display.show_reveal_codes_on_new
        ));
        out.push_str(&format!(
            "reveal_codes_ratio_pct = {}\n",
            self.display.reveal_codes_ratio_pct.clamp(12, 70)
        ));
        out.push_str(&format!("reveal_wrap_lines = {}\n", self.display.reveal_wrap_lines));
        out.push_str(&format!(
            "reveal_show_spaces_as_diamonds = {}\n",
            self.display.reveal_show_spaces_as_diamonds
        ));
        out.push_str(&format!(
            "units_of_measure = {}\n",
            self.display.units_of_measure.as_ini()
        ));
        out.push_str(&format!(
            "status_bar_units = {}\n",
            self.display.status_bar_units.as_ini()
        ));
        out.push_str(&format!("default_view = {}\n", self.display.default_view.as_ini()));
        out.push_str(&format!("default_zoom = {}\n", self.display.default_zoom.as_ini()));

        out.push_str("\n[environment]\n");
        out.push_str(&format!("user_name = {}\n", escape_ini_val(&self.environment.user_name)));
        out.push_str(&format!(
            "user_initials = {}\n",
            escape_ini_val(&self.environment.user_initials)
        ));
        out.push_str(&format!("beep_on_error = {}\n", self.environment.beep_on_error));
        out.push_str(&format!(
            "beep_on_find_failure = {}\n",
            self.environment.beep_on_find_failure
        ));
        out.push_str(&format!(
            "confirm_code_delete = {}\n",
            self.environment.confirm_code_delete
        ));
        out.push_str(&format!(
            "select_whole_words = {}\n",
            self.environment.select_whole_words
        ));
        out.push_str(&format!(
            "display_shortcut_keys = {}\n",
            self.environment.display_shortcut_keys
        ));
        out.push_str(&format!(
            "save_workspace = {}\n",
            self.environment.save_workspace.as_ini()
        ));

        out.push_str("\n[files]\n");
        out.push_str(&format!("default_dir = {}\n", escape_ini_val(&self.files.default_dir)));
        out.push_str(&format!(
            "default_extension = {}\n",
            escape_ini_val(&self.files.default_extension)
        ));
        out.push_str(&format!("backup_dir = {}\n", escape_ini_val(&self.files.backup_dir)));
        out.push_str(&format!(
            "timed_backup_minutes = {}\n",
            self.files.timed_backup_minutes.clamp(0, 1440)
        ));
        out.push_str(&format!(
            "original_doc_backup = {}\n",
            self.files.original_doc_backup
        ));
        out.push_str(&format!("macros_dir = {}\n", escape_ini_val(&self.files.macros_dir)));
        out.push_str(&format!(
            "supplemental_macros_dir = {}\n",
            escape_ini_val(&self.files.supplemental_macros_dir)
        ));
        out.push_str(&format!("styles_dir = {}\n", escape_ini_val(&self.files.styles_dir)));

        // Written only when something differs, so that files of older versions stay as they are.
        if self.file_menu != FileMenuPrefs::default() {
            out.push_str("\n[file_menu]\n");
            for (name, value) in self.file_menu.fields() {
                out.push_str(&format!("{name} = {}\n", escape_ini_val(&value)));
            }
        }

        out.push_str("\n[summary]\n");
        out.push_str(&format!(
            "default_subject_text = {}\n",
            escape_ini_val(&self.summary.default_subject_text)
        ));
        out.push_str(&format!(
            "default_descriptive_type = {}\n",
            escape_ini_val(&self.summary.default_descriptive_type)
        ));
        out.push_str(&format!(
            "use_descriptive_names = {}\n",
            self.summary.use_descriptive_names
        ));
        out.push_str(&format!(
            "create_summary_on_save = {}\n",
            self.summary.create_summary_on_save
        ));

        out.push_str("\n[font]\n");
        out.push_str(&format!(
            "fine_pct = {}\n",
            self.font.size_ratios.fine_pct.clamp(25, 400)
        ));
        out.push_str(&format!(
            "small_pct = {}\n",
            self.font.size_ratios.small_pct.clamp(25, 400)
        ));
        out.push_str(&format!(
            "large_pct = {}\n",
            self.font.size_ratios.large_pct.clamp(25, 400)
        ));
        out.push_str(&format!(
            "very_large_pct = {}\n",
            self.font.size_ratios.very_large_pct.clamp(25, 400)
        ));
        out.push_str(&format!(
            "extra_large_pct = {}\n",
            self.font.size_ratios.extra_large_pct.clamp(25, 400)
        ));
        out.push_str(&format!(
            "super_sub_pct = {}\n",
            self.font.size_ratios.super_sub_pct.clamp(25, 400)
        ));
        out.push_str(&format!(
            "redline_method = {}\n",
            self.font.redline_method.as_ini()
        ));
        out.push_str(&format!("redline_char = {}\n", self.font.redline_char));

        out.push_str("\n[convert]\n");
        out.push_str(&format!(
            "field_delimiter = {}\n",
            escape_ini_val(&self.convert.field_delimiter)
        ));
        out.push_str(&format!(
            "record_delimiter = {}\n",
            escape_ini_val(&self.convert.record_delimiter)
        ));
        out.push_str(&format!(
            "encapsulated_char = {}\n",
            escape_ini_val(&self.convert.encapsulated_char)
        ));
        out.push_str(&format!(
            "strip_chars = {}\n",
            escape_ini_val(&self.convert.strip_chars)
        ));

        out.push_str("\n[app_bar]\n");
        out.push_str(&format!("show_font = {}\n", self.app_bar.show_font));
        out.push_str(&format!("show_mode = {}\n", self.app_bar.show_mode));
        out.push_str(&format!("show_position = {}\n", self.app_bar.show_position));
        out.push_str(&format!(
            "show_macro_status = {}\n",
            self.app_bar.show_macro_status
        ));

        out.push_str("\n[keyboard]\n");
        out.push_str(&format!("profile = {}\n", self.keyboard.profile.as_ini()));

        out.push_str("\n[colors]\n");
        out.push_str(&format!("scheme = {}\n", self.colors.scheme.as_ini()));
        out.push_str(&format!("doc_bg_rgb = {}\n", fmt_rgb_hex(self.colors.doc_bg_rgb)));
        out.push_str(&format!("doc_fg_rgb = {}\n", fmt_rgb_hex(self.colors.doc_fg_rgb)));
        out.push_str(&format!(
            "reveal_bg_rgb = {}\n",
            fmt_rgb_hex(self.colors.reveal_bg_rgb)
        ));
        out.push_str(&format!(
            "reveal_fg_rgb = {}\n",
            fmt_rgb_hex(self.colors.reveal_fg_rgb)
        ));
        out.push_str(&format!(
            "reveal_chip_rgb = {}\n",
            fmt_rgb_hex(self.colors.reveal_chip_rgb)
        ));
        out.push_str(&format!(
            "margin_guide_rgb = {}\n",
            fmt_rgb_hex(self.colors.margin_guide_rgb)
        ));

        out.push_str("\n[print]\n");
        out.push_str(&format!(
            "default_embed_fonts = {}\n",
            self.print.default_embed_fonts
        ));
        out.push_str(&format!(
            "default_emit_page_labels = {}\n",
            self.print.default_emit_page_labels
        ));
        out.push_str(&format!(
            "default_reverse_order = {}\n",
            self.print.default_reverse_order
        ));
        out.push_str(&format!(
            "default_printer = {}\n",
            escape_ini_val(&self.print.default_printer)
        ));
        out.push_str(&format!(
            "default_copies = {}\n",
            self.print.default_copies.clamp(1, 999)
        ));

        out.push_str("\n[proofing]\n");
        out.push_str(&format!(
            "spell_as_you_go = {}\n",
            self.proofing.spell_as_you_go
        ));
        out.push_str(&format!("grammar_as_you_go = {}\n", self.proofing.grammar_as_you_go));
        out.push_str(&format!("prompt_as_you_go = {}\n", self.proofing.prompt_as_you_go));
        out.push_str(&format!("writing_style = {}\n", escape_ini_val(&self.proofing.writing_style)));
        out.push_str(&format!("writing_formality = {}\n", escape_ini_val(&self.proofing.writing_formality)));
        out.push_str(&format!("grammar_classes = {}\n", escape_ini_val(&self.proofing.grammar_classes)));
        out.push_str(&format!(
            "quick_correct_enabled = {}\n",
            self.proofing.quick_correct_enabled
        ));
        out.push_str(&format!(
            "quick_correct_caps_sentence = {}\n",
            self.proofing.quick_correct_caps_sentence
        ));
        out.push_str(&format!(
            "quick_correct_two_caps = {}\n",
            self.proofing.quick_correct_two_caps
        ));
        out.push_str(&format!(
            "quick_correct_smart_quotes = {}\n",
            self.proofing.quick_correct_smart_quotes
        ));
        out.push_str(&format!(
            "quick_correct_double_space = {}\n",
            self.proofing.quick_correct_double_space
        ));
        out.push_str(&format!("quick_correct_off = {}\n", self.proofing.quick_correct_off.join(", ")));
        out.push_str(&format!("quick_correct_sentence_spaces = {}\n", self.proofing.quick_correct_sentence_spaces));
        out.push_str(&format!("quick_correct_quotes = {}\n", self.proofing.quick_correct_quotes));
        // One line for each word; a word that is taken out of the list has no tab behind it.
        for (word, with) in &self.proofing.quick_correct_words {
            let with = with.as_ref().map(|w| format!("\t{w}")).unwrap_or_default();
            let line = format!("{word}{with}").replace(['\n', '\r'], " ");
            out.push_str(&format!("quick_correct_word = {line}\n"));
        }
        out.push_str(&format!(
            "check_duplicate_words = {}\n",
            self.proofing.check_duplicate_words
        ));
        out.push_str(&format!(
            "check_irregular_caps = {}\n",
            self.proofing.check_irregular_caps
        ));
        out.push_str(&format!(
            "ignore_words_with_numbers = {}\n",
            self.proofing.ignore_words_with_numbers
        ));
        out.push_str(&format!(
            "ignore_all_caps = {}\n",
            self.proofing.ignore_all_caps
        ));
        out.push_str(&format!(
            "user_dictionary_path = {}\n",
            escape_ini_val(&self.proofing.user_dictionary_path)
        ));

        out
    }

    /// Parse preferences from an INI string, validating known keys and ignoring unknown keys.
    /// What was changed from `before` to `now`, applied to `self`: two windows can keep their preferences in
    /// one file without undoing each other's changes.
    pub fn with_changes(&self, before: &Self, now: &Self) -> Self {
        /// The lines by section and key, and by word where a key has several lines.
        fn lines(prefs: &Preferences) -> BTreeMap<(String, String), String> {
            let text = prefs.to_ini_string();
            let mut section = "";
            let mut out = BTreeMap::new();
            for line in text.lines() {
                if line.starts_with('[') {
                    section = line;
                } else if let Some((key, value)) = line.split_once(" = ") {
                    let word = value.split('\t').next().filter(|_| key == "quick_correct_word").unwrap_or("");
                    out.insert((section.to_string(), format!("{key} {word}")), line.to_string());
                }
            }
            out
        }
        let (mut all, before, now) = (lines(self), lines(before), lines(now));
        all.retain(|key, _| now.contains_key(key) || !before.contains_key(key));
        for (key, line) in now {
            if before.get(&key) != Some(&line) {
                all.insert(key, line);
            }
        }
        let mut text = String::new();
        for ((section, _), line) in all {
            text.push_str(&format!("{section}\n{line}\n"));
        }
        Self::from_ini_str(&text).unwrap_or_else(|_| self.clone())
    }

    pub fn from_ini_str(input: &str) -> Result<Self, PrefsError> {
        let mut prefs = Self::default();
        let mut section = String::new();

        for (idx, raw_line) in input.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                continue;
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                section = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            let Some((raw_k, raw_v)) = trimmed.split_once('=') else {
                return Err(PrefsError::InvalidLine {
                    line: line_no,
                    message: format!("expected 'key = value', got '{trimmed}'"),
                });
            };
            let key = raw_k.trim().to_ascii_lowercase();
            let val = raw_v.trim();

            let invalid = || PrefsError::InvalidValue {
                key: format!("{section}.{key}"),
                value: val.to_string(),
            };

            match (section.as_str(), key.as_str()) {
                ("display", "show_margin_guides") => {
                    prefs.display.show_margin_guides = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("display", "show_table_gridlines") => {
                    prefs.display.show_table_gridlines = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("display", "table_guides") => {
                    prefs.display.table_guides = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("display", "column_guides") => {
                    prefs.display.column_guides = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("display", "header_footer_guides") => {
                    prefs.display.header_footer_guides = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("display", "toolbars") => {
                    let names = val.split(',').map(str::trim).filter(|n| !n.is_empty());
                    prefs.display.toolbars = names.map(str::to_string).collect();
                }
                ("display", "web_page_warning") => {
                    prefs.display.web_page_warning = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("display", "shadow_cursor") => {
                    prefs.display.shadow_cursor = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("display", "blinking_cursor") => {
                    prefs.display.blinking_cursor = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("display", "show_ruler") => prefs.display.show_ruler = parse_bool_val(val).ok_or_else(invalid)?,
                ("display", "show_symbols") => prefs.display.show_symbols = parse_bool_val(val).ok_or_else(invalid)?,
                ("display", "show_reveal_codes_on_new") => {
                    prefs.display.show_reveal_codes_on_new =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("display", "reveal_codes_ratio_pct") => {
                    let n = val.parse::<u8>().map_err(|_| invalid())?;
                    prefs.display.reveal_codes_ratio_pct = n.clamp(12, 70);
                }
                ("display", "reveal_wrap_lines") => {
                    prefs.display.reveal_wrap_lines = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("display", "reveal_show_spaces_as_diamonds") => {
                    prefs.display.reveal_show_spaces_as_diamonds =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("display", "units_of_measure") => {
                    prefs.display.units_of_measure = MeasureUnit::from_ini(val).ok_or_else(invalid)?;
                }
                ("display", "status_bar_units") => {
                    prefs.display.status_bar_units = MeasureUnit::from_ini(val).ok_or_else(invalid)?;
                }
                ("display", "default_view") => {
                    prefs.display.default_view =
                        DefaultViewPref::from_ini(val).ok_or_else(invalid)?;
                }
                ("display", "default_zoom") => {
                    prefs.display.default_zoom =
                        DefaultZoomPref::from_ini(val).ok_or_else(invalid)?;
                }
                ("environment", "user_name") => {
                    prefs.environment.user_name = unescape_ini_val(val);
                }
                ("environment", "user_initials") => {
                    prefs.environment.user_initials = unescape_ini_val(val);
                }
                ("environment", "beep_on_error") => {
                    prefs.environment.beep_on_error = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("environment", "beep_on_find_failure") => {
                    prefs.environment.beep_on_find_failure =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("environment", "confirm_code_delete") => {
                    prefs.environment.confirm_code_delete =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("environment", "select_whole_words") => {
                    prefs.environment.select_whole_words =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("environment", "display_shortcut_keys") => {
                    prefs.environment.display_shortcut_keys =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("environment", "save_workspace") => {
                    prefs.environment.save_workspace =
                        SaveWorkspacePref::from_ini(val).ok_or_else(invalid)?;
                }
                ("files", "default_dir") => prefs.files.default_dir = unescape_ini_val(val),
                ("files", "default_extension") => {
                    prefs.files.default_extension = unescape_ini_val(val);
                }
                ("files", "backup_dir") => prefs.files.backup_dir = unescape_ini_val(val),
                ("files", "timed_backup_minutes") => {
                    let n = val.parse::<u16>().map_err(|_| invalid())?;
                    prefs.files.timed_backup_minutes = n.clamp(0, 1440);
                }
                ("files", "original_doc_backup") => {
                    prefs.files.original_doc_backup = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("files", "macros_dir") => prefs.files.macros_dir = unescape_ini_val(val),
                ("files", "supplemental_macros_dir") => {
                    prefs.files.supplemental_macros_dir = unescape_ini_val(val);
                }
                ("files", "styles_dir") => prefs.files.styles_dir = unescape_ini_val(val),
                ("file_menu", key) => {
                    if prefs.file_menu.set(key, &unescape_ini_val(val)).is_none() {
                        return Err(invalid());
                    }
                }
                ("summary", "default_subject_text") => {
                    prefs.summary.default_subject_text = unescape_ini_val(val);
                }
                ("summary", "default_descriptive_type") => {
                    prefs.summary.default_descriptive_type = unescape_ini_val(val);
                }
                ("summary", "use_descriptive_names") => {
                    prefs.summary.use_descriptive_names = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("summary", "create_summary_on_save") => {
                    prefs.summary.create_summary_on_save =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("font", "fine_pct") => {
                    prefs.font.size_ratios.fine_pct =
                        val.parse::<u16>().map_err(|_| invalid())?.clamp(25, 400);
                }
                ("font", "small_pct") => {
                    prefs.font.size_ratios.small_pct =
                        val.parse::<u16>().map_err(|_| invalid())?.clamp(25, 400);
                }
                ("font", "large_pct") => {
                    prefs.font.size_ratios.large_pct =
                        val.parse::<u16>().map_err(|_| invalid())?.clamp(25, 400);
                }
                ("font", "very_large_pct") => {
                    prefs.font.size_ratios.very_large_pct =
                        val.parse::<u16>().map_err(|_| invalid())?.clamp(25, 400);
                }
                ("font", "extra_large_pct") => {
                    prefs.font.size_ratios.extra_large_pct =
                        val.parse::<u16>().map_err(|_| invalid())?.clamp(25, 400);
                }
                ("font", "super_sub_pct") => {
                    prefs.font.size_ratios.super_sub_pct =
                        val.parse::<u16>().map_err(|_| invalid())?.clamp(25, 400);
                }
                ("font", "redline_method") => {
                    prefs.font.redline_method =
                        RedlineMethod::from_ini(val).ok_or_else(invalid)?;
                }
                ("font", "redline_char") => {
                    prefs.font.redline_char = val.chars().next().unwrap_or('|');
                }
                ("convert", "field_delimiter") => {
                    prefs.convert.field_delimiter = unescape_ini_val(val);
                }
                ("convert", "record_delimiter") => {
                    prefs.convert.record_delimiter = unescape_ini_val(val);
                }
                ("convert", "encapsulated_char") => {
                    prefs.convert.encapsulated_char = unescape_ini_val(val);
                }
                ("convert", "strip_chars") => prefs.convert.strip_chars = unescape_ini_val(val),
                ("app_bar", "show_font") => {
                    prefs.app_bar.show_font = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("app_bar", "show_mode") => {
                    prefs.app_bar.show_mode = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("app_bar", "show_position") => {
                    prefs.app_bar.show_position = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("app_bar", "show_macro_status") => {
                    prefs.app_bar.show_macro_status = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("keyboard", "profile") => {
                    prefs.keyboard.profile =
                        KeyboardProfile::from_ini(val).ok_or_else(invalid)?;
                }
                ("colors", "scheme") => {
                    prefs.colors.scheme = ColorScheme::from_ini(val).ok_or_else(invalid)?;
                }
                ("colors", "doc_bg_rgb") => {
                    prefs.colors.doc_bg_rgb = parse_rgb_hex(val).ok_or_else(invalid)?;
                }
                ("colors", "doc_fg_rgb") => {
                    prefs.colors.doc_fg_rgb = parse_rgb_hex(val).ok_or_else(invalid)?;
                }
                ("colors", "reveal_bg_rgb") => {
                    prefs.colors.reveal_bg_rgb = parse_rgb_hex(val).ok_or_else(invalid)?;
                }
                ("colors", "reveal_fg_rgb") => {
                    prefs.colors.reveal_fg_rgb = parse_rgb_hex(val).ok_or_else(invalid)?;
                }
                ("colors", "reveal_chip_rgb") => {
                    prefs.colors.reveal_chip_rgb = parse_rgb_hex(val).ok_or_else(invalid)?;
                }
                ("colors", "margin_guide_rgb") => {
                    prefs.colors.margin_guide_rgb = parse_rgb_hex(val).ok_or_else(invalid)?;
                }
                ("print", "default_embed_fonts") => {
                    prefs.print.default_embed_fonts = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("print", "default_emit_page_labels") => {
                    prefs.print.default_emit_page_labels =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("print", "default_reverse_order") => {
                    prefs.print.default_reverse_order = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("print", "default_printer") => {
                    prefs.print.default_printer = unescape_ini_val(val);
                }
                ("print", "default_copies") => {
                    let n = val.parse::<u16>().map_err(|_| invalid())?;
                    prefs.print.default_copies = n.clamp(1, 999);
                }
                ("proofing", "spell_as_you_go") => {
                    prefs.proofing.spell_as_you_go = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "grammar_as_you_go") => {
                    prefs.proofing.grammar_as_you_go = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "prompt_as_you_go") => {
                    prefs.proofing.prompt_as_you_go = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "writing_style") => prefs.proofing.writing_style = unescape_ini_val(val),
                ("proofing", "writing_formality") => prefs.proofing.writing_formality = unescape_ini_val(val),
                ("proofing", "grammar_classes") => prefs.proofing.grammar_classes = unescape_ini_val(val),
                ("proofing", "quick_correct_enabled") => {
                    prefs.proofing.quick_correct_enabled =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "quick_correct_caps_sentence") => {
                    prefs.proofing.quick_correct_caps_sentence =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "quick_correct_two_caps") => {
                    prefs.proofing.quick_correct_two_caps =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "quick_correct_smart_quotes") => {
                    prefs.proofing.quick_correct_smart_quotes =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "quick_correct_double_space") => {
                    prefs.proofing.quick_correct_double_space =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "quick_correct_off") => {
                    prefs.proofing.quick_correct_off =
                        val.split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
                }
                ("proofing", "quick_correct_word") if !val.is_empty() => {
                    let (word, with) = val.split_once('\t').map_or((val, None), |(a, b)| (a, Some(b.to_string())));
                    prefs.proofing.quick_correct_words.push((word.trim().to_string(), with));
                }
                ("proofing", "quick_correct_sentence_spaces") => {
                    prefs.proofing.quick_correct_sentence_spaces = val.to_string();
                }
                ("proofing", "quick_correct_quotes") => {
                    prefs.proofing.quick_correct_quotes = val.to_string();
                }
                ("proofing", "check_duplicate_words") => {
                    prefs.proofing.check_duplicate_words =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "check_irregular_caps") => {
                    prefs.proofing.check_irregular_caps =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "ignore_words_with_numbers") => {
                    prefs.proofing.ignore_words_with_numbers =
                        parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "ignore_all_caps") => {
                    prefs.proofing.ignore_all_caps = parse_bool_val(val).ok_or_else(invalid)?;
                }
                ("proofing", "user_dictionary_path") => {
                    prefs.proofing.user_dictionary_path = unescape_ini_val(val);
                }
                _ => {
                    // Forward compatibility: tolerate unknown sections/keys.
                }
            }
        }

        Ok(prefs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_ini_round_trips_deterministically_with_lf_only() {
        let mut prefs = Preferences::default();
        prefs.display.show_margin_guides = false;
        prefs.display.show_table_gridlines = false;
        prefs.display.reveal_wrap_lines = false;
        prefs.display.reveal_show_spaces_as_diamonds = false;
        prefs.display.units_of_measure = MeasureUnit::Centimeters;
        prefs.display.status_bar_units = MeasureUnit::Millimeters;
        prefs.display.default_view = DefaultViewPref::FitPage;
        prefs.display.default_zoom = DefaultZoomPref::Custom(125);
        prefs.environment.user_name = "Alice\\Smith".to_string();
        prefs.environment.save_workspace = SaveWorkspacePref::PromptOnExit;
        prefs.files.macros_dir = "/tmp/macros".to_string();
        prefs.summary.default_descriptive_type = "Memo".to_string();
        prefs.font.size_ratios.large_pct = 140;
        prefs.font.redline_method = RedlineMethod::MarkAlternatingMargins;
        prefs.convert.field_delimiter = "|".to_string();
        prefs.app_bar.show_macro_status = false;
        prefs.keyboard.profile = KeyboardProfile::Wp60Dos;
        ColorScheme::WpBlue.apply_to(&mut prefs.colors);
        prefs.print.default_reverse_order = true;

        let ini = prefs.to_ini_string();
        assert!(!ini.contains('\r'));
        let parsed = Preferences::from_ini_str(&ini).expect("parse round-trip INI");
        assert_eq!(parsed, prefs);
        assert_eq!(parsed.to_ini_string(), ini);

        // Unknown keys/sections are tolerated for forward compatibility.
        let extended = format!("{ini}\n[future_section]\nnew_key = 42\n");
        assert_eq!(Preferences::from_ini_str(&extended).unwrap(), prefs);
    }

    #[test]
    fn two_windows_keep_their_preferences_in_one_file() {
        let word = |w: &str, with: &str| (w.to_string(), Some(with.to_string()));
        let mut before = Preferences::default();
        before.proofing.quick_correct_words = vec![word("a", "1"), word("b", "2")];
        let (mut other, mut now) = (before.clone(), before.clone());
        other.display.shadow_cursor = false;
        other.proofing.quick_correct_words = vec![word("b", "2"), word("c", "3")];
        now.display.toolbars = vec!["Font".into(), "Tables".into()];
        now.proofing.quick_correct_words.push(word("d", "4"));
        let both = other.with_changes(&before, &now);
        assert!(!both.display.shadow_cursor);
        assert_eq!(both.display.toolbars, now.display.toolbars);
        assert_eq!(both.proofing.quick_correct_words, [word("b", "2"), word("c", "3"), word("d", "4")]);
        assert_eq!(before.with_changes(&before, &before), before);
    }

    #[test]
    fn measure_units_and_color_schemes_convert_accurately() {
        assert_eq!(MeasureUnit::Inches.from_unit(1.0), Wpu(1200));
        assert_eq!(MeasureUnit::Centimeters.from_unit(2.54), Wpu(1200));
        assert_eq!(MeasureUnit::Millimeters.from_unit(25.4), Wpu(1200));
        assert_eq!(MeasureUnit::Points.from_unit(72.0), Wpu(1200));
        assert_eq!(MeasureUnit::Wpu1200.from_unit(345.0), Wpu(345));
        assert_eq!(MeasureUnit::Inches.format_wpu(Wpu(1200)), "1.00\"");
        assert_eq!(MeasureUnit::Centimeters.format_wpu(Wpu(1200)), "2.54 cm");
        assert_eq!(MeasureUnit::Millimeters.format_wpu(Wpu(1200)), "25.4 mm");
        assert_eq!(MeasureUnit::Points.format_wpu(Wpu(1200)), "72.0 pt");
        assert_eq!(MeasureUnit::Wpu1200.format_wpu(Wpu(1200)), "1200 wpu");

        let mut c = ColorsPrefs::default();
        ColorScheme::ClassicPaper.apply_to(&mut c);
        assert_eq!(c.scheme, ColorScheme::ClassicPaper);
        assert_eq!(c.doc_bg_rgb, [252, 248, 234]);
        ColorScheme::WpGrey.apply_to(&mut c);
        assert_eq!(c, ColorsPrefs::default());
    }
}
