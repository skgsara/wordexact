//! Headers, footers, notes, text boxes and captions are edited in their place on the page, as in
//! WP 8.1 (`docs/re/33-editing-parts.md`).
//!
//! The part is a document of its own in a session behind all others, as an editing window has one.
//! Its text goes into the document it belongs to with every change, and the window shows that
//! document with the lines of the part as the text (`wp_core::layout::PartOnPage`).

use super::*;
use wp_core::layout::PartOnPage;
use wp_core::part_text::PartKind;

/// State of a part that is edited on the page.
#[derive(Debug, Clone, Copy)]
pub(super) struct Live {
    pub(super) page: usize,
    pub(super) footer: bool,
    /// Revision of the part that the document shows.
    shown_rev: u64,
}

impl AppState {
    /// Whether the active part is edited on the page and not in a window of its own.
    pub fn on_page(&self) -> bool {
        self.active().part.as_ref().is_some_and(|p| p.live.is_some())
    }

    /// Number of documents and editing windows, which a part on the page is not.
    pub(super) fn windows(&self) -> usize {
        self.sessions.iter().filter(|s| !s.part.as_ref().is_some_and(|p| p.live.is_some())).count()
    }

    /// The session whose pages the window shows.
    pub(super) fn page_session(&self) -> usize {
        match self.on_page() {
            true => self.part_parent_index(self.active_session).unwrap_or(self.active_session),
            false => self.active_session,
        }
    }

    /// The page on which the part `pid` of the active document can be edited: the one of the cursor if
    /// it shows there, or the next one. `None` if the part has to be edited in a window of its own.
    fn page_for(&self, kind: PartKind, pid: u16, at: usize) -> Option<usize> {
        use PartKind as K;
        if matches!(kind, K::Watermark | K::Comment) || self.active().view().is_continuous() {
            return None;
        }
        let layout = &self.rendered().document_layout;
        let now = layout.cursor.map_or(0, |c| c.page_index);
        let shown = layout.pages_of_part(pid);
        let found = shown.iter().find(|&&p| p >= now).or(shown.last()).copied();
        if matches!(kind, K::BoxText | K::Caption) {
            let boxes = |p: &&std::sync::Arc<wp_core::layout::PageLayout>| {
                p.graphics_boxes.iter().any(|b| b.token_index == at && b.text_turns & 3 == 0)
            };
            let holds = found.or_else(|| layout.pages.iter().find(boxes).map(|p| p.page_index))?;
            let plain = |b: wp_core::native_graphics::BoxSpec| kind == K::Caption || b.equation_pid == 0;
            return self.document().box_at(at).is_some_and(plain).then_some(holds);
        }
        // A new header without text does not show yet; it will be on this page.
        found.or(Some(now).filter(|_| matches!(kind, K::Header | K::Footer)))
    }

    /// Begin to edit the part on the page, if it can be. The session of the part was just made.
    pub(super) fn begin_on_page(&mut self, kind: PartKind, pid: u16, at: usize) -> Option<Live> {
        let page = self.page_for(kind, pid, at)?;
        let parent = self.active_mut();
        // All that is done to the part is one step back in the document.
        parent.document.begin_undo_capture();
        Some(Live { page, footer: kind == PartKind::Footer, shown_rev: 0 })
    }

    /// Put the text of the part on the page into its document, without a step for Undo yet.
    pub(super) fn sync_part(&mut self) {
        let index = self.active_session;
        let Some((parent, link)) = self.part_parent_index(index).zip(self.sessions[index].part.clone()) else { return };
        let Some(live) = link.live else { return };
        let rev = self.sessions[index].document.revision();
        if live.shown_rev == rev {
            return;
        }
        let opts = PageRenderer::layout_options(&self.config);
        let (front, back) = self.sessions.split_at_mut(index);
        let (to, from) = (&mut front[parent], &mut back[0]);
        if live.shown_rev != 0 || link.stored_rev != rev {
            to.document.set_part_document(link.at, link.caption, &from.document);
            // Timed backups keep the text of the part from now on.
            to.dirty |= link.stored_rev != rev;
            to.layout_cache.part_changed(&to.document, &opts, live.page);
        }
        let pid = to.document.part_at(link.at, link.caption).map_or(link.pid, |p| p.1);
        if let Some(part) = from.part.as_mut() {
            part.pid = pid;
            part.live = Some(Live { shown_rev: rev, ..live });
        }
    }

    /// Make what was done to the part so far one step for Undo in its document.
    pub(super) fn keep_part(&mut self) {
        self.sync_part();
        let index = self.active_session;
        let Some((parent, link)) = self.part_parent_index(index).zip(self.sessions[index].part.clone()) else { return };
        let rev = self.sessions[index].document.revision();
        if link.live.is_none() {
            return;
        }
        if link.stored_rev != rev {
            self.tell_lost_letters(index);
        }
        let to = &mut self.sessions[parent];
        if link.stored_rev != rev {
            if let Some(entry) = to.document.finish_undo_capture(None, None) {
                to.undo_log.push(entry);
                to.dirty = true;
            }
            to.document.begin_undo_capture();
        }
        let part = &mut self.sessions[index];
        part.dirty = false;
        if let Some(link) = part.part.as_mut() {
            link.stored_rev = rev;
        }
    }

    /// End editing on the page: the document comes back with its cursor. `false` if no part was
    /// edited on the page.
    pub fn leave_part(&mut self) -> bool {
        if !self.on_page() {
            return false;
        }
        self.keep_part();
        self.record_leaving();
        let index = self.active_session;
        let parent = self.page_session();
        let part = self.sessions.remove(index);
        let parent = if parent > index { parent - 1 } else { parent };
        self.active_session = parent;
        let s = &mut self.sessions[parent];
        s.document.cancel_undo_capture();
        (s.scroll_x_px, s.scroll_y_px) = (part.scroll_x_px, part.scroll_y_px);
        // Pages in front of the one it was edited on may show the same part.
        s.layout_cache.invalidate();
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.note_activity();
        self.re_render();
        true
    }

    /// Insert > Text Box: an empty box at the right margin that grows with its text, and the cursor in it,
    /// as in WP 8.1.
    pub fn create_text_box(&mut self) {
        let def = wp_core::GraphicsBoxDef {
            kind: wp_core::GraphicsBoxKind::TextBox,
            horiz_align: wp_core::BoxHorizAlign::Right,
            width_wpu: 3900,
            height_wpu: 456,
            ..Default::default()
        };
        self.leave_part();
        let area = self.selected_area();
        self.apply_m1_edit("Text box", |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_text_box(&[], def, None);
            let code = (0..doc.cursor()).rev().find(|&i| doc.box_at(i).is_some());
            if let Some(at) = code {
                doc.change_box(at, |b| b.height.0 = 1);
            }
        });
        self.open_part_before_cursor();
    }

    /// Leave the part for a moment: what [`Self::resume_part`] needs to go on with it.
    pub fn suspend_part(&mut self) -> Option<(usize, bool, usize)> {
        let link = self.active().part.as_ref().filter(|p| p.live.is_some())?;
        let place = (link.at, link.caption, self.document().cursor());
        self.part_waits = true;
        self.leave_part();
        Some(place)
    }

    pub fn resume_part(&mut self, (at, caption, cursor): (usize, bool, usize)) {
        let open = self.open_part_view(at, caption);
        self.part_waits = false;
        if open {
            self.active_mut().document.set_cursor(cursor);
            self.re_render_at_caret();
        }
    }

    /// Before a print or an export: leave the part that is edited, on the page or in a window, for
    /// the document it belongs to. `true` if the window shows another text now.
    pub fn show_whole_document(&mut self) -> bool {
        if self.leave_part() {
            return true;
        }
        self.part_parent_index(self.active_session).is_some_and(|parent| self.switch_document(parent))
    }

    /// The layout the window shows while a part is edited on the page.
    pub(super) fn layout_with_part(&mut self) -> Option<wp_core::DocumentLayout> {
        self.sync_part();
        let index = self.active_session;
        let parent = self.page_session();
        let link = self.sessions[index].part.clone()?;
        let live = link.live?;
        let s = &mut self.sessions[parent];
        let layout = self.renderer.visible_layout(&s.document, &self.config, &mut s.layout_cache).0;
        let part = &self.sessions[index].document;
        let place = PartOnPage {
            pid: link.pid,
            code: link.at,
            caption: link.caption,
            footer: live.footer,
            page: live.page,
        };
        Some(layout.with_part(place, part.tokens(), part.cursor()))
    }

    /// A click on a header, a note or the text of a box begins to edit it, and one beside the part
    /// that is edited ends that. `true` if the window shows another text now.
    pub(super) fn follow_click(&mut self, px_x: i32, px_y: i32) -> bool {
        let rv = self.rendered();
        if px_y >= rv.split_y_px as i32 || self.active().view().is_continuous() {
            return false;
        }
        let Some(rect) = rv.page_rects.iter().find(|r| {
            (r.x..r.x + r.w).contains(&px_x) && (r.y..r.y + r.h).contains(&px_y)
        }) else {
            return false;
        };
        let Some(page) = rv.document_layout.pages.get(rect.page_index) else { return false };
        let dpi = self.config.dpi.max(1);
        let x = rv.scale.unscale_px_to_wpu(px_x - rect.x, dpi);
        let y = rect.content_y_offset_wpu + rv.scale.unscale_px_to_wpu(px_y - rect.y, dpi);
        let hit = page.part_at_wpu(x, y);
        let page_index = page.page_index;
        if self.on_page() {
            // The space around its lines belongs to the part.
            let inside = !page.lines.is_empty() && {
                let top = page.lines.iter().map(|l| l.y_top_wpu).min().unwrap_or(0);
                let bottom = page.lines.iter().map(|l| l.y_top_wpu + l.line_height_wpu).max().unwrap_or(0);
                let left = page.lines.iter().map(|l| l.margin_left_wpu).min().unwrap_or(0);
                let right = page.lines.iter().map(|l| page.page_width_wpu - l.margin_right_wpu).max().unwrap_or(0);
                (top - 40..bottom + 40).contains(&y) && (left - 300..right + 300).contains(&x)
            };
            if inside && hit.is_none() {
                return false;
            }
            self.leave_part();
            self.follow_click(px_x, px_y);
            return true;
        }
        let Some(pid) = hit.filter(|_| self.active().part.is_none()) else { return false };
        let near = self.document().cursor();
        let Some(at) = self.document().part_code_of(pid, near) else { return false };
        let caption = self.document().part_at(at, true).is_some_and(|p| p.1 == pid)
            && self.document().part_at(at, false).is_none_or(|p| p.1 != pid);
        if !self.open_part_view(at, caption) {
            return false;
        }
        if let Some(live) = self.active_mut().part.as_mut().and_then(|p| p.live.as_mut()) {
            live.page = page_index;
        }
        self.re_render();
        true
    }

    /// Whether the mouse is over text that a click would begin to edit: that of a box.
    pub fn over_part_text(&self, px_x: i32, px_y: i32) -> bool {
        let rv = self.rendered();
        let Some(rect) = rv.page_rect_for_point(px_x, px_y) else { return false };
        let Some(page) = rv.document_layout.pages.get(rect.page_index) else { return false };
        let dpi = self.config.dpi.max(1);
        let x = rv.scale.unscale_px_to_wpu(px_x - rect.x, dpi);
        let y = rect.content_y_offset_wpu + rv.scale.unscale_px_to_wpu(px_y - rect.y, dpi);
        !self.active().view().is_continuous() && page.part_at_wpu(x, y).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_core::{HeaderFooterKind, HeaderFooterOccurrence};

    fn chars(text: &str) -> Vec<Token> {
        text.chars().map(Token::Char).collect()
    }

    fn state(doc: Document) -> AppState {
        AppState::new(doc, RenderConfig { width_px: 900, height_px: 1200, ..RenderConfig::default() })
    }

    /// Where the letter at `token` of the edited text stands in the window.
    fn place(s: &AppState, lines: &[wp_core::layout::LayoutLine], text: &str) -> (i32, i32) {
        let line = lines.iter().find(|l| l.text().contains(text)).unwrap_or_else(|| panic!("{text} is not shown"));
        let at = line.text().find(text).unwrap();
        let rv = s.rendered();
        let px = |wpu: i32| rv.scale.wpu_to_px(wpu, s.config.dpi);
        let g = &line.glyphs[at];
        (rv.page_rects[0].x + px(g.x_wpu) + 1, rv.page_rects[0].y + px(line.y_top_wpu + line.line_height_wpu / 2))
    }

    /// As in live WP 8.1: a click in the header goes on typing there, with the text of the page in
    /// view, and a click in the text comes back. One Undo takes the visit back.
    #[test]
    fn a_header_and_a_note_are_edited_where_they_are_clicked() {
        let mut doc = Document::new();
        doc.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &chars("The header"));
        doc.insert_str("Body of the text.");
        doc.insert_footnote(&chars("A note"));
        doc.insert_str("\nLine two");
        let mut s = state(doc);
        let page = s.rendered().document_layout.pages[0].clone();
        let (x, y) = place(&s, &page.header_lines, "header");
        s.click_at(x, y, 0, false);
        assert!(s.on_page());
        assert_eq!((s.document_count(), s.window_title().contains("Header A")), (1, true), "{}", s.window_title());
        s.insert_text("big ");
        let page = s.rendered().document_layout.pages[0].clone();
        assert_eq!(page.lines[0].text(), "The big header");
        assert!(page.other_lines.iter().any(|l| l.text().starts_with("Body of")));
        // The caret stands behind what was typed.
        let caret = s.rendered().document_layout.cursor.unwrap().cursor;
        assert_eq!(caret.x_wpu, page.lines[0].glyphs[8].x_wpu);
        // The keys stay in the header.
        s.move_line_end(false);
        s.insert_text("s");
        s.move_up(false);
        s.insert_text(">");

        let (x, y) = place(&s, &page.footnote_lines, "note");
        s.click_at(x, y, 0, false);
        assert!(s.window_title().contains("Footnote"), "{}", s.window_title());
        s.insert_text("short ");
        let (x, y) = place(&s, &s.rendered().document_layout.pages[0].other_lines.clone(), "two");
        s.click_at(x, y, 0, false);
        assert!(!s.on_page());
        s.insert_text("and ");
        let text = |s: &AppState, at: usize| s.document().part_text(at).unwrap().1;
        let doc = s.document();
        let header = doc.header_code_near(0, 0).unwrap();
        let note = (0..doc.tokens().len()).find(|&i| doc.part_at(i, false).is_some_and(|p| p.0 == PartKind::Footnote)).unwrap();
        assert!(doc.plain_text().ends_with("Line and two"), "{}", doc.plain_text());
        assert_eq!((text(&s, header).as_str(), text(&s, note).as_str()), (">The big headers", "A short note"));
        s.undo();
        s.undo();
        assert_eq!((text(&s, header).as_str(), text(&s, note).as_str()), (">The big headers", "A note"));
        s.undo();
        assert_eq!(text(&s, header), "The header");
        s.redo();
        assert_eq!(text(&s, header), ">The big headers");
    }

    /// A document in which only a part was changed so far is not saved: the timed backup must write it while
    /// the part is still open.
    #[test]
    fn the_timed_backup_holds_the_text_of_an_open_part() {
        let mut doc = Document::new();
        doc.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &chars("Top"));
        doc.insert_str("Body");
        let mut s = state(doc);
        let root = std::env::temp_dir().join(format!("wx_part_backup_{}", std::process::id()));
        s.enable_backups(root.clone());
        let at = s.document().header_code_near(0, 0).unwrap();
        assert!(s.open_part_view(at, false) && s.on_page());
        assert!(!s.sessions[0].dirty);
        s.insert_text("x");
        assert_eq!(s.write_backups(), None);
        assert!(s.sessions[0].backup_slot.is_some(), "no backup was written");
        s.leave_part();
        s.close_backups();
        _ = std::fs::remove_dir_all(root);
    }

    /// The text of a box and its caption, a header that is new and empty, and the places of the page
    /// that end editing.
    #[test]
    fn boxes_and_new_headers_are_edited_on_the_page() {
        let mut doc = Document::new();
        doc.insert_str("Line one\n");
        let def = wp_core::GraphicsBoxDef {
            kind: wp_core::GraphicsBoxKind::TextBox,
            width_wpu: 3000,
            height_wpu: 1200,
            ..Default::default()
        };
        doc.insert_text_box(&chars("In the box"), def, None);
        doc.insert_str("Line two");
        let mut s = state(doc);
        let lines = match &s.rendered().document_layout.pages[0].graphics_boxes[0].content {
            wp_core::layout::LayoutBoxContent::TextBox { lines } => lines.clone(),
            other => panic!("{other:?}"),
        };
        let (x, y) = place(&s, &lines, "box");
        assert!(s.over_part_text(x, y));
        s.click_at(x, y, 0, false);
        assert!(s.window_title().contains("Text Box Editor"), "{}", s.window_title());
        s.insert_text("red ");
        s.delete_backward();
        s.insert_text("-");
        assert_eq!(s.rendered().document_layout.pages[0].lines[0].text(), "In the red-box");
        // Before a print or a save the document holds the text.
        assert!(s.show_whole_document());
        let at = (0..s.document().tokens().len()).find(|&i| s.document().box_at(i).is_some()).unwrap();
        assert_eq!(s.document().part_text(at).unwrap().1, "In the red-box");

        // Insert > Text Box: the cursor is in the new box, which grows with its text.
        s.create_text_box();
        assert!(s.on_page() && s.window_title().contains("Text Box Editor"), "{}", s.window_title());
        let low = s.rendered().document_layout.pages[0].graphics_boxes.last().unwrap().height_wpu;
        s.insert_text("One\nTwo\nThree");
        assert_eq!(s.rendered().document_layout.pages[0].lines.len(), 3);
        assert!(s.rendered().document_layout.pages[0].graphics_boxes.last().unwrap().height_wpu > low);
        s.leave_part();

        // A new footer shows its cursor at the foot of the page before anything is typed.
        s.insert_header_footer(HeaderFooterKind::FooterA, HeaderFooterOccurrence::Every, "");
        assert!(s.open_part_before_cursor());
        assert!(s.on_page());
        let caret = s.rendered().document_layout.cursor.unwrap().cursor;
        assert!(caret.y_top_wpu > 11_000, "{caret:?}");
        s.insert_text("Foot\n");
        let caret = s.rendered().document_layout.cursor.unwrap().cursor;
        let page = s.rendered().document_layout.pages[0].clone();
        assert_eq!(page.lines[0].text(), "Foot");
        assert!(caret.y_top_wpu > page.lines[0].y_top_wpu, "the line behind the return");
        s.leave_part();
        assert_eq!(s.document_count(), 1);
        assert!(s.document().plain_text().contains("Line two"));
    }

    #[test]
    fn the_recorder_writes_what_is_done_to_parts_and_tables() {
        let mut s = AppState::new(Document::new(), wp_render::RenderConfig::default());
        s.start_macro_recording(None);
        s.insert_text("Q one");
        s.insert_footnote("");
        assert!(s.open_part_before_cursor());
        s.insert_text("note");
        s.leave_part();
        s.create_text_box();
        s.insert_text("in it");
        // Opening a dialog leaves the part for a moment; nothing of that is recorded.
        let place = s.suspend_part().unwrap();
        s.resume_part(place);
        s.leave_part();
        s.insert_text("\n");
        s.insert_table(3, 1);
        s.insert_text("a");
        s.table_next_cell();
        s.table_insert_row(false);
        // Going into the box again.
        let at = (0..s.document().tokens().len()).find(|&i| s.document().box_at(i).is_some()).unwrap();
        assert!(s.open_part_view(at, false));
        s.insert_text("x");
        s.leave_part();
        let source = s.macro_recorder.to_source();
        let lines: Vec<&str> = source.lines().skip(1).collect();
        assert_eq!(
            lines,
            [
                "Type ({Text: \"Q one\"})",
                "FootnoteCreate ()",
                "Type ({Text: \"note\"})",
                "Close ()",
                "TextBoxCreate ()",
                "Type ({Text: \"in it\"})",
                "Close ()",
                "HardReturn ()",
                "TableCreate (Columns: 3; Rows: 1)",
                "TablePosition (PositionVal: AlignFull!)",
                "Type ({Text: \"a\"})",
                "PosTableTopCellNext ()",
                "TableInsertRow (NumberOfRows: 1; InsertPosition: After!)",
                "BoxEdit (BoxNumber: 1)",
                "BoxContentEdit ()",
                "Type ({Text: \"x\"})",
                "Close ()",
                "BoxEnd (State: Save!)",
            ]
        );
    }

    /// Each of these was played in live WP 8.1 and gave the codes of the window.
    #[test]
    fn the_recorder_writes_moves_and_codes_as_wp_does() {
        let recorded = |edit: &dyn Fn(&mut AppState)| {
            let mut s = AppState::new(Document::new(), wp_render::RenderConfig::default());
            s.start_macro_recording(None);
            edit(&mut s);
            s.macro_recorder.to_source().lines().skip(1).map(str::to_string).collect::<Vec<_>>()
        };
        assert_eq!(
            recorded(&|s| {
                s.insert_text("Qa bb");
                s.move_word_left(true);
                s.toggle_attribute(wp_core::Attribute::Italic);
                s.move_doc_end(false);
                s.move_left(false);
                s.toggle_select_mode();
                s.move_up(false);
                s.toggle_select_mode();
                s.insert_tab_or_indent();
                s.set_font_size_only(20.0);
                s.insert_margins(1.5, 1.0, 1.0, 1.0);
            }),
            [
                "Type ({Text: \"Qa bb\"})",
                "SelectWordPrevious ()",
                "AttributeAppearanceToggle ({Attrib: Italics!})",
                "PosDocBottom ()",
                "PosCharPrevious ()",
                "SelectMode (State: On!)",
                "PosLineUp ()",
                "SelectMode (State: Off!)",
                "Tab ()",
                "FontSize (FontSize: 20.0p)",
                "MarginLeft (MarginWidth: 1.50\")",
            ]
        );
        assert_eq!(
            recorded(&|s| {
                s.insert_outline_item(1, false, "");
                s.demote_outline();
                s.promote_outline();
                s.insert_token(wp_core::Token::HardReturn);
            }),
            ["OutlineParagraphNumber (Level: 1)", "OutlineParagraphDemote ()", "OutlineParagraphPromote ()", "HardReturn ()"]
        );
        assert_eq!(
            recorded(&|s| {
                s.insert_force_page(wp_core::codes::ForcedPage::Odd);
                s.insert_widow_orphan(true);
                s.insert_center_page(wp_core::codes::CenterPageMode::CurrentOn);
                s.insert_hanging_indent();
                s.set_columns(wp_core::ColumnType::Newspaper, 2, 0.5);
                s.discontinue_columns();
            }),
            [
                "ForcePage (EvenOddNew: Odd!)",
                "WidowOrphan (State: On!)",
                "CenterCurrentPage (State: On!)",
                "ParagraphHangingIndent ()",
                "ColumnsDefinition (ColumnsType: Newspaper!; VerticalSpacing: 1.00; {Spacing: 0.5000; SpacingDef: NotFixed!; Spacing: 0.5\"; SpacingDef: Fixed!; Spacing: 0.5000; SpacingDef: NotFixed!})",
                "ColumnsOff ()",
            ]
        );
    }

    /// Live WP 8.1 centers the paragraph wherever the cursor is in it.
    #[test]
    fn codes_of_a_paragraph_stand_in_front_of_its_text() {
        let mut s = AppState::new(Document::new(), wp_render::RenderConfig::default());
        s.insert_text("one\ntwo three");
        s.insert_justification(wp_core::Justification::Center);
        s.insert_line_spacing(2.0);
        s.insert_justification(wp_core::Justification::Right);
        assert_eq!(s.document().reveal_codes_string().split("[HRt]").nth(1).unwrap(), "[Ln Spacing:2.00][Just:Right]two three");
        for _ in 0..3 {
            assert!(s.undo());
        }
        assert!(!s.document().reveal_codes_string().contains("[Just"));
    }
}
