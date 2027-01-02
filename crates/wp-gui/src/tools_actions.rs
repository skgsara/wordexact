//! Commands of the Tools menu and of its bars: what their dialogs ask for, done to the document
//! and recorded as WP's macro commands (docs/re/40-tools-menu.md).

use crate::dialogs;
use crate::reference_forms::{self as forms, ListAnswer, OutlineAnswer};
use crate::state::AppState;
use crate::tool_bar::{BarKind, BarNames};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::codes::{CrossRefKind, TocPageFormat};
use wp_core::generate::{CondenseOptions, GenerateOptions, GenerateReport, MasterDocReport};
use wp_core::outline::{OutlinePreset, OutlineStylePacket};
use wp_core::reference_tools::{page_format_with_names, StoredDefinition};
use wp_core::refs::{DefinitionOptions, RefDefinition};
use wp_core::style_contents::EditedStyle;
use wp_core::Document;

#[derive(Debug, Clone, PartialEq)]
pub enum ToolsAction {
    /// Show the bar of a tool.
    Bar(BarKind),
    CloseBar,
    /// A message on the status bar.
    Say(String),
    MarkList(String),
    DefineLists,
    MarkIndex { heading: String, subheading: String },
    DefineIndex,
    ChooseCounter,
    MarkReference(CrossRefKind, String),
    MarkTarget(String),
    MarkContents(u8),
    DefineContents,
    MarkShortForm(String),
    CreateFullForm,
    EditFullForm,
    DefineAuthorities,
    CloseFullForm { short_form: String, section: String },
    /// Close the window of a style, keeping the changes or not.
    CloseStyle(bool),
    EditStyle(EditedStyle),
    /// For the style whose editor is in front.
    StyleProperties,
    StyleOffCodes,
    StyleAsDefault,
    Generate,
    IncludeSubdocument,
    ExpandMaster,
    CondenseMaster,
    DefineOutline,
    PlayWindow,
    InsertCommand,
    SaveMacro { new_name: bool },
    EditMacro,
    Merge(crate::merge_actions::MergeAction),
    Grammatik,
    AddressBook,
    /// Tools > Proofread: 0 off, 1 spelling, 2 grammar.
    Proofread(u8),
    TogglePrompt,
    /// Put an offer of Prompt-As-You-Go in the place of the word.
    /// `of`: the document and its revision when the offer was made.
    TakePrompt { of: (u64, u64), start: usize, end: usize, text: String },
    Language,
    CharacterMap,
}

impl ToolsAction {
    /// Whether it works on all of the document, never on a header, note or box that is being edited.
    pub fn is_for_whole_document(&self) -> bool {
        matches!(self, Self::Generate | Self::IncludeSubdocument | Self::ExpandMaster | Self::CondenseMaster)
            || matches!(self, Self::Merge(crate::merge_actions::MergeAction::Start))
    }
}

/// The dialog a macro command such as `FontDlg` opens.
pub fn dialog_for_command(name: &str) -> Option<crate::canvas::UiAction> {
    use crate::canvas::UiAction as A;
    use crate::file_actions::FileAction as F;
    use crate::format_actions::FormatAction as Fm;
    use crate::graphics_actions::GraphicsAction as G;
    use crate::merge_actions::MergeAction as M;
    use wp_core::NoteKind;
    Some(match name.strip_suffix("dlg").unwrap_or(name) {
        "graphiccreatechart" => A::ShowChartDialog,
        "wpdraw" => A::ShowVectorDrawDialog,
        "graphiccreatebox" => A::Graphics(G::CustomBox),
        "wpspeller" => A::ShowSpellCheckerDialog,
        "wpthesaurus" => A::ShowThesaurusDialog,
        "wpgrammatik" => A::Tools(ToolsAction::Grammatik),
        "helpcontents" => A::ShowHelpContents,
        "helpmacromanual" => A::ShowMacroHelp,
        // Files.
        "fileopen" | "fileopendoc" => A::OpenDoc,
        "filesaveas" => A::SaveDocAs,
        "fileinsert" | "fileretrieve" => A::InsertFile,
        "print" => A::ShowPrintExportDialog,
        "printercontrol" => A::File(F::PrinterControl),
        "docsummary" => A::ShowDocumentSummaryDialog,
        "expressdocs" | "template" => A::File(F::ExpressDocs),
        "corelversionarchivecurrent" => A::File(F::VersionSave),
        "corelversionretrievecurrent" => A::File(F::VersionRetrieve),
        "corelversionretrievedocument" => A::File(F::VersionRetrieveDocument),
        "corelversionsettings" => A::File(F::VersionPreferences),
        "internetpublisher" => A::File(F::InternetPublisher),
        "remoteopen" => A::File(F::RemoteOpen),
        "remotesave" => A::File(F::RemoteSave),
        "settings" | "prefdisplay" => A::ShowPreferencesDialog,
        "spreadsheetimport" => A::File(F::SheetImport),
        "spreadsheetlinkcreate" => A::File(F::SheetLink),
        "spreadsheetlinkedit" => A::File(F::SheetEdit),
        "spreadsheetlinkoptions" => A::File(F::SheetOptions),
        // Edit and View.
        "find" | "search" | "searchreplace" | "replace" => A::ShowFindReplaceDialog,
        "posgoto" => A::ShowGoToDialog,
        "editpastespecial" => A::ShowPasteSpecialDialog,
        "undoredo" => A::ShowUndoHistoryDialog,
        "repeat" => A::ShowRepeatDialog,
        "zoom" => A::ShowZoomDialog,
        "viewtoolbars" => A::ShowToolbarsDialog,
        "guidelines" => A::Format(Fm::Guidelines),
        "wordcount" | "docinfosummary" => A::ShowDocumentInfo,
        "about" => A::ShowAboutDialog,
        // Format.
        "font" => A::ShowFontDialog,
        "docinitialfont" => A::Format(Fm::DefaultFont),
        "docredlinemethod" => A::Format(Fm::RedlineMethod),
        "formatmargins" | "margins" | "pagemargins" => A::ShowMarginsDialog,
        "linespacing" => A::ShowLineSpacingDialog,
        "lineheight" => A::ShowLineHeightDialog,
        "linenumbering" => A::Format(Fm::LineNumbering),
        "linehyphenation" => A::ShowHyphenationDialog,
        "tabset" => A::ShowTabSetDialog,
        "paragraphformat" => A::ShowParagraphFormatDialog,
        "paragraphborder" | "pageborder" => A::Format(Fm::Border { page: name == "pageborderdlg" }),
        "dropcapsize" | "dropcapfont" | "dropcapadjust" | "dropcapborderfill" | "dropcappositionother" => A::Format(Fm::DropCap),
        "pagenumbering" => A::ShowPageNumberingDialog,
        "pagesuppress" => A::ShowSuppressDialog,
        "delaycodes" => A::ShowDelayCodesDialog,
        "forcepage" => A::ShowForcePageDialog,
        "centerpage" => A::ShowCenterPageDialog,
        "keeptexttogether" => A::ShowKeepTogetherDialog,
        "papersize" | "pagesetup" => A::ShowPageSizeDialog,
        "subdividepage" => A::ShowSubdivideDialog,
        "labels" => A::ShowLabelsDialog,
        "printtwosideddoccodes" | "bindingoptions" => A::Format(Fm::TwoSided),
        "headerfooter" | "header" | "footer" => A::ShowHeaderFooterDialog,
        "watermark" => A::ShowWatermarkDialog,
        "columndefine" => A::ShowColumnsDialog,
        "styles" | "styleslist" => A::ShowStylesDialog,
        "quickformat" => A::Format(Fm::QuickFormat),
        "makeitfit" => A::ShowMakeItFitDialog,
        "envelope" => A::ShowEnvelopeDialog,
        "advance" => A::ShowAdvanceDialog,
        "overstrikecreate" => A::Format(Fm::Overstrike),
        "printercommand" => A::Format(Fm::PrinterCommand),
        "wordletterspace" => A::Format(Fm::WordLetterSpacing),
        "typesetmanualkerning" => A::Format(Fm::ManualKerning),
        "highlightcolor" => A::ShowHighlightColorDialog,
        // Insert.
        "dateformat" => A::ShowDateDialog,
        "insertothercodes" | "insertspecialcodes" => A::ShowOtherCodesDialog,
        "wpcharacters" => A::ShowWpCharsDialog,
        "footnoteendnote" | "footnoteedit" => A::ShowFootnoteDialog,
        "endnoteedit" => A::ShowEndnoteDialog,
        "footnotenewnumber" => A::Format(Fm::NoteNumber(NoteKind::Footnote)),
        "endnotenewnumber" | "endnotesetnumber" => A::Format(Fm::NoteNumber(NoteKind::Endnote)),
        "footnoteoptions" => A::Format(Fm::NoteOptions(NoteKind::Footnote)),
        "endnoteoptions" => A::Format(Fm::NoteOptions(NoteKind::Endnote)),
        "endnoteplacement" => A::InsertEndnotePlacement,
        "commentcreate" => A::ShowCommentDialog,
        "commentedit" => A::EditCommentNear,
        "bookmark" | "bookmarkinsert" => A::ShowBookmarkDialog,
        "hypertextcreate" | "hypertextedit" => A::ShowHyperlinkDialog,
        "bullet" | "numberingoption" | "paragraphnumbering" => A::ShowOutlineBulletsDialog,
        "outlinedefine" => A::Tools(ToolsAction::DefineOutline),
        "counter" => A::ShowCounterDialog,
        "barcode" => A::Graphics(G::BarCode),
        // Tables and graphics.
        "tablecreate" | "tablecreatenew" => A::ShowCreateTableDialog,
        "tableformat" | "tablecell" | "tablecolumn" | "tablerow" => A::ShowTableFormatDialog,
        "tableline" | "tablelinefill" => A::ShowTableBordersShadingDialog,
        "tableformula" => A::ShowTableFormulaDialog,
        "figurecreate" | "clipartretrieve" => A::ShowInsertImageBoxDialog,
        "textboxcreate" => A::ShowTextBoxDialog,
        "custombox" => A::Graphics(G::CustomBox),
        "graphicsboxfind" => A::Graphics(G::FindBox),
        "graphicsstyles" => A::Graphics(G::Styles),
        "editbox" => A::EditBox(None),
        "equationcreate" => A::ShowEquationDialog,
        "linecreate" | "horizlinecreate" | "vertlinecreate" => A::Graphics(G::CustomLine),
        "lineedit" | "horizlineedit" | "vertlineedit" => A::Graphics(G::EditLine),
        // Tools.
        "spell" | "spellcheck" => A::ShowSpellCheckerDialog,
        "quickcorrect" | "quickwords" => A::ShowQuickCorrectDialog,
        "language" => A::Tools(ToolsAction::Language),
        "charmapping" => A::Tools(ToolsAction::CharacterMap),
        "addressbook" => A::Tools(ToolsAction::AddressBook),
        "sort" => A::ShowSortDialog,
        "columnborder" => A::Format(Fm::Border { page: false }),
        "boxborder" => A::Graphics(G::Box(crate::graphics_actions::BoxCommand::BorderFill)),
        "graphicsboxcaption" => A::Graphics(G::Box(crate::graphics_actions::BoxCommand::Caption)),
        "graphicsboxcontent" => A::Graphics(G::Box(crate::graphics_actions::BoxCommand::Content)),
        "graphicsboxsize" => A::Graphics(G::Box(crate::graphics_actions::BoxCommand::Size)),
        "boxpos" => A::Graphics(G::Box(crate::graphics_actions::BoxCommand::Position)),
        "boxwrap" => A::Graphics(G::Box(crate::graphics_actions::BoxCommand::Wrap)),
        "figureretrieve" => A::ShowInsertImageBoxDialog,
        "pagenumbersettings" => A::ShowNumberValuesDialog,
        "outlinenumber" | "paragraphnumberdef" => A::Tools(ToolsAction::DefineOutline),
        "mergefiles" => A::Tools(ToolsAction::Merge(M::Perform)),
        "tablenumbertype" => A::ShowTableFormatDialog,
        "headerfooterdistance" => A::ShowHeaderFooterDialog,
        "keyboardselect" | "prefbackup" | "prefdocsummary" | "prefenvsettings" | "preffont" | "preflocation" | "prefrevealcodes" | "prefprintsettings" => {
            A::ShowPreferencesDialog
        }
        "import" => A::File(F::SheetImport),
        "importcreate" => A::File(F::SheetLink),
        "importedit" => A::File(F::SheetEdit),
        "importoptions" => A::File(F::SheetOptions),
        "merge" => A::Tools(ToolsAction::Merge(M::Start)),
        "mergecodes" => A::Tools(ToolsAction::Merge(M::Codes)),
        "generate" => A::Tools(ToolsAction::Generate),
        "listdefine" => A::Tools(ToolsAction::DefineLists),
        "indexdefine" => A::Tools(ToolsAction::DefineIndex),
        "tocdefine" => A::Tools(ToolsAction::DefineContents),
        "toadefine" => A::Tools(ToolsAction::DefineAuthorities),
        "toacreatefullform" | "toacreate" => A::Tools(ToolsAction::CreateFullForm),
        "toaeditfullform" => A::Tools(ToolsAction::EditFullForm),
        "masterdoccondense" => A::Tools(ToolsAction::CondenseMaster),
        "expand" => A::Tools(ToolsAction::ExpandMaster),
        "masterdocsubdoc" => A::Tools(ToolsAction::IncludeSubdocument),
        "doccompareaddmarkings" => A::ShowCompareDialog,
        "macroplay" => A::ShowMacroPlayDialog,
        _ => return None,
    })
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

fn mode(format: TocPageFormat) -> &'static str {
    ["DefNone!", "DefFollows!", "DefParentheses!", "DefFlushRight!", "DefLeader!"][usize::from(format.to_u8())]
}

/// WP's macro name of one of its own styles, or the name of another in quotes.
fn style_word(name: &str) -> String {
    let own = match name {
        "List" => "ListStyle!".to_string(),
        "TableOfAuth" => "ToAStyle!".to_string(),
        "Index1" | "Index2" => format!("{name}Style!"),
        n => match n.strip_prefix("TableOfCont") {
            Some(level) => format!("ToC{level}Style!"),
            None => return quoted(n),
        },
    };
    own
}

/// The macro command that puts `def` into the text, as WP records it.
fn definition_command(def: &RefDefinition, options: &DefinitionOptions) -> String {
    let style = |i: usize, own: &str| style_word(options.styles.get(i).filter(|s| !s.is_empty()).map_or(own, |s| s));
    let format = options.page_format.as_deref().map(|f| quoted(&page_format_with_names(f)));
    let yes = |on: bool, names: [&'static str; 2]| names[usize::from(on)];
    let with = |mut text: String, name: &str| {
        if let Some(format) = &format {
            text += &format!("; {name}: {format}");
        }
        text + ")"
    };
    match def {
        RefDefinition::List(d) => {
            let boxes = ["FigureBox!", "TableBox!", "TextBox!", "UserBox!", "EquationBox!"];
            let counter = options.captions.map_or("NoBox!", |n| boxes[usize::from(n - 0x81)]);
            let text = format!(
                "ListDefinition (ListName: {}; Style: {}; Numbering: {}; Counter: {counter}",
                quoted(&d.name), style(0, "List"), mode(d.format),
            );
            with(text, "NumberingFormat")
        }
        RefDefinition::Toa(d) => {
            let text = format!(
                "ToADefinition (SectionName: {}; Style: {}; Numbering: {}; Underline: {}; PageCombine: {}",
                quoted(&d.section), style(0, "TableOfAuth"), mode(d.format),
                yes(d.underlining_allowed, ["NoToAUnderline!", "ToAUnderline!"]), yes(d.combine, ["NoCombine!", "Combine!"]),
            );
            with(text, "NumberingFormat")
        }
        RefDefinition::Index { format, combine } => {
            let mut text = format!(
                "IndexDefinition (Heading: {}; Subheading: {}; NumMode: {}; PGCombine: {}",
                style(0, "Index1"), style(1, "Index2"), mode(*format), yes(*combine, ["NoCombine!", "Combine!"]),
            );
            if !options.concordance.is_empty() {
                text += &format!("; Concordance: {}", quoted(&options.concordance));
            }
            with(text, "PageNumberFormat")
        }
        RefDefinition::Toc(d) => {
            let levels: Vec<String> = (0..usize::from(d.num_levels))
                .map(|i| format!("{}; {}", style(i, &format!("TableOfCont{}", i + 1)), mode(d.formats[i])))
                .collect();
            let wrap = yes(d.wrap_last_level, ["No!", "Yes!"]);
            format!("ToCDefine ({wrap}; {}; {{{}}})", format.unwrap_or_default(), levels.join("; "))
        }
    }
}

impl AppState {
    /// The bar to show now: that of the window, or the tool chosen in the menu.
    pub fn tool_bar(&mut self) -> Option<(BarKind, BarNames)> {
        let kind = self.window_bar().or_else(|| self.chosen_bar().cloned())?;
        let key = (self.document().doc_id(), self.bar_epoch());
        // The names are looked up when a bar opens and after its commands, not at every key.
        if let Some((known, k, names)) = self.bar_names() {
            if *known == key && *k == kind {
                return Some((kind, names.clone()));
            }
        }
        let names = BarNames::of(&kind, self.document());
        self.keep_bar_names((key, kind.clone(), names.clone()));
        Some((kind, names))
    }

    fn mark(&mut self, title: &str, command: String, change: impl FnOnce(&mut Document, usize, usize)) -> bool {
        let Some((lo, hi)) = self.selection_pair() else {
            self.set_status_message("Select the text to mark first.");
            return false;
        };
        self.apply_m1_edit(title, |doc, sel| {
            change(doc, lo.min(hi), lo.max(hi));
            *sel = None;
        });
        self.record_command(command);
        true
    }

    /// The selected text in one line, or nothing.
    fn selected_words(&self) -> String {
        let Some((lo, hi)) = self.selection_pair() else { return String::new() };
        let text: String = self.document().tokens().iter_range(lo.min(hi)..lo.max(hi)).filter_map(|t| t.to_plain_text()).collect();
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn insert_definition(&mut self, def: &RefDefinition, options: &DefinitionOptions) {
        self.apply_m1_edit("Inserted a definition", |doc, sel| {
            *sel = None;
            doc.insert_definition_with(def, options);
        });
        self.record_command(definition_command(def, options));
    }


    /// Tools > Reference > Generate; the files of concordances that were not found.
    pub fn generate_document_now(&mut self, how: GenerateOptions) -> (GenerateReport, Vec<String>) {
        let folder = self.folder_of_document();
        let (report, missing) = self.generate_with(|doc, catalog, options| {
            wp_core::generate::generate_document_as(doc, catalog, options, folder.as_deref(), how)
        });
        // WP's recorder writes the first option only: its macros cannot ask for links.
        self.record_command(format!("GenerateDoc (SaveSubdocs: {}; Action: NoUndo!)", if how.save_subdocuments { "Save!" } else { "DontSave!" }));
        (report, missing)
    }

    fn master_edit(&mut self, change: impl FnOnce(&mut Document, &Path) -> Result<MasterDocReport, String>) -> Result<MasterDocReport, String> {
        let folder = self.folder_of_document().unwrap_or_else(|| PathBuf::from("."));
        let mut result = Err(String::new());
        self.apply_m1_edit("Master document", |doc, sel| {
            *sel = None;
            result = change(doc, &folder);
        });
        result
    }
}

/// Define List and Define Table of Authorities: the list of definitions stays until one is put
/// into the text or the dialog is closed.
fn define_named(toa: bool, state: &Rc<RefCell<AppState>>) -> bool {
    let (mut chosen, mut changed) = (0, false);
    loop {
        let (all, known) = {
            let st = state.borrow();
            let doc = st.document();
            let all: Vec<StoredDefinition> =
                doc.named_definitions().into_iter().filter(|d| matches!(d.definition, RefDefinition::Toa(_)) == toa).collect();
            (all, style_list(doc))
        };
        let taken = |name: &str, but: Option<usize>| {
            all.iter().enumerate().any(|(i, d)| Some(i) != but && d.name().eq_ignore_ascii_case(name.trim()))
        };
        let refuse = |name: &str| dialogs::show_error_dialog(&format!("There is a definition with the name \"{name}\" already."));
        match forms::define_named(toa, &all, chosen) {
            ListAnswer::Close => return changed,
            ListAnswer::Insert(at) => {
                let Some(d) = all.get(at) else { return changed };
                state.borrow_mut().insert_definition(&d.definition, &d.options);
                return true;
            }
            ListAnswer::Create => {
                let new = if toa { StoredDefinition::new_section() } else { StoredDefinition::new_list() };
                let Some(d) = forms::edit_definition(&new, true, &known) else { continue };
                if taken(d.name(), None) {
                    refuse(d.name());
                    continue;
                }
                state.borrow_mut().apply_m1_edit("Created a definition", |doc, _| {
                    doc.store_definition(&d.definition, &d.options);
                });
                chosen = index_after(state, toa, d.name());
                changed = true;
            }
            ListAnswer::Edit(at) => {
                let Some(now) = all.get(at) else { continue };
                chosen = at;
                let Some(d) = forms::edit_definition(now, false, &known) else { continue };
                if taken(d.name(), Some(at)) {
                    refuse(d.name());
                    continue;
                }
                state.borrow_mut().apply_m1_edit("Changed a definition", |doc, _| {
                    doc.change_definition(Some(now.pid), &d.definition, &d.options);
                });
                chosen = index_after(state, toa, d.name());
                changed = true;
            }
            ListAnswer::Delete(at) => {
                let Some(d) = all.get(at) else { continue };
                let mut gone = true;
                state.borrow_mut().apply_m1_edit("Deleted a definition", |doc, _| gone = doc.delete_definition(&d.definition));
                if !gone {
                    dialogs::show_error_dialog("The document uses this definition. Delete its code [Def Mark] in the text first.");
                }
                chosen = at.saturating_sub(1);
                changed = true;
            }
            ListAnswer::Retrieve => {
                let Some(from) = open_other(state) else { continue };
                let mut names = Vec::new();
                state.borrow_mut().apply_m1_edit("Retrieved definitions", |doc, _| names = doc.retrieve_definitions(&from, toa));
                if names.is_empty() {
                    dialogs::show_error_dialog("That document has no such definitions.");
                }
                changed = true;
            }
        }
    }
}

fn index_after(state: &Rc<RefCell<AppState>>, toa: bool, name: &str) -> usize {
    let st = state.borrow();
    let mut all = st.document().named_definitions().into_iter().filter(|d| matches!(d.definition, RefDefinition::Toa(_)) == toa);
    all.position(|d| d.name().eq_ignore_ascii_case(name)).unwrap_or(0)
}

/// Another document for Retrieve.
fn open_other(state: &Rc<RefCell<AppState>>) -> Option<Document> {
    let folder = state.borrow().folder_of_document();
    let path = crate::file_dialog::choose_file(folder.as_deref())?;
    let read = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| {
        wp_core::import_document(&b, None, Some(&path), None).map(|d| d.0).map_err(|e| e.to_string())
    });
    match read {
        Ok(doc) => Some(doc),
        Err(e) => {
            dialogs::show_error_dialog(&format!("{}: {e}", path.display()));
            None
        }
    }
}

/// Paragraph styles of the document that are not WP's own.
fn style_list(doc: &Document) -> Vec<String> {
    let mut names: Vec<String> = doc
        .styles()
        .into_iter()
        .filter(|s| s.kind == wp_core::StyleKind::Paragraph && (s.system_id.is_none() || s.name.starts_with("Heading")))
        .map(|s| s.name)
        .collect();
    names.sort();
    names.dedup();
    names
}

fn define_outline(state: &Rc<RefCell<AppState>>) -> bool {
    const PRESETS: [OutlinePreset; 7] = [
        OutlinePreset::Bullets, OutlinePreset::Headings, OutlinePreset::Legal2, OutlinePreset::Legal, OutlinePreset::Numbers,
        OutlinePreset::Outline, OutlinePreset::Paragraph,
    ];
    let mut chosen_name = "Paragraph".to_string();
    let mut changed = false;
    loop {
        let stored = state.borrow().document().outline_definitions();
        let mut all: Vec<(Option<u16>, OutlineStylePacket)> = stored.into_iter().map(|(pid, d)| (Some(pid), d)).collect();
        for preset in PRESETS {
            if !all.iter().any(|(_, d)| d.name.eq_ignore_ascii_case(preset.display_name())) {
                all.push((None, OutlineStylePacket::of_wp(preset)));
            }
        }
        all.sort_by_key(|(_, d)| d.name.to_lowercase());
        let shown: Vec<OutlineStylePacket> = all.iter().map(|(_, d)| d.clone()).collect();
        let chosen = shown.iter().position(|d| d.name.eq_ignore_ascii_case(&chosen_name)).unwrap_or(0);
        let store = |def: &OutlineStylePacket, old: Option<u16>| {
            state.borrow_mut().apply_m1_edit("Outline definition", |doc, _| {
                doc.store_outline_definition(def, old);
            });
        };
        let taken = |name: &str| shown.iter().any(|d| d.name.eq_ignore_ascii_case(name.trim()));
        let refuse = |name: &str| dialogs::show_error_dialog(&format!("There is a definition with the name \"{name}\" already."));
        match forms::define_outline(&shown, chosen, true) {
            OutlineAnswer::Close => return changed,
            OutlineAnswer::Use { at, restart } => {
                let Some((pid, def)) = all.into_iter().nth(at) else { return changed };
                let name = def.name.clone();
                state.borrow_mut().apply_m1_edit("Define Outline", |doc, _| {
                    let pid = pid.unwrap_or_else(|| doc.store_outline_definition(&def, None));
                    doc.begin_outline(pid, restart);
                });
                state.borrow_mut().record_command(format!("OutlineStyleSelect (Style: {})", quoted(&name)));
                return true;
            }
            OutlineAnswer::Create => {
                let start = OutlineStylePacket::custom("", "", &OutlineStylePacket::from_preset(OutlinePreset::Paragraph, "").templates, true);
                let Some(def) = forms::edit_outline(&start, true) else { continue };
                if taken(&def.name) {
                    refuse(&def.name);
                    continue;
                }
                store(&def, None);
                chosen_name = def.name;
                changed = true;
            }
            OutlineAnswer::Edit(at) => {
                let Some((pid, now)) = all.get(at) else { continue };
                chosen_name = now.name.clone();
                let Some(mut def) = forms::edit_outline(now, false) else { continue };
                if !def.name.eq_ignore_ascii_case(&now.name) && taken(&def.name) {
                    refuse(&def.name);
                    continue;
                }
                if now.is_system() {
                    // A changed definition of WP's own keeps its kind.
                    let styled = if now.uses_level_styles() { now.flags } else { 0x23 };
                    (def.name, def.flags) = (now.name.clone(), if def.uses_level_styles() { styled } else { 0x27 });
                }
                store(&def, *pid);
                chosen_name = def.name;
                changed = true;
            }
            OutlineAnswer::Copy(at) => {
                let Some((_, now)) = all.get(at) else { continue };
                let Some(name) = forms::ask_name("Copy Outline Definition", "Name of the copy:", "") else { continue };
                if taken(&name) {
                    refuse(&name);
                    continue;
                }
                let mut def = OutlineStylePacket::custom(&name, &now.description, &now.templates, now.uses_level_styles());
                def.styles = now.styles;
                store(&def, None);
                chosen_name = name;
                changed = true;
            }
            OutlineAnswer::Delete(at) => {
                let Some((pid, now)) = all.get(at) else { continue };
                let Some(pid) = pid.filter(|_| !now.is_system()) else {
                    dialogs::show_error_dialog("The definitions that wordexact has by itself stay.");
                    continue;
                };
                let mut gone = true;
                state.borrow_mut().apply_m1_edit("Deleted a definition", |doc, _| gone = doc.delete_outline_definition(pid));
                if !gone {
                    dialogs::show_error_dialog("The document uses this definition. Delete its code [Outline] in the text first.");
                }
                changed = true;
            }
            OutlineAnswer::Retrieve => {
                let Some(from) = open_other(state) else { continue };
                let mut names = Vec::new();
                state.borrow_mut().apply_m1_edit("Retrieved definitions", |doc, _| names = doc.retrieve_outline_definitions(&from));
                match names.first() {
                    Some(name) => chosen_name = name.clone(),
                    None => dialogs::show_error_dialog("That document has no outline definitions of its own."),
                }
                changed = true;
            }
            OutlineAnswer::SaveAs => {
                let folder = state.borrow().folder_of_document();
                let Some(path) = crate::file_dialog::choose_target(folder.map(|f| f.join("outlines.wpd")).as_deref()) else { continue };
                let mut out = Document::new();
                out.retrieve_outline_definitions(state.borrow().document());
                if let Err(e) = crate::file_lock::write_unopened(&path, &out.to_wpd_bytes()) {
                    dialogs::show_error_dialog(&e);
                }
            }
        }
    }
}

fn condense(state: &Rc<RefCell<AppState>>) -> bool {
    let names = wp_core::generate::subdocument_paths(state.borrow().document())[1].clone();
    if names.is_empty() {
        dialogs::show_error_dialog("No subdocument is expanded here.");
        return false;
    }
    let Some(answer) = forms::condense_master(&names) else { return false };
    let mut done = false;
    let mut problems = Vec::new();
    for (condense, save) in [(true, true), (true, false), (false, true)] {
        let chosen: Vec<String> = names.iter().zip(&answer).filter(|(_, a)| **a == (condense, save)).map(|(n, _)| n.clone()).collect();
        if chosen.is_empty() {
            continue;
        }
        let mut options = CondenseOptions { save_subdocs: save, keep_expanded: !condense, ..Default::default() };
        let work = |options: CondenseOptions| {
            let chosen = &chosen;
            state.borrow_mut().master_edit(|doc, dir| {
                wp_core::generate::condense_subdocuments(doc, dir, options, Some(chosen)).map_err(|e| e.to_string())
            })
        };
        let mut result = work(options);
        done = true;
        if result.as_ref().is_ok_and(|r| !r.unsaved_paths.is_empty()) {
            let unsaved = result.as_ref().map(|r| r.unsaved_paths.clone()).unwrap_or_default();
            match dialogs::show_unsaved_subdocuments_dialog(&unsaved) {
                dialogs::UnsavedSubdocs::Save => options.save_subdocs = true,
                dialogs::UnsavedSubdocs::Discard => options.discard_unsaved = true,
                dialogs::UnsavedSubdocs::Keep => continue,
            }
            result = work(options);
        }
        if result.as_ref().is_ok_and(|r| !r.changed_paths.is_empty())
            && dialogs::show_changed_subdocuments_dialog(&result.as_ref().map(|r| r.changed_paths.clone()).unwrap_or_default())
        {
            options.overwrite_changed = true;
            result = work(options);
        }
        match result {
            Ok(report) => problems.extend(report.problems),
            Err(e) => problems.push(e),
        }
    }
    if !problems.is_empty() {
        dialogs::show_error_dialog(&format!("Left expanded:\n{}", problems.join("\n")));
    }
    done
}

/// Do `action`. Tells whether the window has something new to show.
pub fn run(action: ToolsAction, state: &Rc<RefCell<AppState>>) -> bool {
    use ToolsAction as T;
    state.borrow_mut().next_bar_epoch();
    match action {
        T::Bar(kind) => state.borrow_mut().set_tool_bar(Some(kind)),
        T::CloseBar => state.borrow_mut().set_tool_bar(None),
        T::Say(message) => state.borrow_mut().set_status_message(message),
        T::MarkList(name) => {
            let command = format!("ListMark (ListName: {})", quoted(&name));
            return state.borrow_mut().mark("Marked for a list", command, |doc, lo, hi| doc.mark_list_range(&name, lo, hi));
        }
        T::MarkContents(level) => {
            let command = format!("ToCMark (Level: {level})");
            return state.borrow_mut().mark("Marked for the table of contents", command, |doc, lo, hi| doc.mark_toc_range(level, lo, hi));
        }
        T::MarkIndex { heading, subheading } => {
            let mut st = state.borrow_mut();
            let heading = if heading.trim().is_empty() { st.selected_words() } else { heading };
            if heading.is_empty() {
                st.set_status_message("Type a heading or select a word first.");
                return false;
            }
            st.insert_index_mark(&heading, &subheading);
            st.record_command(format!("IndexMark (Heading: {}; Subheading: {})", quoted(&heading), quoted(&subheading)));
        }
        T::DefineLists => return define_named(false, state),
        T::DefineAuthorities => return define_named(true, state),
        T::DefineIndex | T::DefineContents => {
            let known = style_list(state.borrow().document());
            let answer = if action == T::DefineIndex { forms::define_index(&known) } else { forms::define_contents(&known) };
            let Some((def, options)) = answer else { return false };
            state.borrow_mut().insert_definition(&def, &options);
        }
        T::ChooseCounter => {} // the bar does it
        T::MarkReference(kind, target) => {
            let mut st = state.borrow_mut();
            st.insert_cross_ref(&kind, &target);
            let (word, counter) = match &kind {
                CrossRefKind::Page => ("RefPage!", String::new()),
                CrossRefKind::SecondaryPage => ("RefSecondaryPage!", String::new()),
                CrossRefKind::Chapter => ("RefChapter!", String::new()),
                CrossRefKind::Volume => ("RefVolume!", String::new()),
                CrossRefKind::ParagraphNumber => ("RefParagraph!", String::new()),
                CrossRefKind::FootnoteNumber => ("RefFootnote!", String::new()),
                CrossRefKind::EndnoteNumber => ("RefEndnote!", String::new()),
                CrossRefKind::Box(_) => ("RefBox!", "; CounterName: None!".into()),
                CrossRefKind::Counter(name) => ("RefCounter!", format!("; CounterName: {}", quoted(name))),
            };
            st.record_command(format!("CrossRefMarkReference (TargetName: {}; RefType: {word}{counter})", quoted(&target)));
        }
        T::MarkTarget(name) => {
            let mut st = state.borrow_mut();
            st.insert_cross_ref_target(&name);
            st.record_command(format!("CrossRefMarkTarget (TargetName: {})", quoted(&name)));
        }
        T::MarkShortForm(name) => {
            let mut st = state.borrow_mut();
            st.insert_toa_short(&name);
            st.record_command(format!("ToAMarkShortForm (ShortForm: {})", quoted(&name)));
        }
        T::CreateFullForm => {
            let words = state.borrow().selected_words();
            if words.is_empty() {
                state.borrow_mut().set_status_message("Select the text of the authority first.");
                return false;
            }
            let sections = state.borrow().document().section_names();
            let short: String = words.chars().take(40).collect();
            let Some((section, short)) = forms::create_full_form(&sections, short.trim()) else { return false };
            let mut st = state.borrow_mut();
            let Some((lo, hi)) = st.selection_pair() else { return false };
            st.apply_m1_edit("Marked a full form", |doc, sel| {
                *sel = None;
                let kept = |t: &&wp_core::Token| t.to_plain_text().is_some() || matches!(t, wp_core::Token::AttrOn(_) | wp_core::Token::AttrOff(_));
                let text: Vec<wp_core::Token> = doc.tokens().iter_range(lo.min(hi)..lo.max(hi)).filter(kept).cloned().collect();
                doc.set_cursor(lo.max(hi));
                doc.insert_toa_full(&section, &short, &text);
            });
            st.record_command(format!("ToAMark (SectionName: {}; ShortForm: {})", quoted(&section), quoted(&short)));
            st.open_part_before_cursor();
        }
        T::EditFullForm => {
            let forms_here = state.borrow().document().full_forms();
            if forms_here.is_empty() {
                dialogs::show_error_dialog("The document has no full forms.");
                return false;
            }
            let rows: Vec<Vec<String>> = forms_here.iter().map(|f| vec![f.short_form.clone(), f.section.clone()]).collect();
            let Some(at) = forms::choose_row("Edit Full Form", &[("Short Form", 224), ("Section", 140)], &rows) else { return false };
            state.borrow_mut().open_part_view(forms_here[at].at, false);
        }
        T::CloseFullForm { short_form, section } => {
            let mut st = state.borrow_mut();
            let index = st.active_document_index();
            let place = st.part_place(index);
            st.store_part_views();
            st.close_document_at(index);
            st.record_command("SubstructureExit ()".into());
            if let Some(at) = place.filter(|_| !short_form.trim().is_empty() && !section.trim().is_empty()) {
                let known = st.document().full_forms().into_iter().find(|f| f.at == at);
                if known.is_some_and(|f| f.short_form != short_form.trim() || f.section != section.trim()) {
                    st.apply_m1_edit("Renamed a full form", |doc, _| {
                        doc.rename_full_form(at, short_form.trim(), section.trim());
                    });
                }
            }
        }
        T::EditStyle(style) => {
            if !state.borrow_mut().open_style_view(style) {
                dialogs::show_error_dialog("This style cannot be edited here.");
            }
        }
        T::StyleProperties => {
            let Some((index, EditedStyle::Style(pid))) = state.borrow().style_in_front() else { return false };
            return crate::style_forms::change_properties(state, index, pid).is_some();
        }
        T::StyleOffCodes => {
            let Some((_, EditedStyle::Style(pid))) = state.borrow().style_in_front() else { return false };
            let problem = state.borrow_mut().close_style_view(true);
            if let Some(problem) = problem {
                dialogs::show_error_dialog(&problem);
            } else if !state.borrow_mut().open_style_view(EditedStyle::End(pid)) {
                dialogs::show_error_dialog("An open style is never switched off: it has no codes that end it.");
            }
        }
        T::StyleAsDefault => {
            let done = state.borrow_mut().use_style_as_default();
            match done {
                Ok(()) => state.borrow_mut().set_status_message("New documents begin with this style"),
                Err(e) => dialogs::show_error_dialog(&e),
            }
        }
        T::CloseStyle(keep) => {
            let problem = state.borrow_mut().close_style_view(keep);
            if let Some(problem) = problem {
                dialogs::show_error_dialog(&problem);
            }
        }
        T::Generate => {
            let Some(how) = forms::generate() else { return false };
            let (_, missing) = state.borrow_mut().generate_document_now(how);
            if !missing.is_empty() {
                dialogs::show_error_dialog(&format!("This concordance or subdocument was not found: {}\nThe words marked before stay marked.", missing.join(", ")));
            }
        }
        T::IncludeSubdocument => {
            let Some(name) = forms::include_subdocument() else { return false };
            let mut st = state.borrow_mut();
            // A file beside the document is named without its folder, so both can be moved.
            let folder = st.folder_of_document();
            let short = folder.and_then(|f| Path::new(&name).strip_prefix(&f).ok().map(|p| p.to_string_lossy().into_owned()));
            let name = short.unwrap_or(name);
            st.insert_subdoc_link(&name);
            st.record_command(format!("SubdocInclude (DocumentName: {})", quoted(&name)));
        }
        T::ExpandMaster => {
            let names = wp_core::generate::subdocument_paths(state.borrow().document())[0].clone();
            if names.is_empty() {
                dialogs::show_error_dialog("The document has no subdocuments to expand.");
                return false;
            }
            let Some(marked) = forms::expand_master(&names) else { return false };
            let chosen: Vec<String> = names.into_iter().zip(marked).filter(|m| m.1).map(|m| m.0).collect();
            let result = state.borrow_mut().master_edit(|doc, dir| {
                wp_core::generate::expand_subdocuments(doc, dir, Some(&chosen)).map_err(|e| e.to_string())
            });
            state.borrow_mut().record_command("MasterDocExpand ()".into());
            match result {
                Ok(report) if report.missing_paths.is_empty() => {}
                Ok(report) => dialogs::show_error_dialog(&format!("Not found:\n{}", report.missing_paths.join("\n"))),
                Err(e) => dialogs::show_error_dialog(&e),
            }
        }
        T::AddressBook => {
            let path = crate::address_forms::book_path(&state.borrow());
            let Some(entries) = crate::address_forms::address_book(path, "Insert") else { return false };
            let text: Vec<String> = entries.iter().map(|e| e.address()).collect();
            state.borrow_mut().insert_text(&text.join("\n\n"));
        }
        T::Grammatik => {
            crate::proof_forms::grammatik(state);
        }
        T::Proofread(level) => state.borrow_mut().set_proofread(level),
        T::TogglePrompt => {
            state.borrow_mut().change_proofing(|p| p.prompt_as_you_go = !p.prompt_as_you_go);
        }
        T::TakePrompt { of, start, end, text } => {
            let mut st = state.borrow_mut();
            // Typing may have gone on since the offer was made, or another document is in front.
            if of == (st.document().doc_id(), st.document().revision()) {
                st.replace_found(start, end, &text);
            }
        }
        T::Language => {
            let (now, mixed) = {
                let st = state.borrow();
                let (from, to) = st.selection_pair().map_or((st.document().cursor(), 0), |(a, b)| (a.min(b), a.max(b)));
                let mixed = (from..to).any(|i| matches!(st.document().tokens().get(i), Some(wp_core::Token::RawVariable(rv)) if rv.language().is_some()));
                (st.document().writing_at(from), mixed)
            };
            let Some(new) = crate::proof_forms::language(now).filter(|n| mixed || *n != now) else { return false };
            state.borrow_mut().set_language(new);
        }
        T::CharacterMap => {
            let (now, bytes) = {
                let st = state.borrow();
                (st.document().character_map(), st.document().to_wpd_bytes().len())
            };
            let Some(map) = crate::proof_forms::character_map(&now, bytes) else { return false };
            state.borrow_mut().apply_m1_edit("Character Mapping", |doc, _| doc.set_character_map(map));
        }
        T::Merge(action) => return crate::merge_actions::run(action, state),
        T::CondenseMaster => return condense(state),
        T::DefineOutline => return define_outline(state),
        T::PlayWindow => {
            let source = state.borrow().document().plain_text();
            let res = state.borrow_mut().leave_macro_window(&source);
            let res = res.and_then(|()| crate::state::macro_play::play_with_dialogs(state, &source));
            let warning = state.borrow_mut().take_save_warning();
            for message in [warning, res.err()].into_iter().flatten() {
                dialogs::show_error_dialog(&message);
            }
        }
        T::InsertCommand => {
            let Some(text) = crate::macro_forms::command_inserter() else { return false };
            state.borrow_mut().insert_text(&text);
        }
        T::SaveMacro { new_name } => return save_macro(state, new_name),
        T::EditMacro => {
            let folder = state.borrow().macro_folder();
            let Some(path) = crate::macro_forms::choose_macro("Edit Macro", "Edit", &folder) else { return false };
            let read = state.borrow_mut().open_macro_window(&path);
            if let Err(e) = read {
                dialogs::show_error_dialog(&e);
            }
        }
    }
    true
}

/// Check the macro in the window and write it as a file WP can play. `false` if that was not done.
pub fn save_macro(state: &Rc<RefCell<AppState>>, new_name: bool) -> bool {
    let source = state.borrow().document().plain_text();
    if let Err(e) = wp_core::parse_macro(&source) {
        let text = format!("The macro has a mistake and was not saved:\n{e}");
        dialogs::show_error_dialog(&text);
        return false;
    }
    let known = state.borrow().macro_window_path().filter(|_| !new_name);
    let path = match known {
        Some(path) => path,
        None => {
            let folder = state.borrow().macro_folder();
            let Some(mut path) = crate::file_dialog::choose_target(Some(&folder.join("macro.wcm"))) else { return false };
            if path.extension().is_none() {
                path.set_extension("wcm");
            }
            path
        }
    };
    let saved = state.borrow_mut().save_macro_source(&path, &source);
    match saved {
        Ok(()) => state.borrow_mut().macro_window_saved(path),
        Err(e) => {
            dialogs::show_error_dialog(&e);
            return false;
        }
    }
    true
}

/// The counters a reference can name: those of the boxes and of the document.
pub fn choose_counter(state: &Rc<RefCell<AppState>>) -> Option<String> {
    let mut rows: Vec<(String, String)> = [("Equation Box", 5), ("Figure Box", 1), ("Table Box", 2), ("Text Box", 3), ("User Box", 4)]
        .map(|(name, n)| (name.to_string(), format!("System Counter {n}")))
        .to_vec();
    let own = state.borrow().document().counter_names();
    rows.extend(own.into_iter().filter(|n| !n.starts_with("System Counter")).map(|n| (n.clone(), n)));
    let shown: Vec<Vec<String>> = rows.iter().map(|r| vec![r.0.clone()]).collect();
    let at = forms::choose_row("Counter", &[("Counter to Reference", 300)], &shown)?;
    Some(rows.swap_remove(at).1)
}
