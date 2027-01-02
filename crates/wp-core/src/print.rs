//! Native OS printing dispatch (CUPS `lp`/`lpr` on Linux & macOS, Win32/PowerShell on Windows).
//!
//! Zero new dependencies (`std::process::Command` + `wp_core::export`). Supports deterministic
//! command planning, `dry_run`, and `spool_to_file` so CI tests run identically across all OSes.

use crate::export::{
    export_pdf_with_options, export_postscript_with_options, ExportError, ExportOptions,
    FontEmbedProvider,
};
use crate::hash::sha256_hex;
use crate::layout::DocumentLayout;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use thiserror::Error;

/// Target OS spooler command convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintTargetOs {
    Linux,
    MacOs,
    Windows,
}

impl PrintTargetOs {
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Wire format sent to the native OS print spooler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintPayloadFormat {
    #[default]
    PostScript,
    Pdf,
}

/// Duplex printing mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuplexMode {
    #[default]
    Simplex,
    LongEdge,
    ShortEdge,
}

/// Discovered native OS printer queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrinterInfo {
    pub name: String,
    pub is_default: bool,
    pub status: String,
}

/// Complete print job specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintJobOptions {
    pub printer_name: Option<String>,
    pub copies: u16,
    pub collate: bool,
    pub duplex: DuplexMode,
    pub quality: PrintQuality,
    /// Shades of grey, also on a printer with colours.
    pub black_only: bool,
    pub job_title: String,
    pub payload_format: PrintPayloadFormat,
    pub export_options: ExportOptions,
    pub spool_to_file: Option<PathBuf>,
    pub dry_run: bool,
}

impl Default for PrintJobOptions {
    fn default() -> Self {
        Self {
            printer_name: None,
            copies: 1,
            collate: true,
            duplex: DuplexMode::Simplex,
            quality: PrintQuality::High,
            black_only: false,
            job_title: "wordexact Document".to_string(),
            payload_format: PrintPayloadFormat::PostScript,
            export_options: ExportOptions::default(),
            spool_to_file: None,
            dry_run: false,
        }
    }
}

/// Print Quality of the Print dialog. High is what the printer is set to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintQuality {
    #[default]
    High,
    Medium,
    Draft,
}

/// Planned OS command invocation for printing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintCommandPlan {
    pub program: String,
    pub args: Vec<String>,
    pub fallback_program: Option<String>,
    pub fallback_args: Vec<String>,
}

/// Result returned by `print_document_layout`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintJobReport {
    pub payload_format: PrintPayloadFormat,
    pub payload_bytes: usize,
    pub payload_sha256: String,
    pub plan: PrintCommandPlan,
    pub spooled_to_file: Option<String>,
    pub dry_run: bool,
    pub submitted_program: Option<String>,
    pub spooler_stdout: String,
}

#[derive(Debug, Error)]
pub enum PrintError {
    #[error("export failed while building print payload: {0}")]
    Export(#[from] ExportError),
    #[error("I/O error during print spooling: {0}")]
    Io(#[from] std::io::Error),
    #[error("The printer could not be reached. Check that a printer is set up on this computer.\n\n{0}")]
    SpoolerFailed(String),
}

/// Construct a deterministic command plan for the given OS and print options.
pub fn plan_print_command(
    os: PrintTargetOs,
    opts: &PrintJobOptions,
    spool_hint: &str,
) -> PrintCommandPlan {
    let copies = opts.copies.max(1);
    match os {
        PrintTargetOs::Linux | PrintTargetOs::MacOs => {
            let mut args = Vec::new();
            if let Some(ref p) = opts.printer_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                args.push("-d".to_string());
                args.push((*p).to_string());
            }
            if copies > 1 {
                args.push("-n".to_string());
                args.push(copies.to_string());
            }
            if !opts.job_title.trim().is_empty() {
                args.push("-t".to_string());
                args.push(opts.job_title.trim().to_string());
            }
            args.push("-o".to_string());
            args.push(format!("collate={}", if opts.collate { "true" } else { "false" }));
            let sides = match opts.duplex {
                DuplexMode::Simplex => "one-sided",
                DuplexMode::LongEdge => "two-sided-long-edge",
                DuplexMode::ShortEdge => "two-sided-short-edge",
            };
            args.push("-o".to_string());
            args.push(format!("sides={sides}"));
            // The names of the Internet Printing Protocol, which CUPS passes on to the printer.
            let quality = match opts.quality {
                PrintQuality::High => None,
                PrintQuality::Medium => Some("print-quality=4"),
                PrintQuality::Draft => Some("print-quality=3"),
            };
            for option in quality.into_iter().chain(opts.black_only.then_some("print-color-mode=monochrome")) {
                args.extend(["-o".to_string(), option.to_string()]);
            }
            args.push("-".to_string());

            let mut fb = Vec::new();
            if let Some(ref p) = opts.printer_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                fb.push("-P".to_string());
                fb.push((*p).to_string());
            }
            if copies > 1 {
                fb.push(format!("-#{copies}"));
            }
            if !opts.job_title.trim().is_empty() {
                fb.push("-T".to_string());
                fb.push(opts.job_title.trim().to_string());
            }

            PrintCommandPlan {
                program: "lp".to_string(),
                args,
                fallback_program: Some("lpr".to_string()),
                fallback_args: fb,
            }
        }
        PrintTargetOs::Windows => {
            let escaped_path = spool_hint.replace('\'', "''");
            let script = match opts.payload_format {
                PrintPayloadFormat::PostScript => {
                    let printer_expr = match opts.printer_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        Some(p) => format!("'{}'", p.replace('\'', "''")),
                        None => "(Get-CimInstance Win32_Printer | Where-Object {$_.Default} | Select-Object -First 1 -ExpandProperty Name)".to_string(),
                    };
                    format!(
                        "$p={printer_expr}; $b=[IO.File]::ReadAllBytes('{escaped_path}'); \
                         Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; \
                         public static class RawP {{ \
                           [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Ansi)] public class DI {{ public string pDocName; public string pOutputFile; public string pDataType; }} \
                           [DllImport(\"winspool.drv\",SetLastError=true,CharSet=CharSet.Ansi)] public static extern bool OpenPrinter(string sz, out IntPtr h, IntPtr pd); \
                           [DllImport(\"winspool.drv\",SetLastError=true)] public static extern bool ClosePrinter(IntPtr h); \
                           [DllImport(\"winspool.drv\",SetLastError=true,CharSet=CharSet.Ansi)] public static extern bool StartDocPrinter(IntPtr h, int lvl, DI di); \
                           [DllImport(\"winspool.drv\",SetLastError=true)] public static extern bool EndDocPrinter(IntPtr h); \
                           [DllImport(\"winspool.drv\",SetLastError=true)] public static extern bool StartPagePrinter(IntPtr h); \
                           [DllImport(\"winspool.drv\",SetLastError=true)] public static extern bool EndPagePrinter(IntPtr h); \
                           [DllImport(\"winspool.drv\",SetLastError=true)] public static extern bool WritePrinter(IntPtr h, byte[] data, int len, out int w); }}'; \
                         $h=[IntPtr]::Zero; [RawP]::OpenPrinter($p,[ref]$h,[IntPtr]::Zero)|Out-Null; \
                         $di=New-Object RawP+DI; $di.pDocName='{}'; $di.pDataType='RAW'; \
                         [RawP]::StartDocPrinter($h,1,$di)|Out-Null; \
                         for($c=0;$c -lt {copies};$c++){{ [RawP]::StartPagePrinter($h)|Out-Null; $w=0; [RawP]::WritePrinter($h,$b,$b.Length,[ref]$w)|Out-Null; [RawP]::EndPagePrinter($h)|Out-Null; }} \
                         [RawP]::EndDocPrinter($h)|Out-Null; [RawP]::ClosePrinter($h)|Out-Null;",
                        opts.job_title.replace('\'', "''")
                    )
                }
                PrintPayloadFormat::Pdf => {
                    if let Some(p) = opts.printer_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        format!(
                            "Start-Process -FilePath '{escaped_path}' -Verb PrintTo -ArgumentList '\"{}\"' -Wait",
                            p.replace('\'', "''")
                        )
                    } else {
                        format!(
                            "Start-Process -FilePath '{escaped_path}' -Verb Print -Wait"
                        )
                    }
                }
            };
            PrintCommandPlan {
                program: "powershell.exe".to_string(),
                args: vec![
                    "-NoProfile".to_string(),
                    "-NonInteractive".to_string(),
                    "-Command".to_string(),
                    script,
                ],
                fallback_program: None,
                fallback_args: Vec::new(),
            }
        }
    }
}

/// Pure-Rust parser for CUPS `lpstat -d` and `lpstat -p` outputs.
pub fn parse_lpstat_output(default_out: &str, printers_out: &str) -> Vec<PrinterInfo> {
    let default_name = default_out
        .lines()
        .find_map(|line| {
            let trimmed = line.trim();
            trimmed
                .split_once(':')
                .map(|(_, rhs)| rhs.trim().to_string())
                .filter(|s| !s.is_empty())
        });

    let mut out = Vec::new();
    for line in printers_out.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("printer ") {
            let mut parts = rest.splitn(2, ' ');
            let name = parts.next().unwrap_or("").trim().to_string();
            let status = parts.next().unwrap_or("unknown").trim().to_string();
            if !name.is_empty() {
                let is_default = default_name
                    .as_deref()
                    .is_some_and(|d| d.eq_ignore_ascii_case(&name));
                out.push(PrinterInfo {
                    name,
                    is_default,
                    status,
                });
            }
        }
    }
    out
}

/// Pure-Rust parser for Windows `Get-CimInstance Win32_Printer` CSV lines (`"Name","Default","PrinterStatus"`).
pub fn parse_windows_printer_csv(csv: &str) -> Vec<PrinterInfo> {
    let mut out = Vec::new();
    for line in csv.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.to_ascii_lowercase().starts_with("\"name\"") {
            continue;
        }
        let cols: Vec<String> = trimmed
            .split(',')
            .map(|c| c.trim().trim_matches('"').to_string())
            .collect();
        if cols.is_empty() || cols[0].is_empty() {
            continue;
        }
        let is_default = cols
            .get(1)
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let status = cols
            .get(2)
            .cloned()
            .unwrap_or_else(|| "Ready".to_string());
        out.push(PrinterInfo {
            name: cols[0].clone(),
            is_default,
            status,
        });
    }
    out
}

/// A command without a console window of its own: on Windows one would open for a moment each time
/// the window program `wp-gui.exe`, which has no console, starts PowerShell.
fn quiet_command(program: &str) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Query installed OS printers (gracefully returns empty list if no spooler is installed).
pub fn list_printers() -> Vec<PrinterInfo> {
    if cfg!(target_os = "windows") {
        let out = quiet_command("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-CimInstance Win32_Printer | Select-Object Name,Default,PrinterStatus | ConvertTo-Csv -NoTypeInformation",
            ])
            .output();
        return match out {
            Ok(o) if o.status.success() => {
                parse_windows_printer_csv(&String::from_utf8_lossy(&o.stdout))
            }
            _ => Vec::new(),
        };
    }
    let def = Command::new("lpstat")
        .arg("-d")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let prn = Command::new("lpstat")
        .arg("-p")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    parse_lpstat_output(&def, &prn)
}

/// Build deterministic PS/PDF payload and either spool to file, dry-run, or submit to native OS spooler.
pub fn print_document_layout(
    layout: &DocumentLayout,
    embed_provider: Option<&dyn FontEmbedProvider>,
    opts: &PrintJobOptions,
) -> Result<PrintJobReport, PrintError> {
    let payload = match opts.payload_format {
        PrintPayloadFormat::PostScript => {
            export_postscript_with_options(layout, &opts.export_options, embed_provider)?
        }
        PrintPayloadFormat::Pdf => {
            export_pdf_with_options(layout, &opts.export_options, embed_provider)?
        }
    };
    let payload_sha256 = sha256_hex(&payload);
    let payload_bytes = payload.len();

    let hint = opts
        .spool_to_file
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| {
            if opts.payload_format == PrintPayloadFormat::Pdf {
                "wordexact_print_job.pdf".to_string()
            } else {
                "wordexact_print_job.ps".to_string()
            }
        });
    let plan = plan_print_command(PrintTargetOs::current(), opts, &hint);

    if let Some(ref path) = opts.spool_to_file {
        crate::atomic_file::atomic_write(path, &payload)?;
        return Ok(PrintJobReport {
            payload_format: opts.payload_format,
            payload_bytes,
            payload_sha256,
            plan,
            spooled_to_file: Some(path.display().to_string()),
            dry_run: opts.dry_run,
            submitted_program: None,
            spooler_stdout: String::new(),
        });
    }

    if opts.dry_run {
        return Ok(PrintJobReport {
            payload_format: opts.payload_format,
            payload_bytes,
            payload_sha256,
            plan,
            spooled_to_file: None,
            dry_run: true,
            submitted_program: None,
            spooler_stdout: String::new(),
        });
    }

    if PrintTargetOs::current() == PrintTargetOs::Windows {
        let ext = if opts.payload_format == PrintPayloadFormat::Pdf {
            "pdf"
        } else {
            "ps"
        };
        let tmp_path = std::env::temp_dir().join(format!(
            "wordexact_print_{}_{}.{ext}",
            std::process::id(),
            &payload_sha256[..8]
        ));
        fs::write(&tmp_path, &payload)?;
        let win_plan = plan_print_command(PrintTargetOs::Windows, opts, &tmp_path.display().to_string());
        let res = quiet_command(&win_plan.program).args(&win_plan.args).output();
        let _ = fs::remove_file(&tmp_path);
        return match res {
            Ok(o) if o.status.success() => Ok(PrintJobReport {
                payload_format: opts.payload_format,
                payload_bytes,
                payload_sha256,
                plan: win_plan.clone(),
                spooled_to_file: None,
                dry_run: false,
                submitted_program: Some(win_plan.program),
                spooler_stdout: String::from_utf8_lossy(&o.stdout).trim().to_string(),
            }),
            Ok(o) => Err(PrintError::SpoolerFailed(
                String::from_utf8_lossy(&o.stderr).trim().to_string(),
            )),
            Err(e) => Err(PrintError::SpoolerFailed(e.to_string())),
        };
    }

    // Unix / macOS: try `lp` via stdin pipe, then fallback to `lpr`.
    let try_pipe = |prog: &str, args: &[String]| -> Result<String, String> {
        let mut child = Command::new(prog)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{prog}: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(&payload)
                .map_err(|e| format!("{prog} stdin: {e}"))?;
        }
        let out = child.wait_with_output().map_err(|e| format!("{prog}: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            Err(format!(
                "{prog} exited {}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    };

    match try_pipe(&plan.program, &plan.args) {
        Ok(stdout) => Ok(PrintJobReport {
            payload_format: opts.payload_format,
            payload_bytes,
            payload_sha256,
            plan: plan.clone(),
            spooled_to_file: None,
            dry_run: false,
            submitted_program: Some(plan.program),
            spooler_stdout: stdout,
        }),
        Err(err1) => {
            if let Some(ref fb_prog) = plan.fallback_program {
                match try_pipe(fb_prog, &plan.fallback_args) {
                    Ok(stdout) => Ok(PrintJobReport {
                        payload_format: opts.payload_format,
                        payload_bytes,
                        payload_sha256,
                        plan: plan.clone(),
                        spooled_to_file: None,
                        dry_run: false,
                        submitted_program: Some(fb_prog.clone()),
                        spooler_stdout: stdout,
                    }),
                    Err(err2) => Err(PrintError::SpoolerFailed(format!("{err1}; {err2}"))),
                }
            } else {
                Err(PrintError::SpoolerFailed(err1))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::layout::{layout_document_pages, FallbackMetrics, LayoutOptions};

    #[test]
    fn print_command_plans_and_parsers_are_deterministic() {
        let opts = PrintJobOptions {
            printer_name: Some("LaserJet_Pro".to_string()),
            copies: 3,
            collate: true,
            duplex: DuplexMode::LongEdge,
            job_title: "Quarterly Brief".to_string(),
            payload_format: PrintPayloadFormat::PostScript,
            ..PrintJobOptions::default()
        };
        let linux = plan_print_command(PrintTargetOs::Linux, &opts, "job.ps");
        assert_eq!(linux.program, "lp");
        assert!(linux.args.contains(&"-d".to_string()));
        assert!(linux.args.contains(&"LaserJet_Pro".to_string()));
        assert!(linux.args.contains(&"-n".to_string()));
        assert!(linux.args.contains(&"3".to_string()));
        assert!(linux.args.contains(&"sides=two-sided-long-edge".to_string()));
        assert_eq!(linux.fallback_program.as_deref(), Some("lpr"));

        let win = plan_print_command(PrintTargetOs::Windows, &opts, "C:\\temp\\job.ps");
        assert_eq!(win.program, "powershell.exe");
        assert!(win.args.iter().any(|a| a.contains("winspool.drv")));

        let parsed_cups = parse_lpstat_output(
            "system default destination: Office_PS\n",
            "printer Office_PS is idle.\nprinter Draft_Ink disabled.\n",
        );
        assert_eq!(parsed_cups.len(), 2);
        assert!(parsed_cups[0].is_default);
        assert_eq!(parsed_cups[0].name, "Office_PS");
        assert!(!parsed_cups[1].is_default);

        let parsed_win = parse_windows_printer_csv(
            "\"Name\",\"Default\",\"PrinterStatus\"\n\"PDF Writer\",\"True\",\"3\"\n\"HP\",\"False\",\"3\"\n",
        );
        assert_eq!(parsed_win.len(), 2);
        assert!(parsed_win[0].is_default);
        assert_eq!(parsed_win[0].name, "PDF Writer");
    }

    #[test]
    fn print_dry_run_and_spool_to_file_emit_exact_ps_and_pdf() {
        let mut doc = Document::new();
        doc.insert_str("Print test.");
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());

        let rep = print_document_layout(
            &layout,
            None,
            &PrintJobOptions {
                dry_run: true,
                payload_format: PrintPayloadFormat::PostScript,
                ..PrintJobOptions::default()
            },
        )
        .expect("dry run PS");
        assert!(rep.dry_run);
        assert!(rep.payload_bytes > 100);
        assert_eq!(rep.payload_sha256.len(), 64);

        let tmp = std::env::temp_dir().join(format!("we_spool_test_{}.pdf", std::process::id()));
        let rep2 = print_document_layout(
            &layout,
            None,
            &PrintJobOptions {
                payload_format: PrintPayloadFormat::Pdf,
                spool_to_file: Some(tmp.clone()),
                ..PrintJobOptions::default()
            },
        )
        .expect("spool PDF");
        let saved = std::fs::read(&tmp).expect("read spooled PDF");
        let _ = std::fs::remove_file(&tmp);
        assert!(saved.starts_with(b"%PDF-1.4\n"));
        assert_eq!(saved.len(), rep2.payload_bytes);
    }
}
