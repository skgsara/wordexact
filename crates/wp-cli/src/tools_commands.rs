//! Commands of the Tools menu for `wp-cli json` (docs/re/40-tools-menu.md).

use crate::json_session::JsonSession;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use wp_core::codes::{DefList, DefToa, DefToc, TocPageFormat};
use wp_core::outline::OutlineStylePacket;
use wp_core::reference_tools::{page_format_from_names, page_format_with_names, StoredDefinition};
use wp_core::refs::{DefinitionOptions, RefDefinition};
use wp_core::Document;

fn yes() -> bool {
    true
}

/// A definition of a list, an index, a table of contents or a section of a table of authorities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DefinitionSpec {
    /// `list`, `index`, `contents` or `authorities`.
    kind: String,
    /// Name of the list or section.
    #[serde(default)]
    name: String,
    /// Where the page numbers stand: one for all levels, or one for each level of the contents.
    #[serde(default)]
    formats: Vec<TocPageFormat>,
    #[serde(default)]
    levels: Option<u8>,
    #[serde(default)]
    wrap_last_level: bool,
    #[serde(default = "yes")]
    underlining_allowed: bool,
    #[serde(default = "yes")]
    combine: bool,
    /// Names of the styles of the levels.
    #[serde(default)]
    styles: Vec<String>,
    /// With `[Pg #]`, `[SPg #]`, `[Chp #]`, `[Vol #]` and `[Tot Pages #]`.
    #[serde(default)]
    page_format: Option<String>,
    #[serde(default)]
    concordance: String,
    /// `figure`, `table`, `text`, `user` or `equation`: a list of the captions of these boxes.
    #[serde(default)]
    captions: Option<String>,
}

const BOXES: [&str; 5] = ["figure", "table", "text", "user", "equation"];

impl DefinitionSpec {
    fn parts(&self) -> Result<(RefDefinition, DefinitionOptions), String> {
        let first = self.formats.first().copied().unwrap_or(TocPageFormat::FlushRightDotLeader);
        let definition = match &self.kind[..] {
            "list" => RefDefinition::List(DefList { name: self.name.clone(), format: first }),
            "index" => RefDefinition::Index { format: first, combine: self.combine },
            "contents" => RefDefinition::Toc(DefToc {
                num_levels: self.levels.unwrap_or(3).clamp(1, 5),
                formats: std::array::from_fn(|i| self.formats.get(i).copied().unwrap_or(first)),
                wrap_last_level: self.wrap_last_level,
            }),
            "authorities" => RefDefinition::Toa(DefToa {
                section: self.name.clone(),
                format: first,
                underlining_allowed: self.underlining_allowed,
                combine: self.combine,
            }),
            other => return Err(format!("no kind of definition {other}")),
        };
        let captions = match self.captions.as_deref() {
            Some(name) => Some(0x81 + BOXES.iter().position(|b| *b == name).ok_or(format!("no kind of box {name}"))? as u8),
            None => None,
        };
        Ok((definition, DefinitionOptions {
            styles: self.styles.clone(),
            page_format: self.page_format.as_deref().map(page_format_from_names),
            concordance: self.concordance.clone(),
            captions,
        }))
    }
}

fn shown(d: &StoredDefinition) -> serde_json::Value {
    let (kind, settings) = match &d.definition {
        RefDefinition::List(l) => ("list", serde_json::json!(l)),
        RefDefinition::Toa(t) => ("authorities", serde_json::json!(t)),
        RefDefinition::Toc(t) => ("contents", serde_json::json!(t)),
        RefDefinition::Index { format, combine } => ("index", serde_json::json!({ "format": format, "combine": combine })),
    };
    serde_json::json!({
        "kind": kind,
        "settings": settings,
        "styles": d.options.styles,
        "page_format": d.options.page_format.as_deref().map(page_format_with_names),
        "concordance": d.options.concordance,
        "captions": d.options.captions.map(|n| BOXES[usize::from(n - 0x81)]),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ToolsCommand {
    /// Put a definition into the text at the cursor.
    InsertDefinition(DefinitionSpec),
    /// Store a list or a section of a table of authorities without putting it into the text. One of
    /// the same name takes the new settings.
    StoreDefinition(DefinitionSpec),
    DeleteDefinition(DefinitionSpec),
    /// What the bars of Tools > Reference offer: definitions, list names, headings, targets, full forms.
    ListReferences,
    /// Give a full form another short form and section.
    RenameFullForm { short_form: String, new_short_form: String, section: String },
    /// Store an outline definition; one of the same name takes the new settings.
    StoreOutline {
        name: String,
        #[serde(default)]
        description: String,
        /// For each level: `1 a A i I 0` stand for the number.
        levels: Vec<String>,
        #[serde(default)]
        with_styles: bool,
        /// Names of paragraph styles for the first levels in place of WP's own (Associated Style).
        #[serde(default)]
        level_styles: Vec<String>,
    },
    /// The upper half of WP's Styles Editor. What is left out stays as it is. `enter`: `hard_return`, `off`, `again`, or
    /// the name of the style that the Enter key goes on with.
    SetStyleProperties {
        name: String,
        #[serde(default)]
        new_name: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        kind: Option<wp_core::StyleKind>,
        #[serde(default)]
        enter: Option<String>,
    },
    /// Delete a style with its codes in the text, or leave them there as plain codes.
    DeleteStyle {
        name: String,
        #[serde(default)]
        leave_codes: bool,
    },
    /// Start an outline with a stored definition.
    BeginOutline {
        name: String,
        #[serde(default = "yes")]
        restart: bool,
    },
    DeleteOutline { name: String },
    ListOutlines,
    /// The number of notes in the text or in the note, with text before and after it.
    SetNoteNumberStyle {
        #[serde(default)]
        endnote: bool,
        #[serde(default)]
        in_note: bool,
        #[serde(default)]
        before: String,
        #[serde(default)]
        after: String,
    },
    /// Tools > Language > Settings: from the cursor on, or for the selection.
    SetLanguage {
        #[serde(default)]
        code: Option<String>,
        #[serde(default)]
        tools_off: Option<bool>,
    },
    /// Tools > Language > Character Mapping: `US ASCII`, `Cyrillic` or `Greek`.
    SetCharacterMap { name: String },
    /// The address book in the file `path`: first take in the file `import`, `add` entries, `remove`
    /// them by number, then look for `find` in `group` and write what was found to `export`.
    AddressBook {
        path: PathBuf,
        #[serde(default)]
        import: Option<PathBuf>,
        #[serde(default)]
        add: Vec<wp_core::address_book::Entry>,
        #[serde(default)]
        remove: Vec<u64>,
        #[serde(default)]
        find: String,
        #[serde(default)]
        group: Option<String>,
        #[serde(default)]
        export: Option<PathBuf>,
    },
    /// What Tools > Grammatik finds, with a writing style of WP's names.
    CheckGrammar {
        #[serde(default)]
        style: String,
        #[serde(default)]
        formality: wp_core::grammar::Formality,
        /// Only these classes.
        #[serde(default)]
        only: Vec<wp_core::grammar::RuleClass>,
    },
}

fn eight(levels: &[String]) -> [String; 8] {
    std::array::from_fn(|i| levels.get(i).cloned().unwrap_or_default())
}

fn outline_named(doc: &Document, name: &str) -> Option<(u16, OutlineStylePacket)> {
    doc.outline_definitions().into_iter().find(|(_, d)| d.name.eq_ignore_ascii_case(name.trim()))
}

impl ToolsCommand {
    pub fn run(self, session: &mut JsonSession) -> Result<serde_json::Value, String> {
        let doc = &mut session.doc;
        match self {
            Self::InsertDefinition(spec) => {
                let (def, options) = spec.parts()?;
                doc.insert_definition_with(&def, &options);
            }
            Self::StoreDefinition(spec) => {
                let (def, options) = spec.parts()?;
                doc.store_definition(&def, &options);
            }
            Self::DeleteDefinition(spec) => {
                let (def, _) = spec.parts()?;
                if !doc.delete_definition(&def) {
                    return Err("there is no such definition".into());
                }
            }
            Self::ListReferences => {
                let definitions: Vec<_> = doc.named_definitions().iter().map(shown).collect();
                let forms: Vec<_> = doc
                    .full_forms()
                    .iter()
                    .map(|f| serde_json::json!({ "at": f.at, "short_form": f.short_form, "section": f.section }))
                    .collect();
                return Ok(serde_json::json!({
                    "ok": true,
                    "definitions": definitions,
                    "lists": doc.list_names(),
                    "headings": doc.index_headings(),
                    "targets": doc.target_names(),
                    "sections": doc.section_names(),
                    "full_forms": forms,
                }));
            }
            Self::RenameFullForm { short_form, new_short_form, section } => {
                let found = doc.full_forms().into_iter().find(|f| f.short_form.eq_ignore_ascii_case(&short_form));
                let form = found.ok_or(format!("no full form {short_form}"))?;
                doc.rename_full_form(form.at, &new_short_form, &section);
            }
            Self::SetStyleProperties { name, new_name, description, kind, enter } => {
                use wp_core::StyleEnter;
                let pid = |doc: &Document, name: &str| doc.styles().into_iter().find(|s| s.name.eq_ignore_ascii_case(name)).map(|s| s.pid);
                let style = pid(doc, &name).ok_or(format!("no style {name}"))?;
                let mut now = doc.style_properties(style).ok_or("the style cannot be read")?;
                now.name = new_name.unwrap_or(now.name);
                now.description = description.unwrap_or(now.description);
                now.kind = kind.unwrap_or(now.kind);
                now.enter = match enter.as_deref() {
                    None => now.enter,
                    Some("hard_return") => StyleEnter::HardReturn,
                    Some("off") => StyleEnter::Off,
                    Some("again") => StyleEnter::Again,
                    Some(other) => StyleEnter::Other(pid(doc, other).ok_or(format!("no style {other}"))?),
                };
                if !doc.set_style_properties(style, &now) {
                    return Err("there is a style with this name, or the style is one of WP's own".into());
                }
            }
            Self::DeleteStyle { name, leave_codes } => {
                let style = doc.styles().into_iter().find(|s| s.name.eq_ignore_ascii_case(&name)).ok_or(format!("no style {name}"))?;
                doc.delete_style(style.pid, !leave_codes);
            }
            Self::StoreOutline { name, description, levels, with_styles, level_styles } => {
                let old = outline_named(doc, &name).map(|o| o.0);
                let styles: Vec<Option<String>> = level_styles.into_iter().map(|s| (!s.is_empty()).then_some(s)).collect();
                doc.store_outline_with_styles(&OutlineStylePacket::custom(&name, &description, &eight(&levels), with_styles), &styles, old);
            }
            Self::BeginOutline { name, restart } => {
                let (pid, _) = outline_named(doc, &name).ok_or(format!("no outline definition {name}"))?;
                doc.begin_outline(pid, restart);
            }
            Self::DeleteOutline { name } => {
                let (pid, _) = outline_named(doc, &name).ok_or(format!("no outline definition {name}"))?;
                doc.delete_outline_definition(pid);
            }
            Self::SetNoteNumberStyle { endnote, in_note, before, after } => {
                use wp_core::style_contents::EditedStyle;
                let kind = if endnote { wp_core::NoteKind::Endnote } else { wp_core::NoteKind::Footnote };
                let style = EditedStyle::NoteNumber { kind, in_note };
                let mut part = doc.style_document(style).ok_or("no such style")?;
                part.set_cursor(0);
                part.insert_str(&before);
                part.move_cursor_doc_end();
                part.insert_str(&after);
                if !doc.set_style_document(style, &part) {
                    return Err("the style needs the number of the note".into());
                }
            }
            Self::SetLanguage { code, tools_off } => {
                let selected = session.selection_anchor.take().map(|a| (a.min(doc.cursor()), a.max(doc.cursor())));
                let mut new = doc.writing_at(selected.map_or(doc.cursor(), |s| s.0));
                if let Some(code) = code {
                    new.language = wp_core::language::code_from_text(&code).ok_or("a language has two letters")?;
                }
                new.tools_off = tools_off.unwrap_or(new.tools_off);
                doc.set_writing(new, selected);
            }
            Self::SetCharacterMap { name } => {
                use wp_core::language::CharacterMap;
                let map = CharacterMap::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(&name));
                doc.set_character_map(map.ok_or("no such character map")?);
            }
            Self::AddressBook { path, import, add, remove, find, group, export } => {
                use wp_core::address_book::{self, AddressBook};
                let mut new = import.map(|p| address_book::import(&p)).transpose()?.unwrap_or_default();
                new.extend(add);
                let (book, added) = if new.is_empty() && remove.is_empty() {
                    (AddressBook::load(&path)?, 0)
                } else {
                    AddressBook::update(&path, |b| {
                        b.remove(&remove);
                        b.add_all(new)
                    })?
                };
                let found = book.search(&find, group.as_deref());
                if let Some(to) = export {
                    address_book::export(&to, &found)?;
                }
                return Ok(serde_json::json!({ "ok": true, "added": added, "groups": book.groups, "entries": found }));
            }
            Self::CheckGrammar { style, formality, only } => {
                use wp_core::grammar::{check_grammar, GrammarOptions, RuleClass};
                let mut options = GrammarOptions::for_style(&style, formality);
                if !only.is_empty() {
                    options.off = RuleClass::ALL.into_iter().filter(|c| !only.contains(c)).collect();
                }
                let found = check_grammar(doc, 0..usize::MAX, &options);
                let rows: Vec<_> = found
                    .iter()
                    .map(|i| {
                        let sentence: String = doc.tokens().iter_range(i.sentence.clone()).filter_map(|t| t.to_plain_text()).collect();
                        let mut row = serde_json::json!(i);
                        row["sentence"] = sentence.into();
                        row["sentence_at"] = i.sentence.start.into();
                        row
                    })
                    .collect();
                let words: usize = doc.plain_text().split_whitespace().count();
                return Ok(serde_json::json!({ "ok": true, "words": words, "issues": rows }));
            }
            Self::ListOutlines => {
                let all: Vec<_> = doc.outline_definitions().into_iter().map(|(_, d)| d).collect();
                return Ok(serde_json::json!({ "ok": true, "outlines": all }));
            }
        }
        Ok(serde_json::json!({ "ok": true }))
    }
}

/// The directory of the document of `session`, where files it names are looked for first.
pub fn document_directory(session: &JsonSession) -> Option<PathBuf> {
    let path = session.doc_path.as_deref()?;
    Path::new(path).parent().map(Path::to_path_buf)
}
