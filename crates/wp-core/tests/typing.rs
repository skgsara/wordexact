//! Random keys with QuickCorrect on: nothing panics, and the file that is saved reads back the same.

use std::panic::{catch_unwind, AssertUnwindSafe};
use wp_core::*;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// `<` is the Left key, `#` Backspace, `\t` and `\n` Tab and Return.
fn press(keys: &str, options: impl FnOnce(&mut QuickCorrectOptions)) -> Document {
    let (mut qc, mut doc) = (QuickCorrectEngine::new(), Document::new());
    options(&mut qc.options);
    for key in keys.chars() {
        match key {
            '\t' if qc.before_tab(&mut doc) => {}
            '\t' => {
                qc.apply_to_word_before(&mut doc);
                doc.press_tab_key(TabKeyPlace::default());
            }
            '\n' => {
                qc.before_return(&mut doc);
                doc.insert_token(Token::HardReturn);
            }
            '<' => _ = doc.move_cursor_left(),
            '#' => _ = doc.delete_backward(),
            '-' => {
                doc.insert_token(Token::RawSingleByte(0x84));
                qc.after_typing(&mut doc, key);
            }
            _ => {
                doc.insert_char(key);
                qc.after_typing(&mut doc, key);
            }
        }
        assert!((doc.min_cursor()..=doc.tokens().len()).contains(&doc.cursor()));
    }
    doc
}

#[test]
fn random_keys() {
    let letters: Vec<char> = "ab1 23stndrdthTHé€ßŉ\"'-\u{2013}\u{2014}.,;:!?()[]=*o>+^ivx@w/\u{a0}".chars().collect();
    let words = ["née ", "été ", "1st ", "1é ", "www.é.x ", "mailto:é ", "a@b.c ", "----\n", "====\n", "1.\t", "*\t", "iv)\t", "1²rd "];
    for seed in 1..700u64 {
        let mut r = Rng(seed * 7919 + 1);
        let mut keys = String::new();
        for _ in 0..22 {
            match r.below(3) {
                0 => keys.push_str(words[r.below(words.len())]),
                _ => keys.push(letters[r.below(letters.len())]),
            }
            for (often, key) in [(10, '\t'), (12, '\n'), (9, '<'), (13, '#')] {
                if r.below(often) == 0 {
                    keys.push(key);
                }
            }
        }
        let spaces = [SentenceSpaces::Any, SentenceSpaces::One, SentenceSpaces::Two][r.below(3)];
        let run = || {
            let doc = press(&keys, |o| o.sentence_spaces = spaces);
            let bytes = doc.to_wpd_bytes();
            let again = Document::from_wpd_bytes(&bytes).unwrap();
            assert!(again.to_wpd_bytes() == bytes, "the saved file changes");
            assert_eq!(again.plain_text(), doc.plain_text());
        };
        if catch_unwind(AssertUnwindSafe(run)).is_err() {
            panic!("seed {seed}: {keys:?}");
        }
    }
}

/// Tabs at the start of a list item, as live WP 8.1 writes them: the first is a tab in front of the mark, more are
/// indents in front of that, Return keeps them, and Backspace takes the mark and leaves the tabs.
#[test]
fn tabs_in_front_of_a_bullet() {
    for (keys, codes) in [
        ("*\t\tx", "[Para Style][Tab]●[Hd Left Ind]x[Para Style]"),
        ("*\t\t\t\tx", "[Para Style][Hd Left Ind][Hd Left Ind][Tab]●[Hd Left Ind]x[Para Style]"),
        ("1.\t\t#x", "[Tab]X"),
        ("1.\t\t##x", "X"),
        ("*\ta\n\tb\n\nc", "[Para Style]●[Hd Left Ind]a[Para Style][HRt][Para Style][Tab]●[Hd Left Ind]b[Para Style][HRt]\
            [HRt][Para Style][Tab]●[Hd Left Ind]c[Para Style]"),
    ] {
        assert_eq!(press(keys, |_| {}).reveal_codes_string().replace("[Open Style: InitialStyle]", ""), codes, "{keys:?}");
    }
}

/// Shift+Ctrl+B: Return goes on with the bullet, Return in an empty item moves it down, Backspace ends the list.
#[test]
fn a_bullet_goes_on_with_return() {
    let mut doc = Document::new();
    doc.insert_bullet_item(1);
    for key in "one\ntwo\n\nthree\n#end".chars() {
        match key {
            '#' => _ = doc.delete_backward(),
            _ => doc.insert_char(key),
        }
    }
    let codes = doc.reveal_codes_string().replace("[Open Style: InitialStyle]", "");
    let item = |text: &str| format!("[Para Style]\u{2022}[Hd Left Ind]{text}[Para Style][HRt]");
    assert_eq!(codes, [item("one"), item("two"), "[HRt]".into(), item("three"), "end".into()].concat());
}
