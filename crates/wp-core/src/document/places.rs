//! Places in a document that Go To and the Bookmark dialog lead to.

use super::{scan_doc_tables, Document};
use crate::codes::Token;

/// A table and where its cells begin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TablePlace {
    pub name: String,
    /// From its code to behind its end.
    pub start: usize,
    pub end: usize,
    rows: Vec<Vec<(usize, usize)>>,
}

impl TablePlace {
    /// Where the text of a cell such as `B2` begins; of a range, its first cell.
    pub fn cell(&self, name: &str) -> Option<usize> {
        let name = name.split([':', '.']).next()?.trim();
        let letters = name.chars().take_while(char::is_ascii_alphabetic).count();
        let column = name[..letters].bytes().fold(0usize, |n, b| n.saturating_mul(26).saturating_add(usize::from(b.to_ascii_uppercase() - b'A') + 1));
        let row: usize = name[letters..].parse().ok()?;
        let cells = self.rows.get(row.checked_sub(1)?)?;
        let column = column.checked_sub(1)?;
        cells.iter().rev().find(|c| c.0 <= column).map(|c| c.1)
    }
}

impl Document {
    /// The letters of the text that WordPerfect's own formats cannot hold: how many, and the first few different ones.
    pub fn letters_without_a_place(&self) -> (usize, String) {
        let (mut count, mut first) = (0, String::new());
        for t in self.tokens().iter() {
            if let Token::Char(c) = t {
                if !crate::wpd::has_a_place(*c) {
                    count += 1;
                    if first.chars().count() < 12 && !first.contains(*c) {
                        first.push(*c);
                    }
                }
            }
        }
        (count, first)
    }

    /// The tables of the text in order. One without a name has the name WP gives it, `TABLE A` and so on.
    pub fn table_places(&self) -> Vec<TablePlace> {
        let name = |at: usize, n: usize| {
            let define = match self.tokens.get(at) {
                Some(Token::RawVariable(v)) => self.wpd_prefix.as_ref().and_then(|p| p.table_name(v)),
                _ => None,
            };
            define.unwrap_or_else(|| {
                let mut letters = String::new();
                let mut n = n + 1;
                while n > 0 {
                    letters.insert(0, char::from(b'A' + ((n - 1) % 26) as u8));
                    n = (n - 1) / 26;
                }
                format!("TABLE {letters}")
            })
        };
        let cells = |r: &super::ScannedRow| r.cells.iter().map(|c| (c.col_idx, c.body_start)).collect();
        scan_doc_tables(&self.tokens)
            .iter()
            .enumerate()
            .map(|(n, t)| TablePlace {
                name: name(t.table_start, n),
                start: t.table_start,
                end: t.table_end,
                rows: t.rows.iter().map(cells).collect(),
            })
            .collect()
    }

    /// The text between the two ends of a bookmark that holds a selection.
    pub fn bookmark_range(&self, name: &str) -> Option<(usize, usize)> {
        // The code at the end has no name: ends belong to the last selection that is still open.
        let mut open: Vec<(usize, bool)> = Vec::new();
        for (at, _, d) in self.bookmarks().into_iter().filter(|b| b.2.is_selected) {
            if !d.is_selected_end {
                open.push((at, d.name.eq_ignore_ascii_case(name)));
            } else if let Some((start, true)) = open.pop() {
                return Some((start + 1, at));
            }
        }
        None
    }

    /// Give a bookmark another name. Links to it follow.
    pub fn rename_bookmark(&mut self, old: &str, new: &str) -> bool {
        let Some(at) = self.find_bookmark(old) else { return false };
        let cursor = self.cursor;
        let links: Vec<_> = self
            .hyperlinks()
            .into_iter()
            .filter(|l| l.2.target.is_empty() && l.2.bookmark.eq_ignore_ascii_case(old))
            .map(|l| l.0)
            .collect();
        for begin in links.into_iter().rev() {
            self.rename_link(begin, new);
        }
        // Where they are after the links have changed.
        let range = self.bookmark_range(old);
        let at = self.find_bookmark(old).unwrap_or(at);
        self.delete_bookmark(old);
        match range {
            Some((a, b)) => _ = self.insert_selected_bookmark(new, a - 1, b - 1),
            None => {
                self.set_cursor(at);
                self.insert_bookmark(new);
            }
        }
        self.set_cursor(cursor);
        true
    }

    /// Let the link whose first code is at `begin` lead to another bookmark.
    fn rename_link(&mut self, begin: usize, bookmark: &str) {
        let Some(link) = self.hyperlinks().into_iter().find(|l| l.0 == begin) else { return };
        let def = crate::codes::HyperlinkDef { bookmark: bookmark.to_string(), ..link.2 };
        self.replace_link(begin, &def);
    }

    /// Give the text of the link that begins at `begin` another link. The text can have codes in it.
    fn replace_link(&mut self, begin: usize, def: &crate::codes::HyperlinkDef) {
        let text = self.expansion_end(begin).unwrap_or(begin + 1);
        let end_code = |t: &Token| {
            let Token::RawVariable(v) = t else { return false };
            matches!(self.ref_code(v), Some(crate::refs::RefCode::LinkEnd | crate::refs::RefCode::LinkBegin(_)))
        };
        let stop = (text..self.tokens.len()).find(|&i| end_code(&self.tokens[i])).unwrap_or(self.tokens.len());
        self.remove_hyperlink_at(begin);
        self.apply_hyperlink_to_range(def, begin, begin + (stop - text));
    }

    /// Let the link at the cursor lead somewhere else.
    pub fn change_hyperlink_at_cursor(&mut self, def: &crate::codes::HyperlinkDef) -> bool {
        let at = self.cursor;
        let Some(link) = self.hyperlinks().into_iter().find(|l| (l.0..=l.1).contains(&at)) else { return false };
        self.replace_link(link.0, def);
        true
    }

    /// Put a bookmark to the cursor, or around a selection.
    pub fn move_bookmark(&mut self, name: &str, selection: Option<(usize, usize)>) -> bool {
        let end = self.bookmark_range(name).map(|r| r.1);
        let gone = self.bookmarks().into_iter();
        let gone = gone.filter(|b| !b.2.is_quickmark && (b.2.name.eq_ignore_ascii_case(name) || Some(b.0) == end));
        let before = |at: usize, places: &[usize]| at - places.iter().filter(|p| **p < at).count();
        let places: Vec<usize> = gone.map(|b| b.0).collect();
        if places.is_empty() {
            return false;
        }
        let selection = selection.map(|(a, b)| (before(a, &places), before(b, &places)));
        self.delete_bookmark(name);
        match selection {
            Some((a, b)) => _ = self.insert_selected_bookmark(name, a, b),
            None => _ = self.insert_bookmark(name),
        }
        true
    }

    /// Words, sentences and paragraphs as WP 8.1's Document Information counts them: characters without
    /// spaces, and the most words of one sentence.
    pub fn count_text(&self) -> TextCounts {
        let text = self.plain_text();
        let mut out = TextCounts { characters: text.chars().filter(|c| !c.is_whitespace()).count(), ..Default::default() };
        for paragraph in text.split('\n').filter(|p| !p.trim().is_empty()) {
            out.paragraphs += 1;
            let mut words = 0;
            for word in paragraph.split_whitespace() {
                out.words += 1;
                words += 1;
                out.most_words = out.most_words.max(words);
                let word = word.trim_end_matches(['"', '\'', ')', ']', '\u{201D}', '\u{2019}']);
                if word.ends_with(['.', '!', '?']) {
                    out.sentences += 1;
                    words = 0;
                }
            }
            out.sentences += usize::from(words > 0);
        }
        out
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextCounts {
    /// Without spaces.
    pub characters: usize,
    pub words: usize,
    pub sentences: usize,
    pub paragraphs: usize,
    /// In one sentence.
    pub most_words: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The document and the numbers of a capture of WP's Document Information.
    #[test]
    fn text_is_counted_as_in_wp() {
        let mut doc = Document::new();
        doc.insert_str("Aaa bbb.  Ccc ddd? Eee fff! Ggg.\nSecond paragraph with words.\nThird line.");
        let counts = doc.count_text();
        assert_eq!(counts, TextCounts { characters: 60, words: 13, sentences: 6, paragraphs: 3, most_words: 4 });
        // Averages are cut off.
        assert_eq!((counts.characters / counts.words, counts.words / counts.sentences), (4, 2));
    }

    #[test]
    fn bookmarks_are_renamed_and_moved() {
        let mut doc = Document::new();
        doc.insert_str("one two three");
        let min = doc.min_cursor();
        doc.insert_selected_bookmark("mark", min + 4, min + 7);
        assert_eq!(doc.bookmark_range("mark").map(|(a, b)| doc.plain_text_range(a, b)).as_deref(), Some("two"));
        doc.set_cursor(doc.tokens().len());
        doc.insert_hyperlink(&crate::codes::HyperlinkDef { target: String::new(), bookmark: "mark".into() }, "there");
        assert!(doc.rename_bookmark("mark", "other"));
        assert_eq!(doc.bookmark_range("other").map(|(a, b)| doc.plain_text_range(a, b)).as_deref(), Some("two"));
        let links = doc.hyperlinks();
        assert_eq!((links.len(), links[0].2.bookmark.as_str(), links[0].3.as_str()), (1, "other", "there"));
        assert_eq!(doc.find_bookmark("mark"), None);
        doc.set_cursor(doc.min_cursor());
        assert!(doc.move_bookmark("other", None));
        assert_eq!(doc.find_bookmark("other"), Some(doc.min_cursor()));
        assert_eq!(doc.plain_text(), "one two threethere");
    }

    #[test]
    fn a_cell_is_found_by_its_name() {
        let mut doc = Document::new();
        let cells = ["a1", "b1", "a2", "b2"].map(|t| t.chars().map(Token::Char).collect::<Vec<_>>());
        doc.insert_table(2, 2, None, &cells, None);
        let tables = doc.table_places();
        let at = tables[0].cell("b2").unwrap();
        assert_eq!(doc.plain_text_range(at, at + 2), "b2");
        assert_eq!(tables[0].cell("A1:B2"), tables[0].cell("A1"));
        assert_eq!(tables[0].cell("C9"), None);
        assert_eq!(tables[0].cell(""), None);
    }
}
