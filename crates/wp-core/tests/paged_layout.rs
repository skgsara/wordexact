//! Laying out page by page must equal the full layout after any sequence of edits.
//!
//! `PAGED_DOCS` names other directories of documents, `PAGED_ROUNDS` sets the edits per document,
//! `PAGED_SEEDS` how many random sequences each document gets, and `PAGED_FIRST_SEED` the first.
//! With `PAGED_PLAIN` set, no lines are kept between layouts (`layout/kept_lines.rs`).
use std::path::PathBuf;
use wp_core::*;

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

fn chars(s: &str) -> Vec<Token> {
    s.chars().map(Token::Char).collect()
}

fn edit(doc: &mut Document, undo: &mut UndoLog, r: &mut Rng) -> &'static str {
    let mut none = None;
    let op = r.below(34);
    match op {
        0 => {
            undo.undo(doc, &mut none);
            return "undo";
        }
        1 => {
            undo.redo(doc, &mut none);
            return "redo";
        }
        _ => {}
    }
    let len = doc.tokens().len();
    let pos = if r.below(3) > 0 {
        doc.cursor()
    } else {
        r.below(len + 1)
    };
    doc.set_cursor(pos);
    doc.begin_undo_capture();
    let name = match op {
        2..=6 => {
            doc.insert_str(["a", " ", "word ", "Longer words here, ", "x"][r.below(5)]);
            "text"
        }
        7 => {
            doc.insert_str("\n");
            "return"
        }
        8 => {
            doc.insert_token(Token::HardPage);
            "page break"
        }
        9 | 10 => {
            doc.delete_backward();
            "backspace"
        }
        11 => {
            doc.delete_forward();
            "delete"
        }
        12 => {
            doc.delete_range(pos, (pos + r.below(400)).min(len));
            "delete range"
        }
        13 => {
            let a = r.below(len + 1);
            let b = (a + r.below(600)).min(len);
            let copied = doc.tokens_range(a, b);
            doc.insert_tokens(&copied);
            "copy"
        }
        14 => {
            doc.toggle_attribute(Attribute::Bold);
            "bold"
        }
        15 => {
            let cells: Vec<_> = (0..12)
                .map(|i| chars(&"cell ".repeat(i * 7 % 40)))
                .collect();
            doc.insert_table(3, 4, None, &cells, None);
            "table"
        }
        16 => {
            doc.insert_footnote(&chars("A note at the foot of the page."));
            "footnote"
        }
        17 => {
            let kind = [
                ColumnType::Newspaper,
                ColumnType::BalancedNewspaper,
                ColumnType::Parallel,
            ];
            doc.insert_columns_define(kind[r.below(3)], 2, 300, None, 65_536);
            doc.insert_str(&"text in columns ".repeat(r.below(90)));
            doc.insert_column_break();
            doc.insert_str("second column");
            doc.insert_columns_off();
            "columns"
        }
        18 => {
            let def = GraphicsBoxDef {
                width_wpu: 2400,
                height_wpu: 1500,
                ..GraphicsBoxDef::default()
            };
            doc.insert_text_box(&chars("Text in a box"), def, None);
            "box"
        }
        19 => {
            let which = [0u8, 1, 2][r.below(3)];
            let body = vec![0, 1, 0, which];
            let code = codes::RawVariableFunction::new(0xD3, 0x13, body);
            doc.insert_token(Token::RawVariable(code));
            "force page"
        }
        20 => {
            doc.insert_str(&"\n".repeat(r.below(70)));
            "empty lines"
        }
        21 => {
            doc.toggle_hidden_text(pos, (pos + r.below(300)).min(len));
            "hidden text"
        }
        22 => {
            doc.show_hidden_text(!doc.shows_hidden_text());
            "view hidden text"
        }
        23 => {
            let on = r.below(3) > 0;
            let numbering = line_number::LineNumbering {
                on,
                restart_each_page: r.below(2) > 0,
                from_margin: r.below(2) > 0,
                ..line_number::LineNumbering::default()
            };
            doc.set_line_numbering(&numbering);
            "line numbering"
        }
        24 => {
            let cap = drop_cap::DropCap {
                characters: r.below(4) as u8,
                lines: 2 + r.below(4) as u8,
                text_down: r.below(3) as u8,
                no_wrap: r.below(4) == 0,
                allow_descender: r.below(2) > 0,
                ..drop_cap::DropCap::default()
            };
            doc.set_drop_cap(Some(&cap).filter(|_| r.below(4) > 0));
            "drop cap"
        }
        25 | 26 => {
            let border = Some(&border_styles::BORDER_STYLES[r.below(30)]).filter(|_| r.below(4) > 0);
            let fill = Some(&border_styles::FILL_STYLES[r.below(31)]).filter(|_| r.below(2) > 0);
            let choice = border_styles::BorderFill { border, fill, ..Default::default() };
            let only_this = r.below(2) > 0;
            if op == 25 {
                doc.set_paragraph_border(&choice, only_this);
                "paragraph border"
            } else {
                let start = doc.hard_page_start();
                doc.set_page_border(&choice, start, only_this);
                "page border"
            }
        }
        27 => {
            doc.set_leading(r.below(300) as i16 - 60);
            "leading"
        }
        28 => {
            doc.step_note_number(NoteKind::Footnote, r.below(2) > 0);
            "note number"
        }
        29 => {
            let mut options = doc.note_options_at_cursor(NoteKind::Footnote);
            options.below_text = r.below(2) > 0;
            options.continued_message = r.below(2) > 0;
            options.keep_together_wpu = r.below(1500) as i32;
            options.separator.style = line_styles::names().nth(r.below(40));
            let start = doc.hard_page_start();
            doc.set_note_options(NoteKind::Footnote, &options, start);
            "note options"
        }
        30 => {
            doc.set_baseline_placement(r.below(2) > 0);
            "baseline placement"
        }
        31 => {
            let method = [RedlineMethod::MarkLeftMargin, RedlineMethod::MarkAlternatingMargins, RedlineMethod::PrinterDependent];
            doc.set_redline_method(method[r.below(3)], '|');
            doc.toggle_attribute(Attribute::Redline);
            "redline"
        }
        32 => {
            doc.insert_overstrike("a/");
            doc.insert_printer_command(&typesetting::PrinterCommand::Text("x".into()));
            "overstrike"
        }
        _ => {
            doc.insert_str(&"More text to push the lines down. ".repeat(r.below(12) + 1));
            "paragraph"
        }
    };
    if let Some(entry) = doc.finish_undo_capture(None, None) {
        undo.push(entry);
    }
    name
}

/// The first few fields in which two pages differ.
fn difference(a: &PageLayout, b: &PageLayout) -> String {
    let (x, y) = (format!("{a:#?}"), format!("{b:#?}"));
    let differ = x.lines().zip(y.lines()).filter(|(p, q)| p != q);
    let shown: Vec<_> = differ
        .take(4)
        .map(|(p, q)| format!("{} / {}", p.trim(), q.trim()))
        .collect();
    format!(
        "{} / {} lines; {}",
        a.lines.len(),
        b.lines.len(),
        shown.join("; ")
    )
}

fn fixtures() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures"))
}

fn setting(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Where the layout for a window, or the finished one, is not that of `layout_document_pages`.
fn check(doc: &Document, paged: &mut PagedLayout, plain: &mut PagedLayout, r: &mut Rng) -> Result<(), String> {
    let opts = LayoutOptions::default();
    let full = layout_document_pages(doc, &FallbackMetrics, &opts);
    let want = r.below(full.pages.len());
    let shown = paged.view(doc, &FallbackMetrics, &opts, want..want + 1);
    if shown.cursor != full.cursor {
        return Err(format!("caret {:?}, not {:?}", shown.cursor, full.cursor));
    }
    let caret = full.cursor.map_or(0, |c| c.page_index);
    let around = |p: usize| p.saturating_sub(1)..(p + 2).min(full.pages.len());
    for p in around(want).chain(around(caret)) {
        if shown.pages[p] != full.pages[p] {
            let what = difference(&shown.pages[p], &full.pages[p]);
            return Err(format!("page {p} (window {want}, caret {caret}): {what}"));
        }
    }
    let lines = [-30, -1, 1, 7, 45][r.below(5)];
    let moved = paged
        .clone()
        .move_cursor_vertical(doc, &FallbackMetrics, &opts, lines, None);
    let wanted = full.move_cursor_vertical(doc.cursor(), lines, None, doc.min_cursor());
    if moved != wanted {
        return Err(format!(
            "{lines} lines from {}: {moved:?}, not {wanted:?}",
            doc.cursor()
        ));
    }
    // Now and then finish the work left for later, and compare everything.
    if r.below(4) == 0 {
        while paged.advance(3, doc, &FallbackMetrics) {}
        let done = paged.full(doc, &FallbackMetrics, &opts);
        if done.pages.len() != full.pages.len() {
            return Err(format!(
                "{} pages, not {}",
                done.pages.len(),
                full.pages.len()
            ));
        }
        if let Some(p) = (0..full.pages.len()).find(|&p| done.pages[p] != full.pages[p]) {
            let what = difference(&done.pages[p], &full.pages[p]);
            return Err(format!("page {p} of the finished layout: {what}"));
        }
        if done != full {
            return Err("finished layout differs".into());
        }
        // Pages whose lines were known from before the edits are what measuring every line gives.
        plain.full(doc, &FallbackMetrics, &opts);
        paged.same_pages_as(plain).map_err(|why| format!("with kept lines, {why}"))?;
        let saved = doc.to_wpd_bytes_with_layout(paged.save_layout(doc, &FallbackMetrics, &opts));
        if saved != doc.to_wpd_bytes_with_layout(&full) {
            return Err("saved file differs".into());
        }
    }
    Ok(())
}

#[test]
fn paged_layout_equals_full_layout_after_edits() {
    let rounds = setting("PAGED_ROUNDS", 25);
    let first_seed = setting("PAGED_FIRST_SEED", 0);
    // To tell whether a difference comes from the lines kept between layouts.
    let plain_only = std::env::var_os("PAGED_PLAIN").is_some();
    let dirs = std::env::var("PAGED_DOCS").map_or_else(
        |_| vec![fixtures()],
        |d| d.split(':').map(PathBuf::from).collect(),
    );
    let mut paths: Vec<PathBuf> = dirs
        .iter()
        .flat_map(|d| std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    paths.sort();
    let (mut docs, mut checks, mut kept, mut bad) = (0, 0, 0, Vec::new());
    for path in paths {
        let bytes = std::fs::read(&path).unwrap();
        let Ok(original) = Document::from_wpd_bytes(&bytes)
            .map_err(|_| ())
            .or_else(|_| convert::import_wp5(&bytes, None).map_err(|_| ()))
        else {
            continue;
        };
        if original.tokens().len() > setting("PAGED_MAX_TOKENS", 60_000) {
            continue;
        }
        docs += 1;
        for seed in first_seed..first_seed + setting("PAGED_SEEDS", 1) {
            let mut doc = original.clone();
            let mut undo = UndoLog::default();
            let mut paged = if plain_only { PagedLayout::without_kept_lines() } else { PagedLayout::new() };
            let mut plain = PagedLayout::without_kept_lines();
            let mut r = Rng(0x9E37_79B9_7F4A_7C15 ^ bytes.len() as u64 ^ ((seed as u64) << 32));
            let mut last = "opened";
            for round in 0..rounds {
                if round > 0 {
                    for _ in 0..=r.below(3) {
                        last = edit(&mut doc, &mut undo, &mut r);
                        paged.sync(&doc, &LayoutOptions::default());
                    }
                }
                checks += 1;
                if let Err(why) = check(&doc, &mut paged, &mut plain, &mut r) {
                    let name = path.file_name().unwrap().to_string_lossy();
                    let at = doc.cursor();
                    bad.push(format!(
                        "{name} seed {seed} round {round} ({last}), caret at {at}: {why}"
                    ));
                    break;
                }
            }
            kept += paged.pages_from_kept_lines();
        }
    }
    println!("{docs} documents, {checks} checks, {kept} pages with lines known from before");
    assert!(docs > 0);
    assert!(
        bad.is_empty(),
        "{} runs differ:\n{}",
        bad.len(),
        bad.join("\n")
    );
    assert!(kept > 0 || plain_only, "no page was made from kept lines");
}

/// The older cache left Delay Codes out when it laid pages out again after an edit.
#[test]
fn delayed_codes_still_apply_after_an_edit_on_the_page_before() {
    let mut doc = Document::new();
    doc.insert_delay_codes(1, &[Token::MarginLeft(Wpu(2400))]);
    doc.insert_str("first page");
    doc.insert_token(Token::HardPage);
    doc.insert_str("second page");
    let opts = LayoutOptions::default();
    let mut paged = PagedLayout::new();
    let margin = |l: &DocumentLayout| l.pages[1].lines[0].margin_left_wpu;
    assert_eq!(margin(&paged.full(&doc, &FallbackMetrics, &opts)), 2400);
    doc.set_cursor(doc.min_cursor() + 4);
    doc.insert_str("x");
    let edited = paged.full(&doc, &FallbackMetrics, &opts);
    assert_eq!(margin(&edited), 2400);
    assert_eq!(edited, layout_document_pages(&doc, &FallbackMetrics, &opts));
}

/// WP hides an empty line at the top of a page if the page before ends with a return, so a page also
/// depends on the token in front of it.
#[test]
fn an_edit_right_before_a_page_can_show_the_empty_line_at_its_top() {
    let opts = LayoutOptions::default();
    let mut doc = Document::new();
    doc.insert_str(&"\n".repeat(200));
    let start = |l: &DocumentLayout| l.pages[1].lines[0].start_token;
    let mut paged = PagedLayout::new();
    let first = start(&paged.full(&doc, &FallbackMetrics, &opts));
    for at in first - 4..first + 2 {
        for text in ["x", "\n", " "] {
            let (mut doc, mut paged) = (doc.clone(), paged.clone());
            doc.set_cursor(at);
            for step in 0..3 {
                if step < 2 {
                    doc.insert_str(text);
                } else {
                    doc.delete_backward();
                }
                let full = layout_document_pages(&doc, &FallbackMetrics, &opts);
                assert_eq!(
                    paged.full(&doc, &FallbackMetrics, &opts),
                    full,
                    "{text:?} at {at}, step {step}"
                );
            }
        }
    }
}

/// The state behind a Force Page code holds the number of that token, so that the code does not end
/// a page twice. An edit before it must move the number, or another code can be taken for it.
#[test]
fn an_edit_moves_the_place_of_a_force_page_code_in_the_state_behind_it() {
    let opts = LayoutOptions::default();
    let mut doc = Document::new();
    doc.insert_str("Some text on the first page");
    let force = |which| {
        let code = codes::RawVariableFunction::new(0xD3, 0x13, vec![0, 1, 0, which]);
        Token::RawVariable(code)
    };
    // The code for an odd page leaves the pages 2 and 4 empty.
    for text in ["x", "y"] {
        doc.insert_token(Token::HardPage);
        doc.insert_token(force(1));
        doc.insert_str(text);
    }
    let mut paged = PagedLayout::new();
    assert_eq!(paged.full(&doc, &FallbackMetrics, &opts).pages.len(), 5);
    // The second code moves to where the first one was.
    doc.delete_range(doc.min_cursor() + 5, doc.min_cursor() + 8);
    let full = layout_document_pages(&doc, &FallbackMetrics, &opts);
    assert_eq!(full.pages.len(), 5);
    assert_eq!(paged.full(&doc, &FallbackMetrics, &opts), full);
}

/// Pages of one table share what an earlier one worked out; that must include attributes.
#[test]
fn an_attribute_set_in_a_cell_stays_on_for_the_pages_after_it() {
    let mut cells = vec![chars("cell"); 200];
    cells[2].insert(0, Token::AttrOn(Attribute::Bold));
    let mut doc = Document::new();
    doc.insert_table(1, 200, None, &cells, None);
    let pages = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default()).pages;
    assert!(pages.len() > 2);
    let bold = |p: usize| pages[p].lines.iter().flat_map(|l| &l.glyphs).last().unwrap().style.bold;
    assert!((0..3).all(bold));
}

fn long_text(paragraphs: usize) -> Document {
    let mut doc = Document::new();
    let sentence = "The quick brown fox jumps over the lazy dog while the committee reviews it. ";
    for i in 0..paragraphs {
        doc.insert_str(&format!("Paragraph {i}. {}\n\n", sentence.repeat(7)));
    }
    doc
}

/// Counts pages, not time, so that it does not depend on the machine.
#[test]
fn typing_in_a_long_document_lays_out_only_the_pages_shown() {
    let mut doc = long_text(360);
    let opts = LayoutOptions::default();
    let mut paged = PagedLayout::new();
    doc.set_cursor(doc.tokens().len() / 2);
    let at = paged
        .view(&doc, &FallbackMetrics, &opts, 0..0)
        .cursor
        .unwrap()
        .page_index;
    while paged.advance(50, &doc, &FallbackMetrics) {}
    assert!(
        paged.exact_pages() > 50 && at > 20,
        "{} pages",
        paged.exact_pages()
    );
    for i in 0..60 {
        doc.insert_str(["word ", "a", "\n"][i % 3]);
        let before = paged.laid_out();
        let shown = paged.view(&doc, &FallbackMetrics, &opts, at..at + 1);
        assert!(
            paged.laid_out() - before <= 5,
            "edit {i}: {} pages",
            paged.laid_out() - before
        );
        assert!(shown.pages.iter().filter(|p| !p.lines.is_empty()).count() <= 5);
    }
}

/// A page can read past its own end; the caret belongs to the page that shows the text.
#[test]
fn the_caret_is_on_the_page_that_shows_its_text() {
    let mut doc = long_text(30);
    let opts = LayoutOptions::default();
    doc.set_cursor(doc.min_cursor());
    doc.insert_token(Token::RawVariable(
        codes::RawVariableFunction::widow_orphan_code(true),
    ));
    let pages = layout_document_pages(&doc, &FallbackMetrics, &opts).pages;
    assert!(pages.len() > 3);
    let breaks = pages.iter().map(|p| p.lines[0].start_token);
    let near: Vec<usize> = breaks.flat_map(|b| b.saturating_sub(4)..b + 4).collect();
    let end = doc.tokens().len();
    for tok in near.into_iter().filter(|t| (4..=end).contains(t)) {
        doc.set_cursor(tok);
        let l = layout_document_pages(&doc, &FallbackMetrics, &opts);
        let c = l.cursor.unwrap();
        let line = &l.pages[c.page_index].lines[c.cursor.line_index];
        assert!(
            line.start_token <= tok && tok <= line.end_token,
            "token {tok}"
        );
    }
}

/// An edit that the first page has read leaves no exact page, but the pages behind it still wait
/// to be confirmed.
#[test]
fn a_character_typed_on_the_first_page_keeps_the_pages_behind_it() {
    let mut doc = long_text(360);
    let opts = LayoutOptions::default();
    let mut paged = PagedLayout::new();
    doc.set_cursor(doc.min_cursor() + 20);
    paged.view(&doc, &FallbackMetrics, &opts, 0..1);
    while paged.advance(50, &doc, &FallbackMetrics) {}
    let pages = paged.exact_pages();
    assert!(pages > 50 && paged.is_complete(), "{pages} pages");
    let before = paged.laid_out();
    doc.insert_str("h");
    paged.sync(&doc, &opts);
    paged.view(&doc, &FallbackMetrics, &opts, 0..1);
    while paged.advance(50, &doc, &FallbackMetrics) {}
    let work = paged.laid_out() - before;
    assert_eq!(paged.exact_pages(), pages);
    assert!(work < 10, "{work} pages laid out");
    let full = paged.full(&doc, &FallbackMetrics, &opts);
    assert!(full == layout_document_pages(&doc, &FallbackMetrics, &opts));
}

/// Text typed at the top moves every page break. The pages behind it get their lines from the
/// layout before, and are the pages that measuring every line gives.
#[test]
fn pages_behind_an_edit_get_their_lines_from_the_layout_before() {
    let mut doc = long_text(240);
    let opts = LayoutOptions::default();
    let mut paged = PagedLayout::new();
    doc.set_cursor(doc.min_cursor());
    paged.view(&doc, &FallbackMetrics, &opts, 0..1);
    while paged.advance(50, &doc, &FallbackMetrics) {}
    let pages = paged.exact_pages();
    assert!(pages > 40 && paged.is_complete(), "{pages} pages");
    let before = paged.pages_from_kept_lines();
    for (i, typed) in ["Seven words that move every page break. ", "x", "\n", "Some more. "].into_iter().enumerate() {
        doc.insert_str(&typed.repeat(3 * i + 1));
        doc.set_cursor(doc.tokens().len());
        let shown = paged.view(&doc, &FallbackMetrics, &opts, 0..0);
        let full = layout_document_pages(&doc, &FallbackMetrics, &opts);
        assert_eq!(shown.cursor, full.cursor, "edit {i}");
        assert_eq!(shown.pages.len(), full.pages.len(), "edit {i}");
        let mut plain = PagedLayout::without_kept_lines();
        plain.view(&doc, &FallbackMetrics, &opts, 0..0);
        assert_eq!(plain.pages_from_kept_lines(), 0);
        paged.same_pages_as(&plain).unwrap_or_else(|why| panic!("edit {i}: {why}"));
        assert!(paged.full(&doc, &FallbackMetrics, &opts) == full, "edit {i}");
        doc.set_cursor(doc.min_cursor() + 3 * i);
        paged.view(&doc, &FallbackMetrics, &opts, 0..1);
    }
    // Three of the edits move the breaks, but a later page can end where it ended before, and
    // the pages behind it are then taken as they are.
    let kept = paged.pages_from_kept_lines() - before;
    assert!(kept > pages, "{kept} pages from kept lines, {pages} pages");
}

/// What a paragraph can depend on besides its text and the formatting in force: the things
/// below stand between plain paragraphs that an edit above moves down line by line, so that
/// every paragraph meets them in every place. The pages must be those of a layout from scratch.
#[test]
fn kept_lines_give_way_to_what_stands_around_a_paragraph() {
    let sentence = "Plain words fill the lines of this paragraph until it ends somewhere. ";
    let para = |doc: &mut Document, n: usize| doc.insert_str(&format!("{}\n", sentence.repeat(n)));
    let text_box = |doc: &mut Document| {
        let def = GraphicsBoxDef { width_wpu: 2400, height_wpu: 2100, ..GraphicsBoxDef::default() };
        doc.insert_text_box(&chars("Text in a box"), def, None);
    };
    let things: Vec<(&str, Box<dyn Fn(&mut Document)>)> = vec![
        ("box", Box::new(text_box)),
        ("columns", Box::new(|doc| {
            doc.insert_columns_define(ColumnType::Newspaper, 2, 300, None, 65_536);
            doc.insert_str(&"text in columns ".repeat(60));
            doc.insert_columns_off();
        })),
        ("columns left on", Box::new(|doc| {
            doc.insert_columns_define(ColumnType::BalancedNewspaper, 3, 300, None, 65_536);
        })),
        ("table", Box::new(|doc| {
            let cells: Vec<_> = (0..12).map(|i| chars(&"cell ".repeat(i * 7 % 40))).collect();
            doc.insert_table(3, 4, None, &cells, None);
        })),
        ("footnote", Box::new(|doc| {
            doc.insert_footnote(&chars(&"A note at the foot of the page. ".repeat(6)));
        })),
        ("endnote", Box::new(|doc| {
            doc.insert_endnote(&chars("A note at the end."));
        })),
        ("header and footer", Box::new(|doc| {
            doc.insert_header_footer(codes::HeaderFooterKind::HeaderA, codes::HeaderFooterOccurrence::Odd, &chars("Odd pages\nin two lines"));
            doc.insert_header_footer(codes::HeaderFooterKind::FooterA, codes::HeaderFooterOccurrence::Every, &chars("Foot"));
        })),
        ("widow and orphan", Box::new(|doc| doc.insert_widow_orphan(true))),
        ("block protect", Box::new(|doc| {
            doc.insert_block_protect(true);
            doc.insert_str(&format!("{}\n{}\n", sentence.repeat(4), sentence.repeat(3)));
            doc.insert_block_protect(false);
        })),
        ("conditional end of page", Box::new(|doc| doc.insert_cond_eop(6))),
        ("hyphenation", Box::new(|doc| doc.insert_hyphenation(true))),
        ("full justification", Box::new(|doc| doc.insert_justification(Justification::Full))),
        ("centered", Box::new(|doc| doc.insert_justification(Justification::Center))),
        ("line spacing", Box::new(|doc| doc.insert_line_spacing(1.5))),
        ("larger font", Box::new(|doc| doc.insert_font_size(900))),
        ("bold", Box::new(|doc| {
            doc.toggle_attribute(Attribute::Bold);
        })),
        ("hanging indent", Box::new(|doc| doc.insert_hanging_indent())),
        ("margins", Box::new(|doc| {
            doc.insert_margin(Token::MarginLeft(units::Wpu(2400)));
            doc.insert_margin(Token::MarginRight(units::Wpu(1800)));
        })),
        ("hyperlink", Box::new(|doc| {
            let def = codes::HyperlinkDef { target: "http://example.org".into(), bookmark: String::new() };
            doc.insert_hyperlink(&def, "a link in the text");
        })),
        ("page numbers", Box::new(|doc| doc.insert_page_number_position(codes::PageNumberPosition::BottomCenter))),
        ("center page", Box::new(|doc| doc.insert_center_page(codes::CenterPageMode::PagesOn))),
        ("hard page", Box::new(|doc| {
            doc.insert_token(Token::HardPage);
        })),
        ("tabs and spaces", Box::new(|doc| {
            doc.insert_token(Token::Tab);
            doc.insert_str(&format!("{}   \n", "wide   gaps  and a verylongwordthatgoesonandon ".repeat(9)));
        })),
        ("comment", Box::new(|doc| {
            doc.insert_comment(&chars("A remark"));
        })),
    ];
    let opts = LayoutOptions::default();
    let mut kept = 0;
    for (name, thing) in &things {
        let mut doc = Document::new();
        for i in 0..8 {
            para(&mut doc, 1 + i % 4);
        }
        let top = doc.cursor();
        for i in 0..6 {
            para(&mut doc, 2 + i % 3);
        }
        // In the middle of a line, at its start and between paragraphs.
        doc.insert_str(&sentence.repeat(2));
        thing(&mut doc);
        doc.insert_str(&format!("{}\n", sentence.repeat(2)));
        thing(&mut doc);
        for i in 0..40 {
            para(&mut doc, 1 + i % 5);
            if i % 13 == 5 {
                doc.insert_str("\n");
                thing(&mut doc);
            }
        }
        let mut paged = PagedLayout::new();
        paged.full(&doc, &FallbackMetrics, &opts);
        doc.set_cursor(top);
        for step in 0..26 {
            match step % 4 {
                0 | 1 => doc.insert_str("\n"),
                2 => doc.insert_str("One more line that is short.\n"),
                _ => doc.insert_str(&sentence.repeat(2)),
            }
            // Now and then a change behind the thing as well.
            if step % 7 == 3 {
                let at = doc.cursor();
                doc.set_cursor(doc.tokens().len() - 40 - step);
                doc.insert_str("word ");
                doc.set_cursor(at);
            }
            let full = layout_document_pages(&doc, &FallbackMetrics, &opts);
            // The last page first, as Ctrl+End asks for it.
            let last = full.pages.len() - 1;
            let shown = paged.view(&doc, &FallbackMetrics, &opts, last..last + 1);
            assert_eq!(shown.pages.len(), full.pages.len(), "{name}, step {step}");
            assert!(shown.pages[last] == full.pages[last], "{name}, step {step}: last page");
            let mut plain = PagedLayout::without_kept_lines();
            plain.view(&doc, &FallbackMetrics, &opts, last..last + 1);
            paged.same_pages_as(&plain).unwrap_or_else(|why| panic!("{name}, step {step}: {why}"));
            let done = paged.full(&doc, &FallbackMetrics, &opts);
            if let Some(p) = (0..full.pages.len()).find(|&p| done.pages[p] != full.pages[p]) {
                panic!("{name}, step {step}, page {p}: {}", difference(&done.pages[p], &full.pages[p]));
            }
            assert!(done == full, "{name}, step {step}");
        }
        kept += paged.pages_from_kept_lines();
    }
    assert!(kept > things.len(), "{kept} pages from kept lines");
}

/// Whether the code of a box that leaves no room below it stays on its page depends on all text up to the
/// next page break, so a page reads that far (corpus file `fb5f0ed416f1`, seed 32, round 39).
#[test]
fn an_edit_far_behind_a_box_can_move_the_line_below_it() {
    let opts = LayoutOptions::default();
    let mut differs = 0;
    for above in 0..6 {
        let mut doc = Document::new();
        doc.insert_str(&"above\n".repeat(above + 30));
        let def = codes::GraphicsBoxDef { width_wpu: 7800, height_wpu: 3000, ..Default::default() };
        doc.insert_text_box(&[Token::Char('b')], def, None);
        doc.insert_str(&"\n".repeat(12));
        let at = doc.cursor();
        doc.insert_str("x\nend");
        let mut paged = PagedLayout::new();
        let first = paged.full(&doc, &FallbackMetrics, &opts);
        doc.set_cursor(at);
        doc.insert_token(Token::HardPage);
        let full = layout_document_pages(&doc, &FallbackMetrics, &opts);
        assert_eq!(paged.full(&doc, &FallbackMetrics, &opts), full, "{above}");
        differs += usize::from(first.pages[0].lines.len() != full.pages[0].lines.len());
    }
    assert!(differs > 0, "the edit changes the first page in no case");
}
