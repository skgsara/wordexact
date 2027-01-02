//! Playing macros on the documents of the window. What the macro works on leaves the state while it runs and
//! goes back when it ends, and also while a dialog of the program is open in the middle of it: then the window
//! shows the document as the macro has made it so far, and the dialog works on it.

use super::*;
use wp_core::layout::OutputDevice;
use std::cell::{RefCell, RefMut};
use std::rc::Rc;

type Dispatch = Rc<dyn Fn(crate::canvas::UiAction)>;

thread_local! {
    /// Carries out an action of the window; set when the window is made.
    static DISPATCH: RefCell<Option<Dispatch>> = const { RefCell::new(None) };
}

pub fn set_dispatch(dispatch: Dispatch) {
    DISPATCH.set(Some(dispatch));
}

/// Play `source` as [`AppState::play_macro_source`] does. Commands such as `FontDlg` open their dialog, and the
/// macro goes on when it is closed.
pub fn play_with_dialogs(state: &Rc<RefCell<AppState>>, source: &str) -> Result<MacroRunResult, String> {
    play(Hold { shared: Some(state), guard: Some(Guard::Shared(state.borrow_mut())) }, source)
}

pub fn play_file_with_dialogs(state: &Rc<RefCell<AppState>>, path: &Path) -> Result<MacroRunResult, String> {
    let source = state.borrow_mut().macro_of_file(path)?;
    play_with_dialogs(state, &source)
}

enum Guard<'a> {
    Own(&'a mut AppState),
    Shared(RefMut<'a, AppState>),
}

/// The state, which is given free while a dialog is open.
struct Hold<'a> {
    shared: Option<&'a Rc<RefCell<AppState>>>,
    guard: Option<Guard<'a>>,
}

impl Hold<'_> {
    fn state(&mut self) -> &mut AppState {
        match self.guard.as_mut() {
            Some(Guard::Own(s)) => s,
            Some(Guard::Shared(s)) => s,
            None => unreachable!("the state is free only while a dialog is open"),
        }
    }

    fn look(&self) -> &AppState {
        match self.guard.as_ref() {
            Some(Guard::Own(s)) => s,
            Some(Guard::Shared(s)) => s,
            None => unreachable!("the state is free only while a dialog is open"),
        }
    }
}

/// What a macro works on.
struct Pieces {
    doc: Document,
    selection_anchor: Option<usize>,
    sel_before: Option<usize>,
    show_reveal_codes: bool,
    spell_dict: wp_core::SpellDictionary,
    quick_correct: wp_core::QuickCorrectEngine,
    thesaurus: std::cell::LazyCell<wp_core::Thesaurus>,
    prefs: Preferences,
    file: MacroFileState,
    /// Documents the macro left for another one (`FileNew`, `FileOpen`, ...).
    displaced: Vec<(Document, MacroFileState)>,
    clipboard: String,
    save_warning: Option<String>,
}

impl AppState {
    pub fn play_macro_source(&mut self, source: &str) -> Result<MacroRunResult, String> {
        play(Hold { shared: None, guard: Some(Guard::Own(self)) }, source)
    }

    fn lend_to_macro(&mut self) -> Pieces {
        let clipboard = self.internal_clipboard.as_ref().map(|(t, ..)| t.clone()).unwrap_or_default();
        let s = &mut self.sessions[self.active_session];
        let clean_rev = (!s.dirty).then(|| (s.document.doc_id(), s.document.revision()));
        let file = MacroFileState {
            path: s.file_path.as_deref().map(|p| p.to_string_lossy().into_owned()),
            password: s.password.clone(),
            format: s.disk_format,
            lock: std::mem::take(&mut s.file_lock),
            clean_rev,
            file_changed: false,
        };
        s.document.begin_undo_capture();
        Pieces {
            selection_anchor: s.selection_anchor,
            sel_before: s.selection_anchor,
            show_reveal_codes: s.show_reveal_codes,
            doc: std::mem::take(&mut s.document),
            spell_dict: std::mem::take(self.renderer.spell_dictionary_mut()),
            quick_correct: std::mem::take(&mut self.quick_correct),
            thesaurus: std::mem::replace(&mut self.thesaurus, std::cell::LazyCell::new(wp_core::Thesaurus::new)),
            prefs: self.preferences.clone(),
            file,
            displaced: Vec::new(),
            clipboard,
            save_warning: None,
        }
    }

    fn take_back(&mut self, p: Pieces) {
        *self.renderer.spell_dictionary_mut() = p.spell_dict;
        (self.quick_correct, self.thesaurus) = (p.quick_correct, p.thesaurus);
        let s = &mut self.sessions[self.active_session];
        (s.document, s.selection_anchor) = (p.doc, p.selection_anchor);
        s.show_reveal_codes = p.show_reveal_codes;
        if p.save_warning.is_some() {
            self.save_warning = p.save_warning;
        }
        self.adopt_macro_documents(p.sel_before, p.file, p.displaced);
        let known = self.internal_clipboard.as_ref().map(|(t, ..)| t.as_str()).unwrap_or_default();
        if p.clipboard != known {
            let toks: CopiedText = p.clipboard.chars().map(Token::Char).collect();
            self.internal_clipboard = Some((p.clipboard, toks, None));
            self.clip_shape = None;
        }
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }
}

fn play(mut hold: Hold, source: &str) -> Result<MacroRunResult, String> {
    let state = hold.state();
    let paused = state.macro_recorder.is_recording() && !state.macro_recorder.is_paused();
    if paused {
        state.macro_recorder.pause();
    }
    state.save_warning = None;
    let pieces = state.lend_to_macro();
    let interactive = state.interactive;
    let mut host = GuiMacroHost { hold, pieces: Some(pieces), layouts: wp_core::LayoutMemory::default(), interactive };
    let res = execute_macro(source, &mut host, DEFAULT_MAX_MACRO_STEPS);
    let GuiMacroHost { mut hold, pieces, .. } = host;
    let state = hold.state();
    if let Some(pieces) = pieces {
        state.take_back(pieces);
    }
    if paused {
        state.macro_recorder.resume();
    }
    let run = res.map_err(|e| format!("Macro error: {e}"))?;
    state.set_status_message(match run.unknown_commands.len() {
        0 => format!("Macro ran ({} commands)", run.commands_executed),
        n => format!("Macro ran ({} commands); {n} unknown skipped: {}", run.commands_executed, run.unknown_commands.join(", ")),
    });
    Ok(run)
}

struct GuiMacroHost<'a> {
    hold: Hold<'a>,
    /// `None` only while a dialog is open.
    pieces: Option<Pieces>,
    layouts: wp_core::LayoutMemory,
    interactive: bool,
}

impl GuiMacroHost<'_> {
    fn p(&self) -> &Pieces {
        self.pieces.as_ref().expect("the macro has its document")
    }

    fn m(&mut self) -> &mut Pieces {
        self.pieces.as_mut().expect("the macro has its document")
    }

    /// Give the documents back to the window, let `run` work on them, and go on with the one that is in front.
    fn between(&mut self, run: impl FnOnce(&mut Self)) {
        if let Some(pieces) = self.pieces.take() {
            self.hold.state().take_back(pieces);
        }
        run(self);
        self.pieces = Some(self.hold.state().lend_to_macro());
    }

    /// Let the window carry out `action` on the document as the macro has made it so far.
    fn carry_out(&mut self, action: crate::canvas::UiAction) {
        let dispatch = DISPATCH.with_borrow(Clone::clone);
        let (Some(shared), Some(dispatch), true) = (self.hold.shared, dispatch, self.interactive) else { return };
        self.between(|host| {
            host.hold.guard = None;
            dispatch(action);
            host.hold.guard = Some(Guard::Shared(shared.borrow_mut()));
        });
    }

    fn lay_out(&self, doc: &Document, device: OutputDevice) -> wp_core::DocumentLayout {
        let state = self.hold.look();
        let options = LayoutOptions { enable_kerning: state.config.enable_kerning, device, ..LayoutOptions::default() };
        state.renderer.layout_document_with_options(doc, &options)
    }
}

impl MacroHost for GuiMacroHost<'_> {
    fn show_dialog(&mut self, dialog: &mut wp_core::macro_dialogs::MacroDialog) -> Option<String> {
        // Tests and captures have no window to show it in.
        if !self.interactive {
            return None;
        }
        crate::macro_forms::show_dialog(dialog)
    }
    fn get_string(&mut self, prompt: &str, title: &str) -> Option<String> {
        if !self.interactive {
            return None;
        }
        crate::reference_forms::ask_name(if title.is_empty() { "Macro" } else { title }, prompt, "")
    }
    fn open_dialog(&mut self, name: &str) -> bool {
        let Some(action) = crate::tools_actions::dialog_for_command(name) else { return false };
        self.carry_out(action);
        true
    }
    fn show_view(&mut self, view: wp_core::macro_engine::MacroView) {
        use crate::canvas::UiAction as A;
        use wp_core::macro_engine::MacroView as V;
        self.carry_out(match view {
            V::Draft => A::SetDraftView,
            V::Page => A::SetPageDirectView,
            V::WholePage => A::SetFitPageView,
            V::Percent(n) => A::SetZoomPercent(n),
        });
    }
    fn print(&mut self, other: Option<&Document>, options: &wp_core::PrintJobOptions) -> Result<bool, String> {
        if !self.interactive {
            return Ok(false);
        }
        let doc = other.unwrap_or(self.document());
        let title = self.p().file.path.as_deref().and_then(|p| Path::new(p).file_name()).map_or("Macro".into(), |n| n.to_string_lossy().into_owned());
        let mut job = crate::file_actions::print_options(title, doc.duplex());
        (job.copies, job.printer_name) = (options.copies, options.printer_name.clone());
        job.export_options.page_subset = options.export_options.page_subset.clone();
        self.hold.look().print_document(doc, &job).map(|_| true)
    }
    fn document_number(&self) -> i64 {
        self.hold.look().active_session as i64 + 1 + self.p().displaced.len() as i64
    }
    fn document_changed(&self) -> bool {
        !self.p().file.is_clean(&self.p().doc)
    }
    fn switch_document(&mut self, number: i64) -> Option<bool> {
        let mut found = false;
        self.between(|host| {
            let state = host.hold.state();
            let index = usize::try_from(number - 1).ok().filter(|i| state.sessions.get(*i).is_some_and(|s| s.part.is_none()));
            found = index.is_some();
            if let Some(i) = index {
                state.switch_document(i);
            }
        });
        Some(found)
    }
    fn laid_out(&self) -> Option<std::sync::Arc<wp_core::DocumentLayout>> {
        Some(self.layouts.of(&self.p().doc, &|doc, device| self.lay_out(doc, device)))
    }
    fn laid_out_for_print(&self) -> Option<wp_core::DocumentLayout> {
        Some(self.lay_out(&self.p().doc, OutputDevice::PostScriptPrinter))
    }
    fn document(&self) -> &Document {
        &self.p().doc
    }
    fn document_mut(&mut self) -> &mut Document {
        &mut self.m().doc
    }
    fn selection_anchor(&self) -> Option<usize> {
        self.p().selection_anchor
    }
    fn set_selection_anchor(&mut self, anchor: Option<usize>) {
        self.m().selection_anchor = anchor;
    }
    fn show_reveal_codes(&self) -> bool {
        self.p().show_reveal_codes
    }
    fn set_show_reveal_codes(&mut self, show: bool) {
        self.m().show_reveal_codes = show;
    }
    fn preferences(&self) -> &Preferences {
        &self.p().prefs
    }
    fn doc_path(&self) -> Option<&str> {
        self.p().file.path.as_deref()
    }
    fn set_doc_path(&mut self, path: Option<String>) {
        let file = path.as_deref().map(Path::new).filter(|p| p.is_file());
        let p = self.m();
        p.file.format = file
            .and_then(|p| Some(wp_core::detect_format(&fs::read(p).ok()?, Some(p))))
            .unwrap_or(wp_core::DocumentFormat::Wpd68);
        // What the document had of a file is given back first: it can be the same one.
        p.file.lock = FileLock::None;
        p.file.lock = file.map_or(FileLock::None, FileLock::take);
        p.file.path = path;
        p.file.file_changed = true;
        p.file.clean_rev = Some((p.doc.doc_id(), p.doc.revision()));
    }
    fn set_doc_password(&mut self, password: Option<String>) {
        self.m().file.password = password;
    }
    fn doc_password(&self) -> Option<&str> {
        self.p().file.password.as_deref()
    }
    fn file_in_use(&self, path: &str) -> bool {
        let file = &self.p().file;
        file.lock.refuses(file.path.as_deref().map(Path::new), Path::new(path))
    }
    fn write_document(&mut self, path: &str, bytes: &[u8]) -> std::io::Result<()> {
        let file = &mut self.m().file;
        file.lock = FileLock::None;
        wp_core::atomic_write(path, bytes).inspect_err(|_| {
            file.lock = file.path.as_deref().map_or(FileLock::None, |p| FileLock::take(Path::new(p)));
        })
    }
    fn on_save_warning(&mut self, msg: &str) {
        self.m().save_warning = Some(msg.to_string());
    }
    fn set_document(&mut self, doc: Document) {
        let p = self.m();
        let old = std::mem::replace(&mut p.doc, doc);
        let untitled = MacroFileState {
            path: None,
            password: None,
            format: wp_core::DocumentFormat::Wpd68,
            lock: FileLock::None,
            clean_rev: None,
            file_changed: true,
        };
        let old_file = std::mem::replace(&mut p.file, untitled);
        p.displaced.push((old, old_file));
        p.selection_anchor = None;
    }
    fn clipboard_get(&self) -> String {
        self.p().clipboard.clone()
    }
    fn clipboard_set(&mut self, text: &str) {
        self.m().clipboard = text.to_string();
    }
    fn spell_dictionary_mut(&mut self) -> Option<&mut wp_core::SpellDictionary> {
        Some(&mut self.m().spell_dict)
    }
    fn quick_correct_mut(&mut self) -> Option<&mut wp_core::QuickCorrectEngine> {
        Some(&mut self.m().quick_correct)
    }
    fn thesaurus(&self) -> Option<&wp_core::Thesaurus> {
        Some(&self.p().thesaurus)
    }
    fn show_spell_as_you_go(&self) -> bool {
        self.hold.look().config.show_spell_as_you_go
    }
    fn set_spell_as_you_go(&mut self, on: bool) {
        self.hold.state().config.show_spell_as_you_go = on;
    }
}
