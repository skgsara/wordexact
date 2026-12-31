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
