//! The macro commands that print: `PrintFullDoc`, `PrintPage`, `PrintSelection`, `PrintMultiplePages`,
//! `PrintDocOnDisk` and `PrintCopies` of WP 8.1, and `Print`, which wordexact had before.
//!
//! The host decides what becomes of the pages. One without a person in front of it makes a trial run.

use crate::codes::Token;
use crate::document::Document;
use crate::export::PageSubset;
use crate::macro_engine::{MacroError, MacroHost, MacroValue};
use crate::print::{print_document_layout, PrintJobOptions, PrintPayloadFormat};

type Args = [(Option<String>, MacroValue)];

pub const TRIAL_RUN: &str = "Print: trial run, nothing was sent to a printer; Print (DryRun: No!) prints";

impl Document {
    /// The text between two places alone, with the formatting that holds where it begins.
    pub fn only_range(&self, a: usize, b: usize) -> Document {
        let text = |t: &Token| {
            t.is_paragraph_end()
                || t.to_plain_text().is_some()
                || matches!(t, Token::RawVariable(f) if matches!(f.group, 0xD0 | 0xD7 | 0xDF | 0xE0)
                    || (f.group == 0xD4 && (0x2A..=0x2C).contains(&f.subgroup)))
        };
        let first = self.min_cursor();
        let tokens: Vec<Token> =
            self.tokens().iter().enumerate().take(b).skip(first).filter(|(i, t)| *i >= a || !text(t)).map(|(_, t)| t.clone()).collect();
        let mut out = self.clone();
        out.replace_body_tokens_preserving_prefix(tokens);
        out
    }
}

/// Carry out `name`, one of the commands above. `copies` is what `PrintCopies` has set.
/// `Ok(false)` if there is nothing to print.
pub(crate) fn run(name: &str, args: &Args, copies: &mut u16, host: &mut dyn MacroHost) -> Result<bool, MacroError> {
    let arg = |name: &str| args.iter().find(|a| a.0.as_deref() == Some(name)).map(|a| &a.1);
    let at = |i: usize| args.get(i).map(|a| a.1.as_string()).filter(|t| !t.is_empty());
    let number = |v: &MacroValue| v.as_i64().clamp(1, 999) as u16;
    if name == "printcopies" {
        *copies = args.first().map_or(1, |a| number(&a.1));
        return Ok(true);
    }
    let mut options = PrintJobOptions { copies: *copies, payload_format: PrintPayloadFormat::PostScript, ..Default::default() };
    let mut other = None;
    let range = |text: Option<String>, odd_even: Option<String>| match odd_even.as_deref() {
        Some("PrintOdd" | "2") => Ok(PageSubset::OddOnly),
        Some("PrintEven" | "4") => Ok(PageSubset::EvenOnly),
        _ => text.map_or(Ok(PageSubset::All), |t| PageSubset::parse(&t).map_err(|e| MacroError::RuntimeError(format!("{name}: {e}")))),
    };
    let mut wanted = None;
    match name {
        "printselection" => {
            let cursor = host.document().cursor();
            let Some(a) = host.selection_anchor().filter(|a| *a != cursor) else { return Ok(false) };
            other = Some(host.document().only_range(a.min(cursor), a.max(cursor)));
        }
        "printpage" => {
            let page = host.laid_out_for_print().and_then(|l| l.cursor).map_or(0, |c| c.page_index);
            options.export_options.page_subset = PageSubset::Range(page + 1, page + 1);
        }
        "printmultiplepages" => options.export_options.page_subset = range(at(0), at(4))?,
        "printdocondisk" => {
            let file = at(0).unwrap_or_default();
            let fail = |e: String| MacroError::RuntimeError(format!("PrintDocOnDisk: {file}: {e}"));
            let bytes = std::fs::read(&file).map_err(|e| fail(e.to_string()))?;
            let doc = crate::convert::import_document(&bytes, None, Some(std::path::Path::new(&file)), None).map_err(|e| fail(e.to_string()))?;
            other = Some(doc.0);
            options.export_options.page_subset = range(at(1), at(5))?;
        }
        "print" => {
            options.printer_name = arg("printer").or(args.first().filter(|a| a.0.is_none()).map(|a| &a.1)).map(MacroValue::as_string);
            if let Some(n) = arg("copies").or(args.get(1).filter(|a| a.0.is_none()).map(|a| &a.1)) {
                options.copies = number(n);
            }
            options.spool_to_file = arg("outfile").or(arg("spool")).map(|v| std::path::PathBuf::from(v.as_string()));
            wanted = arg("dryrun").map(MacroValue::as_bool);
        }
        _ => {}
    }
    let fail = |e: String| MacroError::RuntimeError(format!("{name}: {e}"));
    if let Some(file) = options.spool_to_file.as_ref().filter(|f| host.file_in_use(&f.to_string_lossy())) {
        return Err(fail(format!("{} is open", file.display())));
    }
    // A file is written on every host; a trial run that was asked for is one everywhere.
    if options.spool_to_file.is_none() && wanted != Some(true) {
        if host.print(other.as_ref(), &options).map_err(fail)? {
            return Ok(true);
        }
        if wanted.is_none() {
            host.log_message(TRIAL_RUN);
        }
    }
    options.dry_run = wanted.unwrap_or(options.spool_to_file.is_none());
    let layout = match &other {
        None => crate::macro_engine::printed_by(host),
        Some(doc) => {
            let device = crate::OutputDevice::PostScriptPrinter;
            let layout = crate::layout::LayoutOptions { device, ..Default::default() };
            crate::layout::layout_document_pages(doc, &crate::layout::FallbackMetrics, &layout)
        }
    };
    print_document_layout(&layout, None, &options).map_err(|e| fail(e.to_string()))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use crate::macro_engine::{execute_macro, HeadlessMacroHost};
    use crate::{Document, PrintJobOptions};

    #[test]
    fn a_host_with_a_printer_gets_the_jobs() {
        let mut jobs: Vec<(String, PrintJobOptions)> = Vec::new();
        let mut print = |doc: &Document, options: &PrintJobOptions| {
            jobs.push((doc.plain_text(), options.clone()));
            Ok(true)
        };
        let mut doc = Document::new();
        let mut host = HeadlessMacroHost::new(&mut doc);
        host.printer = Some(&mut print);
        let source = "Type (\"one two\")\nPrintFullDoc ()\nPrintCopies (3)\nPrintMultiplePages (\"1-2\")\nPosDocTop ()\nSelectWord ()\nPrintSelection ()\n";
        let run = execute_macro(source, &mut host, 1000).unwrap();
        assert!(run.unknown_commands.is_empty(), "{:?}", run.unknown_commands);
        drop(host);
        assert_eq!(jobs.iter().map(|j| (&j.0[..], j.1.copies)).collect::<Vec<_>>(), [("one two", 1), ("one two", 3), ("one", 3)]);
        assert_eq!(jobs[1].1.export_options.page_subset, crate::export::PageSubset::Range(1, 2));
        assert!(jobs.iter().all(|j| !j.1.dry_run));
    }

    #[test]
    fn without_a_printer_the_run_says_that_it_was_a_trial() {
        let mut doc = Document::new();
        let mut host = HeadlessMacroHost::new(&mut doc);
        execute_macro("PrintFullDoc ()\n", &mut host, 1000).unwrap();
        assert_eq!(host.messages, [super::TRIAL_RUN]);
    }
}
