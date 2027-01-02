//! `Undo` and `Redo` in a macro, with the steps of live WP 8.1 (docs/re/40-tools-menu.md, "Undo").

use crate::document::Document;
use crate::macro_engine::MacroHost;
use crate::Token;

/// A document before a change.
struct State {
    /// The document it belongs to: each open document, and each note or header while the macro is
    /// inside of it, is undone by itself.
    of: u64,
    doc: Document,
}

/// The states that are kept together have no more codes than this, but for the last one.
const MOST_TOKENS: usize = 8_000_000;

#[derive(Default)]
pub(crate) struct MacroUndo {
    before: Vec<State>,
    undone: Vec<State>,
    last: Last,
}

/// What the command before did: some commands go on with its step.
#[derive(Default, Clone, Copy, PartialEq)]
enum Last {
    /// A move, a code, or nothing yet.
    #[default]
    Other,
    /// Text, line ends, hyphens and the like, one behind the other. `open`: attributes switched on
    /// in it and not yet off; `fresh`: it ends with a line end, or a tab goes on with it.
    Insert { open: usize, fresh: bool },
    /// Letters or words, one beside the other.
    Delete,
    /// Attributes of a block.
    Attributes,
}

/// How things stood before a command, see [`MacroUndo::settle`].
pub(crate) struct Mark {
    /// The command is `Undo` or `Redo` itself.
    steps: bool,
    states: usize,
    last: Last,
    revision: (u64, u64),
}

fn revision(host: &dyn MacroHost) -> (u64, u64) {
    (host.document().doc_id(), host.document().revision())
}

/// Commands whose text or code joins what was typed in front of it.
const JOINS: &[&str] = &[
    "type", "typechar", "hardreturn", "hardspace", "hardhyphen", "softhyphen", "hardpagebreak", "center", "linecenter", "flushright",
    "lineflushright", "indent", "paragraphindent", "hyphenationsoftreturn",
];

impl MacroUndo {
    /// Keep the document as it is before `name` changes it.
    pub fn keep(&mut self, name: &str, host: &dyn MacroHost) -> Mark {
        let name = name.to_ascii_lowercase();
        let steps = matches!(&name[..], "undo" | "redo");
        let mark = Mark { steps, states: self.before.len(), last: self.last, revision: revision(host) };
        if steps {
            return mark;
        }
        let block = host.selection_anchor().is_some_and(|a| a != host.document().cursor());
        let (same_step, next) = if name.starts_with("pos") || name.starts_with("select") && name != "selectdelete" {
            (true, Last::Other)
        } else if name.starts_with("attribute") || matches!(&name[..], "bold" | "italic" | "underline") {
            match self.last {
                _ if block => (self.last == Last::Attributes, Last::Attributes),
                Last::Insert { open, .. } if name.ends_with("on") || (name.ends_with("toggle") && open == 0) => {
                    (true, Last::Insert { open: open + 1, fresh: false })
                }
                Last::Insert { open: open @ 1.., .. } => (true, Last::Insert { open: open - 1, fresh: false }),
                // An attribute by itself is no step; what is typed next begins one.
                _ => (true, Last::Other),
            }
        } else if JOINS.contains(&&name[..]) {
            let open = if let Last::Insert { open, .. } = self.last { open } else { 0 };
            (matches!(self.last, Last::Insert { .. }) && !block, Last::Insert { open, fresh: name == "hardreturn" })
        } else if name == "tab" {
            // A tab is a step of its own, but not at the start of a line that was typed just before.
            match self.last {
                Last::Insert { open, fresh: true } if !block => (true, Last::Insert { open, fresh: false }),
                _ => (false, Last::Other),
            }
        } else if name.starts_with("delete") {
            (self.last == Last::Delete && !block, Last::Delete)
        } else {
            (false, Last::Other)
        };
        if !same_step {
            self.push(host);
        }
        self.last = next;
        mark
    }

    /// Forget what was kept if the command has changed nothing.
    pub fn settle(&mut self, mark: Mark, host: &dyn MacroHost) {
        if mark.steps || self.before.len() <= mark.states {
            return;
        }
        if revision(host) == mark.revision {
            self.before.truncate(mark.states);
            self.last = mark.last;
        } else {
            self.undone.clear();
        }
    }

    fn push(&mut self, host: &dyn MacroHost) {
        self.before.push(State { of: host.document().doc_id(), doc: host.document().clone() });
        let mut left = MOST_TOKENS;
        let kept = self.before.iter().rev().take(100).take_while(|s| {
            let fits = left > 0;
            left = left.saturating_sub(s.doc.tokens().len());
            fits
        });
        let over = self.before.len() - kept.count();
        self.before.drain(..over);
    }

    /// Take the last change back, or do it again. `false` if there is none; live WP shows a message then.
    pub fn step(&mut self, back: bool, host: &mut dyn MacroHost) -> bool {
        self.last = Last::Other;
        let (from, to) = if back { (&mut self.before, &mut self.undone) } else { (&mut self.undone, &mut self.before) };
        let of = host.document().doc_id();
        let Some(at) = from.iter().rposition(|s| s.of == of) else { return false };
        let state = from.remove(at);
        to.push(State { of, doc: host.document().clone() });
        host.set_selection_anchor(None);
        let doc = host.document_mut();
        doc.go_back_to(&state.doc);
        // Attribute codes with nothing between them go too.
        while let (Some(Token::AttrOn(on)), Some(Token::AttrOff(off))) = (doc.cursor().checked_sub(1).and_then(|i| doc.tokens().get(i)), doc.tokens().get(doc.cursor())) {
            if on != off {
                break;
            }
            doc.delete_range(doc.cursor() - 1, doc.cursor() + 1);
        }
        true
    }
}
