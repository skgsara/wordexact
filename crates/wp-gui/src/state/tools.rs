//! What the window keeps for the Tools menu: the bar that is shown, windows in which a style or
//! a macro is edited (docs/re/40-tools-menu.md).

use super::*;
use crate::tool_bar::{BarKind, BarNames};
use wp_core::refs::RefCode;
use wp_core::style_contents::EditedStyle;

/// A document and a count of commands, the bar, and the names it offers.
type KeptNames = ((u64, u64), BarKind, BarNames);

#[derive(Default)]
pub(super) struct ToolsState {
    /// The macro being recorded, if it is to be edited afterwards.
    edit_after: Option<PathBuf>,
    bar: Option<BarKind>,
    epoch: u64,
    names: Option<KeptNames>,
    merge: Option<crate::merge_forms::MergeSettings>,
    /// Documents whose merge bar was removed.
    no_merge_bar: Vec<u64>,
}

impl AppState {
    pub fn set_tool_bar(&mut self, kind: Option<BarKind>) {
        self.tools.bar = kind;
    }

    pub(crate) fn chosen_bar(&self) -> Option<&BarKind> {
        self.tools.bar.as_ref()
    }

    /// A command may have brought new names.
    pub(crate) fn next_bar_epoch(&mut self) {
        self.tools.epoch += 1;
    }

    pub(crate) fn bar_epoch(&self) -> u64 {
        self.tools.epoch
    }

    pub(crate) fn bar_names(&self) -> Option<&KeptNames> {
        self.tools.names.as_ref()
    }

    pub(crate) fn keep_bar_names(&mut self, names: KeptNames) {
        self.tools.names = Some(names);
    }

    /// The bar that belongs to the window in front: that of a full form, a style or a macro.
    pub(crate) fn window_bar(&self) -> Option<BarKind> {
        let session = self.active();
        if session.macro_window.is_some() {
            return Some(BarKind::Macro);
        }
        let Some(part) = session.part.as_ref() else { return self.merge_bar() };
        let parent = self.sessions.iter().find(|s| s.document.doc_id() == part.parent)?;
        if let Some(style) = part.style {
            let doc = &parent.document;
            let name = doc.edited_style_name(style);
            let (about, own) = match style {
                EditedStyle::Style(pid) => {
                    let known = doc.styles().into_iter().find(|s| s.pid == pid);
                    let heading = name.strip_prefix("Heading ").is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5"));
                    (doc.style_description(pid), known.is_some_and(|s| s.system_id.is_none()) && !heading)
                }
                EditedStyle::Document => ("Document Initial Style".into(), false),
                _ => (String::new(), false),
            };
            return Some(BarKind::Style { name, about, own, document: style == EditedStyle::Document });
        }
        if matches!(parent.document.part_at(part.at, false), Some((wp_core::part_text::PartKind::Comment, _))) {
            return Some(BarKind::Comment);
        }
        let Some(Token::RawVariable(rv)) = parent.document.tokens().get(part.at).map(|t| t.clone()) else { return None };
        match parent.document.ref_code(&rv)? {
            RefCode::ToaFull { section, short_form, .. } => Some(BarKind::FullForm { short_form, section }),
            _ => None,
        }
    }

    /// From the window of a comment to that of the next one. `false` if there is none.
    pub(crate) fn step_comment(&mut self, back: bool) -> bool {
        let index = self.active_session;
        let Some((parent, at)) = self.part_parent_index(index).zip(self.sessions[index].part.as_ref().map(|p| p.at)) else { return false };
        let all = self.sessions[parent].document.comments();
        let next = if back { all.iter().rev().find(|c| c.0 < at) } else { all.iter().find(|c| c.0 > at) };
        let Some(next) = next.map(|c| c.0) else { return false };
        // The comment that closes goes into a packet of its own: its code stays where it is.
        self.close_document_at(index);
        self.open_part_view(next, false)
    }

    /// The initials or the name of the user, or the date or time, as WP writes them into a comment.
    pub(crate) fn stamp_comment(&mut self, stamp: crate::tool_bar::CommentStamp) -> Option<&'static str> {
        use crate::tool_bar::CommentStamp as S;
        let who = &self.preferences().environment;
        let text = match stamp {
            S::Initials if who.user_initials.is_empty() => return Some("No initials have been defined in Environment Preferences."),
            S::Initials => who.user_initials.clone(),
            S::Name if who.user_name.is_empty() => {
                std::env::var("USER").or_else(|_| std::env::var("USERNAME")).ok().filter(|n| !n.is_empty())?
            }
            S::Name => who.user_name.clone(),
            S::Date => DateTime::now().format(&wp_core::dates::date_format_from_text("[Month] [Day(#)], [Year(4#)]")),
            S::Time => DateTime::now().format(&wp_core::dates::date_format_from_text("[Hour(12)]:[Minute(0#)] [AM]")),
        };
        self.insert_text(&text);
        None
    }

    /// Select the tokens from `start` to `end` and bring them into view.
    pub(crate) fn select_found(&mut self, start: usize, end: usize) {
        let s = self.active_mut();
        s.selection_anchor = Some(start.max(s.document.min_cursor()));
        s.document.set_cursor(end);
        s.preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    /// Put `new` in the place of what the grammar checker found. What both have in common at the
    /// ends stays as it is, with its codes.
    pub(crate) fn replace_found(&mut self, start: usize, end: usize, new: &str) {
        let doc = self.document();
        let shown = |i: usize| doc.tokens().get(i).and_then(|t| t.to_plain_text());
        let (mut lo, mut hi, mut new) = (start, end, new);
        while let (Some(c), true) = (new.chars().next(), lo < hi) {
            match shown(lo) {
                Some(d) if d == c => new = &new[c.len_utf8()..],
                Some(_) => break,
                None => {}
            }
            lo += 1;
        }
        while let (Some(c), true) = (new.chars().next_back(), lo < hi) {
            match shown(hi - 1) {
                Some(d) if d == c => new = &new[..new.len() - c.len_utf8()],
                Some(_) => break,
                None => {}
            }
            hi -= 1;
        }
        let new = new.to_string();
        self.spell_replace_span(lo, hi, &new);
    }

    /// What the blue mark at the caret is about, while Grammar-As-You-Go is on.
    pub(crate) fn marked_grammar_at_caret(&self) -> Option<wp_core::grammar::GrammarIssue> {
        if self.proofread() < 2 {
            return None;
        }
        let doc = self.document();
        let at = doc.cursor();
        let around = wp_core::grammar::paragraphs_around(doc, at..at);
        let found = wp_core::grammar::check_grammar(doc, around, &wp_core::grammar::GrammarOptions::as_you_go());
        found.into_iter().find(|i| (i.start_tok..=i.end_tok).contains(&at))
    }

    /// Where hunspell lists for other languages than English are looked for: in `dictionaries`
    /// beside the preferences, then where Linux systems keep them.
    pub(crate) fn use_word_lists(&mut self, settings: Option<&Path>) {
        let own = settings.map(|d| d.join("dictionaries"));
        let system = ["/usr/share/hunspell", "/usr/share/myspell/dicts", "/usr/share/myspell"].map(PathBuf::from);
        self.renderer.spell_dictionary_mut().list_folders = own.into_iter().chain(system).collect();
    }

    /// Change what the writing tools do, and remember it for the next session.
    pub(crate) fn change_proofing(&mut self, change: impl FnOnce(&mut wp_core::ProofingPrefs)) {
        change(&mut self.preferences.proofing);
        self.save_proofing();
        self.note_activity();
    }

    fn save_proofing(&mut self) {
        // Captures and tests have no place for preferences.
        if let Some(path) = self.prefs_path.clone() {
            let said = self.status_message.clone();
            if let Err(e) = self.save_preferences_file(&path) {
                self.set_status_message(format!("The settings apply only to this session: {e}"));
                return;
            }
            self.status_message = said;
        }
    }

    /// What Prompt-As-You-Go offers for the word at the caret.
    pub(crate) fn prompt_as_you_go(&self) -> Option<crate::proof_forms::Prompt> {
        use crate::proof_forms::{Prompt, PromptKind};
        let doc = self.document();
        let at = doc.cursor();
        let around = wp_core::grammar::paragraphs_around(doc, at..at);
        let found = wp_core::grammar::check_grammar(doc, around, &wp_core::grammar::GrammarOptions::as_you_go());
        if let Some(i) = found.into_iter().find(|i| (i.start_tok..=i.end_tok).contains(&at) && !i.suggestions.is_empty()) {
            return Some(Prompt { word: i.text, span: (i.start_tok, i.end_tok), offers: i.suggestions, kind: PromptKind::Grammar });
        }
        let (start, end, word) = self.current_word_span()?;
        if word.chars().count() > 40 || !word.chars().any(char::is_alphabetic) {
            return None;
        }
        let wrong = self.spell_issue_at_token(start).filter(|i| !i.word.is_empty());
        if let Some(issue) = wrong {
            let offers: Vec<String> = issue.suggestions.into_iter().filter(|s| !s.is_empty()).take(12).collect();
            return Some(Prompt { word, span: (issue.start_tok, issue.end_tok), offers, kind: PromptKind::Spelling });
        }
        let mut offers = Vec::new();
        for synonym in self.thesaurus().lookup(&word).into_iter().flat_map(|e| e.synonyms) {
            if !offers.contains(&synonym) && offers.len() < 15 {
                offers.push(synonym);
            }
        }
        Some(Prompt { word, span: (start, end), offers, kind: PromptKind::Synonyms })
    }

    /// Tools > Proofread: 0 off, 1 spelling, 2 spelling and grammar.
    pub(crate) fn proofread(&self) -> u8 {
        let c = self.config();
        if c.show_grammar_as_you_go { 2 } else { u8::from(c.show_spell_as_you_go) }
    }

    pub(crate) fn set_proofread(&mut self, level: u8) {
        if self.show_spell_as_you_go() != (level > 0) {
            self.toggle_spell_as_you_go();
        }
        self.preferences.proofing.grammar_as_you_go = level > 1;
        self.config.show_grammar_as_you_go = level > 1;
        self.set_status_message(["Proofread: Off", "Spell-As-You-Go: On", "Grammar-As-You-Go: On"][usize::from(level.min(2))]);
        self.save_proofing();
        self.re_render();
    }

    pub(crate) fn set_language(&mut self, new: wp_core::language::Writing) {
        let selected = self.selection_pair().map(|(a, b)| (a.min(b), a.max(b)));
        self.apply_m1_edit("Language", |doc, sel| {
            *sel = None;
            doc.set_writing(new, selected);
        });
        self.record_command(format!("Language (Language: \"{}\")", String::from_utf8_lossy(&new.language)));
    }

    /// The bar of a form or data file, unless a tool's bar was asked for or this one was removed.
    fn merge_bar(&self) -> Option<BarKind> {
        use wp_core::merge_codes::MergeFileKind as Kind;
        if self.tools.bar.is_some() || self.tools.no_merge_bar.contains(&self.document().doc_id()) {
            return None;
        }
        Some(match self.document().merge_file_kind()? {
            Kind::Form => BarKind::Form,
            Kind::TextData => BarKind::Data { table: false },
            Kind::TableData => BarKind::Data { table: true },
        })
    }

    pub fn remove_merge_bar(&mut self) {
        let id = self.document().doc_id();
        self.tools.no_merge_bar.push(id);
    }

    pub(crate) fn merge_settings(&self) -> crate::merge_forms::MergeSettings {
        self.tools.merge.clone().unwrap_or_default()
    }

    pub(crate) fn keep_merge_settings(&mut self, now: crate::merge_forms::MergeSettings) {
        self.tools.merge = Some(now);
    }

    pub(crate) fn folder_of_document(&self) -> Option<PathBuf> {
        self.file_path().and_then(Path::parent).map(Path::to_path_buf)
    }

    /// Show the window of `path`, or open it in one.
    pub(crate) fn show_file(&mut self, path: &Path) -> Result<(), String> {
        let open = self.sessions.iter().position(|s| s.file_path.as_deref() == Some(path));
        match open {
            Some(i) => drop(self.switch_document(i)),
            None => match self.open_document_file(path, true, None) {
                Ok(_) => {}
                Err(OpenDocError::Message(m) | OpenDocError::NeedPassword(m)) => return Err(m),
            },
        }
        Ok(())
    }

    /// Where the code of the part edited in window `index` stands in its document.
    pub(crate) fn part_place(&self, index: usize) -> Option<usize> {
        let part = self.sessions.get(index)?.part.as_ref()?;
        let parent = self.sessions.iter().find(|s| s.document.doc_id() == part.parent)?;
        parent.document.part_code_of(part.pid, part.at)
    }

    /// Open the contents of a style in a window of its own, with Reveal Codes.
    pub fn open_style_view(&mut self, style: EditedStyle) -> bool {
        let parent = self.document().doc_id();
        let open = self.sessions.iter().position(|s| s.part.as_ref().is_some_and(|p| p.parent == parent && p.style == Some(style)));
        if let Some(open) = open {
            return self.switch_document(open) || open == self.active_session;
        }
        let Some(doc) = self.document().style_document(style) else { return false };
        let title = format!("{} - Styles Editor", self.active().display_name());
        let mut base_cfg = self.config;
        base_cfg.scroll_x_px = 0;
        base_cfg.scroll_y_px = 0;
        base_cfg.page_index = None;
        let mut session = DocumentSession::new(1, doc, &base_cfg);
        // Nearly everything in a style is a code.
        session.show_reveal_codes = true;
        let stored_rev = session.document.revision();
        session.part = Some(PartLink { parent, pid: 0, at: 0, caption: false, style: Some(style), title, stored_rev, live: None });
        self.show_new_session(session);
        true
    }

    /// The place of the document a style belongs to, and the style, if the editor of one is in front.
    pub fn style_in_front(&self) -> Option<(usize, EditedStyle)> {
        let part = self.active().part.as_ref()?;
        let index = self.sessions.iter().position(|s| s.document.doc_id() == part.parent)?;
        Some((index, part.style?))
    }

    pub fn document_at(&self, index: usize) -> Option<&Document> {
        self.sessions.get(index).map(|s| &s.document)
    }

    /// Change name, type and the like of a style of the document at `index`.
    pub fn set_style_properties_of(&mut self, index: usize, pid: u16, new: &wp_core::StyleProperties) -> bool {
        let back = std::mem::replace(&mut self.active_session, index);
        let mut done = false;
        self.apply_m1_edit("Style", |doc, _| done = doc.set_style_properties(pid, new));
        self.active_session = back;
        self.re_render();
        done
    }

    /// Where the style of new documents is kept, beside the preferences.
    fn initial_style_path(&self) -> PathBuf {
        let prefs = self.prefs_path.clone().unwrap_or_else(Self::default_prefs_path);
        prefs.with_file_name("initialstyle.wpd")
    }

    /// Use as Default: the codes in the editor are those of every new document from now on.
    pub fn use_style_as_default(&mut self) -> Result<(), String> {
        let codes: Vec<wp_core::Token> = {
            let doc = self.document();
            doc.tokens().iter_range(doc.min_cursor()..doc.tokens().len()).cloned().collect()
        };
        let path = self.initial_style_path();
        if codes.is_empty() {
            return match fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
                _ => Ok(()),
            };
        }
        let mut new = Document::new();
        new.set_style_document(EditedStyle::Document, self.document());
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        wp_core::atomic_write(&path, &new.to_wpd_bytes()).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// A new document, with the style that was made the default.
    pub fn new_document_with_default_style(&self) -> Document {
        // Without preferences, as in captures, nothing depends on who runs the program.
        let read = self.prefs_path.as_ref().and_then(|_| fs::read(self.initial_style_path()).ok()).and_then(|b| Document::from_wpd_bytes(&b).ok());
        let mut doc = Document::new();
        if let Some(style) = read.and_then(|d| d.style_document(EditedStyle::Document)) {
            doc.set_style_document(EditedStyle::Document, &style);
            doc.move_cursor_doc_start();
        }
        doc
    }

    fn show_new_session(&mut self, session: DocumentSession) {
        self.sessions.push(session);
        self.active_session = self.sessions.len() - 1;
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.note_activity();
        self.re_render();
    }

    /// Close the window of a style with what its bar says: another name and description, or `default`, which
    /// makes the initial style that of new documents.
    pub fn close_style_view_as(&mut self, keep: bool, names: Option<(String, String)>, default: bool) -> Option<String> {
        let part = self.active().part.as_ref()?;
        let (style, parent) = (part.style?, part.parent);
        if keep && default {
            if let Err(e) = self.use_style_as_default() {
                return Some(e);
            }
        }
        let problem = self.close_style_view(keep);
        if problem.is_some() || !keep {
            return problem;
        }
        let at = self.sessions.iter().position(|s| s.document.doc_id() == parent)?;
        self.switch_document(at);
        match style {
            EditedStyle::Style(pid) => self.name_style(at, pid, names),
            _ => None,
        }
    }

    /// Give style `pid` of the document at `index` the name and description of its bar. Returns what went wrong.
    pub fn name_style(&mut self, index: usize, pid: u16, names: Option<(String, String)>) -> Option<String> {
        let (name, description) = names?;
        let now = self.document_at(index)?.style_properties(pid)?;
        let new = wp_core::StyleProperties { name: name.trim().into(), description, ..now.clone() };
        if new == now || self.set_style_properties_of(index, pid, &new) {
            return None;
        }
        Some("The style keeps its name: another style has the new one, or it is empty.".into())
    }

    /// At the start of the program: the empty document that is open gets that style too.
    pub fn use_default_style(&mut self) {
        let s = &self.sessions[0];
        if s.file_path.is_none() && s.document.tokens().len() <= s.document.min_cursor() && self.prefs_path.is_some() && self.initial_style_path().exists() {
            self.sessions[0].document = self.new_document_with_default_style();
            self.re_render();
        }
    }

    /// Close the window of a style; `keep` puts its codes into the style first. Returns what went wrong.
    pub fn close_style_view(&mut self, keep: bool) -> Option<String> {
        let index = self.active_session;
        self.sessions[index].part.as_ref()?.style?;
        if !keep {
            let now = self.sessions[index].document.revision();
            if let Some(part) = self.sessions[index].part.as_mut() {
                part.stored_rev = now;
            }
        }
        let problem = self.store_part_views();
        if problem.is_none() {
            self.close_document_at(index);
        }
        problem
    }

    // ---- Macros edited as text ----

    /// The folder macros are looked for in: that of the preferences, or that of the document.
    pub fn macro_folder(&self) -> PathBuf {
        let set = self.preferences.files.macros_dir.trim();
        if !set.is_empty() {
            return PathBuf::from(set);
        }
        self.file_path().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
    }

    /// Open a macro as text in a window of its own, under WP's macro bar.
    pub fn open_macro_window(&mut self, path: &Path) -> Result<(), String> {
        let open = self.sessions.iter().position(|s| s.macro_window.as_ref().is_some_and(|m| m.as_deref() == Some(path)));
        if let Some(open) = open {
            self.switch_document(open);
            return Ok(());
        }
        let source = match fs::read(path) {
            Ok(bytes) => decode_wcm_source(&bytes).map_err(|e| format!("{}: {e}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => "Application (A1; \"WordPerfect\"; Default; \"US\")\n".to_string(),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let mut doc = Document::new();
        doc.insert_str(source.trim_end_matches('\n'));
        doc.move_cursor_doc_start();
        let mut base_cfg = self.config;
        base_cfg.scroll_x_px = 0;
        base_cfg.scroll_y_px = 0;
        base_cfg.page_index = None;
        base_cfg.show_reveal_codes = false;
        let mut session = DocumentSession::new(self.next_untitled_num, doc, &base_cfg);
        session.macro_window = Some(Some(path.to_path_buf()));
        session.show_reveal_codes = false;
        session.dirty = false;
        self.show_new_session(session);
        self.last_macro_path = Some(path.to_path_buf());
        Ok(())
    }

    /// Whether the text of window `index` is the source of a macro.
    pub fn is_macro_window(&self, index: usize) -> bool {
        self.sessions.get(index).is_some_and(|s| s.macro_window.is_some())
    }

    pub fn macro_window_path(&self) -> Option<PathBuf> {
        self.active().macro_window.clone().flatten()
    }

    pub fn macro_window_saved(&mut self, path: PathBuf) {
        let s = self.active_mut();
        s.macro_window = Some(Some(path));
        s.dirty = false;
    }

    pub fn edit_after_recording(&mut self, path: Option<PathBuf>) {
        self.tools.edit_after = path;
    }

    pub fn take_macro_to_edit(&mut self) -> Option<PathBuf> {
        self.tools.edit_after.take().filter(|p| p.is_file())
    }

    /// Go from the window of the macro `source` to the document used before it, or to a new one, to play it there.
    pub fn leave_macro_window(&mut self, source: &str) -> Result<(), String> {
        wp_core::parse_macro(source).map_err(|e| e.to_string())?;
        let target = (0..self.sessions.len()).rev().find(|&i| self.sessions[i].macro_window.is_none() && self.sessions[i].part.is_none());
        match target {
            Some(i) => drop(self.switch_document(i)),
            None => drop(self.new_document_tab()),
        }
        Ok(())
    }

    /// Run `make` on the document as Tools > Generate does: one step for Undo, all pages laid out again.
    pub(crate) fn generate_with<T>(&mut self, make: impl FnOnce(&mut Document, &wp_render::FontCatalog, &LayoutOptions) -> (GenerateReport, T)) -> (GenerateReport, T) {
        let layout_opts = LayoutOptions {
            enable_kerning: self.config.enable_kerning,
            size_ratios: self.config.size_ratios,
            ..LayoutOptions::default()
        };
        let idx = self.active_session;
        let (report, rest) = {
            let s = &mut self.sessions[idx];
            let catalog = self.renderer.catalog();
            let sel_before = s.selection_anchor;
            s.document.begin_undo_capture();
            s.selection_anchor = None;
            let done = make(&mut s.document, catalog, &layout_opts);
            if let Some(entry) = s.document.finish_undo_capture(sel_before, None) {
                s.undo_log.push(entry);
            }
            done
        };
        let s = self.active_mut();
        s.dirty = true;
        s.preferred_x_wpu = None;
        s.layout_cache.invalidate();
        self.note_activity();
        self.set_status_message(format!(
            "Generated ({} pass): TOC={} List={} Idx={} TOA={} XRef={}/{}",
            report.passes,
            report.toc_entries,
            report.list_entries,
            report.index_entries,
            report.toa_entries,
            report.xrefs_resolved,
            report.xrefs_resolved + report.xrefs_unresolved
        ));
        self.re_render_at_caret();
        (report, rest)
    }
}
