//! Tools > QuickCorrect: WP's dialog with its four pages.

use crate::format_forms::Form;
use crate::state::AppState;
use fltk::browser::HoldBrowser;
use fltk::button::{Button, CheckButton};
use fltk::enums::Color;
use fltk::menu::Choice;
use fltk::prelude::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use wp_core::{QuickCorrectEngine, QuickCorrectOptions, SentenceSpaces};

/// What the dialog was left with.
pub struct Answer {
    pub entries: BTreeMap<String, String>,
    /// Words that become links behind `@`, and abbreviations after which a sentence goes on.
    pub links: BTreeMap<String, String>,
    pub exceptions: BTreeSet<String>,
    /// A link of the list to put into the text.
    pub insert_link: Option<(String, String)>,
    pub options: QuickCorrectOptions,
    /// Correct the whole document now.
    pub check_document: bool,
}

const PAGES: [&str; 4] = ["QuickCorrect", "QuickLinks", "Format-As-You-Go", "SmartQuotes"];
const DOUBLE: [(&str, char); 5] = [("“", '“'), ("”", '”'), ("„", '„'), ("«", '«'), ("»", '»')];
const SINGLE: [(&str, char); 5] = [("‘", '‘'), ("’", '’'), ("‚", '‚'), ("‹", '‹'), ("›", '›')];

fn mark_choice(form: &Form, x: i32, y: i32, label: &str, marks: &[(&str, char)], now: char) -> Choice {
    let names: Vec<&str> = marks.iter().map(|m| m.0).collect();
    form.choice(x, y, 46, label, &names, marks.iter().position(|m| m.1 == now).unwrap_or(0))
}

fn chosen_mark(choice: &Choice, marks: &[(&str, char)]) -> char {
    marks[(choice.value().max(0) as usize).min(marks.len() - 1)].1
}

/// The list behind `Exceptions...`: words after which the next letter stays small.
fn change_exceptions(words: &mut BTreeSet<String>) {
    let form = Form::new("Exceptions", 360, 340);
    let word = form.text(10, 30, 230, "Do not capitalize next letter after this word:", "");
    word.clone().set_align(fltk::enums::Align::TopLeft);
    let mut list = HoldBrowser::new(10, 60, 230, 224, None);
    list.set_text_size(12);
    list.set_color(Color::White);
    let mut add = Button::new(252, 30, 98, 24, "Add Entry");
    let mut delete = Button::new(252, 60, 98, 24, "Delete Entry");
    for b in [&mut add, &mut delete] {
        b.set_label_size(12);
    }
    let table = Rc::new(RefCell::new(words.clone()));
    let fill = {
        let (table, mut list) = (Rc::clone(&table), list.clone());
        move |at: &str| {
            list.clear();
            for (i, w) in table.borrow().iter().enumerate() {
                list.add(&format!("{w}."));
                if w == at {
                    list.select(i as i32 + 1);
                }
            }
        }
    };
    fill.clone()("");
    {
        let (table, word, mut fill) = (Rc::clone(&table), word.clone(), fill.clone());
        add.set_callback(move |_| {
            let new = word.value().trim().trim_end_matches('.').to_lowercase();
            if !new.is_empty() {
                table.borrow_mut().insert(new.clone());
                fill(&new);
            }
        });
    }
    let chosen = {
        let (table, list) = (Rc::clone(&table), list.clone());
        move || table.borrow().iter().nth(usize::try_from(list.value() - 1).ok()?).cloned()
    };
    {
        let (table, chosen, mut fill) = (Rc::clone(&table), chosen.clone(), fill);
        delete.set_callback(move |_| {
            if let Some(w) = chosen() {
                table.borrow_mut().remove(&w);
                fill("");
            }
        });
    }
    let mut word = word;
    list.set_callback(move |_| {
        if let Some(w) = chosen() {
            word.set_value(&w);
        }
    });
    if form.run(296) {
        words.clone_from(&table.borrow());
    }
}

pub fn show(engine: &QuickCorrectEngine, now: &QuickCorrectOptions) -> Option<Answer> {
    let entries = engine.entries();
    let form = Form::new("QuickCorrect", 530, 466);
    let heads = form.radios(&[(6, 6, PAGES[0]), (104, 6, PAGES[1]), (194, 6, PAGES[2]), (336, 6, PAGES[3])], 0);
    let page = || form.group(0, 34, 530, 382);

    // QuickCorrect: the list of words.
    let words = page();
    let from = form.text(10, 62, 164, "Replace:", "");
    let to = form.text(182, 62, 246, "With:", "");
    for mut f in [from.clone(), to.clone()] {
        f.set_align(fltk::enums::Align::TopLeft);
    }
    let mut list = HoldBrowser::new(10, 88, 418, 248, None);
    list.set_text_size(12);
    list.set_column_widths(&[168, 240]);
    list.set_column_char('\t');
    let mut add = Button::new(436, 48, 84, 26, "Add Entry");
    let mut delete = Button::new(436, 82, 84, 22, "Delete Entry");
    let check = form.end_button(436, 314, 84, "Check Text");
    let replace = form.check(10, 342, "Replace words as you type", now.enabled);
    let two_caps_note = form.check(10, 371, "Correct other mis-typed words when possible", now.correct_two_caps);
    words.end();
    for b in [&mut add, &mut delete] {
        b.set_label_size(12);
    }
    let table = Rc::new(RefCell::new(entries.clone()));
    let fill = {
        let (table, mut list) = (Rc::clone(&table), list.clone());
        move |at: &str| {
            list.clear();
            for (i, (k, v)) in table.borrow().iter().enumerate() {
                list.add(&format!("{k}\t{v}"));
                if k == at {
                    list.select(i as i32 + 1);
                }
            }
        }
    };
    fill.clone()("");
    {
        let (table, from, to, mut fill) = (Rc::clone(&table), from.clone(), to.clone(), fill.clone());
        add.set_callback(move |_| {
            let word = from.value().trim().to_lowercase();
            if !word.is_empty() {
                table.borrow_mut().insert(word.clone(), to.value());
                fill(&word);
            }
        });
    }
    let word_at = {
        let (table, list) = (Rc::clone(&table), list.clone());
        move || {
            let row = usize::try_from(list.value() - 1).ok()?;
            table.borrow().iter().nth(row).map(|(k, v)| (k.clone(), v.clone()))
        }
    };
    {
        let (table, word_at, mut fill) = (Rc::clone(&table), word_at.clone(), fill);
        delete.set_callback(move |_| {
            if let Some((word, _)) = word_at() {
                table.borrow_mut().remove(&word);
                fill("");
            }
        });
    }
    {
        let (mut from, mut to) = (from, to);
        list.set_callback(move |_| {
            if let Some((word, with)) = word_at() {
                from.set_value(&word);
                to.set_value(&with);
            }
        });
    }

    let links = page();
    let link_word = form.text(10, 62, 164, "Link Word:", "");
    let place = form.text(182, 62, 246, "Location to link to:", "");
    for mut f in [link_word.clone(), place.clone()] {
        f.set_align(fltk::enums::Align::TopLeft);
    }
    let mut link_list = HoldBrowser::new(10, 88, 418, 200, None);
    link_list.set_text_size(12);
    link_list.set_color(Color::White);
    link_list.set_column_widths(&[168, 240]);
    link_list.set_column_char('\t');
    let mut add_link = Button::new(436, 48, 84, 26, "Add Entry");
    let mut delete_link = Button::new(436, 82, 84, 22, "Delete Entry");
    let insert_link = form.end_button(436, 106, 84, "Insert Entry");
    for b in [&mut add_link, &mut delete_link] {
        b.set_label_size(12);
    }
    let link_table = Rc::new(RefCell::new(engine.links().clone()));
    let fill_links = {
        let (table, mut list) = (Rc::clone(&link_table), link_list.clone());
        move |at: &str| {
            list.clear();
            for (i, (k, v)) in table.borrow().iter().enumerate() {
                list.add(&format!("{k}\t{v}"));
                if k == at {
                    list.select(i as i32 + 1);
                }
            }
        }
    };
    fill_links.clone()("");
    let link_at = {
        let (table, list) = (Rc::clone(&link_table), link_list.clone());
        move || table.borrow().iter().nth(usize::try_from(list.value() - 1).ok()?).map(|(k, v)| (k.clone(), v.clone()))
    };
    {
        let (table, word, place, mut fill) = (Rc::clone(&link_table), link_word.clone(), place.clone(), fill_links.clone());
        add_link.set_callback(move |_| {
            let word = word.value().trim().trim_start_matches('@').to_lowercase();
            if !word.is_empty() && !place.value().trim().is_empty() {
                table.borrow_mut().insert(word.clone(), place.value().trim().to_string());
                fill(&word);
            }
        });
    }
    {
        let (table, link_at, mut fill) = (Rc::clone(&link_table), link_at.clone(), fill_links);
        delete_link.set_callback(move |_| {
            if let Some((word, _)) = link_at() {
                table.borrow_mut().remove(&word);
                fill("");
            }
        });
    }
    {
        let (link_at, mut word, mut place) = (link_at.clone(), link_word, place);
        link_list.set_callback(move |_| {
            if let Some((w, to)) = link_at() {
                word.set_value(&w);
                place.set_value(&to);
            }
        });
    }
    form.note(10, 322, 500, 40, "Type @@ and a word of this list to make it a link. Addresses such as www.name.org and me@@name.org become links without it.");
    let quick_links = form.check(10, 294, "Format words as hyperlinks when you type them", now.quick_links);
    links.end();

    let format = page();
    form.frame(8, 50, 512, 78, "Sentence Corrections");
    let capital = form.check(12, 56, "Capitalize next letter after end-of-sentence punctuation", now.capitalize_sentence);
    let mut more = Button::new(424, 56, 90, 22, "Exceptions...");
    more.set_label_size(12);
    let exceptions = Rc::new(RefCell::new(engine.exceptions().clone()));
    {
        let exceptions = Rc::clone(&exceptions);
        more.set_callback(move |_| change_exceptions(&mut exceptions.borrow_mut()));
    }
    let two_caps = form.check(12, 79, "Correct TWo IRregular CApitals (make second letter lower case)", now.correct_two_caps);
    let one_space = form.check(12, 102, "Change two spaces to one space between words", now.double_space_to_single);
    form.frame(8, 144, 512, 74, "End of Sentence Corrections");
    let sentence = form.radios(
        &[
            (12, 146, "None"),
            (12, 169, "Change one space to two spaces between sentences"),
            (12, 192, "Change two spaces to one space between sentences"),
        ],
        match now.sentence_spaces {
            SentenceSpaces::Any => 0,
            SentenceSpaces::Two => 1,
            SentenceSpaces::One => 2,
        },
    );
    form.frame(8, 234, 512, 124, "QuickCorrect Format-As-You-Go Options");
    let bullets = form.check(16, 238, "QuickBullets - Lists and Outlines created as you type", now.quick_bullets);
    let indent = form.check(16, 261, "QuickIndent - TAB works more like Indent", now.quick_indent);
    let lines = form.check(16, 284, "QuickLines - Create graphic lines with (----,====)", now.quick_lines);
    let ordinals = form.check(16, 307, "QuickOrdinals - Replace Ordinals (1st, 2nd...) with superscript", now.quick_ordinals);
    let symbols = form.check(16, 330, "QuickSymbols - Replace (--,---) with (en-dashes,em-dashes)", now.quick_symbols);
    format.end();

    let quotes = page();
    form.frame(8, 50, 512, 92, "Select quotation marks");
    let double = form.check(14, 62, "Use double quotation marks as you type", now.smart_quotes);
    let double_marks = [
        mark_choice(&form, 306, 62, "Open:", &DOUBLE, now.double_marks[0]),
        mark_choice(&form, 404, 62, "Close:", &DOUBLE, now.double_marks[1]),
    ];
    let single = form.check(14, 91, "Use single quotation marks as you type", now.smart_single_quotes);
    let single_marks = [
        mark_choice(&form, 306, 91, "Open:", &SINGLE, now.single_marks[0]),
        mark_choice(&form, 404, 91, "Close:", &SINGLE, now.single_marks[1]),
    ];
    let straight = form.check(14, 116, "Use straight quotation marks after numbers - 6'", now.straight_after_numbers);
    quotes.end();

    let pages = [words, links, format, quotes];
    for page in &pages[1..] {
        page.clone().hide();
    }
    heads.on_any(move |i| {
        for (k, page) in pages.iter().enumerate() {
            if k == i { page.clone().show() } else { page.clone().hide() }
        }
    });
    // The two pages show the same choice of irregular capitals.
    let twins: [(CheckButton, CheckButton); 2] =
        [(two_caps.clone(), two_caps_note.clone()), (two_caps_note, two_caps.clone())];
    for (mut a, mut b) in twins {
        a.set_callback(move |a| b.set_value(a.value()));
    }
    list.set_color(Color::White);

    let ok = form.run(418);
    let check_document = check.get();
    let inserted = insert_link.get().then(link_at).flatten();
    (ok || check_document || inserted.is_some()).then(|| Answer {
        entries: table.borrow().clone(),
        links: link_table.borrow().clone(),
        exceptions: exceptions.borrow().clone(),
        insert_link: inserted,
        options: QuickCorrectOptions {
            enabled: replace.value(),
            capitalize_sentence: capital.value(),
            correct_two_caps: two_caps.value(),
            double_space_to_single: one_space.value(),
            sentence_spaces: [SentenceSpaces::Any, SentenceSpaces::Two, SentenceSpaces::One][sentence.chosen()],
            smart_quotes: double.value(),
            smart_single_quotes: single.value(),
            straight_after_numbers: straight.value(),
            double_marks: [chosen_mark(&double_marks[0], &DOUBLE), chosen_mark(&double_marks[1], &DOUBLE)],
            single_marks: [chosen_mark(&single_marks[0], &SINGLE), chosen_mark(&single_marks[1], &SINGLE)],
            quick_ordinals: ordinals.value(),
            quick_symbols: symbols.value(),
            quick_lines: lines.value(),
            quick_bullets: bullets.value(),
            quick_indent: indent.value(),
            quick_links: quick_links.value(),
        },
        check_document,
    })
}

impl AppState {
    /// Take over the answer of the QuickCorrect dialog, which showed the words `old`. The view stays as it is.
    pub fn set_quick_correct(&mut self, old: &BTreeMap<String, String>, new: &Answer) {
        let engine = self.quick_correct_mut();
        for word in old.keys().filter(|w| !new.entries.contains_key(*w)) {
            engine.remove_entry(word);
        }
        for (word, with) in new.entries.iter().filter(|(w, with)| old.get(*w) != Some(with)) {
            engine.add_entry(word, with);
        }
        let engine = self.quick_correct_mut();
        engine.set_links(new.links.clone());
        engine.set_exceptions(new.exceptions.clone());
        let mut proofing = self.preferences().proofing.clone();
        proofing.set_quick_correct_options(new.options.clone());
        proofing.set_quick_correct_words(self.quick_correct());
        self.set_proofing(proofing);
        self.keep_preferences();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_core::{Document, Preferences, QuickCorrectEngine};

    /// Added, changed and deleted words are there again after the next start, and the zoom of the window stays.
    #[test]
    fn words_of_the_user_are_kept() {
        let mut s = AppState::new(Document::new(), Default::default());
        let prefs = std::env::temp_dir().join(format!("wx_quick_words_{}.ini", std::process::id()));
        s.prefs_path = Some(prefs.clone());
        s.set_zoom_percent(150);
        let old = s.quick_correct().entries().clone();
        let mut entries = old.clone();
        entries.insert("wpx".into(), "WordPerfect = #1".into());
        entries.insert("teh".into(), "THE".into());
        entries.remove("(c)");
        let options = s.preferences().proofing.quick_correct_options();
        let mut links = s.quick_correct().links().clone();
        links.insert("home".into(), "http://www.a.org".into());
        links.remove("yahoo");
        let mut exceptions = s.quick_correct().exceptions().clone();
        exceptions.insert("mr".into());
        exceptions.remove("dr");
        s.set_quick_correct(&old, &Answer {
            entries: entries.clone(),
            links: links.clone(),
            exceptions: exceptions.clone(),
            insert_link: None,
            options,
            check_document: false,
        });
        assert_eq!(s.config().zoom_percent, 150);
        let read = Preferences::from_ini_str(&std::fs::read_to_string(&prefs).unwrap()).unwrap();
        assert_eq!(read, *s.preferences());
        let mut engine = QuickCorrectEngine::new();
        read.proofing.apply_quick_correct_words(&mut engine);
        assert_eq!(*engine.entries(), entries);
        assert_eq!((engine.links(), engine.exceptions()), (&links, &exceptions));
        std::fs::remove_file(prefs).unwrap();
    }
}
