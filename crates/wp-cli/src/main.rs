//! Headless CLI and JSON line-protocol runner for automated differential testing.

mod diff;
mod edit_commands;
mod file_commands;
mod format_commands;
mod graphics_commands;
mod json_session;
mod tools_commands;

pub use json_session::{Command, JsonSession};

use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use wp_core::layout::FontStyle;
use wp_core::{
    decode_wcm_source, encode_wcm_bytes, execute_macro, export_pdf_with_options,
    export_postscript_with_options, parse_header, parse_macro, sha256_hex, Attribute, Document,
    ExportMetadata, ExportOptions, FontEmbedMode, HeadlessMacroHost, LayoutOptions, PageSubset,
    PagedLayout, Token, UndoLog, WpdHeader, Wpu, DEFAULT_MAX_MACRO_STEPS, WPU_PER_INCH,
};
use wp_render::{FontCatalog, PageRenderer, RasterMode, RenderConfig, RenderedView, ViewMode};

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
        /// Also list the text of headers, footers, watermarks, notes, comments and text boxes.
        #[arg(long)]
        parts: bool,
    },
    /// Lay out a .wpd document in WPU coordinates and emit JSON line breaks and metrics.
    Layout {
        #[arg(long)]
        wpd: PathBuf,
        #[arg(long = "font-dir")]
        font_dirs: Vec<PathBuf>,
        #[arg(long, default_value_t = 100)]
        dpi: u32,
        /// Move letter pairs closer together. WordPerfect does not do this by itself.
        #[arg(long)]
        kerning: bool,
        /// Kerning is off anyway; accepted for older scripts.
        #[arg(long, conflicts_with = "kerning")]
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
        /// Optional 1-based page number to align at top (PageDirect) or display (FitPage).
        #[arg(long)]
        page: Option<usize>,
        /// Move letter pairs closer together. WordPerfect does not do this by itself.
        #[arg(long)]
        kerning: bool,
        /// Kerning is off anyway; accepted for older scripts.
        #[arg(long, conflicts_with = "kerning")]
        no_kerning: bool,
        #[arg(long)]
        spell_as_you_go: bool,
        /// Draw the marks of View > Show ¶ (spaces, hard returns, tabs, indents).
        #[arg(long)]
        show_symbols: bool,
        /// Zoom in percent, as in the View menu (25 to 400).
        #[arg(long, default_value_t = 100)]
        zoom: u16,
    },
    /// Export a .wpd document to deterministic PostScript (DSC 3.0).
    ExportPs {
        #[arg(long)]
        wpd: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long = "font-dir")]
        font_dirs: Vec<PathBuf>,
        /// Move letter pairs closer together. WordPerfect does not do this by itself.
        #[arg(long)]
        kerning: bool,
        /// Kerning is off anyway; accepted for older scripts.
        #[arg(long, conflicts_with = "kerning")]
        no_kerning: bool,
        /// Lay out text in printer fonts as the window does. Without this option such text has the
        /// widths of a PostScript printer's fonts, as in WordPerfect's own print, and its lines and
        /// pages can end elsewhere than in the window.
        #[arg(long)]
        window_fonts: bool,
        /// This is the default; accepted for older scripts.
        #[arg(long, hide = true, conflicts_with = "window_fonts")]
        postscript_printer: bool,
        #[arg(long)]
        embed_fonts: bool,
        #[arg(long)]
        pages: Option<String>,
        #[arg(long)]
        reverse: bool,
        /// Two pages of a divided page beside each other, in the order for folding.
        #[arg(long)]
        booklet: bool,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        author: Option<String>,
    },
    /// Export a .wpd document to deterministic PDF 1.4.
    ExportPdf {
        #[arg(long)]
        wpd: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long = "font-dir")]
        font_dirs: Vec<PathBuf>,
        /// Move letter pairs closer together. WordPerfect does not do this by itself.
        #[arg(long)]
        kerning: bool,
        /// Kerning is off anyway; accepted for older scripts.
        #[arg(long, conflicts_with = "kerning")]
        no_kerning: bool,
        /// Lay out text in printer fonts as the window does. Without this option such text has the
        /// widths of a PostScript printer's fonts, as in WordPerfect's own print, and its lines and
        /// pages can end elsewhere than in the window.
        #[arg(long)]
        window_fonts: bool,
        /// This is the default; accepted for older scripts.
        #[arg(long, hide = true, conflicts_with = "window_fonts")]
        postscript_printer: bool,
        #[arg(long)]
        embed_fonts: bool,
        #[arg(long)]
        pages: Option<String>,
        #[arg(long)]
        reverse: bool,
        /// Two pages of a divided page beside each other, in the order for folding.
        #[arg(long)]
        booklet: bool,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        author: Option<String>,
    },
    /// Structurally and canonically compare two .wpd files as JSON.
    DiffWpd {
        #[arg(long)]
        a: PathBuf,
        #[arg(long)]
        b: PathBuf,
        #[arg(long)]
        fail_on_diff: bool,
    },
    /// Execute a PerfectScript .wcm (or plain text) macro against a new or existing .wpd document.
    PlayMacro {
        #[arg(long = "macro")]
        macro_path: PathBuf,
        #[arg(long = "in")]
        input: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        /// JSON list of answers for the dialogs the macro shows: [{"button": "OK", "values": {"Name": "x"}}].
        #[arg(long)]
        answers: Option<PathBuf>,
        #[arg(long = "font-dir")]
        font_dirs: Vec<PathBuf>,
        #[arg(long)]
        dump_codes: bool,
        #[arg(long)]
        fixed_date: Option<String>,
    },
    /// Decode and validate a .wcm macro file and output JSON diagnostics.
    InspectMacro {
        #[arg(long = "macro")]
        macro_path: PathBuf,
    },
    /// Parse and encode a plain-text PerfectScript source file as an uncompiled WP 8.1 .wcm.
    EncodeMacro {
        #[arg(long)]
        src: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Run newline-delimited JSON commands from stdin (or --script) for differential harnesses.
    Json {
        #[arg(long = "font-dir")]
        font_dirs: Vec<PathBuf>,
        #[arg(long)]
        script: Option<PathBuf>,
        #[arg(long, default_value_t = 850)]
        width: u32,
        #[arg(long, default_value_t = 600)]
        height: u32,
        #[arg(long, default_value_t = 100)]
        dpi: u32,
        #[arg(long)]
        page_origin_x: Option<i32>,
        #[arg(long)]
        page_origin_y: Option<i32>,
        #[arg(long)]
        show_cursor: bool,
        /// Move letter pairs closer together. WordPerfect does not do this by itself.
        #[arg(long)]
        kerning: bool,
        /// Kerning is off anyway; accepted for older scripts.
        #[arg(long, conflicts_with = "kerning")]
        no_kerning: bool,
        #[arg(long)]
        continue_on_error: bool,
    },
    /// Run Phase 7 headless micro-benchmarks and output JSON metrics.
    Bench {
        #[arg(long = "font-dir")]
        font_dirs: Vec<PathBuf>,
        #[arg(long, default_value_t = 20)]
        pages: usize,
    },
    /// Generate TOC, Index, TOA, and Cross-References in a .wpd file to fixed-point convergence.
    Generate {
        #[arg(long = "in")]
        input: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long = "font-dir")]
        font_dirs: Vec<PathBuf>,
        /// Move letter pairs closer together. WordPerfect does not do this by itself.
        #[arg(long)]
        kerning: bool,
        /// Kerning is off anyway; accepted for older scripts.
        #[arg(long, conflicts_with = "kerning")]
        no_kerning: bool,
    },
    /// Compare original and revised .wpd files and write a marked-up ([Redln]/[Stkout]) .wpd output.
    Compare {
        #[arg(long)]
        original: PathBuf,
        #[arg(long)]
        revised: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "word")]
        granularity: String,
        #[arg(long)]
        mark_moved: bool,
    },
    /// Recalculate all Table Pro formulas and inline Floating Cells in a .wpd file.
    Recalc {
        #[arg(long = "in")]
        input: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Detect and decode any supported WPG 1.0/2.0, BMP, PNG, JPEG, TIFF, EPS or WMF graphic file.
    InspectGraphic {
        #[arg(long)]
        file: PathBuf,
    },
    /// Rasterize glyphs of a Type 1 font with wordexact's own rasterizer and print the bitmaps
    /// as JSON, in the form `scripts/glyph_reference.py` stores WP's bitmaps.
    GlyphDump {
        /// The font file (.pfb or .pfa).
        #[arg(long)]
        pfb: PathBuf,
        /// Whole pixels per em. Alternatively give --size-50pt and --dpi.
        #[arg(long)]
        ppem: Option<u32>,
        /// Thousandths of a pixel per em, for sizes between whole pixels
        #[arg(long)]
        em_1000: Option<u32>,
        /// The same across, if it is another one
        #[arg(long)]
        across_1000: Option<u32>,
        /// Size in 1/50 pt (600 = 12 pt).
        #[arg(long)]
        size_50pt: Option<u32>,
        #[arg(long, default_value_t = 300)]
        dpi: u32,
        /// Character codes, e.g. "33-126" or "65,66,200-210" (WP's Latin codes; default 33-126).
        #[arg(long)]
        codes: Option<String>,
        /// Glyph names, comma separated, instead of codes.
        #[arg(long)]
        glyphs: Option<String>,
        /// Synthetic italic (the face has no italic of its own).
        #[arg(long)]
        slanted: bool,
        /// Also give the hinted outlines as polygons, in 1/65536 pixel.
        #[arg(long)]
        outlines: bool,
        /// The line of the Outline attribute instead of the filled glyph.
        #[arg(long)]
        contour: bool,
        /// Flatness of curves in 1/65536 pixel, for study.
        #[arg(long)]
        flatness: Option<i32>,
        /// Leave out the clean-up of small sizes (note 29, section 4.4), to see what it does.
        #[arg(long)]
        no_cleanup: bool,
    },
    /// Run clean-room spell checking (and optional Hunspell/wordlist loading) on a .wpd file.
    SpellCheck {
        #[arg(long)]
        wpd: PathBuf,
        #[arg(long)]
        dict: Option<PathBuf>,
        #[arg(long)]
        aff: Option<PathBuf>,
        #[arg(long)]
        wordlist: Option<PathBuf>,
        /// Apply only unambiguous corrections; everything else is just reported.
        #[arg(long)]
        auto_fix: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Look up synonyms and antonyms in the clean-room Thesaurus.
    Thesaurus {
        #[arg(long)]
        word: String,
        #[arg(long)]
        custom: Option<PathBuf>,
    },
    /// Execute a Mail Merge combining a form document with a .wpd, table, or delimited data file.
    MailMerge {
        #[arg(long)]
        form: PathBuf,
        #[arg(long)]
        data: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        delimiter: Option<String>,
        #[arg(long)]
        fixed_date: Option<String>,
        #[arg(long)]
        keep_blank_lines: bool,
    },
    /// Sort lines, paragraphs, merge records, or table rows in a .wpd file.
    Sort {
        #[arg(long)]
        wpd: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "line")]
        record_type: String,
        #[arg(long, default_value = "alpha")]
        key_type: String,
        #[arg(long, default_value = "asc")]
        order: String,
        #[arg(long, default_value_t = 1)]
        field: usize,
        #[arg(long, default_value_t = 1)]
        word: usize,
        #[arg(long)]
        case_sensitive: bool,
    },
    /// Convert between WPD 6-8, OLE2 WPD, encrypted WPD, WP 4.2/5.x, RTF, HTML5, and plain text.
    Convert {
        #[arg(long = "in")]
        input: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        to: Option<String>,
        #[arg(long)]
        password: Option<String>,
        #[arg(long)]
        encrypt_password: Option<String>,
        /// The date that Date codes of an imported WP 4.2/5.x file show (`YYYY-MM-DD`), in
        /// place of today's.
        #[arg(long)]
        fixed_date: Option<String>,
    },
    /// Print a .wpd document via native OS spooler (CUPS / Win32) with dry-run and spool-to-file support.
    Print {
        #[arg(long)]
        wpd: Option<PathBuf>,
        #[arg(long)]
        printer: Option<String>,
        #[arg(long, default_value_t = 1)]
        copies: u16,
        #[arg(long)]
        pages: Option<String>,
        #[arg(long)]
        reverse: bool,
        /// Two pages of a divided page beside each other, in the order for folding.
        #[arg(long)]
        booklet: bool,
        /// `high` (as the printer is set), `medium` or `draft`.
        #[arg(long, default_value = "high")]
        quality: String,
        /// Shades of grey, also on a printer with colours.
        #[arg(long)]
        black: bool,
        #[arg(long)]
        collate: bool,
        #[arg(long)]
        duplex: Option<String>,
        #[arg(long, default_value = "ps")]
        format: String,
        #[arg(long)]
        embed_fonts: bool,
        #[arg(long = "font-dir")]
        font_dirs: Vec<PathBuf>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        spool_file: Option<PathBuf>,
        #[arg(long)]
        list_printers: bool,
    },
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

/// Report text that would be lost off the paper instead of exporting it silently.
fn warn_off_page(layout: &wp_core::DocumentLayout) {
    if let Some(w) = layout.off_page_warning() {
        eprintln!("warning: {w}");
    }
}

fn print_options(enable_kerning: bool, window_fonts: bool) -> LayoutOptions {
    use wp_core::OutputDevice::{PostScriptPrinter, Printer};
    let device = if window_fonts { Printer } else { PostScriptPrinter };
    LayoutOptions { enable_kerning, device, ..LayoutOptions::default() }
}

fn build_renderer(font_dirs: &[PathBuf]) -> PageRenderer {
    if font_dirs.is_empty() {
        PageRenderer::new()
    } else {
        PageRenderer::with_font_dirs(font_dirs)
    }
}

fn write_file_with_parent(path: &PathBuf, bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    wp_core::atomic_write(path, bytes)?;
    Ok(())
}

fn run_json_stream<R: BufRead>(
    reader: R,
    session: &mut JsonSession,
    continue_on_error: bool,
) -> Result<bool, Box<dyn std::error::Error>> {
    let mut stdout = io::stdout();
    let mut had_error = false;
    for line in reader.lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match Command::parse(trimmed) {
            Ok(cmd) => match session.execute(cmd) {
                Ok(resp) => resp,
                Err(err) => {
                    had_error = true;
                    serde_json::json!({
                        "ok": false,
                        "error": err.to_string(),
                    })
                }
            },
            Err(err) => {
                had_error = true;
                serde_json::json!({
                    "ok": false,
                    "error": format!("invalid command JSON: {err}"),
                })
            }
        };
        writeln!(stdout, "{}", serde_json::to_string(&response)?)?;
        stdout.flush()?;
        if had_error && !continue_on_error {
            return Ok(true);
        }
    }
    Ok(had_error)
}

/// The format named by `--from` or `--to`. A name this tool does not know is an error: the
/// document must not come out as WordPerfect under another name.
fn named_format(option: &str, name: Option<&str>) -> Result<Option<wp_core::DocumentFormat>, String> {
    const KNOWN: &str = "wpd, ole2, encrypted, wp51, wp50, wp42, docx, rtf, html, txt, ascii, ascii_generic, \
        latin1, latin_generic, csv; only to read: doc, ws, ascii_srt";
    match name {
        None => Ok(None),
        Some(name) => match wp_core::DocumentFormat::from_name(name) {
            Some(format) if option == "--to" && !format.is_written() => {
                Err(format!("convert: {} files can only be read, not written", format.display_name()))
            }
            Some(format) => Ok(Some(format)),
            None => Err(format!("convert: unknown {option} format '{name}'; known formats: {KNOWN}")),
        },
    }
}

fn main() {
    wp_render::local_time::use_local_time();
    let handle = std::thread::Builder::new()
        .name("wp-cli-main".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| run_main().map_err(|e| format!("{e:?}")))
        .expect("failed to spawn wp-cli main thread");
    match handle.join() {
        Ok(Ok(())) => {}
        Ok(Err(msg)) => {
            eprintln!("Error: {msg}");
            std::process::exit(1);
        }
        Err(panic_payload) => std::panic::resume_unwind(panic_payload),
    }
}

fn run_main() -> Result<(), Box<dyn std::error::Error>> {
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
            write_file_with_parent(&out, &out_bytes)?;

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
                "bytes_identical": out_bytes == in_bytes,
                "reparsed_tokens_match": reparsed.tokens() == doc.tokens(),
                "reparsed_text_match": reparsed.plain_text() == doc.plain_text(),
            });
            if dump_codes {
                summary["reveal_codes"] = serde_json::Value::String(doc.reveal_codes_string());
            }
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Subcommands::Inspect { wpd, parts } => {
            let bytes = fs::read(&wpd)?;
            let doc = Document::from_wpd_bytes(&bytes)?;
            let packet_count = doc.wpd_prefix().map(|p| p.packets.len()).unwrap_or(0);
            let mut out = serde_json::json!({
                "plain_text": doc.plain_text(),
                "reveal_codes": doc.reveal_codes_string(),
                "token_count": doc.tokens().len(),
                "packet_count": packet_count,
            });
            if parts {
                let list: Vec<_> = (0..doc.tokens().len())
                    .filter_map(|at| doc.part_text(at).map(|(kind, text)| (at, kind, text)))
                    .map(|(at, kind, text)| serde_json::json!({"token": at, "kind": format!("{kind:?}"), "text": text}))
                    .collect();
                out["parts"] = serde_json::Value::Array(list);
            }
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        Subcommands::Layout {
            wpd,
            font_dirs,
            dpi,
            kerning,
            no_kerning: _,
        } => {
            let bytes = fs::read(&wpd)?;
            let mut doc = Document::from_wpd_bytes(&bytes)?;
            // As WP shows the file: with the codes of each style as the style is now.
            doc.refresh_styles();
            let renderer = build_renderer(&font_dirs);
            let doc_layout = renderer.layout_document(&doc, kerning);
            let page = doc_layout.first_page();
            let init_style = FontStyle {
                family: page.initial_font_family.as_str().into(),
                bold: false,
                italic: false,
                size_50pt: page.initial_size_50pt,
            };
            let resolved_font = renderer.catalog().resolved_font_name(&init_style);
            let serialize_line = |line: &wp_core::LayoutLine| {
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
                    "justification": line.justification,
                    "ended_by": line.ended_by,
                })
            };
            let lines_json: Vec<serde_json::Value> =
                page.lines.iter().map(serialize_line).collect();
            let pages_json: Vec<serde_json::Value> = doc_layout
                .pages
                .iter()
                .map(|pg| {
                    let mut obj = serde_json::json!({
                        "page_index": pg.page_index,
                        "displayed_page_number": pg.displayed_page_number,
                        "page_width_wpu": pg.page_width_wpu,
                        "page_height_wpu": pg.page_height_wpu,
                        "margin_left_wpu": pg.margin_left_wpu,
                        "margin_right_wpu": pg.margin_right_wpu,
                        "margin_top_wpu": pg.margin_top_wpu,
                        "margin_bottom_wpu": pg.margin_bottom_wpu,
                        "body_top_wpu": pg.body_top_wpu,
                        "body_bottom_wpu": pg.body_bottom_wpu,
                        "header_separator_y_wpu": pg.header_separator_y_wpu,
                        "footer_separator_y_wpu": pg.footer_separator_y_wpu,
                        "header_lines": pg.header_lines.iter().map(serialize_line).collect::<Vec<_>>(),
                        "footer_lines": pg.footer_lines.iter().map(serialize_line).collect::<Vec<_>>(),
                        "page_number_line": pg.page_number_line.as_ref().map(serialize_line),
                        "line_count": pg.lines.len(),
                        "lines": pg.lines.iter().map(serialize_line).collect::<Vec<_>>(),
                    });
                    if !pg.line_numbers.is_empty() {
                        obj["line_numbers"] =
                            serde_json::json!(pg.line_numbers.iter().map(serialize_line).collect::<Vec<_>>());
                    }
                    if !pg.footnote_lines.is_empty() {
                        obj["footnote_lines"] =
                            serde_json::json!(pg.footnote_lines.iter().map(serialize_line).collect::<Vec<_>>());
                    }
                    if !pg.graphics_boxes.is_empty() {
                        obj["graphics_box_count"] = serde_json::json!(pg.graphics_boxes.len());
                        obj["graphics_boxes"] = pg
                            .graphics_boxes
                            .iter()
                            .map(|b| {
                                serde_json::json!({
                                    "token": b.token_index,
                                    "x": b.x_wpu,
                                    "y": b.y_wpu,
                                    "width": b.width_wpu,
                                    "height": b.height_wpu,
                                })
                            })
                            .collect();
                    }
                    obj
                })
                .collect();
            let placed: std::collections::BTreeSet<usize> =
                doc_layout.pages.iter().flat_map(|p| &p.graphics_boxes).map(|b| b.token_index).collect();
            let graphics = wp_core::native_graphics::graphics_codes(doc.tokens().iter());
            let out = serde_json::json!({
                "graphics_codes_not_shown": graphics.iter().filter(|i| !placed.contains(i)).count(),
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
                "page_count": doc_layout.page_count(),
                "pages": pages_json,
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
            page,
            kerning,
            no_kerning: _,
            spell_as_you_go,
            show_symbols,
            zoom,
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
                reveal_codes_ratio_bps: (reveal_codes_ratio.clamp(0.10, 0.70) * 10_000.0).round() as u16,
                view_mode: if fit_page {
                    ViewMode::FitPage
                } else {
                    ViewMode::PageDirect
                },
                raster_mode: raster_mode.into(),
                show_margin_guides: !no_margin_guides,
                guides: wp_render::Guides {
                    table: !no_margin_guides,
                    columns: !no_margin_guides,
                    header_footer: !no_margin_guides,
                },
                show_cursor,
                scroll_x_px: 0,
                scroll_y_px: scroll_y,
                page_origin_x_px: page_origin_x,
                page_origin_y_px: page_origin_y,
                page_index: page.map(|p| p.saturating_sub(1)),
                enable_kerning: kerning,
                selection: None,
                show_spell_as_you_go: spell_as_you_go,
                show_symbols,
                zoom_percent: zoom,
                ..RenderConfig::default()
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
        Subcommands::ExportPs {
            wpd,
            out,
            font_dirs,
            kerning,
            no_kerning: _,
            window_fonts,
            postscript_printer: _,
            embed_fonts,
            pages,
            reverse,
            booklet,
            title,
            author,
        } => {
            let bytes = fs::read(&wpd)?;
            let doc = Document::from_wpd_bytes(&bytes)?;
            let renderer = build_renderer(&font_dirs);
            let doc_layout = renderer.layout_document_with_options(&doc, &print_options(kerning, window_fonts));
            let page_subset = match pages.as_deref() {
                Some(spec) => PageSubset::parse(spec)?,
                None => PageSubset::All,
            };
            let opts = ExportOptions {
                font_embed_mode: if embed_fonts {
                    FontEmbedMode::EmbedType1
                } else {
                    FontEmbedMode::Base14
                },
                page_subset,
                reverse_order: reverse,
                booklet: booklet.then_some(wp_core::Booklet::FrontsFirst),
                emit_page_labels: true,
                metadata: ExportMetadata {
                    title,
                    author,
                    ..ExportMetadata::default()
                },
            };
            let exported_pages = opts
                .page_subset
                .select_indices(doc_layout.page_count(), opts.reverse_order)?
                .len();
            let provider: Option<&dyn wp_core::FontEmbedProvider> =
                if embed_fonts { Some(renderer.catalog()) } else { None };
            let ps_bytes = export_postscript_with_options(&doc_layout, &opts, provider)?;
            write_file_with_parent(&out, &ps_bytes)?;
            let summary = serde_json::json!({
                "ok": true,
                "wpd": wpd,
                "out": out,
                "bytes": ps_bytes.len(),
                "sha256": sha256_hex(&ps_bytes),
                "pages": doc_layout.page_count(),
                "exported_pages": exported_pages,
                "embed_fonts": embed_fonts,
                "off_page_glyphs": doc_layout.off_page_glyphs().0,
                "warnings": doc_layout.off_page_warning().into_iter().collect::<Vec<_>>(),
            });
            warn_off_page(&doc_layout);
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Subcommands::ExportPdf {
            wpd,
            out,
            font_dirs,
            kerning,
            no_kerning: _,
            window_fonts,
            postscript_printer: _,
            embed_fonts,
            pages,
            reverse,
            booklet,
            title,
            author,
        } => {
            let bytes = fs::read(&wpd)?;
            let doc = Document::from_wpd_bytes(&bytes)?;
            let renderer = build_renderer(&font_dirs);
            let doc_layout = renderer.layout_document_with_options(&doc, &print_options(kerning, window_fonts));
            let page_subset = match pages.as_deref() {
                Some(spec) => PageSubset::parse(spec)?,
                None => PageSubset::All,
            };
            let opts = ExportOptions {
                font_embed_mode: if embed_fonts {
                    FontEmbedMode::EmbedType1
                } else {
                    FontEmbedMode::Base14
                },
                page_subset,
                reverse_order: reverse,
                booklet: booklet.then_some(wp_core::Booklet::FrontsFirst),
                emit_page_labels: true,
                metadata: ExportMetadata {
                    title,
                    author,
                    ..ExportMetadata::default()
                },
            };
            let exported_pages = opts
                .page_subset
                .select_indices(doc_layout.page_count(), opts.reverse_order)?
                .len();
            let provider: Option<&dyn wp_core::FontEmbedProvider> =
                if embed_fonts { Some(renderer.catalog()) } else { None };
            let pdf_bytes = export_pdf_with_options(&doc_layout, &opts, provider)?;
            write_file_with_parent(&out, &pdf_bytes)?;
            let summary = serde_json::json!({
                "ok": true,
                "wpd": wpd,
                "out": out,
                "bytes": pdf_bytes.len(),
                "sha256": sha256_hex(&pdf_bytes),
                "pages": doc_layout.page_count(),
                "exported_pages": exported_pages,
                "embed_fonts": embed_fonts,
                "off_page_glyphs": doc_layout.off_page_glyphs().0,
                "warnings": doc_layout.off_page_warning().into_iter().collect::<Vec<_>>(),
            });
            warn_off_page(&doc_layout);
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Subcommands::DiffWpd { a, b, fail_on_diff } => {
            let report = diff::diff_wpd(&a, &b)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            if fail_on_diff && report["canonical_doc_area_equal"] != true {
                std::process::exit(1);
            }
        }
        Subcommands::PlayMacro {
            macro_path,
            input,
            out,
            answers,
            font_dirs,
            dump_codes,
            fixed_date,
        } => {
            let renderer = build_renderer(&font_dirs);
            let macro_bytes = fs::read(&macro_path)?;
            let source = decode_wcm_source(&macro_bytes)?;
            let mut doc = match input {
                Some(ref p) => Document::from_wpd_bytes(&fs::read(p)?)?,
                None => Document::new(),
            };
            let mut host = HeadlessMacroHost::new(&mut doc);
            if let Some(ref p) = input {
                host.doc_path = Some(p.to_string_lossy().into_owned());
            }
            host.fixed_date = fixed_date;
            if let Some(p) = answers {
                host.answers = serde_json::from_slice(&fs::read(&p)?)?;
            }
            let lay_out = |doc: &Document, device| {
                let options = wp_core::LayoutOptions { enable_kerning: true, device, ..Default::default() };
                renderer.layout_document_with_options(doc, &options)
            };
            host.layout = Some(wp_core::MacroLayout::new(&lay_out));
            let run = execute_macro(&source, &mut host, DEFAULT_MAX_MACRO_STEPS)?;
            let out_bytes = doc.to_wpd_bytes_with_layout(&renderer.layout_document(&doc, true));
            write_file_with_parent(&out, &out_bytes)?;
            let mut summary = serde_json::json!({
                // Not ok when commands were skipped: the document is then not what WP would make.
                "ok": run.unknown_commands.is_empty(),
                "unknown_commands": run.unknown_commands,
                "macro": macro_path,
                "out": out,
                "bytes": out_bytes.len(),
                "sha256": sha256_hex(&out_bytes),
                "plain_text": doc.plain_text(),
                "steps_executed": run.steps_executed,
                "commands_executed": run.commands_executed,
                "messages": run.messages,
                "search_matches": run.search_matches,
                "replacements": run.replacements,
                "quit_early": run.quit_early,
            });
            if dump_codes {
                summary["reveal_codes"] = serde_json::json!(doc.reveal_codes_string());
            }
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Subcommands::InspectMacro { macro_path } => {
            let bytes = fs::read(&macro_path)?;
            let (packet_count, has_compiled_bytecode) = match Document::from_wpd_bytes(&bytes) {
                Ok(doc) => match doc.wpd_prefix() {
                    Some(pref) => (
                        Some(pref.packets.len()),
                        pref.packets
                            .iter()
                            .any(|p| matches!(p.packet_type, 0x0A | 0x13 | 0x15) && !p.data.is_empty()),
                    ),
                    None => (None, false),
                },
                Err(_) => (None, false),
            };
            let source = decode_wcm_source(&bytes)?;
            let (parse_ok, statement_count, parse_error) = match parse_macro(&source) {
                Ok(prog) => (true, prog.statements.len(), None),
                Err(e) => (false, 0, Some(e.to_string())),
            };
            let report = serde_json::json!({
                "ok": true,
                "macro": macro_path,
                "bytes": bytes.len(),
                "source": source,
                "statement_count": statement_count,
                "parse_ok": parse_ok,
                "parse_error": parse_error,
                "has_compiled_bytecode": has_compiled_bytecode,
                "packet_count": packet_count,
            });
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Subcommands::EncodeMacro { src, out } => {
            let source = fs::read_to_string(&src)?;
            let prog = parse_macro(&source)?;
            let bytes = encode_wcm_bytes(&source);
            write_file_with_parent(&out, &bytes)?;
            let report = serde_json::json!({
                "ok": true,
                "src": src,
                "out": out,
                "bytes": bytes.len(),
                "sha256": sha256_hex(&bytes),
                "statement_count": prog.statements.len(),
            });
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Subcommands::Json {
            font_dirs,
            script,
            width,
            height,
            dpi,
            page_origin_x,
            page_origin_y,
            show_cursor,
            kerning,
            no_kerning: _,
            continue_on_error,
        } => {
            let config = RenderConfig {
                width_px: width,
                height_px: height,
                dpi,
                page_origin_x_px: page_origin_x,
                page_origin_y_px: page_origin_y,
                show_cursor,
                enable_kerning: kerning,
                ..RenderConfig::default()
            };
            let renderer = build_renderer(&font_dirs);
            let mut session = JsonSession::new(config, renderer);
            let had_error = match script {
                Some(path) => {
                    let file = fs::File::open(path)?;
                    run_json_stream(BufReader::new(file), &mut session, continue_on_error)?
                }
                None => run_json_stream(io::stdin().lock(), &mut session, continue_on_error)?,
            };
            if had_error && !continue_on_error {
                std::process::exit(1);
            }
        }
        Subcommands::Bench { font_dirs, pages } => {
            let report = run_bench(&font_dirs, pages.max(1))?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Subcommands::Generate {
            input,
            out,
            font_dirs,
            kerning,
            no_kerning: _,
        } => {
            let bytes = fs::read(&input)?;
            let mut doc = Document::from_wpd_bytes(&bytes)?;
            let catalog = if font_dirs.is_empty() {
                FontCatalog::discover_default()
            } else {
                FontCatalog::from_dirs(&font_dirs)
            };
            let opts = LayoutOptions {
                enable_kerning: kerning,
                ..LayoutOptions::default()
            };
            let (report, missing) = wp_core::generate::generate_document_in(&mut doc, &catalog, &opts, input.parent());
            for file in missing {
                eprintln!("the concordance file {file} was not found");
            }
            let out_bytes = if doc.save_needs_layout() {
                doc.to_wpd_bytes_with_layout(&wp_core::layout_document_pages(&doc, &catalog, &opts))
            } else {
                doc.to_wpd_bytes()
            };
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            wp_core::atomic_write(&out, &out_bytes)?;
            println!(
                "{}",
                serde_json::to_string(&serde_json::json!({
                    "ok": true,
                    "out": out.display().to_string(),
                    "bytes": out_bytes.len(),
                    "sha256": sha256_hex(&out_bytes),
                    "report": report,
                }))?
            );
        }
        Subcommands::Compare {
            original,
            revised,
            out,
            granularity,
            mark_moved,
        } => {
            let orig_bytes = fs::read(&original)?;
            let rev_bytes = fs::read(&revised)?;
            let orig = Document::from_wpd_bytes(&orig_bytes)?;
            let rev = Document::from_wpd_bytes(&rev_bytes)?;
            let gran = wp_core::CompareGranularity::from_name(&granularity)
                .ok_or_else(|| format!("unknown granularity '{granularity}'"))?;
            let (marked, summary) = wp_core::compare_documents(
                &orig,
                &rev,
                wp_core::CompareOptions {
                    granularity: gran,
                    mark_moved_text: mark_moved,
                },
            );
            let out_bytes = marked.to_wpd_bytes();
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            wp_core::atomic_write(&out, &out_bytes)?;
            println!(
                "{}",
                serde_json::to_string(&serde_json::json!({
                    "ok": true,
                    "out": out.display().to_string(),
                    "bytes": out_bytes.len(),
                    "sha256": sha256_hex(&out_bytes),
                    "summary": summary,
                }))?
            );
        }
        Subcommands::Recalc { input, out } => {
            let bytes = fs::read(&input)?;
            let mut doc = Document::from_wpd_bytes(&bytes)?;
            let report = doc.recalculate_tables();
            let out_bytes = doc.to_wpd_bytes();
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            wp_core::atomic_write(&out, &out_bytes)?;
            println!(
                "{}",
                serde_json::to_string(&serde_json::json!({
                    "ok": true,
                    "out": out.display().to_string(),
                    "bytes": out_bytes.len(),
                    "sha256": sha256_hex(&out_bytes),
                    "report": report,
                }))?
            );
        }
        Subcommands::GlyphDump { pfb, ppem, em_1000, across_1000, size_50pt, dpi, codes, glyphs, slanted, outlines, contour, flatness, no_cleanup } => {
            use wp_render::t1;
            let bytes = fs::read(&pfb)?;
            let font = t1::Font::parse(&bytes).ok_or("not a readable Type 1 font")?;
            let ppem = match (ppem, size_50pt) {
                (Some(p), _) => p,
                (None, Some(s)) => t1::hints::Scale::ppem_for(s, dpi),
                (None, None) if em_1000.is_some() => 0,
                (None, None) => return Err("give --ppem or --size-50pt".into()),
            };
            let sized = match em_1000 {
                Some(em) => match across_1000 {
                    Some(across) => t1::SizedFont::stretched(&font, across, em),
                    None => t1::hints::Scale::exact(em, slanted).map(|s| t1::SizedFont::at(&font, s)),
                },
                None => t1::SizedFont::new(&font, ppem, slanted),
            };
            let mut sized = sized.ok_or("pixels per em out of range (1..=400)")?;
            sized.clean = !no_cleanup;
            sized.hints.tolerance = flatness.unwrap_or(sized.hints.tolerance);
            let mut wanted: Vec<(String, String)> = Vec::new();
            if let Some(names) = glyphs {
                wanted.extend(names.split(',').filter(|n| !n.is_empty()).map(|n| (n.to_string(), n.to_string())));
            } else {
                for part in codes.as_deref().unwrap_or("33-126").split(',') {
                    let (a, b) = match part.split_once('-') {
                        Some((a, b)) => (a.trim().parse::<u32>()?, b.trim().parse::<u32>()?),
                        None => (part.trim().parse::<u32>()?, part.trim().parse::<u32>()?),
                    };
                    for code in a..=b.min(255) {
                        if let Some(name) = t1::parse::wp_latin_glyph_name(code as u8) {
                            wanted.push((code.to_string(), name.to_string()));
                        }
                    }
                }
            }
            let mut out = serde_json::Map::new();
            for (key, name) in wanted {
                let Some(bm) = (if contour { sized.contour(&name) } else { sized.rasterize(&name) }) else { continue };
                let mut entry = serde_json::json!({
                    "name": name, "w": bm.width, "h": bm.height, "left": bm.left, "top": bm.top,
                    "rows": bm.hex_rows(),
                });
                if outlines {
                    // Pixels as decimal text with 5 places would hide the last bit: give 1/65536 px.
                    entry["polygons"] = serde_json::json!(sized.polygons(&name).unwrap_or_default());
                }
                out.insert(key, entry);
            }
            println!("{}", serde_json::to_string(&serde_json::json!({
                "font_name": font.font_name, "ppem": ppem, "slanted": slanted, "glyphs": out,
            }))?);
        }
        Subcommands::InspectGraphic { file } => {
            let bytes = fs::read(&file)?;
            let fmt = wp_core::detect_image_format(&bytes);
            let decoded = wp_core::decode_graphic(&bytes)?;
            let (kind, width, height, primitive_count) = match decoded {
                wp_core::DecodedGraphic::Raster(r) => ("raster", r.width, r.height, 0usize),
                wp_core::DecodedGraphic::Vector(v) => (
                    "vector",
                    v.width_wpu.max(0) as u32,
                    v.height_wpu.max(0) as u32,
                    v.primitives.len(),
                ),
            };
            println!(
                "{}",
                serde_json::to_string(&serde_json::json!({
                    "ok": true,
                    "format": format!("{fmt:?}").to_lowercase(),
                    "kind": kind,
                    "width": width,
                    "height": height,
                    "primitive_count": primitive_count,
                    "bytes": bytes.len(),
                    "sha256": sha256_hex(&bytes),
                }))?
            );
        }
        Subcommands::SpellCheck {
            wpd,
            dict,
            aff,
            wordlist,
            auto_fix,
            out,
        } => {
            let mut sp = wp_core::SpellDictionary::new();
            let mut loaded_extra = 0usize;
            if let Some(wl) = wordlist {
                loaded_extra += sp.load_wordlist_str(&fs::read_to_string(wl)?);
            }
            if let Some(dp) = dict {
                let dic_bytes = fs::read(dp)?;
                let dic_txt = String::from_utf8_lossy(&dic_bytes);
                let aff_txt = match aff {
                    Some(ap) => Some(fs::read_to_string(ap)?),
                    None => None,
                };
                loaded_extra += sp.load_hunspell_dic_aff(&dic_txt, aff_txt.as_deref());
            }
            let bytes = fs::read(&wpd)?;
            let (mut doc, _) = wp_core::import_document(&bytes, None, Some(&wpd), None)?;
            let issues = sp.check_document(&doc);
            let mut fixed: Vec<serde_json::Value> = Vec::new();
            if auto_fix {
                // Back to front, so earlier token positions stay valid.
                for (iss, text) in sp.auto_corrections(&doc).into_iter().rev() {
                    doc.replace_range_with_text(iss.start_tok, iss.end_tok, &text);
                    fixed.push(serde_json::json!({
                        "start": iss.start_tok,
                        "word": iss.word,
                        "replacement": text,
                    }));
                }
                fixed.reverse();
                if let Some(op) = out {
                    write_file_with_parent(&op, &doc.to_wpd_bytes())?;
                }
            }
            let items: Vec<serde_json::Value> = issues
                .into_iter()
                .map(|iss| {
                    serde_json::json!({
                        "start": iss.start_tok,
                        "end": iss.end_tok,
                        "word": iss.word,
                        "kind": format!("{:?}", iss.kind),
                        "suggestions": iss.suggestions,
                    })
                })
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "loaded_extra": loaded_extra,
                    "issue_count": items.len(),
                    "fixed": fixed.len(),
                    "corrections": fixed,
                    "issues": items,
                }))?
            );
        }
        Subcommands::Thesaurus { word, custom } => {
            let mut th = wp_core::Thesaurus::new();
            if let Some(cp) = custom {
                th.load_custom_str(&fs::read_to_string(cp)?);
            }
            let entries: Vec<serde_json::Value> = th
                .lookup(&word)
                .into_iter()
                .map(|e| {
                    serde_json::json!({
                        "headword": e.headword,
                        "pos": e.pos,
                        "gloss": e.gloss,
                        "synonyms": e.synonyms,
                        "antonyms": e.antonyms,
                    })
                })
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "word": word,
                    "entries": entries,
                }))?
            );
        }
        Subcommands::MailMerge {
            form,
            data,
            out,
            delimiter,
            fixed_date,
            keep_blank_lines,
        } => {
            let form_bytes = fs::read(&form)?;
            let (form_doc, _) = wp_core::import_document(&form_bytes, None, Some(&form), None)?;
            let data_bytes = fs::read(&data)?;
            let mut conv_prefs = wp_core::ConvertPrefs::default();
            if let Some(d) = delimiter {
                conv_prefs.field_delimiter = d;
            }
            let ds = wp_core::MergeDataSource::from_file_bytes(&data_bytes, Some(&data), &conv_prefs);
            let opts = wp_core::MergeOptions {
                remove_blank_lines_from_empty_fields: !keep_blank_lines,
                fixed_date,
                ..wp_core::MergeOptions::default()
            };
            // A form may name other files; they are looked for beside the form.
            let folder = form.parent().map(Path::to_path_buf).unwrap_or_default();
            let mut host = wp_core::merge_engine::FolderMergeHost(folder);
            let (merged, report) =
                wp_core::execute_mail_merge_with_host(&form_doc, &ds, &opts, &mut host)?;
            let out_bytes = merged.to_wpd_bytes_laid_out();
            write_file_with_parent(&out, &out_bytes)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "out": out,
                    "bytes": out_bytes.len(),
                    "sha256": sha256_hex(&out_bytes),
                    "report": report,
                }))?
            );
        }
        Subcommands::Sort {
            wpd,
            out,
            record_type,
            key_type,
            order,
            field,
            word,
            case_sensitive,
        } => {
            let bytes = fs::read(&wpd)?;
            let (mut doc, _) = wp_core::import_document(&bytes, None, Some(&wpd), None)?;
            let rt = match record_type.to_ascii_lowercase().as_str() {
                "paragraph" | "para" => wp_core::SortRecordType::Paragraph,
                "merge" | "merge_record" => wp_core::SortRecordType::MergeRecord,
                "table" | "table_row" => wp_core::SortRecordType::TableRow,
                _ => wp_core::SortRecordType::Line,
            };
            let kt = match key_type.to_ascii_lowercase().as_str() {
                "numeric" | "num" => wp_core::SortKeyType::Numeric,
                _ => wp_core::SortKeyType::Alpha,
            };
            let ord = match order.to_ascii_lowercase().as_str() {
                "desc" | "descending" => wp_core::SortOrder::Descending,
                _ => wp_core::SortOrder::Ascending,
            };
            let opts = wp_core::SortOptions {
                record_type: rt,
                keys: vec![wp_core::SortKey {
                    key_type: kt,
                    order: ord,
                    field: field.max(1),
                    line: 1,
                    word: word.max(1).min(i32::MAX as usize) as i32,
                }],
                case_sensitive,
                ..wp_core::SortOptions::default()
            };
            let records_sorted = wp_core::sort_document(&mut doc, &opts)?;
            let out_bytes = doc.to_wpd_bytes();
            write_file_with_parent(&out, &out_bytes)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "out": out,
                    "records_sorted": records_sorted,
                    "bytes": out_bytes.len(),
                    "sha256": sha256_hex(&out_bytes),
                }))?
            );
        }
        Subcommands::Convert {
            input,
            out,
            from,
            to,
            password,
            encrypt_password,
            fixed_date,
        } => {
            if let Some(text) = fixed_date.as_deref() {
                let date = wp_core::dates::DateTime::parse(text)
                    .ok_or_else(|| format!("--fixed-date: {text} is no date (YYYY-MM-DD)"))?;
                wp_core::set_import_date(Some((date.year, date.month, date.day)));
            }
            let in_fmt = named_format("--from", from.as_deref())?;
            let to_fmt = named_format("--to", to.as_deref())?;
            let bytes = fs::read(&input)?;
            let (doc, detected) =
                wp_core::import_document(&bytes, in_fmt, Some(&input), password.as_deref())?;
            let out_fmt = to_fmt
                .or_else(|| {
                    out.extension()
                        .and_then(|e| e.to_str())
                        .and_then(wp_core::DocumentFormat::from_name)
                })
                .unwrap_or(wp_core::DocumentFormat::Wpd68);
            let final_fmt = if encrypt_password.is_some() && out_fmt == wp_core::DocumentFormat::Wpd68 {
                wp_core::DocumentFormat::WpdEncrypted
            } else {
                out_fmt
            };
            let out_bytes =
                wp_core::export_document(&doc, final_fmt, encrypt_password.as_deref())?;
            write_file_with_parent(&out, &out_bytes)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "from": format!("{detected:?}").to_lowercase(),
                    "to": format!("{final_fmt:?}").to_lowercase(),
                    "out": out,
                    "bytes": out_bytes.len(),
                    "sha256": sha256_hex(&out_bytes),
                    "plain_text_len": doc.plain_text().len(),
                }))?
            );
        }
        Subcommands::Print {
            wpd,
            printer,
            copies,
            pages,
            reverse,
            booklet,
            quality,
            black,
            collate,
            duplex,
            format,
            embed_fonts,
            font_dirs,
            dry_run,
            spool_file,
            list_printers,
        } => {
            if list_printers {
                let printers = wp_core::list_printers();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "ok": true,
                        "printers": printers,
                    }))?
                );
            } else {
                let wpd_path = wpd.ok_or("print requires --wpd (or --list-printers)")?;
                let bytes = fs::read(&wpd_path)?;
                let (doc, _) = wp_core::import_document(&bytes, None, Some(&wpd_path), None)?;
                let renderer = build_renderer(&font_dirs);
                let layout = renderer.layout_for_print(&doc, false);
                let payload_format = match format.to_ascii_lowercase().as_str() {
                    "pdf" => wp_core::PrintPayloadFormat::Pdf,
                    _ => wp_core::PrintPayloadFormat::PostScript,
                };
                let duplex_mode = match duplex.as_deref().unwrap_or("simplex").to_ascii_lowercase().as_str() {
                    "long" | "long_edge" | "longedge" => wp_core::DuplexMode::LongEdge,
                    "short" | "short_edge" | "shortedge" => wp_core::DuplexMode::ShortEdge,
                    _ => wp_core::DuplexMode::Simplex,
                };
                let page_subset = match pages.as_deref() {
                    Some(spec) => PageSubset::parse(spec)?,
                    None => PageSubset::All,
                };
                let font_embed_mode = if embed_fonts {
                    FontEmbedMode::EmbedType1
                } else {
                    FontEmbedMode::Base14
                };
                let provider: Option<&dyn wp_core::FontEmbedProvider> = if embed_fonts {
                    Some(renderer.catalog())
                } else {
                    None
                };
                let report = wp_core::print_document_layout(
                    &layout,
                    provider,
                    &wp_core::PrintJobOptions {
                        quality: match quality.as_str() {
                            "draft" => wp_core::PrintQuality::Draft,
                            "medium" => wp_core::PrintQuality::Medium,
                            "high" => wp_core::PrintQuality::High,
                            other => return Err(format!("no print quality {other}").into()),
                        },
                        black_only: black,
                        printer_name: printer,
                        copies: copies.max(1),
                        collate,
                        duplex: duplex_mode,
                        job_title: wpd_path
                            .file_name()
                            .map(|f| f.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "wordexact".to_string()),
                        payload_format,
                        export_options: ExportOptions {
                            font_embed_mode,
                            page_subset,
                            reverse_order: reverse,
                booklet: booklet.then_some(wp_core::Booklet::FrontsFirst),
                            ..ExportOptions::default()
                        },
                        dry_run,
                        spool_to_file: spool_file,
                    },
                )?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "ok": true,
                        "report": report,
                        "warnings": layout.off_page_warning().into_iter().collect::<Vec<_>>(),
                    }))?
                );
            }
        }
    }
    let _ = Attribute::Bold;
    Ok(())
}

fn build_bench_doc(pages: usize) -> Document {
    let mut doc = Document::new();
    let sample_lines = [
        "The quick brown fox jumps over the lazy dog.",
        "WordPerfect 8.1 stores text in a token stream.",
        "Gap buffers give constant-time caret locality.",
        "Incremental pagination caches page checkpoints.",
    ];
    for p in 0..pages {
        doc.insert_str(&format!("Page {} Benchmark Heading", p + 1));
        doc.insert_char('\n');
        for line_idx in 0..32 {
            if line_idx % 7 == 0 {
                doc.insert_token(Token::AttrOn(Attribute::Bold));
                doc.insert_str("Sec: ");
                doc.insert_token(Token::AttrOff(Attribute::Bold));
            }
            doc.insert_str(sample_lines[line_idx % sample_lines.len()]);
            doc.insert_char('\n');
        }
        if p + 1 < pages {
            doc.insert_token(Token::HardPage);
        }
    }
    doc
}

fn run_bench(font_dirs: &[PathBuf], pages: usize) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    // 1. Lazy AFM catalog initialization vs first render.
    let t_cat = Instant::now();
    let cat_probe = if font_dirs.is_empty() {
        FontCatalog::discover_default()
    } else {
        FontCatalog::from_dirs(font_dirs)
    };
    let catalog_init_ms = t_cat.elapsed().as_secs_f64() * 1000.0;
    let face_count = cat_probe.face_count();
    let loaded_afm_before = cat_probe.loaded_afm_count();
    drop(cat_probe);

    let renderer = build_renderer(font_dirs);
    let mut base_doc = build_bench_doc(pages);
    let base_tokens = base_doc.tokens().len();

    // 2. Gap buffer mid-document insert throughput (1,000 single-char inserts).
    let mut gb_doc = base_doc.clone();
    let mid_pos = (gb_doc.tokens().len() / 2).max(gb_doc.min_cursor());
    gb_doc.set_cursor(mid_pos);
    let edits_mid = 1000usize;
    let t_gb = Instant::now();
    for i in 0..edits_mid {
        let ch = (b'a' + (i % 26) as u8) as char;
        gb_doc.insert_char(ch);
    }
    let gb_ms = t_gb.elapsed().as_secs_f64() * 1000.0;
    let gb_final_tokens = gb_doc.tokens().len();
    drop(gb_doc);

    // 3. Delta undo log memory & round-trip speed (200 edits + 200 undos + 200 redos).
    let mut undo_doc = base_doc.clone();
    undo_doc.set_cursor((undo_doc.tokens().len() / 2).max(undo_doc.min_cursor()));
    let mut undo_log = UndoLog::default();
    let mut sel_anchor = None;
    for i in 0..200usize {
        undo_doc.begin_undo_capture();
        undo_doc.insert_char((b'a' + (i % 26) as u8) as char);
        if let Some(entry) = undo_doc.finish_undo_capture(sel_anchor, sel_anchor) {
            undo_log.push(entry);
        }
    }
    let undo_log_bytes = undo_log.estimated_bytes();
    let est_single_clone_bytes = undo_doc.tokens().len() * std::mem::size_of::<Token>()
        + undo_doc
            .wpd_prefix()
            .map_or(0, |p| p.extended_header.len() + p.packets.iter().map(|pk| pk.data.len()).sum::<usize>());
    let est_200x_clone_bytes = est_single_clone_bytes.saturating_mul(200);
    let reduction_factor = if undo_log_bytes > 0 {
        est_200x_clone_bytes as f64 / undo_log_bytes as f64
    } else {
        0.0
    };
    let t_undo = Instant::now();
    for _ in 0..200usize {
        undo_log.undo(&mut undo_doc, &mut sel_anchor);
    }
    let undo_200_ms = t_undo.elapsed().as_secs_f64() * 1000.0;
    let t_redo = Instant::now();
    for _ in 0..200usize {
        undo_log.redo(&mut undo_doc, &mut sel_anchor);
    }
    let redo_200_ms = t_redo.elapsed().as_secs_f64() * 1000.0;
    drop(undo_doc);

    // 4. Incremental layout cache vs cold full-document pagination.
    let layout_opts = LayoutOptions::default();
    let mut cache = PagedLayout::new();
    let t_cold = Instant::now();
    cache.sync(&base_doc, &layout_opts);
    while cache.advance(64, &base_doc, renderer.catalog()) {}
    let page_count = cache.exact_pages();
    let cold_ms = t_cold.elapsed().as_secs_f64() * 1000.0;
    let cold_rebuilt_pages = cache.laid_out();

    // Choose a mid-document character position (near page `pages / 2`).
    let edit_pos = (base_doc.tokens().len() / 2).max(base_doc.min_cursor());
    base_doc.set_cursor(edit_pos);
    base_doc.insert_char('X');
    let t_inc = Instant::now();
    let page_count_after = cache
        .view(&base_doc, renderer.catalog(), &layout_opts, 0..0)
        .total_pages;
    let incremental_ms = t_inc.elapsed().as_secs_f64() * 1000.0;
    let edit_rebuilt_pages = cache.laid_out() - cold_rebuilt_pages;
    let speedup = if incremental_ms > 0.0 {
        cold_ms / incremental_ms
    } else {
        0.0
    };

    // 5. First page render + lazy AFM after-count + caret blink dirty-rect + glyph LRU stats.
    let cfg = RenderConfig {
        width_px: 850,
        height_px: 568,
        dpi: 100,
        show_reveal_codes: true,
        show_cursor: true,
        ..RenderConfig::default()
    };
    let mut render_cache = PagedLayout::new();
    let mut rv_opt: Option<RenderedView> = None;
    let loaded_afm_pre_render = renderer.catalog().loaded_afm_count();
    let t_first_render = Instant::now();
    renderer.render_with_cache_into(&base_doc, &cfg, &mut render_cache, &mut rv_opt);
    let first_render_ms = t_first_render.elapsed().as_secs_f64() * 1000.0;
    let loaded_afm_after = renderer.catalog().loaded_afm_count();
    let face_cache_len = renderer.catalog().face_cache_len();

    let rv = rv_opt.as_mut().expect("rendered view populated");
    let t_blink = Instant::now();
    for i in 0..200usize {
        let _ = rv.set_caret_visible(i % 2 == 0);
    }
    let blink_total_ms = t_blink.elapsed().as_secs_f64() * 1000.0;
    let lru = renderer.catalog().glyph_cache_stats();

    // 6. N-page PostScript and PDF 1.4 export timings.
    let export_opts = ExportOptions::default();
    let t_ps = Instant::now();
    let ps_bytes = renderer.export_postscript_with_options(&base_doc, true, &export_opts)?;
    let ps_ms = t_ps.elapsed().as_secs_f64() * 1000.0;
    let t_pdf = Instant::now();
    let pdf_bytes = renderer.export_pdf_with_options(&base_doc, true, &export_opts)?;
    let pdf_ms = t_pdf.elapsed().as_secs_f64() * 1000.0;

    Ok(serde_json::json!({
        "ok": true,
        "pages_requested": pages,
        "page_count": page_count,
        "page_count_after_edit": page_count_after,
        "base_tokens": base_tokens,
        "gap_buffer_mid_insert": {
            "edits": edits_mid,
            "total_ms": gb_ms,
            "per_edit_us": (gb_ms * 1000.0) / edits_mid as f64,
            "final_tokens": gb_final_tokens,
        },
        "delta_undo_200_edits": {
            "undo_log_bytes": undo_log_bytes,
            "estimated_200x_full_clone_bytes": est_200x_clone_bytes,
            "reduction_factor": reduction_factor,
            "undo_200_ms": undo_200_ms,
            "redo_200_ms": redo_200_ms,
        },
        "incremental_layout": {
            "page_count": page_count,
            "cold_ms": cold_ms,
            "incremental_ms": incremental_ms,
            "speedup": speedup,
            "cold_rebuilt_pages": cold_rebuilt_pages,
            "edit_rebuilt_pages": edit_rebuilt_pages,
        },
        "lazy_afm_startup": {
            "catalog_init_ms": catalog_init_ms,
            "face_count": face_count,
            "loaded_afm_before": loaded_afm_before.min(loaded_afm_pre_render),
            "first_render_ms": first_render_ms,
            "loaded_afm_after": loaded_afm_after,
            "face_cache_len": face_cache_len,
        },
        "caret_blink_and_lru": {
            "blinks": 200,
            "total_ms": blink_total_ms,
            "per_blink_us": (blink_total_ms * 1000.0) / 200.0,
            "entries": lru.entries,
            "bytes": lru.bytes,
            "max_entries": lru.max_entries,
            "max_bytes": lru.max_bytes,
            "hits": lru.hits,
            "misses": lru.misses,
            "evictions": lru.evictions,
        },
        "export_ps_pdf": {
            "ps_ms": ps_ms,
            "ps_bytes": ps_bytes.len(),
            "pdf_ms": pdf_ms,
            "pdf_bytes": pdf_bytes.len(),
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_core::{RawVariableFunction, WpdPrefix};

    fn test_session() -> JsonSession {
        let config = RenderConfig {
            width_px: 200,
            height_px: 150,
            ..RenderConfig::default()
        };
        JsonSession::new(config, PageRenderer::with_font_dirs(&[]))
    }

    /// `wp-cli convert --to doc` wrote a WordPerfect file under the name `o.doc` and said ok.
    #[test]
    fn convert_refuses_a_format_it_does_not_know() {
        assert_eq!(named_format("--to", None), Ok(None));
        assert_eq!(named_format("--to", Some("rtf")), Ok(Some(wp_core::DocumentFormat::Rtf)));
        assert_eq!(named_format("--from", Some("WP51")), Ok(Some(wp_core::DocumentFormat::Wp51)));
        let error = named_format("--to", Some("odt")).unwrap_err();
        assert!(error.contains("unknown --to format 'odt'") && error.contains("rtf"), "{error}");
        assert!(named_format("--from", Some("pages")).is_err());
        let error = named_format("--to", Some("doc")).unwrap_err();
        assert!(error.contains("can only be read"), "{error}");
        assert_eq!(named_format("--from", Some("doc")), Ok(Some(wp_core::DocumentFormat::Doc)));
    }

    #[test]
    fn a_wrong_command_says_what_is_wrong_with_it() {
        let error = |json: &str| Command::parse(json).unwrap_err().to_string();
        assert!(error(r#"{"cmd":"insert_text"}"#).contains("missing field `text`"));
        assert!(error(r#"{"cmd":"set_drop_cap"}"#).contains("missing field `lines`"));
        assert!(error(r#"{"cmd":"nonsense"}"#).contains("unknown variant `nonsense`"));
        for chars in ["chars", "text"] {
            let json = format!(r#"{{"cmd":"insert_overstrike","{chars}":"a/"}}"#);
            assert!(matches!(Command::parse(&json), Ok(Command::InsertOverstrike { .. })));
        }
    }

    /// Right after `insert_table` the cursor is behind the table; the answer was a bare
    /// `{"ok": false}`.
    #[test]
    fn a_table_command_outside_a_table_says_why() {
        let mut session = test_session();
        let run = |session: &mut JsonSession, json: &str| {
            session.execute(Command::parse(json).unwrap()).unwrap()
        };
        run(&mut session, r#"{"cmd":"insert_text","text":"Before"}"#);
        run(&mut session, r#"{"cmd":"press_key","key":"enter"}"#);
        run(&mut session, r#"{"cmd":"insert_table","cols":2,"rows":2,"cells":["1","2","3","4"]}"#);
        let formula = r#"{"cmd":"table_set_cell_formula","row":1,"col":1,"formula":"A1*10"}"#;
        let outside = run(&mut session, formula);
        assert_eq!(outside["ok"], false);
        let error = outside["error"].as_str().unwrap_or_default();
        assert!(error.starts_with("table_set_cell_formula: the cursor is not in a table"), "{outside}");
        run(&mut session, r#"{"cmd":"table_move_cell","dir":"prev"}"#);
        let inside = run(&mut session, formula);
        assert_eq!(inside["ok"], true, "{inside}");
        assert!(inside.get("error").is_none());
        let no_cell = run(&mut session, r#"{"cmd":"table_set_cell_formula","row":9,"col":9,"formula":"1+1"}"#);
        assert_eq!(no_cell["ok"], false);
        assert!(no_cell["error"].as_str().unwrap_or_default().contains("no such cell"), "{no_cell}");
    }

    #[test]
    fn json_command_deserializes_and_executes() {
        let mut session = test_session();

        let insert: Command =
            serde_json::from_str(r#"{"cmd":"insert_text","text":"Alpha\nBeta"}"#).unwrap();
        let resp = session.execute(insert).unwrap();
        assert_eq!(resp["ok"], true);

        let toggle: Command =
            serde_json::from_str(r#"{"cmd":"toggle_reveal_codes"}"#).unwrap();
        let resp = session.execute(toggle).unwrap();
        assert_eq!(resp["show_reveal_codes"], true);

        let dump: Command =
            serde_json::from_str(r#"{"cmd":"dump_reveal_codes"}"#).unwrap();
        let resp = session.execute(dump).unwrap();
        assert_eq!(resp["reveal_codes"], "Alpha[HRt]Beta");
    }

    #[test]
    fn json_editing_and_wpd_roundtrip_commands_work() {
        let mut session = test_session();

        let margin: Command =
            serde_json::from_str(r#"{"cmd":"insert_margin","side":"left","inches":1.5}"#).unwrap();
        assert_eq!(session.execute(margin).unwrap()["wpu"], 1800);

        let bold_on: Command =
            serde_json::from_str(r#"{"cmd":"toggle_attr","attr":"Bold"}"#).unwrap();
        assert_eq!(session.execute(bold_on).unwrap()["active"], true);

        let insert: Command =
            serde_json::from_str(r#"{"cmd":"insert_text","text":"Hi"}"#).unwrap();
        session.execute(insert).unwrap();

        let bold_off: Command =
            serde_json::from_str(r#"{"cmd":"toggle_attr","attr":"Bold"}"#).unwrap();
        assert_eq!(session.execute(bold_off).unwrap()["active"], false);

        let move_left: Command =
            serde_json::from_str(r#"{"cmd":"move_cursor","direction":"doc_start"}"#).unwrap();
        assert_eq!(session.execute(move_left).unwrap()["cursor"], 0);

        let bytes = session.doc.to_wpd_bytes();
        let reloaded = Document::from_wpd_bytes(&bytes).unwrap();
        assert_eq!(reloaded.plain_text(), "Hi");
        assert!(reloaded.reveal_codes_string().contains("[Lft Mar:1.50\"]"));
        assert!(reloaded.reveal_codes_string().contains("[Bold On]Hi[Bold Off]"));

        // Save/open roundtrip via temporary path.
        let tmp_path = std::env::temp_dir().join("wp_cli_phase4_test.wpd");
        let resp = session
            .execute(Command::SaveWpd {
                path: tmp_path.clone(),
            })
            .unwrap();
        assert_eq!(resp["ok"], true);
        assert_eq!(resp["sha256"].as_str().unwrap().len(), 64);

        let mut fresh = test_session();
        let resp = fresh
            .execute(Command::OpenWpd {
                path: tmp_path.clone(),
            })
            .unwrap();
        assert_eq!(resp["ok"], true);
        // The four packets of a new prefix and the five that close it.
        assert_eq!(resp["packet_count"], 9);
        assert_eq!(fresh.doc.plain_text(), "Hi");
        let _ = fs::remove_file(&tmp_path);
    }

    #[test]
    fn json_phase4_type_text_press_key_selection_and_exports_work() {
        let mut s = test_session();

        // type_text emits 0x84 for '-' while insert_text keeps 0x2D.
        s.execute(Command::TypeText {
            text: "a-b".to_string(),
        })
        .unwrap();
        assert!(s.doc.tokens().contains(&Token::RawSingleByte(0x84)));
        assert_eq!(s.doc.plain_text(), "a-b");

        s.execute(Command::PressKey {
            key: "Return".to_string(),
        })
        .unwrap();
        s.execute(Command::PressKey {
            key: "Ctrl+e".to_string(),
        })
        .unwrap();
        s.execute(Command::TypeText {
            text: "Center".to_string(),
        })
        .unwrap();
        s.execute(Command::PressKey {
            key: "Shift+Left".to_string(),
        })
        .unwrap();
        s.execute(Command::PressKey {
            key: "Shift+Left".to_string(),
        })
        .unwrap();
        // Wrap selection "er" in Bold.
        s.execute(Command::PressKey {
            key: "Ctrl+b".to_string(),
        })
        .unwrap();
        assert!(s
            .doc
            .reveal_codes_string()
            .contains("[Just:Center]Cent[Bold On]er[Bold Off]"));

        // Overwrite selection via typing.
        s.execute(Command::PressKey {
            key: "End".to_string(),
        })
        .unwrap();
        s.execute(Command::TypeText {
            text: " xyz".to_string(),
        })
        .unwrap();
        s.execute(Command::PressKey {
            key: "Shift+Left".to_string(),
        })
        .unwrap();
        s.execute(Command::PressKey {
            key: "Shift+Left".to_string(),
        })
        .unwrap();
        s.execute(Command::TypeText {
            text: "Q".to_string(),
        })
        .unwrap();
        assert!(s.doc.plain_text().ends_with(" xQ"));

        // Test export_ps, export_pdf, render_png, dump_layout, and get_state.
        let tmp = std::env::temp_dir().join("wp_cli_phase4_exports");
        let ps_path = tmp.join("out.ps");
        let pdf_path = tmp.join("out.pdf");
        let png_path = tmp.join("out.png");

        let ps_resp = s
            .execute(Command::ExportPs {
                booklet: false,
                range: None,
                out: ps_path.clone(),
                embed_fonts: false,
                pages: None,
                reverse: false,
                title: None,
                author: None,
            })
            .unwrap();
        assert_eq!(ps_resp["ok"], true);
        assert!(fs::read(&ps_path).unwrap().starts_with(b"%!PS-Adobe-3.0\n"));

        let pdf_resp = s
            .execute(Command::ExportPdf {
                booklet: false,
                range: None,
                out: pdf_path.clone(),
                embed_fonts: false,
                pages: None,
                reverse: false,
                title: None,
                author: None,
            })
            .unwrap();
        assert_eq!(pdf_resp["ok"], true);
        assert!(fs::read(&pdf_path).unwrap().starts_with(b"%PDF-1.4\n"));

        let png_resp = s
            .execute(Command::RenderPng {
                out: png_path.clone(),
                reveal_codes: Some(true),
                width: Some(320),
                height: Some(200),
                dpi: None,
                show_cursor: Some(false),
                page_origin_x: None,
                page_origin_y: None,
                page: None,
                reveal_codes_ratio: None,
            })
            .unwrap();
        assert_eq!(png_resp["width"], 320);
        assert_eq!(png_resp["height"], 200);
        assert_eq!(png_resp["rgba_sha256"].as_str().unwrap().len(), 64);

        let layout = s.execute(Command::DumpLayout).unwrap();
        assert!(layout["line_count"].as_u64().unwrap() >= 2);
        let state = s.execute(Command::GetState).unwrap();
        assert_eq!(state["ok"], true);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn json_phase5_multipage_commands_and_diff_canonicalization_work() {
        let mut s = test_session();
        s.execute(serde_json::from_str(r#"{"cmd":"insert_header_footer","kind":"header_a","occurrence":"every","text":"H [Pg #]/[Total Pgs]"}"#).unwrap()).unwrap();
        s.execute(serde_json::from_str(r#"{"cmd":"insert_header_distance","inches":0.25}"#).unwrap()).unwrap();
        s.execute(serde_json::from_str(r#"{"cmd":"insert_footer_distance","inches":0.20}"#).unwrap()).unwrap();
        s.execute(serde_json::from_str(r#"{"cmd":"insert_page_number_method","method":"lower_roman"}"#).unwrap()).unwrap();
        s.execute(serde_json::from_str(r#"{"cmd":"insert_new_page_number","value":5}"#).unwrap()).unwrap();
        s.execute(serde_json::from_str(r#"{"cmd":"insert_page_number_format","format":"P-[Pg #]"}"#).unwrap()).unwrap();
        s.execute(serde_json::from_str(r#"{"cmd":"insert_page_number_position","position":"alternating_top"}"#).unwrap()).unwrap();
        s.execute(serde_json::from_str(r#"{"cmd":"insert_suppress","mask":1}"#).unwrap()).unwrap();
        s.execute(Command::InsertText {
            text: "First page".to_string(),
        })
        .unwrap();
        s.execute(Command::InsertHardPage).unwrap();
        s.execute(serde_json::from_str(r#"{"cmd":"discontinue_header_footer","kind":"header_a"}"#).unwrap()).unwrap();
        s.execute(Command::InsertText {
            text: "Second page".to_string(),
        })
        .unwrap();

        let layout = s.execute(Command::DumpLayout).unwrap();
        assert_eq!(layout["page_count"], 2);
        assert_eq!(layout["pages"][0]["displayed_page_number"], 5);
        assert_eq!(layout["pages"][1]["displayed_page_number"], 6);
        assert!(layout["pages"][1]["header_lines"].as_array().unwrap().is_empty());
        assert_eq!(
            layout["pages"][1]["page_number_line"]["text"],
            "P-vi"
        );

        let st = s.execute(Command::GetState).unwrap();
        assert_eq!(st["page_count"], 2);
        assert_eq!(st["current_page"], 6);

        let tmp = std::env::temp_dir().join("wp_cli_phase5_exports");
        let ps_resp = s
            .execute(Command::ExportPs {
                booklet: false,
                range: None,
                out: tmp.join("p5.ps"),
                embed_fonts: false,
                pages: None,
                reverse: false,
                title: None,
                author: None,
            })
            .unwrap();
        let pdf_resp = s
            .execute(Command::ExportPdf {
                booklet: false,
                range: None,
                out: tmp.join("p5.pdf"),
                embed_fonts: false,
                pages: None,
                reverse: false,
                title: None,
                author: None,
            })
            .unwrap();
        let png_resp = s
            .execute(Command::RenderPng {
                out: tmp.join("p5_p2.png"),
                reveal_codes: Some(false),
                width: Some(300),
                height: Some(200),
                dpi: None,
                show_cursor: Some(false),
                page_origin_x: None,
                page_origin_y: None,
                page: Some(2),
                reveal_codes_ratio: None,
            })
            .unwrap();
        assert_eq!(ps_resp["pages"], 2);
        assert_eq!(pdf_resp["pages"], 2);
        assert_eq!(png_resp["ok"], true);
        let _ = fs::remove_dir_all(&tmp);

        // Verify diff.rs strips deletable trailing bytes on D1:02, D1:1A, D1:1B, D8:02, D9:02.
        let with_del = vec![
            Token::RawVariable(RawVariableFunction::new(
                0xD1,
                0x02,
                vec![0x00, 0x01, 0x00, 0x05, 0x00, 0x0a],
            )),
            Token::RawVariable(RawVariableFunction::new(
                0xD1,
                0x1A,
                vec![0x00, 0x02, 0x00, 0x2c, 0x01, 0xc8, 0x00],
            )),
            Token::RawVariable(RawVariableFunction::new(
                0xD1,
                0x1B,
                vec![0x00, 0x02, 0x00, 0x2c, 0x01, 0xc8, 0x00],
            )),
            Token::RawVariable(RawVariableFunction::new(
                0xD8,
                0x02,
                vec![0x00, 0x04, 0x00, 0x01, 0x00, 0x05, 0x00, 0xaa],
            )),
            Token::RawVariable(RawVariableFunction::new(
                0xD9,
                0x02,
                vec![0x00, 0x02, 0x00, 0x00, 0x03, 0xbb],
            )),
        ];
        let (canon, counts) = diff::canonicalize_tokens(&with_del);
        assert_eq!(counts.d1_02_deletable_stripped, 1);
        assert_eq!(counts.d1_1a_1b_deletable_stripped, 2);
        assert_eq!(counts.d8_02_deletable_stripped, 1);
        assert_eq!(counts.d9_02_deletable_stripped, 1);
        let expected = vec![
            Token::RawVariable(RawVariableFunction::suppress(0x05)),
            Token::RawVariable(RawVariableFunction::header_distance(Wpu(300))),
            Token::RawVariable(RawVariableFunction::footer_distance(Wpu(300))),
            Token::RawVariable(RawVariableFunction::new_page_number_code(5)),
            Token::RawVariable(RawVariableFunction::page_number_method_code(
                wp_core::PageNumberMethod::LowerRoman,
            )),
        ];
        assert_eq!(canon, expected);
    }

    #[test]
    fn diff_wpd_canonicalizes_f1_undo_d0_codes_srt_and_deletable_just() {
        let (prefix, open_style) = WpdPrefix::minimal_wp81();
        let mut tokens_a = open_style.clone();
        // Simulated live WP 8.1 stream with spellcheck, F1 insert/delete spans, D0 04/09, SRt, deletable D3 05, ISRt.
        tokens_a.push(Token::RawVariable(RawVariableFunction::new(
            0xD4,
            0x5F,
            vec![0, 6, 0, 3, 0, 0, 0, 0, 3],
        )));
        tokens_a.push(Token::RawFixed {
            code: 0xF1,
            payload: Box::new(vec![0x02, 0x01, 0x00]),
        });
        tokens_a.push(Token::Char('A'));
        tokens_a.push(Token::RawFixed {
            code: 0xF1,
            payload: Box::new(vec![0x00, 0x02, 0x00]),
        });
        tokens_a.push(Token::Char('Z')); // deleted!
        tokens_a.push(Token::RawFixed {
            code: 0xF1,
            payload: Box::new(vec![0x01, 0x02, 0x00]),
        });
        tokens_a.push(Token::SoftReturn);
        tokens_a.push(Token::Char('B'));
        tokens_a.push(Token::RawSingleByte(0xBC));
        tokens_a.push(Token::Char('D'));
        tokens_a.push(Token::RawFixed {
            code: 0xF1,
            payload: Box::new(vec![0x03, 0x01, 0x00]),
        });
        tokens_a.push(Token::RawVariable(RawVariableFunction::new(
            0xD0,
            0x04,
            vec![0, 0, 0],
        )));
        tokens_a.push(Token::RawVariable(RawVariableFunction::new(
            0xD3,
            0x05,
            vec![0x00, 0x01, 0x00, 0x02, 0x00],
        )));
        tokens_a.push(Token::Char('C'));
        tokens_a.push(Token::RawVariable(RawVariableFunction::new(
            0xD0,
            0x09,
            vec![0, 0, 0],
        )));

        let mut tokens_b = open_style;
        tokens_b.extend([
            Token::Char('A'),
            Token::Char(' '),
            Token::Char('B'),
            Token::Char('D'),
            Token::HardReturn,
            Token::RawVariable(RawVariableFunction::justification(2)),
            Token::Char('C'),
            Token::HardPage,
        ]);

        let tmp = std::env::temp_dir().join("wp_cli_diff_test");
        fs::create_dir_all(&tmp).unwrap();
        let pa = tmp.join("a.wpd");
        let pb = tmp.join("b.wpd");
        fs::write(&pa, prefix.serialize_with_doc_area(&wp_core::encode_document_area(&tokens_a))).unwrap();
        fs::write(&pb, prefix.serialize_with_doc_area(&wp_core::encode_document_area(&tokens_b))).unwrap();

        let report = diff::diff_wpd(&pa, &pb).unwrap();
        assert_eq!(report["header_equal"], true);
        assert_eq!(report["canonical_doc_area_equal"], true);
        assert_eq!(report["plain_text_equal"], true);
        assert_eq!(report["canonical_reveal_codes_equal"], true);
        assert_eq!(report["stripped_volatile_counts"]["a"]["deleted_tokens_skipped"], 1);
        assert_eq!(report["stripped_volatile_counts"]["a"]["d4_5f_spellcheck"], 1);
        assert_eq!(report["stripped_volatile_counts"]["a"]["d0_hard_page_normalized"], 1);
        assert_eq!(report["stripped_volatile_counts"]["a"]["d0_hard_eol_normalized"], 1);
        assert_eq!(report["stripped_volatile_counts"]["a"]["d3_05_deletable_stripped"], 1);
        assert_eq!(report["visual_lines_a"], serde_json::json!(["A", "B", "D", "C"]));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn phase5_m2_json_session_tables_columns_styles_work() {
        let tmp = std::env::temp_dir().join("wp_cli_m2_test");
        fs::create_dir_all(&tmp).unwrap();
        let ps_path = tmp.join("m2.ps");
        let pdf_path = tmp.join("m2.pdf");
        let mut session = JsonSession::new(RenderConfig::default(), PageRenderer::new());

        let r_style = session
            .execute(Command::CreateStyle {
                name: "Emph".to_string(),
                kind: "character".to_string(),
                attrs: vec![wp_core::Attribute::Bold, wp_core::Attribute::Italic],
                justification: None,
                center_on_margins: false,
            })
            .unwrap();
        let emph_pid = r_style["pid"].as_u64().unwrap() as u16;
        assert_eq!(r_style["ok"], true);

        session
            .execute(Command::InsertText {
                text: "Title".to_string(),
            })
            .unwrap();
        session
            .execute(Command::ApplyStyle {
                pid: None,
                name: None,
                heading_level: Some(1),
                start: Some(session.doc.min_cursor()),
                end: Some(session.doc.cursor()),
            })
            .unwrap();
        session.execute(Command::InsertTable {
            cols: 2,
            rows: 2,
            col_widths_wpu: None,
            cells: vec![
                "A1".to_string(),
                "[Bold On]B1[Bold Off]".to_string(),
                "A2".to_string(),
                "B2".to_string(),
            ],
            cell_tokens: None,
            spans: None,
        }).unwrap();
        session
            .execute(Command::InsertColumnsDefine {
                col_type: "newspaper".to_string(),
                num_cols: 2,
                gutter_inches: Some(0.5),
                custom_widths_wpu: None,
                row_spacing: Some(1.0),
            })
            .unwrap();
        session
            .execute(Command::InsertText {
                text: "Left".to_string(),
            })
            .unwrap();
        session.execute(Command::InsertColumnBreak).unwrap();
        session
            .execute(Command::InsertText {
                text: "Right".to_string(),
            })
            .unwrap();
        session.execute(Command::InsertColumnsOff).unwrap();
        session
            .execute(Command::UpdateStyle {
                pid: emph_pid,
                attrs: vec![wp_core::Attribute::Underline],
                justification: None,
            })
            .unwrap();

        let state = session.state_json();
        assert!(state["styles"].as_array().unwrap().len() >= 3);
        let lay = session.layout_json();
        assert!(lay["pages"][0]["table_rule_count"].as_u64().unwrap() > 0);

        let r_ps = session
            .execute(Command::ExportPs {
                booklet: false,
                range: None,
                out: ps_path.clone(),
                embed_fonts: false,
                pages: None,
                reverse: false,
                title: None,
                author: None,
            })
            .unwrap();
        let r_pdf = session
            .execute(Command::ExportPdf {
                booklet: false,
                range: None,
                out: pdf_path.clone(),
                embed_fonts: false,
                pages: None,
                reverse: false,
                title: None,
                author: None,
            })
            .unwrap();
        assert_eq!(r_ps["ok"], true);
        assert_eq!(r_pdf["ok"], true);
        assert!(fs::read_to_string(&ps_path).unwrap().contains(" TF\n"));
        assert!(fs::read(&pdf_path).unwrap().starts_with(b"%PDF-1.4\n"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn phase5_m3_json_export_and_format_commands_work() {
        let mut session = JsonSession::new(RenderConfig::default(), PageRenderer::new());
        session
            .execute(Command::InsertFontFace {
                family: "Helve-WP".to_string(),
                size_pt: Some(18.0),
            })
            .unwrap();
        session
            .execute(Command::InsertTextColor {
                r: 0x00,
                g: 0x33,
                b: 0x99,
            })
            .unwrap();
        session
            .execute(Command::InsertText {
                text: "Page one".to_string(),
            })
            .unwrap();
        session
            .execute(Command::InsertFontSize { size_pt: 12.0 })
            .unwrap();
        session.execute(Command::InsertHardPage).unwrap();
        session
            .execute(Command::InsertPaperSize {
                width_in: Some(11.0),
                height_in: Some(8.5),
                width_wpu: None,
                height_wpu: None,
            })
            .unwrap();
        session
            .execute(Command::InsertText {
                text: "Page two landscape".to_string(),
            })
            .unwrap();
        session.execute(Command::InsertHardPage).unwrap();
        session
            .execute(Command::InsertPaperSize {
                width_in: None,
                height_in: None,
                width_wpu: Some(10_200),
                height_wpu: Some(13_200),
            })
            .unwrap();
        session
            .execute(Command::InsertText {
                text: "Page three".to_string(),
            })
            .unwrap();

        let tmp = std::env::temp_dir().join("wp_cli_phase5_m3_test");
        let ps_path = tmp.join("m3.ps");
        let pdf_path = tmp.join("m3_subset.pdf");
        let r_ps = session
            .execute(Command::ExportPs {
                booklet: false,
                range: None,
                out: ps_path.clone(),
                embed_fonts: true,
                pages: None,
                reverse: false,
                title: Some("M3 Test".to_string()),
                author: Some("wordexact".to_string()),
            })
            .unwrap();
        assert_eq!(r_ps["pages"], 3);
        assert_eq!(r_ps["exported_pages"], 3);
        assert_eq!(r_ps["embed_fonts"], true);
        let ps = fs::read_to_string(&ps_path).unwrap();
        assert!(ps.contains("%%PageOrientation: Landscape\n"));
        assert!(ps.contains("0 0.20 0.60 setrgbcolor\n"));

        let r_pdf = session
            .execute(Command::ExportPdf {
                booklet: false,
                range: None,
                out: pdf_path.clone(),
                embed_fonts: true,
                pages: Some("2-3".to_string()),
                reverse: true,
                title: Some("M3 Subset".to_string()),
                author: Some("wordexact".to_string()),
            })
            .unwrap();
        assert_eq!(r_pdf["pages"], 3);
        assert_eq!(r_pdf["exported_pages"], 2);
        let pdf_bytes = fs::read(&pdf_path).unwrap();
        let pdf_txt = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf_txt.contains("/Title (M3 Subset)"));
        assert!(pdf_txt.contains("/Count 2"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn phase5_m4_json_macros_find_case_summary_and_prefs_work() {
        let tmp = std::env::temp_dir().join("wp_cli_phase5_m4_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let wcm_path = tmp.join("rec.wcm");
        let sum_path = tmp.join("sum.wpd");
        let ini_path = tmp.join("prefs.ini");

        // Record -> pause -> resume -> stop -> save .wcm -> replay.
        let mut rec = test_session();
        rec.execute(Command::RecordMacroStart).unwrap();
        rec.execute(Command::InsertText {
            text: "Hello ".to_string(),
        })
        .unwrap();
        rec.execute(Command::RecordMacroPause).unwrap();
        assert_eq!(rec.state_json()["macro_paused"], true);
        rec.execute(Command::InsertText {
            text: "IGNORED ".to_string(),
        })
        .unwrap();
        rec.execute(Command::RecordMacroPause).unwrap();
        rec.execute(Command::ToggleAttr {
            attr: Attribute::Bold,
        })
        .unwrap();
        rec.execute(Command::InsertText {
            text: "Macro".to_string(),
        })
        .unwrap();
        rec.execute(Command::ToggleAttr {
            attr: Attribute::Bold,
        })
        .unwrap();
        rec.execute(Command::InsertJustification {
            mode: "center".to_string(),
        })
        .unwrap();
        let stop = rec
            .execute(Command::RecordMacroStop {
                out_wcm: Some(wcm_path.clone()),
            })
            .unwrap();
        assert_eq!(stop["ok"], true);
        assert!(!stop["source"].as_str().unwrap().contains("IGNORED"));

        let mut replay = test_session();
        let run = replay
            .execute(Command::PlayMacro {
                path: Some(wcm_path),
                source: None,
                answers: Vec::new(),
            })
            .unwrap();
        assert_eq!(run["ok"], true);
        assert_eq!(replay.doc.plain_text(), "Hello Macro");
        assert!(replay
            .doc
            .reveal_codes_string()
            .contains("[Bold On]Macro[Bold Off]"));
        assert!(replay.doc.reveal_codes_string().contains("[Just:Center]"));

        // Find/Replace & ConvertCase.
        let fr = replay
            .execute(Command::FindReplace {
                find: "macro".to_string(),
                replace: Some("world".to_string()),
                replace_all: false,
                case_sensitive: false,
                whole_word: true,
                backward: true,
                wrap: true,
            })
            .unwrap();
        assert_eq!(fr["found"], true);
        assert_eq!(fr["replaced"], true);
        assert_eq!(replay.doc.plain_text(), "Hello world");

        let len = replay.doc.tokens().len();
        replay
            .execute(Command::ConvertCase {
                mode: "upper".to_string(),
                start: Some(0),
                end: Some(len),
            })
            .unwrap();
        assert_eq!(replay.doc.plain_text(), "HELLO WORLD");

        // Document Summary (0x12) round-trips through .wpd.
        replay
            .execute(Command::SetDocumentSummary {
                descriptive_name: Some("Macro Report".to_string()),
                descriptive_type: Some("Memo".to_string()),
                creation_date: None,
                revision_date: None,
                author: Some("wordexact".to_string()),
                typist: None,
                subject: Some("RE: M4".to_string()),
                account: None,
                keywords: Some("macro".to_string()),
                abstract_text: Some("Summary body".to_string()),
            })
            .unwrap();
        replay
            .execute(Command::SaveWpd {
                path: sum_path.clone(),
            })
            .unwrap();

        let mut loaded = test_session();
        loaded
            .execute(Command::OpenWpd { path: sum_path })
            .unwrap();
        let sum = loaded.execute(Command::GetDocumentSummary).unwrap();
        assert_eq!(sum["summary"]["descriptive_name"], "Macro Report");
        assert_eq!(sum["summary"]["author"], "wordexact");

        // Preferences INI save/load + size_ratios affects DumpLayout line height.
        loaded
            .execute(Command::ToggleAttr {
                attr: Attribute::Large,
            })
            .unwrap();
        loaded
            .execute(Command::InsertText {
                text: "Big".to_string(),
            })
            .unwrap();
        let base_h = loaded.layout_json()["lines"][0]["line_height_wpu"]
            .as_i64()
            .unwrap();
        let mut prefs = wp_core::Preferences::default();
        prefs.font.size_ratios.large_pct = 150;
        loaded
            .execute(Command::SetPreferences {
                prefs: prefs.clone(),
            })
            .unwrap();
        loaded
            .execute(Command::SavePreferences {
                path: ini_path.clone(),
            })
            .unwrap();
        let mut loaded2 = test_session();
        let lp = loaded2
            .execute(Command::LoadPreferences { path: ini_path })
            .unwrap();
        assert_eq!(lp["preferences"]["font"]["size_ratios"]["large_pct"], 150);
        loaded2.doc = loaded.doc.clone();
        let big_h = loaded2.layout_json()["lines"][0]["line_height_wpu"]
            .as_i64()
            .unwrap();
        assert!(big_h > base_h, "expected larger line height ({big_h} > {base_h})");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bench_helper_runs_cleanly() {
        let report = run_bench(&[], 3).expect("run_bench should succeed");
        assert_eq!(report["ok"], true);
        assert_eq!(report["page_count"], 3);
        assert!(report["incremental_layout"]["edit_rebuilt_pages"].as_u64().unwrap() <= 2);
        assert!(report["delta_undo_200_edits"]["reduction_factor"].as_f64().unwrap() > 1.0);
        assert!(report["export_ps_pdf"]["ps_bytes"].as_u64().unwrap() > 0);
        assert!(report["export_ps_pdf"]["pdf_bytes"].as_u64().unwrap() > 0);
    }

    #[test]
    fn phase9_m1_json_commands_and_diff_canonicalizers() {
        let mut sess = test_session();
        let cmds = vec![
            r#"{"cmd":"set_tab_set","relative":true,"origin_wpu":0,"stops":[{"pos_wpu":1800,"align":"center"},{"pos_wpu":3600,"align":"right","dot_leader":true}]}"#,
            r#"{"cmd":"insert_tab_action","action":"center_tab"}"#,
            r#"{"cmd":"insert_hanging_indent"}"#,
            r#"{"cmd":"set_decimal_align_char","ch":","}"#,
            r#"{"cmd":"set_dot_leader","ch":".","spaces":1}"#,
            r#"{"cmd":"set_hyphenation","enabled":true}"#,
            r#"{"cmd":"set_hzone","left_pct":12,"right_pct":5}"#,
            r#"{"cmd":"insert_soft_hyphen"}"#,
            r#"{"cmd":"insert_cancel_hyphenation"}"#,
            r#"{"cmd":"set_widow_orphan","enabled":true}"#,
            r#"{"cmd":"insert_cond_eop","lines":3}"#,
            r#"{"cmd":"set_block_protect","on":true}"#,
            r#"{"cmd":"set_block_protect","on":false}"#,
            r#"{"cmd":"set_center_page","mode":"current_on"}"#,
            r#"{"cmd":"insert_advance","kind":"down","amount_wpu":600}"#,
            r#"{"cmd":"insert_delay_codes","pages":1,"margin_left_wpu":1800}"#,
            r#"{"cmd":"insert_wp_char","set":3,"char_num":0}"#,
            r#"{"cmd":"set_render_config","view_mode":"draft"}"#,
            r#"{"cmd":"set_render_config","view_mode":"two_page"}"#,
        ];
        for line in cmds {
            let cmd: Command = serde_json::from_str(line).unwrap();
            let resp = sess.execute(cmd).unwrap();
            assert_eq!(resp["ok"], true, "failed cmd {line}: {resp}");
        }
        assert_eq!(sess.config.view_mode, ViewMode::TwoPage);

        // Verify canonicalizer strips deletable caches and normalizes 0xD1 0x15 opaque ID.
        let mut delay_a = wp_core::RawVariableFunction::delay_codes_code(5, 2);
        let mut delay_b = wp_core::RawVariableFunction::delay_codes_code(5, 2);
        delay_b.body[6] = 0xAA;
        delay_b.body[7] = 0xBB;
        let mut tab_a = wp_core::RawVariableFunction::tab_action_code(wp_core::TabAction::CenterTab { dot_leader: false });
        tab_a.body = vec![0x00, 0x00, 0x00, 0x12, 0x34];
        let (ca, counts_a) = diff::canonicalize_tokens(&[Token::RawVariable(delay_a.clone()), Token::RawVariable(tab_a)]);
        let (cb, counts_b) = diff::canonicalize_tokens(&[
            Token::RawVariable(delay_b),
            Token::RawVariable(wp_core::RawVariableFunction::tab_action_code(wp_core::TabAction::CenterTab { dot_leader: false })),
        ]);
        delay_a.body[6] = 0;
        delay_a.body[7] = 0;
        assert_eq!(ca, cb);
        assert_eq!(ca[0], Token::RawVariable(delay_a));
        assert_eq!(counts_a.d1_15_opaque_id_normalized, 1);
        assert_eq!(counts_a.e0_tab_action_stripped, 1);
        assert_eq!(counts_b.d1_15_opaque_id_normalized, 1);
    }

    #[test]
    fn phase9_m3_json_commands_and_diff_canonicalizer() {
        let mut sess = json_session::JsonSession::new(
            RenderConfig::default(),
            PageRenderer::new(),
        );
        let cmds = [
            r#"{"cmd":"insert_image_box","synthetic":"png_gradient","def":{"width_wpu":1800,"height_wpu":1200,"wrap":"square_left"},"caption":"Fig 1"}"#,
            r#"{"cmd":"insert_text_box","text":"Callout","def":{"width_wpu":2400,"height_wpu":600,"fill_rgb":[240,244,250]}}"#,
            r#"{"cmd":"insert_vector_box","scene":{"width_wpu":1800,"height_wpu":1200,"shapes":[{"type":"rect","x":100,"y":100,"w":600,"h":400,"fill_rgb":[42,98,168],"stroke_rgb":[0,0,0],"stroke_wpu":12}]}}"#,
            r#"{"cmd":"insert_chart_box","chart":{"chart_type":"bar","title":"Q1","categories":["A","B"],"series":[{"name":"S","values_milli":[10000,25000]}]}}"#,
            r#"{"cmd":"insert_equation_box","source":"{a+b} OVER c","inline":false}"#,
            r#"{"cmd":"insert_table","cols":3,"rows":2,"cells":["Item","Qty","Tot","Pen","3",""]}"#,
            r#"{"cmd":"table_move_cell","dir":"prev"}"#,
            r#"{"cmd":"table_set_pro_meta","meta":{"name":"T1","header_rows":1}}"#,
            r#"{"cmd":"table_set_row_header","is_header":true}"#,
            r#"{"cmd":"table_set_cell_formula","row":1,"col":2,"formula":"B2*5","num_format":{"currency":2}}"#,
            r#"{"cmd":"move_cursor","direction":"doc_end"}"#,
            r#"{"cmd":"insert_floating_cell","name":"Tot","formula":"T1.C2","num_format":{"currency":2}}"#,
            r#"{"cmd":"recalculate_tables"}"#,
            r#"{"cmd":"dump_layout"}"#,
        ];
        let mut last = serde_json::Value::Null;
        for line in cmds {
            let cmd: json_session::Command = serde_json::from_str(line).unwrap();
            last = sess.execute(cmd).unwrap();
            assert_eq!(last["ok"], true, "failed cmd {line}: {last}");
        }
        assert!(last["pages"][0]["graphics_box_count"].as_u64().unwrap() >= 4);
        assert!(sess.doc.plain_text().contains("$15.00"));
        let toks = sess.doc.tokens().to_vec();
        let (_, counts) = diff::canonicalize_tokens(&toks);
        // Boxes, tables, formulas and floating cells are all written as WP 8.1 does.
        assert_eq!(counts.db_80_86_canonicalized, 0);

        let old = [
            wp_core::RawVariableFunction::graphics_box_code(&Default::default(), 1, 0),
            wp_core::RawVariableFunction::table_pro_meta_code(&Default::default()),
            wp_core::RawVariableFunction::table_row_meta_code(&Default::default()),
            wp_core::RawVariableFunction::table_cell_style_code(&Default::default()),
            wp_core::RawVariableFunction::floating_cell_end_code(),
        ]
        .map(Token::RawVariable);
        let (canon, counts) = diff::canonicalize_tokens(&old);
        assert_eq!(counts.db_80_86_canonicalized, 5);
        assert_eq!(canon, old);
    }

    #[test]
    fn phase9_m4_json_commands_and_merge_canonicalizer() {
        let mut sess = json_session::JsonSession::new(
            RenderConfig::default(),
            PageRenderer::new(),
        );
        let cmds = [
            r#"{"cmd":"type_text","text":"Teh recieve quick fox\n"}"#,
            r#"{"cmd":"spell_check"}"#,
            r#"{"cmd":"set_spell_as_you_go","enabled":true}"#,
            r#"{"cmd":"spell_add_word","word":"recieve"}"#,
            r#"{"cmd":"quick_correct_add","from":"wpx","to":"wordexact"}"#,
            r#"{"cmd":"type_text","text":"wpx "}"#,
            r#"{"cmd":"quick_correct_apply"}"#,
            r#"{"cmd":"thesaurus_lookup","word":"quick"}"#,
            r#"{"cmd":"insert_merge_field","name":"Name"}"#,
            r#"{"cmd":"insert_merge_code","kind":"date"}"#,
            r#"{"cmd":"insert_merge_code","kind":"if","arg":"Tier=Gold"}"#,
            r#"{"cmd":"insert_merge_code","kind":"else"}"#,
            r#"{"cmd":"insert_merge_code","kind":"endif"}"#,
            r#"{"cmd":"print_document","dry_run":true,"format":"pdf"}"#,
            r#"{"cmd":"list_printers"}"#,
        ];
        for line in cmds {
            let cmd: json_session::Command = serde_json::from_str(line).unwrap();
            let resp = sess.execute(cmd).unwrap();
            assert_eq!(resp["ok"], true, "failed cmd {line}: {resp}");
        }
        assert!(sess.config.show_spell_as_you_go);
        assert!(sess.doc.plain_text().contains("wordexact"));
        let toks = sess.doc.tokens().to_vec();
        let (_, counts) = diff::canonicalize_tokens(&toks);
        // The off codes of FIELD, IF and the FIELD in its condition hold a position.
        assert_eq!(counts.merge_codes_canonicalized, 3);
        assert!(sess.renderer.spell_dictionary().check_word("recieve"));

        // Envelope & Labels & Sort smoke checks.
        for line in [
            r#"{"cmd":"create_envelope","size":"com10","return_address":"From","mailing_address":"To\n90210-1234"}"#,
            r#"{"cmd":"create_labels","preset":"avery5160","entries":["Alice","Bob"]}"#,
        ] {
            let cmd: json_session::Command = serde_json::from_str(line).unwrap();
            assert_eq!(sess.execute(cmd).unwrap()["ok"], true);
        }
    }

    #[test]
    fn the_manual_page_names_every_command() {
        use clap::CommandFactory;
        let page = include_str!("../../../packaging/linux/data/wordexact-cli.1");
        for cmd in Cli::command().get_subcommands() {
            let entry = format!(".TP\n.B {}\n", cmd.get_name().replace('-', "\\-"));
            assert!(page.contains(&entry), "{} is not in the manual page", cmd.get_name());
        }
    }
}
