//! Random edits keep attribute codes in pairs and leave the codes of styles alone.
//!
//! The check looks only at the codes that belong to the text. The codes a paragraph style brings
//! with it are compared with the style's own, so they cannot be mistaken for unpaired ones.
//!
//! `WE_ATTR_SESSIONS` (default 300) and `WE_ATTR_SEED` (default 1) choose the sessions,
//! `WE_ATTR_OPS` (default 60) their length. `WE_ATTR_PASTE=0` leaves out copy and paste,
//! `WE_ATTR_ONLY` runs one session and `WE_ATTR_TRACE=1` prints every step of a failing one.

use wp_core::codes::StyleMarkerKind as K;
use wp_core::{Attribute, Document, Token};

const ATTRS: [Attribute; 5] =
    [Attribute::Bold, Attribute::Italic, Attribute::Underline, Attribute::Large, Attribute::Redline];

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn opens(kind: K) -> bool {
    matches!(kind, K::ParaBeginOn1 | K::ParaBeginOn2 | K::ParaEndOn | K::CharBeginOn | K::CharEndOn | K::OpenOn)
}

/// What is wrong with the attribute codes of `doc`, if anything.
///
/// Pairs may be nested and may reach over paragraphs, as in WP. Wrong are: an Off code without an
/// On code before it, an attribute that is still on at the end, and style codes that differ from
/// the style's own, and two paragraph styles in one paragraph.
fn problem(doc: &Document) -> Option<String> {
    let (mut hidden, mut in_codes) = (0usize, false);
    let mut depth = [0usize; 32];
    let mut in_style = false;
    let mut styles_in_paragraph = 0usize;
    let mut block = String::new();
    for (i, t) in doc.tokens().iter().enumerate() {
        if t.is_paragraph_end() && hidden == 0 {
            styles_in_paragraph = 0;
        }
        if let Token::RawFixed { code: 0xF1, payload } = t {
            match payload.first() {
                Some(0) => hidden += 1,
                Some(1) => hidden = hidden.saturating_sub(1),
                _ => {}
            }
            continue;
        }
        if hidden > 0 {
            continue;
        }
        if let Token::RawVariable(v) = t {
            if let Some((kind, _)) = v.style_marker() {
                match kind {
                    K::ParaBeginOn1 => {
                        if in_style {
                            return Some(format!("token {i}: a paragraph style starts inside another"));
                        }
                        in_style = true;
                        // As in every file of WP: after a join the second style is gone.
                        styles_in_paragraph += 1;
                        if styles_in_paragraph > 1 {
                            return Some(format!("token {i}: a second paragraph style in one paragraph"));
                        }
                    }
                    K::ParaBeginOff1 | K::ParaBeginOff2 => {
                        if !pristine(true).contains(&block) {
                            return Some(format!("token {i}: begin codes of a style changed: {block:?}"));
                        }
                    }
                    K::ParaEndOn if !in_style => {
                        return Some(format!("token {i}: a paragraph style ends that did not start"));
                    }
                    K::ParaEndOff => {
                        in_style = false;
                        if !pristine(false).contains(&block) {
                            return Some(format!("token {i}: end codes of a style changed: {block:?}"));
                        }
                    }
                    _ => {}
                }
                block.clear();
                in_codes = opens(kind);
                continue;
            }
        }
        let (attr, on) = match t {
            Token::AttrOn(a) => (*a, true),
            Token::AttrOff(a) => (*a, false),
            _ => continue,
        };
        if in_codes {
            block.push_str(&format!("{}{:?};", if on { '+' } else { '-' }, attr));
        }
        let slot = attr.to_wpd_code() as usize;
        if on {
            depth[slot] += 1;
        } else if depth[slot] == 0 {
            return Some(format!("token {i}: {attr:?} Off without On"));
        } else {
            depth[slot] -= 1;
        }
    }
    if let Some(a) = depth.iter().position(|&n| n > 0) {
        return Some(format!("attribute {a} is never switched off"));
    }
    if in_style {
        return Some("a paragraph style never ends".into());
    }
    None
}

fn pristine(begin: bool) -> &'static [String] {
    use std::sync::OnceLock;
    static SETS: OnceLock<(Vec<String>, Vec<String>)> = OnceLock::new();
    let sets = SETS.get_or_init(|| {
        let (mut begins, mut ends) = (vec![String::new()], vec![String::new()]);
        for level in 1..=2 {
            let mut doc = Document::new();
            doc.insert_str("x");
            let start = doc.ensure_initial_codes();
            let pid = doc.ensure_builtin_heading_style(level);
            let len = doc.tokens().len();
            doc.apply_style_to_range(pid, doc.min_cursor() + start, len);
            let (mut block, mut inside) = (String::new(), false);
            for t in doc.tokens().iter() {
                match t {
                    Token::RawVariable(v) if v.style_marker().is_some() => {
                        match v.style_marker().unwrap().0 {
                            K::ParaBeginOff1 | K::ParaBeginOff2 => begins.push(std::mem::take(&mut block)),
                            K::ParaEndOff => ends.push(std::mem::take(&mut block)),
                            kind => inside = opens(kind),
                        }
                        if !opens(v.style_marker().unwrap().0) {
                            inside = false;
                        }
                    }
                    Token::AttrOn(a) if inside => block.push_str(&format!("+{a:?};")),
                    Token::AttrOff(a) if inside => block.push_str(&format!("-{a:?};")),
                    _ => {}
                }
            }
        }
        (begins, ends)
    });
    if begin { &sets.0 } else { &sets.1 }
}

/// The document in short: `+b`/`-b` attribute codes, `{`..`}` begin and `<`..`>` end codes of a
/// paragraph style, `/` a paragraph end, `#` any other code.
fn compact(doc: &Document) -> String {
    let mut out = String::new();
    for t in doc.tokens().iter() {
        match t {
            Token::Char(c) => out.push(*c),
            Token::AttrOn(a) => out.push_str(&format!("+{}", &format!("{a:?}")[..1].to_lowercase())),
            Token::AttrOff(a) => out.push_str(&format!("-{}", &format!("{a:?}")[..1].to_lowercase())),
            Token::RawVariable(v) if v.style_marker().is_some() => out.push(match v.style_marker().unwrap().0 {
                K::ParaBeginOn1 => '{',
                K::ParaBeginOff1 | K::ParaBeginOff2 => '}',
                K::ParaBeginOn2 => '{',
                K::ParaEndOn => '<',
                K::ParaEndOff => '>',
                _ => '#',
            }),
            t if t.is_paragraph_end() => out.push('/'),
            _ => out.push('#'),
        }
    }
    out
}

#[derive(Debug, Clone)]
enum Op {
    Type(&'static str),
    Toggle(usize),
    ToggleOver(usize, usize, usize),
    Return,
    Backspace,
    Delete,
    DeleteRange(usize, usize),
    Move(usize),
    Heading(u8),
    Footnote,
    CopyPaste(usize, usize, usize),
}

fn random_op(rng: &mut Rng, len: usize) -> Op {
    let pos = |rng: &mut Rng| rng.below(len + 1);
    match rng.below(100) {
        0..=21 => Op::Type(["x", "word ", "Zq", " "][rng.below(4)]),
        22..=33 => Op::Toggle(rng.below(ATTRS.len())),
        34..=41 => Op::ToggleOver(rng.below(ATTRS.len()), pos(rng), pos(rng)),
        42..=49 => Op::Return,
        50..=56 => Op::Backspace,
        57..=63 => Op::Delete,
        64..=68 => Op::DeleteRange(pos(rng), pos(rng)),
        69..=86 => Op::Move(rng.below(10)),
        87..=92 => Op::Heading(1 + rng.below(2) as u8),
        93..=95 => Op::Footnote,
        _ if env("WE_ATTR_PASTE", 1) == 0 => Op::Move(rng.below(10)),
        _ => Op::CopyPaste(pos(rng), pos(rng), pos(rng)),
    }
}

fn apply(doc: &mut Document, op: &Op) {
    match op {
        Op::Type(text) => doc.insert_str(text),
        Op::Toggle(a) => doc.toggle_attribute(ATTRS[*a]),
        Op::ToggleOver(a, lo, hi) => doc.toggle_attribute_over(ATTRS[*a], *lo, *hi),
        Op::Return => doc.insert_str("\n"),
        Op::Backspace => drop(doc.delete_backward()),
        Op::Delete => drop(doc.delete_forward()),
        Op::DeleteRange(lo, hi) => drop(doc.delete_range(*lo, *hi)),
        Op::Move(how) => match how {
            0 => drop(doc.move_cursor_left()),
            1 => drop(doc.move_cursor_right()),
            2 => drop(doc.move_cursor_up()),
            3 => drop(doc.move_cursor_down()),
            4 => doc.move_cursor_line_start(),
            5 => doc.move_cursor_line_end(),
            6 => doc.move_cursor_doc_start(),
            7 => doc.move_cursor_doc_end(),
            8 => drop(doc.move_cursor_word_left()),
            _ => drop(doc.move_cursor_word_right()),
        },
        Op::Heading(level) => {
            let shift = doc.ensure_initial_codes();
            let pid = doc.ensure_builtin_heading_style(*level);
            let at = doc.cursor() + shift;
            doc.apply_style_to_range(pid, at, at);
        }
        Op::Footnote => drop(doc.insert_footnote(&[Token::Char('f'), Token::Char('n')])),
        Op::CopyPaste(lo, hi, to) => {
            let copied = doc.tokens_range(*lo, *hi);
            if env("WE_ATTR_TRACE", 0) == 1 {
                let mut d = Document::new();
                d.insert_tokens(&copied);
                eprintln!("      copied: {}", compact(&d));
            }
            doc.set_cursor(*to);
            doc.insert_tokens(&copied);
        }
    }
}

fn start() -> Document {
    let mut doc = Document::new();
    doc.insert_str("Alpha beta gamma\nSecond paragraph here");
    doc
}

/// Runs `ops`; the index of the first operation after which something is wrong.
fn first_failure(ops: &[Op]) -> Option<(usize, String)> {
    let mut doc = start();
    for (k, op) in ops.iter().enumerate() {
        apply(&mut doc, op);
        if let Some(what) = problem(&doc) {
            return Some((k, what));
        }
    }
    // Saving and opening again must give the same codes.
    let bytes = doc.to_wpd_bytes();
    let again = Document::from_wpd_bytes(&bytes).expect("the saved file opens");
    let initial = "[Open Style: InitialStyle]";
    let (a, b) = (doc.reveal_codes_string(), again.reveal_codes_string());
    if a.replacen(initial, "", 1) != b.replacen(initial, "", 1) {
        return Some((ops.len(), format!("saving changed the codes:\n {a}\n {b}")));
    }
    problem(&again).map(|what| (ops.len(), format!("after saving: {what}")))
}

#[test]
fn random_edits_keep_attribute_codes_paired() {
    let sessions = env("WE_ATTR_SESSIONS", 300);
    let seed = env("WE_ATTR_SEED", 1);
    let n_ops = env("WE_ATTR_OPS", 60) as usize;
    let mut failures = Vec::new();
    let only = env("WE_ATTR_ONLY", u64::MAX);
    for s in (0..sessions).filter(|&s| only == u64::MAX || s == only) {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (seed * 1_000_003 + s).wrapping_mul(0x2545_F491_4F6C_DD1D) | 1);
        let mut doc = start();
        let mut ops = Vec::with_capacity(n_ops);
        for _ in 0..n_ops {
            let op = random_op(&mut rng, doc.tokens().len());
            apply(&mut doc, &op);
            ops.push(op);
        }
        let Some((at, _)) = first_failure(&ops) else { continue };
        // Shrink: drop every operation that is not needed for a failure.
        let mut ops: Vec<Op> = ops[..(at + 1).min(ops.len())].to_vec();
        let mut k = 0;
        while k < ops.len() {
            let mut fewer = ops.clone();
            fewer.remove(k);
            if first_failure(&fewer).is_some() {
                ops = fewer;
            } else {
                k += 1;
            }
        }
        let what = first_failure(&ops).map(|f| f.1).unwrap_or_default();
        let mut doc = start();
        let mut trace = format!("\n    {ops:?}");
        for (k, op) in ops.iter().enumerate() {
            apply(&mut doc, op);
            if k + 3 >= ops.len() || env("WE_ATTR_TRACE", 0) == 1 {
                trace.push_str(&format!("\n    {op:?} -> {} (cursor {})", compact(&doc), doc.cursor()));
            }
        }
        failures.push(format!("session {s} (seed {seed}): {what}{trace}"));
        if failures.len() >= 5 {
            break;
        }
    }
    assert!(failures.is_empty(), "{} of {sessions} sessions failed:\n{}", failures.len(), failures.join("\n"));
}
