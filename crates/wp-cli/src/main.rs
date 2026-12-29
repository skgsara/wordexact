//! Headless CLI and JSON line-protocol runner for automated differential testing.

use clap::{Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use wp_core::layout::FontStyle;
use wp_core::{parse_header, Attribute, Document, Token, WpdHeader, Wpu, WPU_PER_INCH};
use wp_render::{PageRenderer, RasterMode, RenderConfig, ViewMode};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliRasterMode {
    Mono,
    Gray,
}

impl From<CliRasterMode> for RasterMode {
    fn from(value: CliRasterMode) -> Self {
        match value {
            CliRasterMode::Mono => RasterMode::Monochrome,
            CliRasterMode::Gray => RasterMode::Grayscale,
        }
    }
}

#[derive(Debug, Parser)]
#[command(name = "wp-cli", version, about = "Headless runner for wordexact")]
struct Cli {
    #[command(subcommand)]
    command: Subcommands,
}

#[derive(Debug, Subcommand)]
enum Subcommands {
    /// Print workspace/engine metadata as JSON, optionally inspecting a .wpd file.
    Info {
        #[arg(long)]
        wpd: Option<PathBuf>,
    },
    /// Open a .wpd file, re-serialize it through wp-core, and write the output .wpd file.
    Roundtrip {
        #[arg(long = "in")]
        input: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        dump_codes: bool,
    },
    /// Inspect a .wpd file's plain text, Reveal Codes stream, token count, and packet count.
    Inspect {
        #[arg(long)]
        wpd: PathBuf,
    },
    /// Lay out a .wpd document in WPU coordinates and emit JSON line breaks and metrics.
    Layout {
        #[arg(long)]
        wpd: PathBuf,
        #[arg(long = "font-dir")]
        font_dirs: Vec<PathBuf>,
        #[arg(long, default_value_t = 100)]
        dpi: u32,
        #[arg(long)]
        no_kerning: bool,
    },
    /// Render a document to an RGBA PNG via wp-render.
    Render {
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        wpd: Option<PathBuf>,
        #[arg(long, default_value = "")]
        text: String,
        #[arg(long)]
        reveal_codes: bool,
        #[arg(long, default_value_t = 0.28)]
        reveal_codes_ratio: f32,
        #[arg(long, default_value_t = 850)]
        width: u32,
        #[arg(long, default_value_t = 600)]
        height: u32,
        #[arg(long, default_value_t = 100)]
        dpi: u32,
        #[arg(long = "font-dir")]
        font_dirs: Vec<PathBuf>,
        #[arg(long)]
        fit_page: bool,
        #[arg(long, value_enum, default_value_t = CliRasterMode::Mono)]
        raster_mode: CliRasterMode,
        #[arg(long)]
        no_margin_guides: bool,
        #[arg(long)]
        show_cursor: bool,
        #[arg(long, default_value_t = 0)]
        scroll_y: i32,
        #[arg(long)]
        page_origin_x: Option<i32>,
        #[arg(long)]
        page_origin_y: Option<i32>,
        #[arg(long)]
        no_kerning: bool,
    },
    /// Run newline-delimited JSON commands from stdin for differential test harnesses.
    Json,
}

/// JSON command protocol accepted by `wp-cli json` (one JSON object per line).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    OpenWpd { path: PathBuf },
    SaveWpd { path: PathBuf },
    InsertText { text: String },
    InsertHardSpace,
    ToggleAttr { attr: Attribute },
    InsertMargin { side: String, inches: f64 },
    MoveCursor { direction: String },
    DeleteBackward,
    DeleteForward,
    ToggleRevealCodes,
    RenderPng { out: PathBuf },
    DumpRevealCodes,
}

#[derive(Debug, Serialize)]
struct PacketSummary {
    id: u16,
    flags: u8,
    packet_type: u8,
    packet_type_name: &'static str,
    use_count: u16,
    hidden_count: u16,
    size: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    font_name: Option<String>,
}

#[derive(Debug, Serialize)]
struct InfoOutput {
    name: &'static str,
    version: &'static str,
    wpu_per_inch: i32,
    crates: [&'static str; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    wpd_header: Option<WpdHeader>,
    #[serde(skip_serializing_if = "Option::is_none")]
    packet_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    packets: Option<Vec<PacketSummary>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    token_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    plain_text_preview: Option<String>,
}

fn summarize_packets(doc: &Document) -> (Option<usize>, Option<Vec<PacketSummary>>) {
    match doc.wpd_prefix() {
        Some(prefix) => {
            let packets = prefix
                .packets
                .iter()
                .map(|p| PacketSummary {
                    id: p.id,
                    flags: p.flags,
                    packet_type: p.packet_type,
                    packet_type_name: p.packet_type_name(),
                    use_count: p.use_count,
                    hidden_count: p.hidden_count,
                    size: p.data.len(),
                    font_name: p.desired_font_name(),
                })
                .collect();
            (Some(prefix.packets.len()), Some(packets))
        }
        None => (None, None),
    }
}

fn preview_text(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

fn build_renderer(font_dirs: &[PathBuf]) -> PageRenderer {
    if font_dirs.is_empty() {
        PageRenderer::new()
    } else {
        PageRenderer::with_font_dirs(font_dirs)
    }
}

fn execute_command(
    cmd: Command,
    doc: &mut Document,
    config: &mut RenderConfig,
    renderer: &PageRenderer,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    match cmd {
        Command::OpenWpd { path } => {
            let bytes = fs::read(&path)?;
            *doc = Document::from_wpd_bytes(&bytes)?;
            let packet_count = doc.wpd_prefix().map(|p| p.packets.len()).unwrap_or(0);
            Ok(serde_json::json!({
                "ok": true,
                "path": path,
                "packet_count": packet_count,
                "cursor": doc.cursor(),
                "token_count": doc.tokens().len(),
            }))
        }
        Command::SaveWpd { path } => {
            let bytes = doc.to_wpd_bytes();
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            fs::write(&path, &bytes)?;
            Ok(serde_json::json!({
                "ok": true,
                "path": path,
                "bytes": bytes.len(),
            }))
        }
        Command::InsertText { text } => {
            doc.insert_str(&text);
            Ok(serde_json::json!({
                "ok": true,
                "cursor": doc.cursor(),
                "token_count": doc.tokens().len(),
            }))
        }
        Command::InsertHardSpace => {
            doc.insert_token(Token::HardSpace);
            Ok(serde_json::json!({
                "ok": true,
                "cursor": doc.cursor(),
                "token_count": doc.tokens().len(),
            }))
        }
        Command::ToggleAttr { attr } => {
            doc.toggle_attribute(attr);
            Ok(serde_json::json!({
                "ok": true,
                "attr": attr,
                "active": doc.is_attribute_active(attr),
                "cursor": doc.cursor(),
                "token_count": doc.tokens().len(),
            }))
        }
        Command::InsertMargin { side, inches } => {
            let wpu = Wpu::from_inches(inches);
            let token = match side.as_str() {
                "left" => Token::MarginLeft(wpu),
                "right" => Token::MarginRight(wpu),
                "top" => Token::MarginTop(wpu),
                "bottom" => Token::MarginBottom(wpu),
                other => return Err(format!("unknown margin side '{other}'").into()),
            };
            doc.insert_token(token);
            Ok(serde_json::json!({
                "ok": true,
                "side": side,
                "wpu": wpu.0,
                "cursor": doc.cursor(),
                "token_count": doc.tokens().len(),
            }))
        }
        Command::MoveCursor { direction } => {
            let moved = match direction.as_str() {
                "left" => doc.move_cursor_left(),
                "right" => doc.move_cursor_right(),
                "home" => {
                    let before = doc.cursor();
                    doc.move_cursor_line_start();
                    doc.cursor() != before
                }
                "end" => {
                    let before = doc.cursor();
                    doc.move_cursor_line_end();
                    doc.cursor() != before
                }
                "doc_start" => {
                    let before = doc.cursor();
                    doc.move_cursor_doc_start();
                    doc.cursor() != before
                }
                "doc_end" => {
                    let before = doc.cursor();
                    doc.move_cursor_doc_end();
                    doc.cursor() != before
                }
                "word_left" => doc.move_cursor_word_left(),
                "word_right" => doc.move_cursor_word_right(),
                "up" => doc.move_cursor_up(),
                "down" => doc.move_cursor_down(),
                other => return Err(format!("unknown cursor direction '{other}'").into()),
            };
            Ok(serde_json::json!({
                "ok": true,
                "moved": moved,
                "cursor": doc.cursor(),
            }))
        }
        Command::DeleteBackward => {
            let deleted = doc.delete_backward().map(|t| t.to_string());
            Ok(serde_json::json!({
                "ok": true,
                "deleted": deleted,
                "cursor": doc.cursor(),
                "token_count": doc.tokens().len(),
            }))
        }
        Command::DeleteForward => {
            let deleted = doc.delete_forward().map(|t| t.to_string());
            Ok(serde_json::json!({
                "ok": true,
                "deleted": deleted,
                "cursor": doc.cursor(),
                "token_count": doc.tokens().len(),
            }))
        }
        Command::ToggleRevealCodes => {
            config.show_reveal_codes = !config.show_reveal_codes;
            Ok(serde_json::json!({
                "ok": true,
                "show_reveal_codes": config.show_reveal_codes,
            }))
        }
        Command::RenderPng { out } => {
            let buf = renderer.render(doc, config);
            buf.save_png(&out)?;
            Ok(serde_json::json!({
                "ok": true,
                "out": out,
                "width": buf.width(),
                "height": buf.height(),
            }))
        }
        Command::DumpRevealCodes => Ok(serde_json::json!({
            "ok": true,
            "plain_text": doc.plain_text(),
            "reveal_codes": doc.reveal_codes_string(),
        })),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Subcommands::Info { wpd } => {
            let (wpd_header, packet_count, packets, token_count, plain_text_preview) = match wpd {
                Some(path) => {
                    let bytes = fs::read(&path)?;
                    let header = parse_header(&bytes)?;
                    match Document::from_wpd_bytes(&bytes) {
                        Ok(doc) => {
                            let (pc, pkts) = summarize_packets(&doc);
                            let tc = Some(doc.tokens().len());
                            let preview = Some(preview_text(&doc.plain_text(), 200));
                            (Some(header), pc, pkts, tc, preview)
                        }
                        Err(_) => (Some(header), None, None, None, None),
                    }
                }
                None => (None, None, None, None, None),
            };
            let info = InfoOutput {
                name: "wordexact",
                version: env!("CARGO_PKG_VERSION"),
                wpu_per_inch: WPU_PER_INCH,
                crates: ["wp-core", "wp-render", "wp-gui", "wp-cli"],
                wpd_header,
                packet_count,
                packets,
                token_count,
                plain_text_preview,
            };
            println!("{}", serde_json::to_string_pretty(&info)?);
        }
        Subcommands::Roundtrip {
            input,
            out,
            dump_codes,
        } => {
            let in_bytes = fs::read(&input)?;
            let doc = Document::from_wpd_bytes(&in_bytes)?;
            let out_bytes = doc.to_wpd_bytes();
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            fs::write(&out, &out_bytes)?;

            let reparsed = Document::from_wpd_bytes(&out_bytes)?;
            let packet_count = doc.wpd_prefix().map(|p| p.packets.len()).unwrap_or(0);
            let mut summary = serde_json::json!({
                "ok": true,
                "input": input,
                "out": out,
                "input_bytes": in_bytes.len(),
                "output_bytes": out_bytes.len(),
                "packet_count": packet_count,
                "token_count": doc.tokens().len(),
                "reparsed_tokens_match": reparsed.tokens() == doc.tokens(),
                "reparsed_text_match": reparsed.plain_text() == doc.plain_text(),
            });
            if dump_codes {
                summary["reveal_codes"] = serde_json::Value::String(doc.reveal_codes_string());
            }
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Subcommands::Inspect { wpd } => {
            let bytes = fs::read(&wpd)?;
            let doc = Document::from_wpd_bytes(&bytes)?;
            let packet_count = doc.wpd_prefix().map(|p| p.packets.len()).unwrap_or(0);
            let out = serde_json::json!({
                "plain_text": doc.plain_text(),
                "reveal_codes": doc.reveal_codes_string(),
                "token_count": doc.tokens().len(),
                "packet_count": packet_count,
            });
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        Subcommands::Layout {
            wpd,
            font_dirs,
            dpi,
            no_kerning,
        } => {
            let bytes = fs::read(&wpd)?;
            let doc = Document::from_wpd_bytes(&bytes)?;
            let renderer = build_renderer(&font_dirs);
            let page = renderer.layout(&doc, !no_kerning);
            let init_style = FontStyle {
                family: page.initial_font_family.clone(),
                bold: false,
                italic: false,
                size_50pt: page.initial_size_50pt,
            };
            let resolved_font = renderer.catalog().resolved_font_name(&init_style);
            let lines_json: Vec<serde_json::Value> = page
                .lines
                .iter()
                .map(|line| {
                    serde_json::json!({
                        "line_index": line.line_index,
                        "text": line.text(),
                        "x_start_wpu": line.x_start_wpu,
                        "y_top_wpu": line.y_top_wpu,
                        "baseline_y_wpu": line.baseline_y_wpu,
                        "line_height_wpu": line.line_height_wpu,
                        "width_wpu": line.width_wpu,
                        "y_top_px": Wpu(line.y_top_wpu).to_pixels(dpi),
                        "baseline_y_px": Wpu(line.baseline_y_wpu).to_pixels(dpi),
                        "ended_by": line.ended_by,
                    })
                })
                .collect();
            let out = serde_json::json!({
                "wpd": wpd,
                "dpi": dpi,
                "loaded_faces": renderer.catalog().face_count(),
                "initial_font_family": page.initial_font_family,
                "initial_size_50pt": page.initial_size_50pt,
                "resolved_font": resolved_font,
                "page_width_wpu": page.page_width_wpu,
                "page_height_wpu": page.page_height_wpu,
                "margin_left_wpu": page.margin_left_wpu,
                "margin_right_wpu": page.margin_right_wpu,
                "margin_top_wpu": page.margin_top_wpu,
                "margin_bottom_wpu": page.margin_bottom_wpu,
                "line_count": page.lines.len(),
                "lines": lines_json,
            });
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        Subcommands::Render {
            out,
            wpd,
            text,
            reveal_codes,
            reveal_codes_ratio,
            width,
            height,
            dpi,
            font_dirs,
            fit_page,
            raster_mode,
            no_margin_guides,
            show_cursor,
            scroll_y,
            page_origin_x,
            page_origin_y,
            no_kerning,
        } => {
            let mut doc = match wpd {
                Some(path) => {
                    let bytes = fs::read(&path)?;
                    Document::from_wpd_bytes(&bytes)?
                }
                None => Document::new(),
            };
            if !text.is_empty() {
                doc.insert_str(&text);
            }
            let config = RenderConfig {
                dpi,
                width_px: width,
                height_px: height,
                show_reveal_codes: reveal_codes,
                reveal_codes_ratio,
                view_mode: if fit_page {
                    ViewMode::FitPage
                } else {
                    ViewMode::PageDirect
                },
                raster_mode: raster_mode.into(),
                show_margin_guides: !no_margin_guides,
                show_cursor,
                scroll_x_px: 0,
                scroll_y_px: scroll_y,
                page_origin_x_px: page_origin_x,
                page_origin_y_px: page_origin_y,
                enable_kerning: !no_kerning,
                selection: None,
            };
            let renderer = build_renderer(&font_dirs);
            let buf = renderer.render(&doc, &config);
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            buf.save_png(&out)?;
            println!(
                "Rendered {}x{} PNG to {} (dpi={}, faces={})",
                buf.width(),
                buf.height(),
                out.display(),
                dpi,
                renderer.catalog().face_count(),
            );
        }
        Subcommands::Json => {
            let mut doc = Document::new();
            let mut config = RenderConfig::default();
            let renderer = PageRenderer::new();
            let stdin = io::stdin();
            let mut stdout = io::stdout();

            for line in stdin.lock().lines() {
                let line = line?;
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let cmd: Command = serde_json::from_str(trimmed)?;
                let response = execute_command(cmd, &mut doc, &mut config, &renderer)?;
                writeln!(stdout, "{}", serde_json::to_string(&response)?)?;
                stdout.flush()?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_command_deserializes_and_executes() {
        let mut doc = Document::new();
        let mut config = RenderConfig {
            width_px: 200,
            height_px: 150,
            ..RenderConfig::default()
        };
        let renderer = PageRenderer::new();

        let insert: Command =
            serde_json::from_str(r#"{"cmd":"insert_text","text":"Alpha\nBeta"}"#).unwrap();
        let resp = execute_command(insert, &mut doc, &mut config, &renderer).unwrap();
        assert_eq!(resp["ok"], true);

        let toggle: Command =
            serde_json::from_str(r#"{"cmd":"toggle_reveal_codes"}"#).unwrap();
        let resp = execute_command(toggle, &mut doc, &mut config, &renderer).unwrap();
        assert_eq!(resp["show_reveal_codes"], true);

        let dump: Command =
            serde_json::from_str(r#"{"cmd":"dump_reveal_codes"}"#).unwrap();
        let resp = execute_command(dump, &mut doc, &mut config, &renderer).unwrap();
        assert_eq!(resp["reveal_codes"], "Alpha[HRt]Beta");
    }

    #[test]
    fn json_editing_and_wpd_roundtrip_commands_work() {
        let mut doc = Document::new();
        let mut config = RenderConfig::default();
        let renderer = PageRenderer::new();

        let margin: Command =
            serde_json::from_str(r#"{"cmd":"insert_margin","side":"left","inches":1.5}"#).unwrap();
        assert_eq!(
            execute_command(margin, &mut doc, &mut config, &renderer).unwrap()["wpu"],
            1800
        );

        let bold_on: Command =
            serde_json::from_str(r#"{"cmd":"toggle_attr","attr":"Bold"}"#).unwrap();
        assert_eq!(
            execute_command(bold_on, &mut doc, &mut config, &renderer).unwrap()["active"],
            true
        );

        let insert: Command =
            serde_json::from_str(r#"{"cmd":"insert_text","text":"Hi"}"#).unwrap();
        execute_command(insert, &mut doc, &mut config, &renderer).unwrap();

        let bold_off: Command =
            serde_json::from_str(r#"{"cmd":"toggle_attr","attr":"Bold"}"#).unwrap();
        assert_eq!(
            execute_command(bold_off, &mut doc, &mut config, &renderer).unwrap()["active"],
            false
        );

        let move_left: Command =
            serde_json::from_str(r#"{"cmd":"move_cursor","direction":"doc_start"}"#).unwrap();
        assert_eq!(
            execute_command(move_left, &mut doc, &mut config, &renderer).unwrap()["cursor"],
            0
        );

        let bytes = doc.to_wpd_bytes();
        let reloaded = Document::from_wpd_bytes(&bytes).unwrap();
        assert_eq!(reloaded.plain_text(), "Hi");
        assert!(reloaded.reveal_codes_string().contains("[Lft Mar:1.50\"]"));
        assert!(reloaded.reveal_codes_string().contains("[Bold On]Hi[Bold Off]"));

        // Save/open roundtrip via temporary path.
        let tmp_path = std::env::temp_dir().join("wp_cli_phase1_test.wpd");
        let save: Command = Command::SaveWpd {
            path: tmp_path.clone(),
        };
        let resp = execute_command(save, &mut doc, &mut config, &renderer).unwrap();
        assert_eq!(resp["ok"], true);

        let mut fresh = Document::new();
        let open: Command = Command::OpenWpd {
            path: tmp_path.clone(),
        };
        let resp = execute_command(open, &mut fresh, &mut config, &renderer).unwrap();
        assert_eq!(resp["ok"], true);
        assert_eq!(resp["packet_count"], 4);
        assert_eq!(fresh.plain_text(), "Hi");
        let _ = fs::remove_file(&tmp_path);
    }
}
