//! Grammatik with its Writing Style dialogs, Prompt-As-You-Go, Tools > Language > Settings and
//! Character Mapping, laid out like captures of live WP 8.1 (docs/re/40-tools-menu.md). The checker
//! and its texts are ours.

use crate::format_forms::Form;
use crate::reference_forms::{push, rows};
use crate::state::AppState;
use fltk::button::{Button, CheckButton};
use fltk::enums::{Align, CallbackTrigger, Color, Font, FrameType};
use fltk::frame::Frame;
use fltk::menu::{MenuButton, MenuFlag};
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use wp_core::grammar::{check_grammar, GrammarIssue, GrammarOptions, RuleClass, RuleGroup, WRITING_STYLES};
use wp_core::language::{CharacterMap, Writing, LANGUAGES};

const PX: i32 = 12;
type State = Rc<RefCell<AppState>>;

/// The parts of a document that Grammatik can check, in the order of its Check menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extent {
    Sentence,
    Paragraph,
    Document,
    ToEnd,
    Selected,
    Word,
    /// So many pages from that of the cursor on.
    Pages(usize),
}

/// The tokens of a part of the document.
pub(crate) fn extent_range(st: &AppState, extent: Extent) -> Range<usize> {
    let doc = st.document();
    let len = doc.tokens().len();
    let at = doc.cursor();
    match extent {
        Extent::Document => 0..len,
        Extent::ToEnd => at..len,
        Extent::Paragraph => wp_core::grammar::paragraphs_around(doc, at..at),
        Extent::Selected => st.selection_pair().map_or(at..at, |(a, b)| a.min(b)..a.max(b)),
        Extent::Sentence => {
            let all = wp_core::grammar::paragraphs_around(doc, at..at);
            sentence_around(doc, all, at)
        }
        Extent::Word => {
            let (a, b) = doc.word_bounds_at(at);
            a..b
        }
        Extent::Pages(n) => st.pages_from_cursor(n.max(1)).unwrap_or(0..len),
    }
}

/// A run of the checker through a part of the document.
struct Run {
    /// Tokens still to be checked. The end counts from the end of the document, which changes.
    at: usize,
    behind_end: usize,
    /// Classes switched off until the dialog closes.
    off: Vec<RuleClass>,
    issue: Option<GrammarIssue>,
    /// The problem is a word that is in no list; WP's Grammatik reports those too.
    spelling: bool,
}

impl Run {
    fn new(state: &State, extent: Extent) -> Self {
        let st = state.borrow();
        let len = st.document().tokens().len();
        let range = extent_range(&st, extent);
        Self { at: range.start, behind_end: len - range.end, off: Vec::new(), issue: None, spelling: false }
    }

    /// Look for the next problem and select it in the document.
    fn next(&mut self, state: &State) {
        let (found, spelling) = {
            let st = state.borrow();
            let mut options = st.preferences().proofing.grammar_options();
            options.off.extend(&self.off);
            let end = st.document().tokens().len().saturating_sub(self.behind_end);
            // Whole paragraphs are read, so that a sentence is judged from its start.
            let from = wp_core::grammar::paragraphs_around(st.document(), self.at..self.at).start;
            let found = check_grammar(st.document(), from..end, &options).into_iter().find(|i| i.start_tok >= self.at);
            let before = found.as_ref().map_or(end, |i| i.start_tok);
            let word = st.renderer().spell_dictionary().check_document_from(st.document(), self.at);
            let word = word.filter(|w| w.kind == wp_core::SpellIssueKind::Misspelled && w.start_tok < before);
            match word {
                Some(w) => {
                    let around = wp_core::grammar::paragraphs_around(st.document(), w.start_tok..w.end_tok);
                    let issue = GrammarIssue {
                        class: RuleClass::Capitalization,
                        start_tok: w.start_tok,
                        end_tok: w.end_tok,
                        message: format!("The word \"{}\" is in none of the word lists.", w.word),
                        text: w.word,
                        suggestions: w.suggestions,
                        sentence: sentence_around(st.document(), around, w.start_tok),
                    };
                    (Some(issue), true)
                }
                None => (found, false),
            }
        };
        self.spelling = spelling;
        if let Some(i) = &found {
            state.borrow_mut().select_found(i.start_tok, i.end_tok);
        }
        self.issue = found;
    }
}

/// The sentence of `doc` at the token `at` in the paragraph `all`.
fn sentence_around(doc: &wp_core::Document, all: Range<usize>, at: usize) -> Range<usize> {
    let ends = |i: usize| matches!(doc.tokens().get(i).and_then(|t| t.to_plain_text()), Some('.' | '!' | '?'));
    let from = (all.start..at.min(all.end)).rev().find(|&i| ends(i)).map_or(all.start, |i| i + 1);
    let to = (at.max(from)..all.end).find(|&i| ends(i)).map_or(all.end, |i| i + 1);
    from..to
}

fn label(x: i32, y: i32, w: i32, h: i32, text: &str) -> Frame {
    let mut f = Frame::new(x, y, w, h, None).with_label(&text.replace('@', "@@"));
    f.set_label_size(PX);
    f.set_align(Align::Left | Align::Inside);
    f
}

/// Tools > Grammatik. `true` if the document was changed.
pub fn grammatik(state: &State) -> bool {
    let selected = state.borrow().selection_pair().is_some();
    let run = Rc::new(RefCell::new(Run::new(state, if selected { Extent::Selected } else { Extent::Document })));
    run.borrow_mut().next(state);
    let changed = Rc::new(std::cell::Cell::new(false));

    let mut win = Window::default().with_size(380, 236).with_label("Grammatik (U.S. English)");
    win.make_modal(true);
    let mut check = MenuButton::new(6, 4, 74, 22, "Check");
    let mut options = MenuButton::new(84, 4, 84, 22, "Options");
    for m in [&mut check, &mut options] {
        m.set_label_size(PX);
        m.set_text_size(PX);
    }
    label(8, 32, 64, 20, "Rule Class:");
    let mut class = CheckButton::new(74, 32, 290, 20, None);
    class.set_label_size(PX);
    let mut message = Frame::new(8, 56, 364, 76, None);
    message.set_frame(FrameType::DownBox);
    message.set_color(Color::White);
    message.set_label_size(PX);
    message.set_align(Align::Left | Align::Top | Align::Inside | Align::Wrap);
    label(8, 134, 120, 16, "Replacements:");
    let list = rows(8, 150, 176, 76, &[], 0);
    let buttons: Vec<Button> = [
        (192, 150, "Replace"), (284, 150, "Skip"), (192, 176, "Ignore Word"), (284, 176, "Next Sentence"), (192, 202, "Add"), (284, 202, "Close"),
    ]
    .into_iter()
    .map(|(x, y, text)| push(x, y, 88, text))
    .collect();
    win.end();

    // Show what was found.
    let show: Rc<dyn Fn()> = {
        let (run, state) = (Rc::clone(&run), Rc::clone(state));
        let (replace, skip, sentence) = (buttons[0].clone(), buttons[1].clone(), buttons[3].clone());
        let words = [buttons[2].clone(), buttons[4].clone()];
        let cells = RefCell::new((class.clone(), message.clone(), list.clone()));
        Rc::new(move || {
            let run = run.borrow();
            let (class, message, list) = &mut *cells.borrow_mut();
            list.clear();
            match &run.issue {
                Some(issue) => {
                    class.set_label(if run.spelling { "Spelling" } else { issue.class.name() });
                    class.set_value(true);
                    class.activate();
                    let st = state.borrow();
                    let text: String = st.document().tokens().iter_range(issue.sentence.clone()).filter_map(|t| t.to_plain_text()).collect();
                    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    let short: String = text.chars().take(150).collect();
                    let more = if short.len() < text.len() { "..." } else { "" };
                    message.set_label(&format!("{}\n\n{short}{more}", issue.message).replace('@', "@@"));
                    for s in &issue.suggestions {
                        list.add(&format!("@.{s}"));
                    }
                    if !issue.suggestions.is_empty() {
                        list.select(1);
                    }
                }
                None => {
                    class.set_label("");
                    class.set_value(false);
                    class.deactivate();
                    message.set_label("The check has reached its end. Choose Check for another part of the document.");
                }
            }
            let on = |b: &Button, yes: bool| if yes { b.clone().activate() } else { b.clone().deactivate() };
            let found = run.issue.is_some();
            on(&replace, run.issue.as_ref().is_some_and(|i| !i.suggestions.is_empty()));
            on(&skip, found);
            on(&sentence, found);
            words.iter().for_each(|b| on(b, found && run.spelling));
            fltk::app::redraw();
        })
    };
    show();

    // Every command changes the run, looks for the next problem and shows it.
    let step = |act: Box<dyn Fn(&mut Run)>| {
        let (run, state, show) = (Rc::clone(&run), Rc::clone(state), Rc::clone(&show));
        move || {
            {
                let mut run = run.borrow_mut();
                act(&mut run);
                run.next(&state);
            }
            show();
        }
    };
    let skip = step(Box::new(|run| run.at = run.issue.as_ref().map_or(run.at, |i| i.start_tok + 1)));
    buttons[1].clone().set_callback(move |_| skip());
    let next = step(Box::new(|run| run.at = run.issue.as_ref().map_or(run.at, |i| i.sentence.end.max(i.start_tok + 1))));
    buttons[3].clone().set_callback(move |_| next());
    let replace = {
        let (state, list, changed) = (Rc::clone(state), list.clone(), Rc::clone(&changed));
        step(Box::new(move |run| {
            let Some(issue) = run.issue.take() else { return };
            let Some(new) = issue.suggestions.get((list.value() - 1).max(0) as usize) else { return };
            state.borrow_mut().replace_found(issue.start_tok, issue.end_tok, new);
            changed.set(true);
            run.at = issue.start_tok + new.chars().count().max(1);
        }))
    };
    buttons[0].clone().set_callback(move |_| replace());
    let undo = {
        let (state, changed) = (Rc::clone(state), Rc::clone(&changed));
        step(Box::new(move |run| {
            // Only what this dialog has changed.
            if changed.get() {
                state.borrow_mut().undo();
                changed.set(false);
                run.at = state.borrow().document().min_cursor();
            }
        }))
    };
    for (i, keep) in [(2, false), (4, true)] {
        let state = Rc::clone(state);
        let word = step(Box::new(move |run| {
            if let Some(issue) = run.issue.take().filter(|_| run.spelling) {
                let mut st = state.borrow_mut();
                if keep {
                    st.spell_add_word(&issue.text);
                } else {
                    st.spell_ignore_word(&issue.text);
                }
            }
        }));
        buttons[i].clone().set_callback(move |_| word());
    }
    {
        let mut win = win.clone();
        buttons[5].clone().set_callback(move |_| win.hide());
    }
    {
        let show = Rc::clone(&show);
        let (run, state) = (Rc::clone(&run), Rc::clone(state));
        class.set_callback(move |b| {
            let Some(name) = run.borrow().issue.as_ref().map(|i| i.class) else { return };
            if b.value() || run.borrow().spelling {
                b.set_value(true);
                return;
            }
            let text = format!("Nothing of the class \"{}\" is shown until this dialog is closed. Options, Restore Rule Classes takes that back.", name.name());
            if crate::dialogs::button_dialog("Grammatik", &text, ["&OK", "&Cancel"]) == Some(0) {
                let mut run = run.borrow_mut();
                run.off.push(name);
                run.next(&state);
            }
            show();
        });
    }
    for name in ["Sentence", "Paragraph", "Document", "To End Of Document", "Selected Text"] {
        check.add_choice(name);
    }
    {
        let (run, state, show) = (Rc::clone(&run), Rc::clone(state), Rc::clone(&show));
        check.set_callback(move |m| {
            let extents = [Extent::Sentence, Extent::Paragraph, Extent::Document, Extent::ToEnd, Extent::Selected];
            let Some(extent) = extents.get(m.value().max(0) as usize) else { return };
            {
                let mut run = run.borrow_mut();
                let off = std::mem::take(&mut run.off);
                *run = Run { off, ..Run::new(&state, *extent) };
                run.next(&state);
            }
            show();
        });
    }
    options.add_choice("Writing Style...");
    options.add_choice("Restore Rule Classes");
    options.add_choice("Undo Last Change");
    options.add_choice("Help");
    {
        let (run, state, show) = (Rc::clone(&run), Rc::clone(state), Rc::clone(&show));
        options.set_callback(move |m| {
            match m.value() {
                0 => writing_style(&state),
                1 => run.borrow_mut().off.clear(),
                2 => return undo(),
                _ => return crate::help::show("tools.md#grammatik"),
            };
            {
                let mut run = run.borrow_mut();
                run.at = run.issue.as_ref().map_or(run.at, |i| i.start_tok.min(run.at));
                run.next(&state);
            }
            show();
        });
    }

    crate::fit_text::show(&mut win);
    while win.shown() {
        fltk::app::wait();
    }
    changed.get()
}

/// Writing Style: one of WP's styles and how formal the text is.
fn writing_style(state: &State) {
    loop {
        let now = state.borrow().preferences().proofing.clone();
        let form = Form::new("Writing Style", 320, 220);
        form.note(8, 4, 120, 18, "Writing Style:");
        let names = WRITING_STYLES.map(String::from);
        let chosen = names.iter().position(|n| *n == now.writing_style).unwrap_or(0);
        let list = rows(8, 24, 150, 150, &names, chosen);
        form.frame(170, 20, 142, 84, "Formality Level");
        let levels = ["standard", "formal", "informal"];
        let level = form.radios(&[(180, 26, "Standard"), (180, 50, "Formal"), (180, 74, "Informal")], levels.iter().position(|l| *l == now.writing_formality).unwrap_or(0));
        let edit = form.end_button(170, 116, 70, "Edit...");
        let ok = form.run(182);
        if !ok && !edit.get() {
            return;
        }
        let mut next = now.clone();
        let style = names[(list.value() - 1).clamp(0, 9) as usize].clone();
        let formality = levels[level.chosen().min(2)].to_string();
        if (&style, &formality) != (&now.writing_style, &now.writing_formality) {
            // The person's own changes belong to the style they were made for.
            next.grammar_classes.clear();
        }
        (next.writing_style, next.writing_formality) = (style, formality);
        if edit.get() {
            if let Some(options) = rule_classes(&next.grammar_options(), &next.writing_style) {
                next.set_grammar_classes(&options);
            }
        }
        state.borrow_mut().change_proofing(|p| *p = next);
        if ok {
            return;
        }
    }
}

/// Writing Style Settings: which classes of rules a style uses. Only classes with rules are listed.
fn rule_classes(now: &GrammarOptions, style: &str) -> Option<GrammarOptions> {
    let form = Form::new("Writing Style Settings", 530, 330);
    form.note(8, 4, 300, 18, &format!("Writing Style: {style}"));
    let mut boxes: Vec<(RuleClass, CheckButton)> = Vec::new();
    let mut y = [44; 3];
    for (group, title) in [(0, "Style"), (1, "Grammar"), (2, "Mechanical")] {
        label(12 + 174 * group, 24, 140, 18, title).set_label_font(Font::HelveticaBold);
    }
    for class in RuleClass::ALL {
        let group = match class.group() {
            RuleGroup::Style => 0,
            RuleGroup::Grammar => 1,
            RuleGroup::Mechanical => 2,
        };
        let mut b = CheckButton::new(8 + 174 * group as i32, y[group], 172, 17, None).with_label(class.name());
        b.set_label_size(11);
        b.set_value(now.checks(class));
        y[group] += 17;
        boxes.push((class, b));
    }
    let ok = form.run(290);
    ok.then(|| {
        let off = boxes.iter().filter(|(_, b)| !b.value()).map(|(c, _)| *c).collect();
        GrammarOptions { off, ..now.clone() }
    })
}

// ---- Prompt-As-You-Go ----

/// What the field on the property bar offers for the word at the caret.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Prompt {
    pub word: String,
    pub span: (usize, usize),
    pub offers: Vec<String>,
    pub kind: PromptKind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PromptKind {
    /// Words of a similar meaning.
    #[default]
    Synonyms,
    Spelling,
    Grammar,
}

impl PromptKind {
    pub fn color(self) -> Color {
        match self {
            Self::Synonyms => Color::Black,
            Self::Spelling => Color::from_rgb(200, 0, 0),
            Self::Grammar => Color::from_rgb(0, 0, 200),
        }
    }
}

/// Fill the field. It is emptied when there is nothing to offer.
pub fn show_prompt(field: &mut MenuButton, prompt: Option<&Prompt>) {
    field.clear();
    field.set_label("");
    let Some(prompt) = prompt else { return };
    let color = prompt.kind.color();
    field.set_label(&if prompt.kind == PromptKind::Synonyms { prompt.word.clone() } else { prompt.offers.first().cloned().unwrap_or_default() }.replace('@', "@@"));
    field.set_label_color(color);
    for offer in &prompt.offers {
        field.add(&offer.replace('\\', "\\\\").replace('/', "\\/").replace('&', "&&"), fltk::enums::Shortcut::None, MenuFlag::Normal, |_| {});
    }
}

// ---- Language ----

/// Tools > Language > Settings.
pub fn language(now: Writing) -> Option<Writing> {
    let form = Form::new("Language", 300, 270);
    let code = String::from_utf8_lossy(&now.language).into_owned();
    form.note(8, 4, 200, 18, &format!("Current Language:  {code}"));
    let mut names = vec!["- Other -".to_string()];
    names.extend(LANGUAGES.iter().map(|l| l.name.to_string()));
    let chosen = LANGUAGES.iter().position(|l| l.code == now.language).map_or(0, |i| i + 1);
    let mut list = rows(8, 26, 284, 120, &names, chosen);
    list.middle_line(chosen as i32 + 1);
    let mut typed = form.text(80, 152, 40, "Language:", &code);
    let about = label(8, 178, 284, 32, "");
    let off = form.check(8, 210, "Disable Writing Tools (in this portion of the text)", now.tools_off);
    let explain = |mut about: Frame, code: &str| {
        let text = match wp_core::language::code_from_text(code) {
            Some(c) if wp_core::language::is_english(c) => "Spelling, grammar and hyphenation\nare checked as English.",
            Some(_) => "Not hyphenated. Spelling is checked if a hunspell\nword list for it is installed, else not at all.",
            None => "Type the two letters of a language.",
        };
        about.set_label(text);
    };
    explain(about.clone(), &code);
    list.set_callback({
        let (mut typed, about) = (typed.clone(), about.clone());
        move |l| {
            let code = match (l.value() - 2).try_into().ok().and_then(|i: usize| LANGUAGES.get(i)) {
                Some(language) => String::from_utf8_lossy(&language.code).into_owned(),
                None => "XX".into(),
            };
            typed.set_value(&code);
            explain(about.clone(), &code);
        }
    });
    typed.set_trigger(CallbackTrigger::Changed);
    typed.set_callback(move |t| explain(about.clone(), &t.value()));
    form.run(236).then(|| wp_core::language::code_from_text(&typed.value())).flatten().map(|language| Writing { language, tools_off: off.value() })
}

/// Tools > Language > Character Mapping.
pub fn character_map(now: &str, bytes: usize) -> Option<CharacterMap> {
    let form = Form::new("Document Character Map", 320, 220);
    form.note(8, 4, 300, 32, "Greek and Cyrillic letters take less room in the file with their own map. The text stays the same.");
    form.note(8, 38, 200, 18, "Character Maps:");
    let names = CharacterMap::ALL.map(|m| m.name().to_string());
    let list = rows(8, 58, 304, 66, &names, names.iter().position(|n| n == now).unwrap_or(0));
    form.note(8, 130, 300, 18, &format!("Current Character Map:  {now}"));
    form.note(8, 150, 300, 18, &format!("Document Byte Size:  {bytes}"));
    form.run(176).then(|| CharacterMap::ALL[(list.value() - 1).clamp(0, 2) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_is_found_around_a_place() {
        let mut doc = wp_core::Document::new();
        doc.insert_str("One is here. Two are there! Three");
        let start = doc.min_cursor();
        let all = start..doc.tokens().len();
        let text = |at: usize| -> String {
            let r = sentence_around(&doc, all.clone(), start + at);
            doc.tokens().iter_range(r).filter_map(|t| t.to_plain_text()).collect()
        };
        assert_eq!([text(3), text(16), text(30)], ["One is here.", " Two are there!", " Three"]);
    }
}
