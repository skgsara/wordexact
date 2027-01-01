//! Tools > Spell Check and Tools > Thesaurus, laid out like captures of live WP 8.1 (docs/re/42-menu-gate.md).
//! The word lists are ours or the user's.

use crate::format_forms::{whole, Form};
use crate::proof_forms::{extent_range, Extent};
use crate::state::AppState;
use fltk::app;
use fltk::button::Button;
use fltk::enums::{Align, CallbackTrigger, Event, FrameType, Key, Shortcut};
use fltk::frame::Frame;
use fltk::input::Input;
use fltk::menu::{MenuBar, MenuFlag};
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use wp_core::{SpellIssue, SpellIssueKind};

type State = Rc<RefCell<AppState>>;
const PX: i32 = 12;

fn push(x: i32, y: i32, w: i32, text: &str) -> Button {
    crate::reference_forms::push(x, y, w, text)
}

fn note(x: i32, y: i32, w: i32, text: &str) -> Frame {
    let mut f = Frame::new(x, y, w, 20, None).with_label(text);
    f.set_label_size(PX);
    f.set_align(Align::Left | Align::Inside | Align::Clip);
    f
}

fn bar(w: i32) -> MenuBar {
    let mut m = MenuBar::new(0, 0, w, 24, None);
    m.set_frame(FrameType::UpBox);
    m.set_text_size(PX);
    m
}

/// WP's Edit menu of its writing tools, for the field `field`.
fn edit_menu(menu: &mut MenuBar, field: &Input) {
    let mut add = |path: &str, flags: MenuFlag, run: fn(&mut Input)| {
        let mut field = field.clone();
        menu.add(path, Shortcut::None, flags, move |_| run(&mut field));
    };
    add("&Edit/&Undo", MenuFlag::MenuDivider, |f| _ = f.undo());
    add("&Edit/Cu&t", MenuFlag::Normal, |f| _ = f.cut());
    add("&Edit/&Copy", MenuFlag::Normal, |f| _ = f.copy());
    add("&Edit/&Paste", MenuFlag::MenuDivider, |f| app::paste_text(f));
    add("&Edit/Select &All", MenuFlag::Normal, |f| {
        let _ = f.take_focus();
        let _ = f.set_position(0);
        let _ = f.set_mark(f.value().len() as i32);
    });
}

/// A run of the speller through a part of the document.
struct Run {
    at: usize,
    /// Tokens behind the end of the part; the text in front of them changes.
    behind_end: usize,
    issue: Option<SpellIssue>,
}

impl Run {
    fn new(state: &State, extent: Extent) -> Self {
        let st = state.borrow();
        let len = st.document().tokens().len();
        let range = extent_range(&st, extent);
        Run { at: range.start, behind_end: len - range.end.min(len), issue: None }
    }

    fn next(&mut self, state: &State) {
        self.issue = {
            let st = state.borrow();
            let end = st.document().tokens().len().saturating_sub(self.behind_end);
            st.renderer().spell_dictionary().check_document_from(st.document(), self.at).filter(|i| i.start_tok < end)
        };
        if let Some(i) = &self.issue {
            state.borrow_mut().select_found(i.start_tok, i.end_tok);
        }
    }
}

/// Tools > Spell Check (496 x 292). `true` if the document was changed.
pub fn spell_check(state: &State) -> bool {
    let selected = state.borrow().selection_pair().is_some();
    let run = Rc::new(RefCell::new(Run::new(state, if selected { Extent::Selected } else { Extent::Document })));
    run.borrow_mut().next(state);
    let changed = Rc::new(Cell::new(false));

    let mut win = Window::default().with_size(470, 306).with_label("Spell Checker");
    win.make_modal(true);
    let mut menu = bar(470);
    let mut kind = note(8, 30, 84, "Not found:");
    kind.set_align(Align::Right | Align::Inside);
    let word = note(96, 30, 270, "");
    let mut with = Input::new(96, 54, 270, 22, "Replace With:");
    with.set_text_size(PX);
    with.set_label_size(PX);
    let mut title = note(8, 80, 84, "Suggestions:");
    title.set_align(Align::Right | Align::Inside);
    let mut list = crate::reference_forms::rows(96, 82, 270, 166, &[], 0);
    let buttons: Vec<Button> = [(54, "Replace"), (82, "Skip Once"), (108, "Skip Always"), (134, "Add"), (160, "Suggest"), (188, "Close")]
        .into_iter()
        .map(|(y, t)| push(374, y, 88, t))
        .collect();
    let mut to = fltk::menu::Choice::new(96, 256, 270, 22, "Add To:");
    to.set_text_size(PX);
    to.set_label_size(PX);
    to.add_choice("User Word List");
    to.add_choice("Document Words (this session)");
    to.set_value(0);
    let state_line = note(96, 282, 360, "");
    win.end();

    let show: Rc<dyn Fn()> = {
        let (run, buttons) = (run.clone(), buttons.clone());
        let cells = RefCell::new((kind, word, with.clone(), list.clone(), state_line));
        Rc::new(move || {
            let run = run.borrow();
            let (kind, word, with, list, state_line) = &mut *cells.borrow_mut();
            list.clear();
            let found = run.issue.is_some();
            if let Some(i) = &run.issue {
                kind.set_label(match i.kind {
                    SpellIssueKind::Misspelled => "Not found:",
                    SpellIssueKind::DuplicateWord => "Duplicate:",
                    SpellIssueKind::IrregularCase => "Capitals:",
                });
                word.set_label(&i.word.replace('@', "@@"));
                with.set_value(i.suggestions.first().map_or(i.word.as_str(), |s| s));
                i.suggestions.iter().for_each(|s| list.add(s));
                if !i.suggestions.is_empty() {
                    list.select(1);
                }
                state_line.set_label("");
            } else {
                kind.set_label("Not found:");
                word.set_label("");
                with.set_value("");
                state_line.set_label("The spell check has reached its end.");
            }
            for (i, b) in buttons.iter().enumerate().take(4) {
                let mut b = b.clone();
                // Only a word that is not in the lists can be added.
                let on = found && (i != 3 || run.issue.as_ref().is_some_and(|i| i.kind != SpellIssueKind::DuplicateWord));
                if on { b.activate() } else { b.deactivate() }
            }
            app::redraw();
        })
    };
    show();

    let step = |act: Box<dyn Fn(&mut Run)>| {
        let (run, state, show) = (run.clone(), state.clone(), show.clone());
        move || {
            {
                let mut run = run.borrow_mut();
                act(&mut run);
                run.next(&state);
            }
            show();
        }
    };
    let replace: Rc<dyn Fn()> = Rc::new({
        let (state, with, changed) = (state.clone(), with.clone(), changed.clone());
        step(Box::new(move |run| {
            let Some(issue) = run.issue.take() else { return };
            let new = with.value();
            state.borrow_mut().replace_found(issue.start_tok, issue.end_tok, &new);
            changed.set(true);
            run.at = issue.start_tok + new.chars().count();
        }))
    });
    {
        let replace = replace.clone();
        buttons[0].clone().set_callback(move |_| replace());
    }
    let skip = step(Box::new(|run| run.at = run.issue.as_ref().map_or(run.at, |i| i.end_tok)));
    buttons[1].clone().set_callback(move |_| skip());
    let always = {
        let state = state.clone();
        step(Box::new(move |run| {
            if let Some(i) = run.issue.take() {
                state.borrow_mut().spell_ignore_word(&i.word);
                // A doubled word is no word of its own.
                run.at = if i.kind == SpellIssueKind::Misspelled { run.at } else { i.end_tok };
            }
        }))
    };
    buttons[2].clone().set_callback(move |_| always());
    let add = {
        let (state, to) = (state.clone(), to.clone());
        step(Box::new(move |run| {
            if let Some(i) = run.issue.take() {
                if to.value() == 1 {
                    state.borrow_mut().spell_ignore_word(&i.word);
                } else {
                    state.borrow_mut().spell_add_word(&i.word);
                }
            }
        }))
    };
    buttons[3].clone().set_callback(move |_| add());
    {
        // Words like the one that is typed.
        let (state, with, mut list) = (state.clone(), with.clone(), list.clone());
        buttons[4].clone().set_callback(move |_| {
            list.clear();
            for s in state.borrow().renderer().spell_dictionary().suggest(with.value().trim(), 30) {
                list.add(&s);
            }
            list.redraw();
        });
    }
    {
        let mut win = win.clone();
        buttons[5].clone().set_callback(move |_| win.hide());
    }
    {
        let mut with = with.clone();
        let replace = replace.clone();
        list.set_callback(move |l| {
            if let Some(t) = l.selected_text() {
                with.set_value(&t);
            }
            if app::event_clicks() {
                replace();
            }
        });
    }
    with.set_trigger(CallbackTrigger::EnterKeyAlways);
    with.set_callback(move |_| replace());

    let check: [(&str, Extent, bool); 8] = [
        ("&Word", Extent::Word, false),
        ("Senten&ce", Extent::Sentence, false),
        ("&Paragraph", Extent::Paragraph, false),
        ("Pa&ge", Extent::Pages(1), false),
        ("&Document", Extent::Document, !selected),
        ("To &End of Document", Extent::ToEnd, false),
        ("&Selected Text", Extent::Selected, selected),
        ("&Number of Pages...", Extent::Pages(0), false),
    ];
    for (name, extent, on) in check {
        let (run, state, show) = (run.clone(), state.clone(), show.clone());
        let flags = if on { MenuFlag::Radio | MenuFlag::Value } else { MenuFlag::Radio };
        let flags = if extent == Extent::Selected && !selected { flags | MenuFlag::Inactive } else { flags };
        menu.add(&format!("Chec&k/{name}"), Shortcut::None, flags, move |_| {
            let extent = if extent == Extent::Pages(0) {
                let form = Form::new("Number of Pages", 230, 90);
                let n = form.spin(160, 14, 56, "Number of Pages:", 1, (1, 9999));
                if !form.run(46) {
                    return;
                }
                Extent::Pages(whole(&n, 1, 9999, 1) as usize)
            } else {
                extent
            };
            {
                let mut run = run.borrow_mut();
                *run = Run::new(&state, extent);
                run.next(&state);
            }
            show();
        });
    }
    {
        let again = step(Box::new(|run| run.at = run.issue.as_ref().map_or(run.at, |i| i.start_tok)));
        let state2 = state.clone();
        menu.add("&Dictionaries/&Main...", Shortcut::None, MenuFlag::Normal, move |_| {
            // A word list of Hunspell takes the place of the one built in.
            let Some(dic) = crate::file_dialog::choose_file(Some(&PathBuf::from("/usr/share/hunspell"))) else { return };
            let aff = Some(dic.with_extension("aff")).filter(|a| a.is_file());
            let read = state2.borrow_mut().spell_load_hunspell(&dic, aff.as_deref());
            match read {
                Ok(_) => again(),
                Err(e) => crate::dialogs::show_error_dialog(&e),
            }
        });
    }
    {
        let again = step(Box::new(|run| run.at = run.issue.as_ref().map_or(run.at, |i| i.start_tok)));
        let state = state.clone();
        menu.add("&Dictionaries/&Supplementary...", Shortcut::None, MenuFlag::Normal, move |_| {
            user_words(&state);
            again();
        });
    }
    edit_menu(&mut menu, &with);
    for (i, name) in ["Words with &Numbers", "&Duplicate Words", "&Irregular Capitalization", "Words in &Capitals"].into_iter().enumerate() {
        let p = state.borrow().preferences().proofing.clone();
        let on = [!p.ignore_words_with_numbers, p.check_duplicate_words, p.check_irregular_caps, !p.ignore_all_caps][i];
        let again = step(Box::new(|run| run.at = run.issue.as_ref().map_or(run.at, |i| i.start_tok)));
        let state = state.clone();
        let flags = if on { MenuFlag::Toggle | MenuFlag::Value } else { MenuFlag::Toggle };
        menu.add(&format!("&Options/{name}"), Shortcut::None, flags, move |_| {
            let mut p = state.borrow().preferences().proofing.clone();
            let field = match i {
                0 => &mut p.ignore_words_with_numbers,
                1 => &mut p.check_duplicate_words,
                2 => &mut p.check_irregular_caps,
                _ => &mut p.ignore_all_caps,
            };
            *field = !*field;
            state.borrow_mut().keep_proofing(p);
            again();
        });
    }
    menu.add("&Help/&Spell Checker", Shortcut::None, MenuFlag::Normal, |_| crate::help::show("tools.md#spell-check"));

    let _ = with.take_focus();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    changed.get()
}

/// The words the user has added: take some out, or put others in.
fn user_words(state: &State) {
    let form = Form::new("Supplementary Word List", 300, 250);
    form.note(8, 6, 280, 18, "Your words, one in a line:");
    let mut text = fltk::input::MultilineInput::new(8, 26, 284, 170, None);
    text.set_text_size(PX);
    let old: Vec<String> = state.borrow().renderer().spell_dictionary().user_words().iter().cloned().collect();
    text.set_value(&old.join("\n"));
    if !form.run(206) {
        return;
    }
    let new: Vec<String> = text.value().split_whitespace().map(String::from).collect();
    let mut st = state.borrow_mut();
    st.change_user_words(&old, &new);
}

const COLUMNS: usize = 3;

/// What a column of the thesaurus shows: the headword and its rows, each with the word it stands for.
#[derive(Default, Clone)]
struct Column {
    head: String,
    rows: Vec<(String, Option<String>)>,
}

fn look_up(state: &State, word: &str) -> Column {
    let entries = state.borrow().thesaurus().lookup(word);
    let mut rows = Vec::new();
    for e in &entries {
        if !rows.is_empty() {
            rows.push((String::new(), None));
        }
        let pos = e.pos.chars().next().map_or(String::new(), |c| format!("{} ({c})", word.trim()));
        rows.push((pos, None));
        rows.extend(e.synonyms.iter().map(|s| (format!("\u{2022} {s}"), Some(s.clone()))));
        rows.extend(e.antonyms.iter().map(|s| (format!("\u{2022} {s} (ant)"), Some(s.clone()))));
    }
    Column { head: word.trim().to_string(), rows }
}

/// Tools > Thesaurus (500 x 306): up to three words side by side, each found in the one before. Returns the
/// word that is to take the place of the one in the text.
pub fn thesaurus(state: &State, initial: &str) -> Option<String> {
    let mut win = Window::default().with_size(500, 306).with_label("Thesaurus");
    win.make_modal(true);
    let mut menu = bar(500);
    let mut missing = note(8, 28, 484, "");
    let heads: Vec<Input> = (0..COLUMNS as i32)
        .map(|i| {
            let mut f = Input::new(8 + 163 * i, 50, 158, 22, None);
            f.set_text_size(PX);
            f.set_readonly(true);
            f.visible_focus(false);
            f
        })
        .collect();
    let lists: Vec<_> = (0..COLUMNS as i32).map(|i| crate::reference_forms::rows(8 + 163 * i, 76, 158, 148, &[], 0)).collect();
    let mut left = push(8, 230, 50, "<<");
    let mut right = push(62, 230, 50, ">>");
    let mut field = Input::new(166, 230, 326, 22, "Word:");
    field.set_text_size(PX);
    field.set_label_size(PX);
    field.set_value(initial);
    let mut line = Frame::new(0, 260, 500, 2, None);
    line.set_frame(FrameType::EngravedFrame);
    let mut replace = push(276, 272, 66, "Replace");
    let mut look = push(350, 272, 66, "Look Up");
    let mut close = push(424, 272, 66, "Close");
    win.end();

    // Columns, and the first that is shown.
    let columns: Rc<RefCell<(Vec<Column>, usize)>> = Rc::default();
    let history: Rc<RefCell<Vec<String>>> = Rc::default();
    let show: Rc<dyn Fn()> = {
        let columns = columns.clone();
        let cells = RefCell::new((heads.clone(), lists.clone(), left.clone(), right.clone()));
        Rc::new(move || {
            let (all, first) = &*columns.borrow();
            let (heads, lists, left, right) = &mut *cells.borrow_mut();
            for i in 0..COLUMNS {
                let c = all.get(first + i).cloned().unwrap_or_default();
                heads[i].set_value(&c.head);
                lists[i].clear();
                c.rows.iter().for_each(|r| lists[i].add(&r.0));
            }
            if *first > 0 { left.activate() } else { left.deactivate() }
            if first + COLUMNS < all.len() { right.activate() } else { right.deactivate() }
        })
    };
    // Look `word` up in column `at`; what stood behind it goes.
    let find: Rc<dyn Fn(&str, usize)> = {
        let (columns, history, show, state) = (columns.clone(), history.clone(), show.clone(), state.clone());
        let missing = RefCell::new(missing.clone());
        let menu = RefCell::new(menu.clone());
        Rc::new(move |word: &str, at: usize| {
            let word = word.trim();
            if word.is_empty() {
                return;
            }
            let column = look_up(&state, word);
            let found = !column.rows.is_empty();
            missing.borrow_mut().set_label(&if found { String::new() } else { format!("Word not found: {word}").replace('@', "@@") });
            if found {
                let mut c = columns.borrow_mut();
                c.0.truncate(at);
                c.0.push(column);
                c.1 = c.0.len().saturating_sub(COLUMNS);
                let mut h = history.borrow_mut();
                if !h.iter().any(|w| w.eq_ignore_ascii_case(word)) {
                    h.push(word.to_string());
                    // The entry is chosen later; the callback of the bar looks it up by its name.
                    menu.borrow_mut().add(&format!("H&istory/{}", word.replace('/', "\\/")), Shortcut::None, MenuFlag::Normal, |_| {
                        PICKED.set(true);
                    });
                }
            }
            show();
        })
    };
    {
        let state = state.clone();
        let (find, field) = (find.clone(), field.clone());
        menu.add("&Dictionary/&Change Dictionary...", Shortcut::None, MenuFlag::Normal, move |_| {
            let Some(path) = crate::file_dialog::choose_file(None) else { return };
            match std::fs::read_to_string(&path) {
                Ok(text) => {
                    let n = state.borrow_mut().load_thesaurus(&text);
                    if n == 0 {
                        crate::dialogs::show_error_dialog("No entries were found. A thesaurus file has lines of the form word|part of speech|meaning|words|opposites.");
                    }
                    find(&field.value(), 0);
                }
                Err(e) => crate::dialogs::show_error_dialog(&format!("{}: {e}", path.display())),
            }
        });
    }
    edit_menu(&mut menu, &field);
    menu.add("H&istory/", Shortcut::None, MenuFlag::Submenu, |_| {});
    menu.add("&Help/&Thesaurus", Shortcut::None, MenuFlag::Normal, |_| crate::help::show("tools.md#thesaurus"));
    find(initial, 0);

    for (i, list) in lists.iter().enumerate() {
        let (columns, find, mut field) = (columns.clone(), find.clone(), field.clone());
        list.clone().set_callback(move |l| {
            let at = columns.borrow().1 + i;
            let word = {
                let c = columns.borrow();
                usize::try_from(l.value() - 1).ok().and_then(|r| c.0.get(at)?.rows.get(r)?.1.clone())
            };
            let Some(word) = word else { return };
            field.set_value(&word);
            if app::event_clicks() || (app::event() == Event::KeyDown && app::event_key() == Key::Enter) {
                find(&word, at + 1);
            }
        });
    }
    for (b, by) in [(&mut left, -1i32), (&mut right, 1)] {
        let (columns, show) = (columns.clone(), show.clone());
        b.set_callback(move |_| {
            {
                let mut c = columns.borrow_mut();
                c.1 = (c.1 as i32 + by).clamp(0, (c.0.len().saturating_sub(COLUMNS)) as i32) as usize;
            }
            show();
        });
    }
    {
        let (find, field) = (find.clone(), field.clone());
        look.set_callback(move |_| find(&field.value(), 0));
    }
    {
        let find = find.clone();
        field.set_trigger(CallbackTrigger::EnterKeyAlways);
        field.set_callback(move |f| find(&f.value(), 0));
    }
    let chosen: Rc<RefCell<Option<String>>> = Rc::default();
    {
        let (chosen, field, mut win) = (chosen.clone(), field.clone(), win.clone());
        replace.set_callback(move |_| {
            *chosen.borrow_mut() = Some(field.value().trim().to_string()).filter(|w| !w.is_empty());
            win.hide();
        });
    }
    {
        let mut win = win.clone();
        close.set_callback(move |_| win.hide());
    }
    missing.redraw();
    let _ = field.take_focus();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
        if PICKED.replace(false) {
            if let Some(word) = menu.choice() {
                field.set_value(&word);
                find(&word, 0);
            }
        }
    }
    chosen.take()
}

thread_local! {
    static PICKED: Cell<bool> = const { Cell::new(false) };
}
