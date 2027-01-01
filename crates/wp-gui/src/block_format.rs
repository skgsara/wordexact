//! Font, justification and line spacing for selected text: what stands behind the block keeps the
//! format it had. WP does the same with paired codes around the block; wordexact writes the new
//! code in front of it and the old one behind it.

use crate::state::AppState;
use wp_core::{Document, Justification, Token};

/// A font: face and size in 1/50 point.
pub(crate) type Font = (String, u32);

/// Take away the codes `is` names between two tokens. Returns the new end.
fn remove_codes(doc: &mut Document, lo: usize, hi: usize, is: impl Fn(&wp_core::RawVariableFunction) -> bool) -> usize {
    let old: Vec<usize> =
        (lo..hi).filter(|&i| matches!(doc.tokens().get(i), Some(Token::RawVariable(rv)) if is(rv))).collect();
    for &at in old.iter().rev() {
        doc.remove_code(at);
    }
    hi - old.len()
}

/// How many tokens `put` inserts at `at`.
fn put_at(doc: &mut Document, at: usize, put: impl FnOnce(&mut Document)) -> usize {
    let before = doc.tokens().len();
    doc.set_cursor(at);
    put(doc);
    doc.tokens().len().saturating_sub(before)
}

/// Give the tokens from `lo` to `hi` a face, a size or both; `behind` is the font of what follows.
/// Returns where the block stands now.
pub(crate) fn set_font(
    doc: &mut Document,
    (face, size): (Option<&str>, Option<u32>),
    behind: &Font,
    lo: usize,
    hi: usize,
) -> (usize, usize) {
    // The first packet of a new document brings its initial style with it.
    let first = doc.min_cursor();
    if let Some(face) = face {
        doc.font_packet_for(face);
    }
    let moved = doc.min_cursor() - first;
    let (lo, hi) = (lo + moved, hi + moved);
    let hi = remove_codes(doc, lo, hi, |rv| {
        face.is_some() && rv.font_face_pid().is_some() || size.is_some() && rv.font_size_50pt().is_some()
    });
    let put = |doc: &mut Document, face: Option<&str>, size: Option<u32>| match (face, size) {
        (Some(face), size) => {
            doc.insert_font_face(face, size);
        }
        (None, Some(size)) => doc.insert_font_size(size),
        (None, None) => {}
    };
    put_at(doc, hi, |doc| put(doc, face.map(|_| behind.0.as_str()), size.map(|_| behind.1)));
    let front = put_at(doc, lo, |doc| put(doc, face, size));
    (lo + front, hi + front)
}

/// The colour a code gives the text at `at`.
pub(crate) fn color_at(doc: &Document, at: usize) -> [u8; 3] {
    let code = (0..at.min(doc.tokens().len())).rev().find_map(|i| match &doc.tokens()[i] {
        Token::RawVariable(rv) => rv.text_color_rgb(),
        _ => None,
    });
    code.unwrap_or_default()
}

/// As [`set_font`], for the colour of text.
pub(crate) fn set_color(doc: &mut Document, rgb: [u8; 3], behind: [u8; 3], lo: usize, hi: usize) -> (usize, usize) {
    let hi = remove_codes(doc, lo, hi, |rv| rv.text_color_rgb().is_some());
    put_at(doc, hi, |doc| doc.insert_text_color(behind[0], behind[1], behind[2]));
    let front = put_at(doc, lo, |doc| doc.insert_text_color(rgb[0], rgb[1], rgb[2]));
    (lo + front, hi + front)
}

/// The paragraphs of a block: from the start of the first to behind the end of the last.
fn paragraphs(doc: &Document, lo: usize, hi: usize) -> (usize, usize) {
    let tokens = doc.tokens();
    let start = (0..lo).rev().find(|&i| tokens[i].is_paragraph_end()).map_or(0, |i| i + 1).max(doc.min_cursor());
    let last = hi.max(lo + 1) - 1;
    let end = (last..tokens.len()).find(|&i| tokens[i].is_paragraph_end()).map_or(tokens.len(), |i| i + 1);
    (start, end)
}

impl AppState {
    /// The font in force at a token, as laid out.
    fn font_at(&self, at: usize) -> Font {
        match self.format_at(at) {
            Some(f) => (f.family().to_string(), f.size_50pt()),
            None => self.initial_font(),
        }
    }

    /// Change the font of the selected text, which stays selected, or of what is typed next.
    pub(crate) fn change_font(&mut self, face: Option<&str>, size: Option<u32>) {
        let block = self.normalized_selection().map(|(lo, hi)| (lo, hi, self.font_at(hi)));
        self.edit_with_undo(|doc, sel| match block {
            Some((lo, hi, behind)) => {
                let (lo, hi) = set_font(doc, (face, size), &behind, lo, hi);
                doc.set_cursor(hi);
                *sel = Some(lo);
            }
            None => match (face, size) {
                (Some(face), size) => {
                    doc.insert_font_face(face, size);
                }
                (None, Some(size)) => doc.insert_font_size(size),
                (None, None) => {}
            },
        });
    }

    /// Run `set` for the selected paragraphs and `restore` behind them, or `set` at the cursor.
    fn change_paragraphs(&mut self, set: impl FnOnce(&mut Document), restore: impl FnOnce(&mut Document, Justification, f64)) {
        let block = self.normalized_selection().map(|(lo, hi)| {
            let (start, end) = paragraphs(self.document(), lo, hi);
            let after = self.format_at(end);
            let spacing = after.as_ref().map_or(1.0, |f| f64::from(f.line_spacing_fp16()) / 65_536.0);
            (start, end, hi, after.map_or(Justification::Left, |f| f.justification()), spacing)
        });
        self.edit_with_undo(|doc, sel| {
            let Some((start, end, hi, just, spacing)) = block else { return set(doc) };
            if end < doc.tokens().len() {
                put_at(doc, end, |doc| restore(doc, just, spacing));
            }
            let front = put_at(doc, start, set);
            doc.set_cursor(hi + front);
            *sel = sel.map(|_| start + front);
        });
    }

    pub(crate) fn change_justification(&mut self, just: Justification) {
        self.change_paragraphs(|doc| doc.insert_justification(just), |doc, old, _| doc.insert_justification(old));
    }

    pub(crate) fn change_line_spacing(&mut self, spacing: f64) {
        self.change_paragraphs(|doc| doc.insert_line_spacing(spacing), |doc, _, old| doc.insert_line_spacing(old));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(text: &str, from: usize, to: usize) -> AppState {
        let mut doc = Document::new();
        doc.insert_str(text);
        let mut state = AppState::new(doc, wp_render::RenderConfig::default());
        state.edit_with_undo(|doc, sel| {
            doc.set_cursor(doc.min_cursor() + to);
            *sel = Some(doc.min_cursor() + from);
        });
        state.re_render();
        state
    }

    fn codes(state: &AppState) -> String {
        state.document().reveal_codes_string()
    }

    #[test]
    fn a_font_chosen_for_a_block_keeps_its_text_and_what_follows() {
        let mut s = state("one two three", 4, 7);
        s.set_font_face_only("Helve-WP");
        assert_eq!(codes(&s), "[Open Style: InitialStyle]one [Font]two[Font] three");
        s.set_font_size_only(18.0);
        let text = codes(&s);
        assert!(text.ends_with("one [Font][Font Size:18pt]two[Font Size:12pt][Font] three"), "{text}");
        assert_eq!(s.font_at(s.document().cursor()), ("Helve-WP".to_string(), 900));
        let end = s.document().tokens().len();
        assert_eq!(s.font_at(end), ("Roman-WP".to_string(), 600));
        s.undo();
        s.undo();
        assert_eq!(codes(&s), "one two three");
    }

    #[test]
    fn the_font_dialog_changes_the_block_alone() {
        let mut s = state("one two three", 4, 7);
        s.apply_font_selection("Helve-WP", 18.0, None, &[wp_core::Attribute::Bold]);
        let end = s.document().tokens().len();
        assert_eq!(s.font_at(end), ("Roman-WP".to_string(), 600));
        assert!(codes(&s).contains("[Bold On]two[Bold Off]"), "{}", codes(&s));
        // The same font again writes nothing.
        let mut s = state("one", 0, 0);
        s.apply_font_selection("Roman-WP", 12.0, None, &[]);
        assert_eq!(codes(&s), "one");
    }

    #[test]
    fn justification_and_spacing_of_selected_paragraphs() {
        let mut s = state("one\ntwo\nthree", 5, 6);
        s.insert_justification(Justification::Center);
        let text = codes(&s);
        assert!(text.starts_with("one[HRt][Just:Center]two[HRt][Just:Left]three"), "{text}");
        let mut s = state("one\ntwo\nthree", 5, 6);
        s.insert_line_spacing(2.0);
        let text = codes(&s);
        assert_eq!(text.replace(|c: char| c == '[', " [").matches("Ln Spacing").count(), 2, "{text}");
        assert!(text.contains("two[HRt]["), "{text}");
    }
}
