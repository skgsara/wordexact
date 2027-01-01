//! Finding and copying text of long documents.

use wp_core::codes::{Attribute, Token};
use wp_core::{Document, FindOptions};

fn doc(text: &str) -> Document {
    let mut d = Document::new();
    d.insert_str(text);
    d
}

/// Every option against a search written the plain way.
#[test]
fn find_text_finds_the_same_as_a_plain_search() {
    let texts = ["aAbaab ab", "ab", "", "abab_ab a", "one\ntwo one", "aaaa"];
    for text in texts {
        let d = doc(text);
        let base = d.min_cursor();
        let chars: Vec<char> = text.chars().collect();
        for needle in ["a", "ab", "AB", "aa", "one", "\n", "zz", "aaaaaaaaaaaaaa"] {
            for bits in 0..16 {
                let on = |b: u32| bits & (1 << b) != 0;
                let opts = FindOptions { case_sensitive: on(0), whole_word: on(1), backward: on(2), wrap: on(3) };
                let fold = |c: char| if opts.case_sensitive { c } else { c.to_ascii_lowercase() };
                let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_');
                let n = needle.chars().count();
                let hits: Vec<usize> = (0..chars.len())
                    .filter(|&i| {
                        chars[i..].len() >= n
                            && chars[i..i + n].iter().zip(needle.chars()).all(|(a, b)| fold(*a) == fold(b))
                            && !(opts.whole_word && (i > 0 && word(chars.get(i - 1)) || word(chars.get(i + n))))
                    })
                    .collect();
                for start in 0..=chars.len() {
                    let front = hits.iter().copied().filter(|&i| i < start);
                    let behind = hits.iter().copied().filter(|&i| i >= start);
                    let want = if opts.backward {
                        front.last().or(behind.last().filter(|_| opts.wrap))
                    } else {
                        behind.min().or(front.min().filter(|_| opts.wrap))
                    };
                    assert_eq!(
                        d.find_text(needle, base + start, opts),
                        want.map(|i| (base + i, base + i + n)),
                        "{text:?} {needle:?} from {start} {opts:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn copied_text_gives_back_its_tokens() {
    let mut d = doc("plain ");
    d.insert_token(Token::AttrOn(Attribute::Bold));
    d.insert_str("bold \u{e9}\u{3b1}\n");
    d.insert_table(2, 2, None, &[], None);
    d.insert_str("cell");
    d.move_cursor_doc_end();
    d.insert_str("end");
    let len = d.tokens().len();
    for lo in d.min_cursor()..len {
        for hi in lo..=len {
            assert_eq!(d.copied_range(lo, hi).tokens(), d.tokens_range(lo, hi), "{lo}..{hi}");
        }
    }
}

/// Bytes a long text may take besides itself, counted by the allocator.
mod allocated {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static NOW: Cell<isize> = const { Cell::new(0) };
        static PEAK: Cell<isize> = const { Cell::new(0) };
    }
    pub struct Counting;

    fn add(bytes: isize) {
        let _ = NOW.try_with(|now| {
            now.set(now.get() + bytes);
            let _ = PEAK.try_with(|peak| peak.set(peak.get().max(now.get())));
        });
    }

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            add(layout.size() as isize);
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            add(-(layout.size() as isize));
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    /// Bytes allocated on this thread now.
    pub fn now() -> isize {
        NOW.with(Cell::get)
    }

    /// The most that `f` had allocated at one time on this thread.
    pub fn peak<R>(f: impl FnOnce() -> R) -> (R, usize) {
        let start = NOW.with(Cell::get);
        PEAK.with(|peak| peak.set(start));
        let result = f();
        (result, (PEAK.with(Cell::get) - start) as usize)
    }
}

#[global_allocator]
static COUNTING: allocated::Counting = allocated::Counting;

#[test]
fn searching_and_copying_a_long_text_takes_little_memory() {
    let mut text = "Lorem ipsum dolor sit amet ".repeat(4000);
    text.push_str("zebrafish");
    let d = doc(&text);
    let end = d.tokens().len();
    let (found, bytes) = allocated::peak(|| d.find_text("zebrafish", d.min_cursor(), FindOptions::default()));
    assert_eq!(found, Some((end - 9, end)));
    assert!(bytes < 10_000, "{bytes} bytes to search");
    let (copied, bytes) = allocated::peak(|| d.copied_range(d.min_cursor(), end));
    assert_eq!(copied.tokens().len(), end - d.min_cursor());
    assert!(bytes < 4 * text.len(), "{bytes} bytes to copy {}", text.len());
}

/// Cut kept the text as tokens for Undo, and the emptied document kept its room; Paste copied
/// the tokens four times on their way in.
#[test]
fn cutting_and_pasting_a_long_text_takes_little_memory() {
    let text = "Lorem ipsum dolor sit amet ".repeat(4000);
    let mut d = doc(&text);
    let mut undo = wp_core::UndoLog::default();
    let (lo, hi) = (d.min_cursor(), d.tokens().len());
    // A token in a document takes four bytes on every machine (`TokenBuffer`).
    let as_tokens = (hi - lo) * 4;
    let copied = d.copied_range(lo, hi);
    let before = allocated::now();
    d.begin_undo_capture();
    let ((), peak) = allocated::peak(|| d.delete_range_quietly(lo, hi));
    undo.push(d.finish_undo_capture(None, None).unwrap());
    assert!(undo.estimated_bytes() < 2 * text.len(), "{} bytes to undo", undo.estimated_bytes());
    assert!(peak < 4 * text.len(), "{peak} bytes to cut {as_tokens} bytes of tokens");
    let after = allocated::now();
    assert!(after < before - as_tokens as isize / 2, "{} bytes more after the cut", after - before);

    d.begin_undo_capture();
    let ((), peak) = allocated::peak(|| d.insert_copied_from(None, &copied));
    undo.push(d.finish_undo_capture(None, None).unwrap());
    assert!(peak < as_tokens + 4 * text.len(), "{peak} bytes to paste {as_tokens} bytes of tokens");
    assert!(undo.estimated_bytes() < 4 * text.len(), "{} bytes to undo", undo.estimated_bytes());
    let all = |d: &Document| d.plain_text_range(d.min_cursor(), d.tokens().len());
    assert_eq!(all(&d), text);
    // Undo and Redo of both steps: no list of the tokens that go, and room only for those
    // that come.
    let mut none = None;
    for (step, empty) in [(0, true), (0, false), (1, true), (1, false)] {
        let (done, peak) = allocated::peak(|| match step {
            0 => undo.undo(&mut d, &mut none),
            _ => undo.redo(&mut d, &mut none),
        });
        assert!(done && all(&d).is_empty() == empty && (empty || all(&d) == text));
        let most = if empty { 4 * text.len() } else { as_tokens + 4 * text.len() };
        assert!(peak < most, "{peak} bytes to undo or redo {as_tokens} bytes of tokens");
    }
}

/// Text from the clipboard goes in as a list of tokens does: the same document, caret and undo
/// step, wherever it is pasted.
#[test]
fn pasting_copied_text_equals_inserting_its_tokens() {
    let fixtures = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures"));
    let mut paths: Vec<_> = std::fs::read_dir(fixtures).unwrap().flatten().map(|e| e.path()).collect();
    paths.sort();
    let mut seed = 11u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) as usize % n.max(1)
    };
    let pieces = [
        Token::Char('a'),
        Token::Char(' '),
        Token::Char('\u{e9}'),
        Token::HardReturn,
        Token::Tab,
        Token::HardSpace,
        Token::AttrOn(Attribute::Bold),
        Token::AttrOff(Attribute::Bold),
        Token::HardPage,
        Token::SoftReturn,
    ];
    let (mut docs, mut checks) = (0, 0);
    for path in paths {
        let Ok(original) = Document::from_wpd_bytes(&std::fs::read(&path).unwrap()) else { continue };
        docs += 1;
        for _ in 0..40 {
            let tokens: Vec<Token> = (0..next(12) + 1).map(|_| pieces[next(pieces.len())].clone()).collect();
            let copied: wp_core::CopiedText = tokens.iter().cloned().collect();
            let at = next(original.tokens().len() + 1);
            let (mut a, mut b) = (original.clone(), original.clone());
            for (d, as_text) in [(&mut a, true), (&mut b, false)] {
                d.set_cursor(at);
                d.begin_undo_capture();
                // Twice, so that the second insertion joins the first in the undo step.
                for _ in 0..2 {
                    match as_text {
                        true => d.insert_copied_from(original.wpd_prefix(), &copied),
                        false => d.insert_tokens_from(original.wpd_prefix(), &tokens),
                    }
                }
            }
            let name = path.file_name().unwrap().to_string_lossy();
            assert_eq!(a.finish_undo_capture(None, None), b.finish_undo_capture(None, None), "{name} at {at}");
            assert!(a.tokens() == b.tokens() && a.cursor() == b.cursor(), "{name} at {at}: {tokens:?}");
            assert!(a.to_wpd_bytes() == b.to_wpd_bytes(), "{name} at {at}");
            checks += 1;
        }
    }
    assert!(docs > 10 && checks > 400, "{docs} documents");
}

/// A deletion that does not give its tokens back leaves the same document, caret and undo step
/// as one that does, and Undo and Redo of either give the same documents again.
#[test]
fn deleting_quietly_equals_deleting_with_the_tokens_given_back() {
    let fixtures = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures"));
    let mut paths: Vec<_> = std::fs::read_dir(fixtures).unwrap().flatten().map(|e| e.path()).collect();
    paths.sort();
    let mut seed = 23u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) as usize % n.max(1)
    };
    let (mut docs, mut checks) = (0, 0);
    for path in paths {
        let Ok(original) = Document::from_wpd_bytes(&std::fs::read(&path).unwrap()) else { continue };
        docs += 1;
        let len = original.tokens().len();
        for round in 0..60 {
            let lo = next(len + 1);
            let hi = match round % 3 {
                0 => len,
                1 => (lo + next(40)).min(len),
                _ => lo + next(len + 1 - lo),
            };
            let (mut a, mut b) = (original.clone(), original.clone());
            a.begin_undo_capture();
            b.begin_undo_capture();
            a.delete_range_quietly(lo, hi);
            b.delete_range(lo, hi);
            let name = path.file_name().unwrap().to_string_lossy();
            let (step, other) = (a.finish_undo_capture(None, None), b.finish_undo_capture(None, None));
            assert_eq!(step, other, "{name} {lo}..{hi}");
            assert!(a.tokens() == b.tokens() && a.cursor() == b.cursor(), "{name} {lo}..{hi}");
            assert!(a.to_wpd_bytes() == b.to_wpd_bytes(), "{name} {lo}..{hi}");
            let Some(step) = step else { continue };
            let mut undo = wp_core::UndoLog::default();
            undo.push(step);
            let mut none = None;
            assert!(undo.undo(&mut a, &mut none), "{name} {lo}..{hi}");
            assert!(a.tokens() == original.tokens(), "{name} {lo}..{hi}: undo");
            assert!(undo.redo(&mut a, &mut none), "{name} {lo}..{hi}");
            assert!(a.tokens() == b.tokens(), "{name} {lo}..{hi}: redo");
            checks += 1;
        }
    }
    assert!(docs > 10 && checks > 400, "{docs} documents, {checks} checks");
}

/// The page settings come from the codes in front of the first text, however these came there.
#[test]
fn page_settings_follow_every_edit_of_the_first_codes() {
    use wp_core::units::Wpu;
    let mut seed = 7u32;
    let mut next = |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % n
    };
    for _ in 0..300 {
        let mut d = Document::new();
        for _ in 0..12 {
            let len = d.tokens().len();
            d.set_cursor(next(len as u32 + 1) as usize);
            match next(9) {
                0 => d.insert_token(Token::MarginLeft(Wpu(1200))),
                1 => d.insert_token(Token::MarginLeft(Wpu(600 + next(5) as i32))),
                2 => d.insert_paper_size(Wpu(6000 + next(2) as i32), Wpu(7000)),
                3 => d.insert_str("ab"),
                4 => drop(d.delete_backward()),
                5 => drop(d.delete_range(next(4) as usize, 2 + next(6) as usize)),
                6 => d.insert_tokens(&[Token::AttrOn(Attribute::Bold), Token::MarginTop(Wpu(900)), Token::Char('x')]),
                _ => d.insert_token(Token::AttrOn(Attribute::Italic)),
            }
            let mut fresh = Document::new();
            fresh.insert_tokens(&d.tokens().iter().cloned().collect::<Vec<_>>());
            assert_eq!(d.page(), fresh.page(), "{:?}", d.tokens().iter().collect::<Vec<_>>());
        }
    }
}

/// Each of these codes used to be read again for each that followed: minutes instead of a moment.
#[test]
fn html_with_many_tags_in_front_of_its_text() {
    let html = format!("<html><body>{}{}text", "<b>x</b>y".repeat(40_000), "<i><u>".repeat(40_000));
    let d = wp_core::convert::import_html(html.as_bytes());
    assert_eq!(d.plain_text(), format!("{}text", "xy".repeat(40_000)));
    assert!(d.tokens().len() >= 160_004, "{}", d.tokens().len());
}

/// A code of 24 bytes is one token. Room for a token a byte let files of some MiB run out of memory.
#[test]
fn a_file_full_of_long_codes_is_read_in_little_memory() {
    let mut d = Document::new();
    let code = wp_core::codes::RawVariableFunction::new(0xE0, 0x10, vec![0; 17]);
    d.insert_tokens(&vec![Token::RawVariable(code); 50_000]);
    let bytes = d.to_wpd_bytes();
    assert!(bytes.len() > 50_000 * 24);
    let (read, peak) = allocated::peak(|| Document::from_wpd_bytes(&bytes).unwrap());
    assert!(read.tokens().len() >= 50_000);
    assert!(peak < 8 * bytes.len(), "{peak} bytes to read {}", bytes.len());
}
