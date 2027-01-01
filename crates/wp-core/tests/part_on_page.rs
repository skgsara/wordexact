//! Parts that are edited on the page: after random edits of notes, headers, boxes and captions of the fixtures the
//! kept pages are those of a new layout, and the caret stands on the line that holds its token.

use std::path::Path;
use wp_core::layout::{PagedLayout, PartOnPage};
use wp_core::{layout_document_pages, Document, FallbackMetrics, LayoutOptions, Token};

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn edit_parts(mut doc: Document, r: &mut Rng) -> usize {
    let opts = LayoutOptions::default();
    for _ in 0..4 {
        let min = doc.min_cursor();
        doc.set_cursor(min + r.below(doc.tokens().len() - min + 1));
        doc.insert_footnote(&"a note".chars().map(Token::Char).collect::<Vec<_>>());
    }
    let codes = (0..doc.tokens().len()).flat_map(|i| [(i, false), (i, true)]);
    let parts: Vec<_> = codes.filter(|&(i, caption)| doc.part_at(i, caption).is_some()).collect();
    let mut paged = PagedLayout::new();
    paged.view(&doc, &FallbackMetrics, &opts, 0..2);
    while paged.advance(50, &doc, &FallbackMetrics) {}
    let mut edits = 0;
    for _ in 0..6 {
        let (code, caption) = parts[r.below(parts.len())];
        let Some((_, pid, mut part)) = doc.part_document(code, caption) else { continue };
        let shown = layout_document_pages(&doc, &FallbackMetrics, &opts).pages_of_part(pid);
        let Some(&page) = shown.first() else { continue };
        part.set_cursor(r.below(part.tokens().len() + 1));
        (0..r.below(30)).for_each(|_| part.insert_str(["word ", "\n", "x"][r.below(3)]));
        if r.below(3) == 0 {
            (0..20).for_each(|_| _ = part.delete_backward());
        }
        doc.set_part_document(code, caption, &part);
        paged.part_changed(&doc, &opts, page);
        while paged.advance(50, &doc, &FallbackMetrics) {}
        edits += 1;

        let new = layout_document_pages(&doc, &FallbackMetrics, &opts);
        let kept = paged.full(&doc, &FallbackMetrics, &opts);
        assert!(kept.pages.len() == new.pages.len() && kept.pages[page..] == new.pages[page..]);
        let pid = doc.part_at(code, caption).unwrap().1;
        for cursor in 0..=part.tokens().len() {
            let place = PartOnPage { pid, code, caption, footer: false, page };
            let view = new.with_part(place, part.tokens(), cursor);
            let caret = view.cursor.expect("a caret");
            let line = &view.pages[caret.page_index].lines[caret.cursor.line_index];
            assert!((line.start_token..=line.end_token).contains(&cursor), "caret {cursor}");
        }
    }
    edits
}

#[test]
fn random_edits_of_parts_keep_pages_and_caret_right() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut files: Vec<_> = std::fs::read_dir(fixtures).unwrap().flatten().map(|e| e.path()).collect();
    files.sort();
    let mut edits = 0;
    for (i, file) in files.iter().filter(|f| f.is_file()).enumerate() {
        if let Ok(doc) = Document::from_wpd_bytes(&std::fs::read(file).unwrap()) {
            edits += edit_parts(doc, &mut Rng(977 * (i as u64 + 1)));
        }
    }
    assert!(edits > 40, "{edits} edits");
}
