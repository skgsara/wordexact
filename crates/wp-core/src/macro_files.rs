//! Macro commands of the File menu and of Insert > Spreadsheet/Database. Names and values are
//! those of WP 8.1's list of macro commands; the commands that open a dialog belong to the window.

use std::path::{Path, PathBuf};

use crate::macro_engine::{MacroError, MacroHost, MacroValue};
use crate::sheet_link::{self, SheetTarget};

/// What the `ImportSet...` commands have said so far.
#[derive(Debug, Clone, Default)]
pub(crate) struct Import {
    file: String,
    range: String,
    target: SheetTarget,
}

type Args = [(Option<String>, MacroValue)];

fn text(args: &Args, at: usize) -> String {
    args.get(at).map(|a| a.1.as_string()).unwrap_or_default()
}

/// Write `doc` as a web page at `path`, and its pictures into the directory `folder` beside it.
pub fn publish_html(doc: &crate::Document, path: &Path, folder: Option<&str>) -> Result<Vec<PathBuf>, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // WP names the directory of the pictures after the page, with `.htg`.
    let folder = folder.map_or_else(|| format!("{name}.htg"), str::to_string);
    let page = crate::exchange::html_out::write_page(doc, &folder);
    let base = path.parent().unwrap_or(Path::new("")).join(&folder);
    let mut out = Vec::new();
    if !page.pictures.is_empty() {
        std::fs::create_dir_all(&base).map_err(|e| format!("{}: {e}", base.display()))?;
    }
    for (name, bytes) in &page.pictures {
        let file = base.join(name);
        crate::atomic_write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        out.push(file);
    }
    crate::atomic_write(path, &page.html).map_err(|e| format!("{}: {e}", path.display()))?;
    out.insert(0, path.to_path_buf());
    Ok(out)
}

/// Run a command of this module; `Ok(false)`: not one of them.
pub(crate) fn run(state: &mut Import, name: &str, args: &Args, host: &mut dyn MacroHost) -> Result<bool, MacroError> {
    let failed = |e: String| MacroError::RuntimeError(format!("{name}: {e}"));
    let document = host.doc_path().map(PathBuf::from);
    match name {
        "importsetsource" => {
            let kind = text(args, 0).to_ascii_lowercase();
            if !kind.contains("spreadsheet") && !kind.contains("ascii") {
                return Err(failed(format!("the source {kind} is not supported")));
            }
        }
        "importsetfilename" => state.file = text(args, 0),
        "importsetrange" => state.range = text(args, 0),
        "importsetdestination" => {
            state.target = match text(args, 0).trim_end_matches('!').to_ascii_lowercase().as_str() {
                "mergedata" => SheetTarget::MergeData,
                "tabbedtext" | "text" => SheetTarget::Text,
                _ => SheetTarget::Table,
            };
        }
        "importdoimport" | "importdolink" => {
            let book = sheet_link::load(&state.file, document.as_deref()).map_err(failed)?;
            let link = (name == "importdolink").then(|| state.file.clone());
            sheet_link::insert(host.document_mut(), &book, &state.range, state.target, link.as_deref()).map_err(failed)?;
        }
        "importdoedit" => {
            let at = sheet_link::link_at(host.document()).ok_or_else(|| failed("there is no link".into()))?;
            let book = sheet_link::load(&state.file, document.as_deref()).map_err(failed)?;
            sheet_link::change(host.document_mut(), at, &book, &state.file, &state.range, state.target).map_err(failed)?;
        }
        "importdoupdate" | "spreadsheetlinkupdateall" => {
            let (_, problems) = sheet_link::update_all(host.document_mut(), document.as_deref());
            if !problems.is_empty() {
                return Err(failed(problems.join("; ")));
            }
        }
        "webpublish" => {
            let to = text(args, 0);
            if to.is_empty() {
                return Err(failed("no file name given".into()));
            }
            publish_html(host.document(), Path::new(&to), None).map_err(failed)?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}
