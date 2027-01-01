//! Commands of the File menu and of Insert > Spreadsheet/Database for `wp-cli json`
//! (docs/re/41-file-menu.md).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wp_core::sheet_link::{self, SheetTarget};
use wp_core::templates;
use wp_core::versions::{self, VersionFile};

use crate::json_session::JsonSession;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum FileCommand {
    /// Names, sheets and sizes in a spreadsheet.
    InspectSpreadsheet { path: String },
    InsertSpreadsheet {
        path: String,
        #[serde(default)]
        range: String,
        #[serde(default)]
        target: SheetTarget,
        #[serde(default)]
        link: bool,
    },
    ListSpreadsheetLinks,
    EditSpreadsheetLink {
        index: usize,
        path: String,
        #[serde(default)]
        range: String,
        #[serde(default)]
        target: SheetTarget,
    },
    UpdateSpreadsheetLinks,
    ListTemplates {
        #[serde(default)]
        folder: Option<PathBuf>,
    },
    /// Make a document of a template. `answers` go to its prompts in order.
    FillTemplate {
        file: String,
        #[serde(default)]
        folder: Option<PathBuf>,
        #[serde(default)]
        answers: Vec<String>,
        #[serde(default)]
        personal: [String; 7],
    },
    /// Show the form of a template as it is.
    OpenTemplate { file: String },
    /// Put the document, as it would be saved, among the versions in `file`.
    SaveVersion {
        file: PathBuf,
        document: PathBuf,
        #[serde(default)]
        comment: String,
        #[serde(default)]
        user: String,
        #[serde(default)]
        permanent: bool,
        #[serde(default)]
        most: Option<u16>,
        /// Year, month, day, hour, minute.
        #[serde(default)]
        time: Option<[i32; 5]>,
    },
    ListVersions { file: PathBuf },
    RetrieveVersion { file: PathBuf, number: u16 },
    PublishHtml {
        path: PathBuf,
        #[serde(default)]
        folder: Option<String>,
    },
}

impl FileCommand {
    pub fn run(self, s: &mut JsonSession) -> Result<Value, String> {
        let document = s.doc_path.clone().map(PathBuf::from);
        let document = document.as_deref();
        Ok(match self {
            Self::InspectSpreadsheet { path } => {
                let book = sheet_link::load(&path, document)?;
                let sheets: Vec<Value> = book.sheets.iter().map(|s| json!({ "name": s.name, "cells": s.cells.len() })).collect();
                json!({ "ok": true, "choices": book.choices(), "sheets": sheets })
            }
            Self::InsertSpreadsheet { path, range, target, link } => {
                let book = sheet_link::load(&path, document)?;
                sheet_link::insert(&mut s.doc, &book, &range, target, link.then_some(path.as_str()))?;
                json!({ "ok": true })
            }
            Self::ListSpreadsheetLinks => {
                let links: Vec<Value> = sheet_link::links(&s.doc)
                    .into_iter()
                    .map(|l| json!({ "path": l.path, "range": l.range, "target": l.target }))
                    .collect();
                json!({ "ok": true, "links": links })
            }
            Self::EditSpreadsheetLink { index, path, range, target } => {
                let book = sheet_link::load(&path, document)?;
                sheet_link::change(&mut s.doc, index, &book, &path, &range, target)?;
                json!({ "ok": true })
            }
            Self::UpdateSpreadsheetLinks => {
                let (updated, problems) = sheet_link::update_all(&mut s.doc, document);
                json!({ "ok": problems.is_empty(), "updated": updated, "problems": problems })
            }
            Self::ListTemplates { folder } => {
                let all: Vec<Value> = templates::list(folder.as_deref())
                    .into_iter()
                    .map(|e| json!({ "file": e.file, "description": e.description, "own": e.path.is_some() }))
                    .collect();
                json!({ "ok": true, "templates": all })
            }
            Self::FillTemplate { file, folder, answers, personal } => {
                let all = templates::list(folder.as_deref());
                let entry = all.iter().find(|e| e.file == file).ok_or_else(|| format!("no template {file}"))?;
                let form = templates::open(entry)?;
                let (mut answers, mut prompts) = (answers.into_iter(), Vec::new());
                let filled = templates::fill(&form, &personal, s.fixed_date.as_deref(), &mut |p, _| {
                    prompts.push(p.to_string());
                    Some(answers.next().unwrap_or_default())
                })?;
                s.doc = filled.ok_or("cancelled")?;
                (s.selection_anchor, s.doc_path) = (None, None);
                json!({ "ok": true, "prompts": prompts, "cursor": s.doc.cursor() })
            }
            Self::OpenTemplate { file } => {
                s.doc = templates::built_in(&file).ok_or_else(|| format!("no template {file}"))?;
                (s.selection_anchor, s.doc_path) = (None, None);
                json!({ "ok": true })
            }
            Self::SaveVersion { file, document, comment, user, permanent, most, time } => {
                let mut f = VersionFile::open(&file, &document)?.unwrap_or_default();
                f.most = most.unwrap_or(f.most);
                let [y, mo, d, h, mi] = time.unwrap_or([1980, 1, 1, 0, 0]);
                let time = versions::dos_time(y, mo as u32, d as u32, h as u32, mi as u32, 0);
                let number = f.add(s.doc.to_wpd_bytes(), &comment, &user, permanent, time)?;
                f.store(&file, &document)?;
                json!({ "ok": true, "number": number, "versions": f.versions.len(), "name": versions::file_name(&document) })
            }
            Self::ListVersions { file } => {
                let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
                let f = VersionFile::parse(&bytes)?;
                let all: Vec<Value> = f
                    .versions
                    .iter()
                    .map(|v| json!({ "number": v.number, "permanent": v.permanent, "when": v.when(), "user": v.user, "comment": v.comment, "bytes": v.data.len() }))
                    .collect();
                json!({ "ok": true, "most": f.most, "versions": all })
            }
            Self::RetrieveVersion { file, number } => {
                let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
                let f = VersionFile::parse(&bytes)?;
                let v = f.versions.iter().find(|v| v.number == number).ok_or_else(|| format!("no version {number}"))?;
                s.doc = wp_core::import_document(&v.data, None, None, None).map_err(|e| e.to_string())?.0;
                (s.selection_anchor, s.doc_path) = (None, None);
                json!({ "ok": true })
            }
            Self::PublishHtml { path, folder } => {
                let files = wp_core::macro_files::publish_html(&s.doc, &path, folder.as_deref())?;
                json!({ "ok": true, "files": files })
            }
        })
    }
}
