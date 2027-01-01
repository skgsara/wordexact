//! Commands of the Format menu for `wp-cli json` (docs/re/35-format-commands.md).

use serde::{Deserialize, Serialize};
use wp_core::border_styles::{BorderFill, BorderStyle, FillStyle};
use wp_core::drop_cap::DropCap;
use wp_core::line_number::LineNumbering;
use wp_core::note_options::SeparatorPlace;
use wp_core::print::DuplexMode;
use wp_core::typesetting::PrinterCommand;
use wp_core::{line_styles, Document, NoteKind, PageNumberMethod, RedlineMethod};

fn note_kind(endnote: bool) -> NoteKind {
    if endnote { NoteKind::Endnote } else { NoteKind::Footnote }
}

/// A border and a fill by the names of WP's lists, and colours with a shade in percent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Looks {
    #[serde(default)]
    border: Option<String>,
    #[serde(default)]
    border_color: Option<[u8; 4]>,
    #[serde(default)]
    fill: Option<String>,
    #[serde(default)]
    fill_colors: Option<[[u8; 4]; 2]>,
}

impl Looks {
    fn choice(&self) -> Result<BorderFill, String> {
        let border = self.border.as_ref().map(|n| BorderStyle::by_name(n).ok_or(format!("no border style {n}")));
        let fill = self.fill.as_ref().map(|n| FillStyle::by_name(n).ok_or(format!("no fill style {n}")));
        Ok(BorderFill {
            border: border.transpose()?,
            border_color: self.border_color,
            fill: fill.transpose()?,
            fill_colors: self.fill_colors,
        })
    }
}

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
    /// Format > Paragraph > Border/Fill; without a border and a fill it switches them off.
    SetParagraphBorder {
        #[serde(flatten)]
        looks: Looks,
        #[serde(default)]
        only_this: bool,
    },
    /// Format > Page > Border/Fill, for the page that starts at the hard page before the cursor.
    SetPageBorder {
        #[serde(flatten)]
        looks: Looks,
        #[serde(default)]
        only_this: bool,
    },
    /// Format > Paragraph > Drop Cap; 0 lines remove it.
    SetDropCap {
        lines: u8,
        #[serde(default)]
        characters: Option<u8>,
        #[serde(default)]
        text_down: u8,
        #[serde(default)]
        margin_percent: u8,
        #[serde(default)]
        no_wrap: bool,
        #[serde(default)]
        allow_descender: bool,
        #[serde(default)]
        allow_diacritic: bool,
        #[serde(default)]
        font: Option<String>,
        #[serde(flatten)]
        looks: Looks,
    },
    /// Hidden text on the tokens from `from` to `to`.
    ToggleHiddenText { from: usize, to: usize },
    /// View > Hidden Text.
    ShowHiddenText { show: bool },
    InsertOverstrike { text: String },
    /// Format > Typesetting > Printer Command: text, or the name of a file.
    InsertPrinterCommand {
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        file: Option<String>,
        /// Pause Printer.
        #[serde(default)]
        pause: bool,
    },
    /// What Format > Typesetting > Word/Letter Spacing sets besides the spacing.
    SetTypesetting {
        #[serde(default)]
        leading_wpu: Option<i16>,
        #[serde(default)]
        kerning: Option<bool>,
        #[serde(default)]
        justification_limits: Option<[u16; 2]>,
        #[serde(default)]
        baseline_placement: Option<bool>,
    },
    SetInitialFont { family: String, size_50pt: u16 },
    /// `printer_dependent`, `left`, `alternating` or `right`.
    SetRedlineMethod {
        method: String,
        #[serde(default)]
        character: Option<char>,
    },
    /// Edge 0 left, 1 right, 2 top, 3 bottom; duplex `off`, `long` or `short`.
    SetTwoSided {
        #[serde(default)]
        edge: u8,
        #[serde(default)]
        offset_wpu: u16,
        #[serde(default)]
        duplex: String,
    },
    /// Increase or Decrease of the Footnote Number and Endnote Number dialogs.
    StepNoteNumber {
        #[serde(default)]
        endnote: bool,
        up: bool,
    },
    /// Footnote Options and Endnote Options. What is left out stays as it is.
    SetNoteOptions {
        #[serde(default)]
        endnote: bool,
        #[serde(default)]
        space_wpu: Option<i32>,
        #[serde(default)]
        keep_together_wpu: Option<i32>,
        #[serde(default)]
        restart_each_page: Option<bool>,
        #[serde(default)]
        continued_message: Option<bool>,
        #[serde(default)]
        below_text: Option<bool>,
        #[serde(default)]
        separator: Option<SeparatorSpec>,
    },
}

/// The line above footnotes. Place 0 left, 1 full, 2 center, 3 right, 4 at `position_wpu`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeparatorSpec {
    /// A name of WP's Line Style list; none for no line.
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    place: u8,
    #[serde(default)]
    position_wpu: u16,
    width_wpu: i32,
    above_wpu: i32,
    below_wpu: i32,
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
            Self::SetParagraphBorder { looks, only_this } => doc.set_paragraph_border(&looks.choice()?, only_this),
            Self::SetPageBorder { looks, only_this } => {
                let start = doc.hard_page_start();
                doc.set_page_border(&looks.choice()?, start, only_this);
            }
            Self::SetDropCap { lines: 0, .. } => doc.set_drop_cap(None),
            Self::SetDropCap {
                lines,
                characters,
                text_down,
                margin_percent,
                no_wrap,
                allow_descender,
                allow_diacritic,
                font,
                looks,
            } => {
                let font_pid = font.map_or(0, |f| doc.font_packet_for(&f));
                let (border_pid, fill_pid) = looks.choice()?.packets(doc);
                let mut cap = DropCap {
                    characters: characters.unwrap_or(1),
                    lines: lines.min(99),
                    text_down: text_down.min(99),
                    no_wrap,
                    allow_descender,
                    allow_diacritic,
                    font_pid,
                    border_pid,
                    fill_pid,
                    ..DropCap::default()
                };
                cap.set_margin_percent(margin_percent);
                doc.set_drop_cap(Some(&cap));
            }
            Self::ToggleHiddenText { from, to } => doc.toggle_hidden_text(from, to),
            Self::ShowHiddenText { show } => doc.show_hidden_text(show),
            Self::InsertOverstrike { text } => doc.insert_overstrike(&text),
            Self::InsertPrinterCommand { text, file, pause } => doc.insert_printer_command(&match (text, file) {
                (None, None) if pause => PrinterCommand::Pause,
                (Some(text), None) if !pause => PrinterCommand::Text(text),
                (None, Some(name)) if !pause => PrinterCommand::File(name),
                _ => return Err("either text, file or pause".into()),
            }),
            Self::SetTypesetting { leading_wpu, kerning, justification_limits, baseline_placement } => {
                leading_wpu.into_iter().for_each(|w| doc.set_leading(w));
                kerning.into_iter().for_each(|on| doc.set_kerning(on));
                justification_limits.into_iter().for_each(|[a, b]| doc.set_justification_limits(a, b));
                baseline_placement.into_iter().for_each(|on| doc.set_baseline_placement(on));
            }
            Self::SetInitialFont { family, size_50pt } => doc.set_initial_font(&family, size_50pt),
            Self::SetRedlineMethod { method, character } => {
                let method = RedlineMethod::from_ini(&method).ok_or(format!("no redline method {method}"))?;
                let character = character.unwrap_or(doc.redline_method().1);
                doc.set_redline_method(method, character);
            }
            Self::SetTwoSided { edge, offset_wpu, duplex } => {
                let duplex = match duplex.as_str() {
                    "" | "off" => DuplexMode::Simplex,
                    "long" => DuplexMode::LongEdge,
                    "short" => DuplexMode::ShortEdge,
                    other => return Err(format!("no duplex mode {other}")),
                };
                let start = doc.hard_page_start();
                doc.set_two_sided(wp_core::two_sided::TwoSided { edge: edge.min(3), offset_wpu, duplex }, start);
            }
            Self::StepNoteNumber { endnote, up } => doc.step_note_number(note_kind(endnote), up),
            Self::SetNoteOptions {
                endnote,
                space_wpu,
                keep_together_wpu,
                restart_each_page,
                continued_message,
                below_text,
                separator,
            } => {
                let kind = note_kind(endnote);
                let mut o = doc.note_options_at_cursor(kind);
                o.space_wpu = space_wpu.unwrap_or(o.space_wpu);
                o.keep_together_wpu = keep_together_wpu.unwrap_or(o.keep_together_wpu);
                o.restart_each_page = restart_each_page.unwrap_or(o.restart_each_page);
                o.continued_message = continued_message.unwrap_or(o.continued_message);
                o.below_text = below_text.unwrap_or(o.below_text);
                if let Some(s) = separator {
                    let style = s.style.map(|n| line_styles::by_name(&n).ok_or(format!("no line style {n}")));
                    o.separator = wp_core::note_options::Separator {
                        style: style.transpose()?,
                        place: SeparatorPlace::from_code(s.place, s.position_wpu),
                        width_wpu: s.width_wpu,
                        above_wpu: s.above_wpu,
                        below_wpu: s.below_wpu,
                    };
                }
                let start = doc.hard_page_start();
                doc.set_note_options(kind, &o, start);
            }
        }
        Ok(serde_json::json!({ "ok": true }))
    }
}
