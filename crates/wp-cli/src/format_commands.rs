//! Commands of the Format menu for `wp-cli json` (docs/re/35-format-commands.md).

use serde::{Deserialize, Serialize};
use wp_core::line_number::LineNumbering;
use wp_core::{Document, PageNumberMethod};

fn yes() -> bool {
    true
}

fn one() -> u16 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum FormatCommand {
    /// Format > Line > Numbering.
    SetLineNumbering {
        #[serde(default = "yes")]
        on: bool,
        #[serde(default = "yes")]
        restart_each_page: bool,
        #[serde(default = "yes")]
        count_blank_lines: bool,
        #[serde(default)]
        all_columns: bool,
        #[serde(default)]
        from_margin: bool,
        #[serde(default)]
        position_wpu: Option<u16>,
        #[serde(default = "one")]
        first: u16,
        #[serde(default = "one")]
        interval: u16,
    },
    /// Starting Line Number of the same dialog.
    SetLineNumber { number: u16 },
    /// Numbering Method of the same dialog: 0 numbers, 1 a, 2 A, 3 i, 4 I.
    SetLineNumberMethod { method: u8 },
}

impl FormatCommand {
    pub fn run(self, doc: &mut Document) -> Result<serde_json::Value, String> {
        match self {
            Self::SetLineNumbering {
                on,
                restart_each_page,
                count_blank_lines,
                all_columns,
                from_margin,
                position_wpu,
                first,
                interval,
            } => doc.set_line_numbering(&LineNumbering {
                on,
                restart_each_page,
                count_blank_lines,
                all_columns,
                from_margin,
                position_wpu: position_wpu.unwrap_or(720),
                first,
                interval: interval.clamp(1, 255) as u8,
                font: None,
            }),
            Self::SetLineNumber { number } => doc.set_line_number(number),
            Self::SetLineNumberMethod { method } => {
                let method = PageNumberMethod::from_wpd_code(method).ok_or("method is 0 to 4")?;
                doc.set_line_number_method(method);
            }
        }
        Ok(serde_json::json!({ "ok": true }))
    }
}
