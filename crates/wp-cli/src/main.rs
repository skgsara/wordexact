//! Headless CLI and JSON line-protocol runner for automated differential testing.

use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use wp_core::{parse_header, Document, WpdHeader, WPU_PER_INCH};
use wp_render::{PageRenderer, RenderConfig};

#[derive(Debug, Parser)]
#[command(name = "wp-cli", version, about = "Headless runner for wordexact")]
struct Cli {
    #[command(subcommand)]
    command: Subcommands,
}

#[derive(Debug, Subcommand)]
enum Subcommands {
    /// Print workspace/engine metadata as JSON, optionally inspecting a .wpd header.
    Info {
        #[arg(long)]
        wpd: Option<PathBuf>,
    },
    /// Render a document to an RGBA PNG via wp-render.
    Render {
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "")]
        text: String,
        #[arg(long)]
        reveal_codes: bool,
        #[arg(long, default_value_t = 800)]
        width: u32,
        #[arg(long, default_value_t = 600)]
        height: u32,
    },
    /// Run newline-delimited JSON commands from stdin for differential test harnesses.
    Json,
}

/// JSON command protocol accepted by `wp-cli json` (one JSON object per line).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    InsertText { text: String },
    ToggleRevealCodes,
    RenderPng { out: PathBuf },
    DumpRevealCodes,
}

#[derive(Debug, Serialize)]
struct InfoOutput {
    name: &'static str,
    version: &'static str,
    wpu_per_inch: i32,
    crates: [&'static str; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    wpd_header: Option<WpdHeader>,
}

fn execute_command(
    cmd: Command,
    doc: &mut Document,
    config: &mut RenderConfig,
    renderer: &PageRenderer,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    match cmd {
        Command::InsertText { text } => {
            doc.insert_str(&text);
            Ok(serde_json::json!({
                "ok": true,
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
            let wpd_header = match wpd {
                Some(path) => {
                    let bytes = fs::read(&path)?;
                    Some(parse_header(&bytes)?)
                }
                None => None,
            };
            let info = InfoOutput {
                name: "wordexact",
                version: env!("CARGO_PKG_VERSION"),
                wpu_per_inch: WPU_PER_INCH,
                crates: ["wp-core", "wp-render", "wp-gui", "wp-cli"],
                wpd_header,
            };
            println!("{}", serde_json::to_string_pretty(&info)?);
        }
        Subcommands::Render {
            out,
            text,
            reveal_codes,
            width,
            height,
        } => {
            let mut doc = Document::new();
            if !text.is_empty() {
                doc.insert_str(&text);
            }
            let config = RenderConfig {
                width_px: width,
                height_px: height,
                show_reveal_codes: reveal_codes,
                ..RenderConfig::default()
            };
            let buf = PageRenderer::new().render(&doc, &config);
            buf.save_png(&out)?;
            println!(
                "Rendered {}x{} PNG to {}",
                buf.width(),
                buf.height(),
                out.display()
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
}
