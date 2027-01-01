//! Random edits in aligned text, headings and the heading WP saves without end codes: every edit
//! can be taken back to the same bytes, what is saved opens with the same codes, and the
//! end codes of styles stand where WP 8.1 puts them.
//!
//! `WE_EDIT_SESSIONS` (default 250) and `WE_EDIT_SEED` (default 1) choose the sessions.

use wp_core::codes::StyleMarkerKind as K;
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

const ATTRS: [Attribute; 4] = [Attribute::Bold, Attribute::Underline, Attribute::Large, Attribute::VeryLarge];

fn edit(doc: &mut Document, op: usize, arg: usize, clip: &mut Vec<Token>) {
    let len = doc.tokens().len();
    let other = (arg * 7 + 3) % (len + 1);
    let dots = arg % 2 == 1;
    match op {
        0..=2 => doc.insert_str(["a", "1.5", "two words"][arg % 3]),
        3 | 4 => doc.insert_token(Token::HardReturn),
        5 => doc.insert_tab_action(TabAction::CenterOnMargins { dot_leader: false }),
        6 => doc.insert_tab_action(TabAction::FlushRight { dot_leader: false }),
        7 => doc.insert_tab_action(TabAction::DecimalTab { dot_leader: dots }),
        8 => doc.insert_tab_action(TabAction::RightTab { dot_leader: dots }),
        9 | 10 => {
            let layout = layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default());
            doc.press_tab_key(TabKeyPlace::of(doc, &layout));
        }
        11 => drop(doc.delete_backward()),
        12 => drop(doc.delete_forward()),
        13 if step_to_letter(doc, dots) => drop(if dots { doc.delete_forward() } else { doc.delete_backward() }),
        14 => drop(doc.delete_range(doc.cursor(), other)),
        15 => *clip = doc.tokens_range(doc.cursor(), other),
        16 | 17 => doc.insert_tokens(clip),
        18 => doc.toggle_attribute(ATTRS[arg % 4]),
        19 => doc.toggle_attribute_over(ATTRS[arg % 4], doc.cursor(), other),
        20 => {
            let pid = doc.ensure_builtin_heading_style(1 + (arg % 5) as u8);
            let (lo, hi) = doc.line_token_bounds(doc.cursor());
            doc.apply_style_to_range(pid, lo, hi);
        }
        21 => {
            let at = doc.cursor();
            doc.switch_in_automatic_style(ATTRS[arg % 4], at, at);
        }
        22 => doc.insert_token(Token::RawSingleByte(0x89)),
        23 => doc.insert_justification([Justification::Left, Justification::Center, Justification::Full][arg % 3]),
        24 => doc.insert_decimal_align_char(if dots { ',' } else { '.' }),
        25 => doc.insert_token(Token::HardPage),
        26 => drop(doc.replace_all(["a", "5", "o", "."][arg % 4], ["", "x", "1.2"][arg % 3], FindOptions::default())),
        _ => {}
    }
}

/// Whether the Hard Return of each paragraph with a style stands in its end codes, and no start or
/// end is without its other half but the start of the last paragraph.
fn styles_are_whole(doc: &Document) -> Result<(), String> {
    let (mut open, mut in_end) = (false, false);
    let mut held = false;
    let mut marks = 0i32;
    for (i, t) in doc.tokens().iter().enumerate() {
        if let Token::RawVariable(v) = t {
            // The contents mark of a heading has its other half in the end codes.
            marks += i32::from((v.group, v.subgroup) == (0xD4, 0x0A)) - i32::from((v.group, v.subgroup) == (0xD4, 0x0B));
            if !(0..=1).contains(&marks) {
                return Err(format!("{i}: half of a contents mark"));
            }
        }
        match t {
            Token::RawVariable(v) => match v.style_marker().map(|m| m.0) {
                Some(K::ParaBeginOn1) if open => return Err(format!("{i}: a style starts in a style")),
                Some(K::ParaBeginOn1) => open = true,
                Some(K::ParaEndOn) if !open => return Err(format!("{i}: an end without a start")),
                Some(K::ParaEndOn) => (open, in_end, held) = (false, true, false),
                Some(K::ParaEndOff) => in_end = false,
                _ => {}
            },
            t if t.is_paragraph_end() && open => return Err(format!("{i}: a style goes over a paragraph end")),
            t if t.is_paragraph_end() && in_end && held => return Err(format!("{i}: two returns in end codes")),
            t if t.is_paragraph_end() => held = in_end,
            _ => {}
        }
    }
    Ok(())
}

/// The file of `doc` after a cursor key. Straight after a letter it can lack one `0x88`
/// (docs/re/18, "A letter typed last").
fn saved_later(doc: &Document) -> Vec<u8> {
    let mut doc = doc.clone();
    doc.set_cursor(0);
    doc.to_wpd_bytes()
}

#[test]
fn random_edits_can_be_undone_and_saved() {
    let env = |name: &str, default| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
    let (sessions, seed) = (env("WE_EDIT_SESSIONS", 250u64), env("WE_EDIT_SEED", 1u64));
    for session in 0..sessions {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (session + 1).wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
        let mut doc = Document::new();
        doc.insert_str("plain\nheading\nlast one");
        doc.ensure_initial_codes();
        for (word, level) in [("heading", 1 + rng.below(5) as u8), ("last", 1 + rng.below(5) as u8)] {
            let at = doc.find_text(word, 0, FindOptions::default()).unwrap().0;
            let pid = doc.ensure_builtin_heading_style(level);
            doc.apply_style_to_range(pid, at, at);
        }
        if session % 2 == 0 {
            // As WP saves the heading that is typed last.
            let mut bytes = doc.to_wpd_bytes();
            bytes.truncate(bytes.windows(2).rposition(|w| w == [0xDD, 0x08]).unwrap());
            let len = (bytes.len() as u32).to_le_bytes();
            bytes[20..24].copy_from_slice(&len);
            doc = Document::from_wpd_bytes(&bytes).unwrap();
        }
        let mut clip = Vec::new();
        let mut trace = Vec::new();
        for _ in 0..40 {
            doc.set_cursor(rng.below(doc.tokens().len() + 1));
            let (op, arg) = (rng.below(27), rng.below(100));
            trace.push((op, arg, doc.cursor()));
            let before = saved_later(&doc);
            doc.begin_undo_capture();
            edit(&mut doc, op, arg, &mut clip);
            let after = saved_later(&doc);
            let entry = doc.finish_undo_capture(None, None);
            let fail = |what: &str| panic!("session {session} (seed {seed}): {what}\n{trace:?}\n{}", doc.reveal_codes_string());
            if let Some(entry) = entry {
                let mut back = doc.clone();
                back.apply_undo(&entry);
                if saved_later(&back) != before {
                    fail("undo gives other bytes");
                }
                back.apply_redo(&entry);
                if saved_later(&back) != after {
                    fail("redo gives other bytes");
                }
            } else if after != before {
                fail("a change without an undo entry");
            }
            if let Err(e) = styles_are_whole(&doc) {
                fail(&e);
            }
            let saved = doc.to_wpd_bytes();
            let opened = Document::from_wpd_bytes(&saved).unwrap();
            if opened.to_wpd_bytes() != saved {
                fail("the saved file changes when it is opened and saved");
            }
            if opened.plain_text() != doc.plain_text() {
                fail("the saved file has another text");
            }
        }
        layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    }
}
