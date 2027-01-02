//! View > Shadow Cursor: a click in empty space puts the cursor there. WP 8.1 shows where that is and
//! writes hard returns, and tabs, a centre or a flush right code (docs/re/39-editing-selections.md,
//! section 8).

use super::*;
use wp_core::layout::{LayoutLine, LineBreakKind};

/// Where a click would put the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShadowPlace {
    /// On the canvas: column of the line of the cursor, its top and its height.
    pub x: i32,
    pub y: i32,
    pub height: i32,
    pub align: ShadowAlign,
    /// Hard returns to write at the end of the document.
    returns: usize,
    /// Where the codes go, and whether text stands in front of them on the line.
    at: usize,
    behind_text: bool,
    tabs: usize,
    /// The place is below columns, which end here.
    columns_end: bool,
    /// Justification at the end of the document.
    justification: Justification,
}

/// Which way text typed there goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShadowAlign {
    Right,
    Both,
    Left,
    /// In a cell of a table: the end of its text, without an arrow. Nothing is written.
    Mark,
}

/// Empty space this near behind the text of a line belongs to the text: a click there goes to its end.
const NEAR_TEXT_WPU: i32 = 1200;

impl AppState {
    pub fn shadow_cursor(&self) -> bool {
        self.preferences.display.shadow_cursor
    }

    /// The answer of the warning of View > Web Page.
    pub fn stop_web_page_warning(&mut self) {
        self.preferences.display.web_page_warning = false;
        self.keep_preferences();
    }

    /// View > Shadow Cursor.
    pub fn toggle_shadow_cursor(&mut self) {
        self.preferences.display.shadow_cursor ^= true;
        self.keep_preferences();
    }

    /// The place the shadow cursor shows with the mouse at a place of the canvas. `None` over text and
    /// outside of the text area.
    pub fn shadow_at_px(&self, px_x: i32, px_y: i32) -> Option<ShadowPlace> {
        let s = self.active();
        if !self.shadow_cursor() || self.suppress_cursor || self.pending || s.part.is_some() || !matches!(s.view(), ViewMode::PageDirect | ViewMode::Draft) {
            return None;
        }
        let rv = self.rendered();
        if px_y >= rv.split_y_px as i32 || self.selection_pair().is_some() {
            return None;
        }
        let inside = |r: &&wp_render::PageScreenRect| {
            (r.x..r.x + r.w).contains(&px_x) && (r.y..r.y + r.h).contains(&px_y)
        };
        // Draft view has no paper below the text, and yet a place there.
        let under = |r: &&wp_render::PageScreenRect| s.view() == ViewMode::Draft && (r.x..r.x + r.w).contains(&px_x) && px_y >= r.y;
        let rect = rv.page_rects.iter().find(inside).or_else(|| rv.page_rects.last().filter(under))?;
        let layout = &rv.document_layout;
        let page = layout.pages.get(rect.page_index)?;
        let dpi = self.config.dpi.max(1);
        let to_wpu = |px: i32| rv.scale.unscale_px_to_wpu(px, dpi);
        let (x, y) = (to_wpu(px_x - rect.x), rect.content_y_offset_wpu + to_wpu(px_y - rect.y));
        if page.part_at_wpu(x, y).is_some() || rv.boxes_px().iter().any(|(_, r)| {
            (r.x..r.x + r.w).contains(&px_x) && (r.y..r.y + r.h).contains(&px_y)
        }) {
            return None;
        }
        let last = page.lines.last()?;
        let in_cell = |l: &LayoutLine| {
            page.cells().any(|(_, [x0, y0, x1, y1])| {
                (y0..y1).contains(&l.y_top_wpu) && (x0..x1).contains(&l.margin_left_wpu)
            })
        };
        let to_px = |wpu: i32| rv.scale.wpu_to_px(wpu, dpi);
        // In a cell the cursor goes to the text that is there.
        if let Some((_, [x0, y0, x1, y1])) = page.cells().find(|(_, [x0, y0, x1, y1])| (*x0..*x1).contains(&x) && (*y0..*y1).contains(&y)) {
            let inside = |l: &&LayoutLine| (y0..y1).contains(&l.y_top_wpu) && (x0..x1).contains(&l.margin_left_wpu);
            let line = page.lines.iter().filter(inside).rfind(|l| l.y_top_wpu <= y).or_else(|| page.lines.iter().find(inside))?;
            let end = line.x_start_wpu + line.width_wpu;
            if y < line.y_top_wpu + line.line_height_wpu && (line.x_start_wpu - 24..end).contains(&x) {
                return None;
            }
            return Some(ShadowPlace {
                x: rect.x + to_px(end),
                y: rect.y + to_px(line.y_top_wpu - rect.content_y_offset_wpu),
                height: to_px(line.line_height_wpu).max(8),
                align: ShadowAlign::Mark,
                returns: 0,
                at: line.end_token,
                behind_text: true,
                tabs: 0,
                columns_end: false,
                justification: line.justification,
            });
        }
        let in_columns = !page.column_frames.is_empty();
        let bottom = page.lines.iter().map(|l| l.y_top_wpu + l.line_height_wpu).max()?;
        let below = y >= if in_columns { bottom } else { last.y_top_wpu + last.line_height_wpu };
        let sides = |l: &LayoutLine| (l.margin_left_wpu, page.page_width_wpu - l.margin_right_wpu);
        let (left, right) = if in_columns && below {
            (page.margin_left_wpu, page.page_width_wpu - page.margin_right_wpu)
        } else if in_columns {
            // Each column has its own edges and its own middle.
            page.lines.iter().map(sides).find(|(l, r)| (l - 24..r + 24).contains(&x))?
        } else {
            sides(last)
        };
        if !(left - 24..right + 24).contains(&x) {
            return None;
        }
        let (line, returns) = if below {
            let is_end = last.ended_by == LineBreakKind::EndOfDocument && page.page_index + 1 == layout.pages.len();
            if !is_end || in_cell(last) || y >= page.body_bottom_wpu {
                return None;
            }
            let from = if in_columns { bottom } else { last.y_top_wpu };
            (last, ((y - from) / last.line_height_wpu.max(1)) as usize)
        } else {
            let on = |l: &&LayoutLine| (l.y_top_wpu..l.y_top_wpu + l.line_height_wpu).contains(&y) && (!in_columns || sides(l).0 == left);
            let mut lines = page.lines.iter().filter(on);
            let line = lines.next()?;
            let ends = matches!(line.ended_by, LineBreakKind::HardReturn | LineBreakKind::EndOfDocument);
            if lines.next().is_some() || !ends || in_cell(line) || line.justification != Justification::Left {
                return None;
            }
            (line, 0)
        };
        let columns_end = in_columns && below;
        let behind_text = returns == 0 && !columns_end && !line.glyphs.is_empty();
        let text_end = if behind_text { line.x_start_wpu + line.width_wpu } else { left };
        if behind_text && x < text_end + NEAR_TEXT_WPU {
            return None;
        }
        let places = self.tab_places(left, right, text_end, behind_text);
        // The nearest of the tab stops, the middle and the right margin.
        let tab = places.iter().enumerate().min_by_key(|(_, p)| (**p - x).abs()).map(|(i, p)| (*p, i + 1));
        let start = (!behind_text).then_some((left, 0));
        let stop = [start, tab].into_iter().flatten().min_by_key(|(p, _)| (p - x).abs());
        let middle = (left + right) / 2;
        let mut best = stop.map(|(p, tabs)| (p, ShadowAlign::Right, tabs));
        for (p, align) in [(middle, ShadowAlign::Both), (right, ShadowAlign::Left)] {
            if best.is_none_or(|b| (p - x).abs() <= (b.0 - x).abs()) && p > text_end {
                best = Some((p, align, 0));
            }
        }
        let (at_x, align, tabs) = best?;
        if returns == 0 && !behind_text && !columns_end && tabs == 0 && align == ShadowAlign::Right {
            return None;
        }
        let y_top = if columns_end { bottom } else { line.y_top_wpu } + returns as i32 * line.line_height_wpu;
        Some(ShadowPlace {
            x: rect.x + to_px(at_x),
            y: rect.y + to_px(y_top - rect.content_y_offset_wpu),
            height: to_px(line.line_height_wpu).max(8),
            align,
            returns,
            at: line.end_token,
            behind_text,
            tabs,
            columns_end,
            justification: line.justification,
        })
    }

    /// The left tab stops behind `from`, as places on the page.
    fn tab_places(&self, left: i32, right: i32, from: i32, behind_text: bool) -> Vec<i32> {
        let set = self.document().active_tab_set_at_cursor();
        let first = from + if behind_text { 60 } else { 1 };
        let stops: Vec<i32> = if set.stops.is_empty() {
            (1..).map(|i| left + 600 * i).take_while(|&x| x < right).collect()
        } else {
            let origin = if set.relative { i32::from(set.origin_wpu) } else { 0 };
            let base = if set.relative { left } else { 0 };
            set.stops.iter().map(|s| base + i32::from(s.pos_wpu) - origin).filter(|&x| x < right).collect()
        };
        stops.into_iter().filter(|&x| x >= first).collect()
    }

    /// Write what takes the cursor to `place`.
    pub fn go_to_shadow(&mut self, place: ShadowPlace) {
        self.apply_m1_edit("", |doc, sel| {
            *sel = None;
            doc.set_cursor(place.at);
            if place.align == ShadowAlign::Mark {
                return;
            }
            if place.columns_end {
                doc.insert_columns_off();
            }
            // Below centred or right-aligned text that alignment is taken back behind the first return, unless
            // the click is where it puts the cursor anyway.
            let same = match place.justification {
                Justification::Center => Some(place.align == ShadowAlign::Both),
                Justification::Right => Some(place.align == ShadowAlign::Left),
                _ => None,
            };
            for i in 0..place.returns {
                doc.insert_token(Token::HardReturn);
                if i == 0 && same == Some(false) {
                    doc.insert_justification(Justification::Left);
                }
            }
            match place.align {
                _ if same == Some(true) => {}
                ShadowAlign::Mark => {}
                ShadowAlign::Right => {
                    for _ in 0..place.tabs {
                        if place.behind_text {
                            doc.insert_token(Token::RawVariable(RawVariableFunction::hard_left_indent()));
                        } else {
                            doc.insert_token(Token::Tab);
                        }
                    }
                }
                ShadowAlign::Both => doc.insert_tab_action(TabAction::CenterOnMargins { dot_leader: false }),
                ShadowAlign::Left => doc.insert_tab_action(TabAction::FlushRight { dot_leader: false }),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(text: &str, x_in: f64, line: i32) -> String {
        let mut doc = Document::new();
        doc.insert_str(text);
        let cfg = RenderConfig { width_px: 900, height_px: 900, show_cursor: true, ..RenderConfig::default() };
        let mut s = AppState::new(doc, cfg);
        let rect = s.rendered().page_rects[0];
        let (x, y) = (rect.x + (x_in * 100.0) as i32, rect.y + 100 + line * 19 + 9);
        if let Some(place) = s.shadow_at_px(x, y) {
            s.go_to_shadow(place);
        }
        s.insert_text("Q");
        s.document().reveal_codes_string()
    }

    /// Live WP 8.1 wrote these below centred and right-aligned text.
    #[test]
    fn below_centred_text_the_alignment_is_taken_back() {
        let below = |just: Justification, x_in: f64| {
            let mut doc = Document::new();
            doc.insert_justification(just);
            doc.insert_str("two");
            let cfg = RenderConfig { width_px: 900, height_px: 900, show_cursor: true, ..RenderConfig::default() };
            let mut s = AppState::new(doc, cfg);
            let rect = s.rendered().page_rects[0];
            let place = s.shadow_at_px(rect.x + (x_in * 100.0) as i32, rect.y + 100 + 2 * 19 + 9).unwrap();
            s.go_to_shadow(place);
            s.insert_text("Q");
            s.document().reveal_codes_string().split_once("two").unwrap().1.to_string()
        };
        use Justification::{Center, Right};
        assert_eq!(below(Center, 4.25), "[HRt][HRt]Q");
        assert_eq!(below(Center, 1.64), "[HRt][Just:Left][HRt][Tab]Q");
        assert_eq!(below(Center, 7.47), "[HRt][Just:Left][HRt][Hd Flush Right]Q");
        assert_eq!(below(Right, 7.47), "[HRt][HRt]Q");
        assert_eq!(below(Right, 4.25), "[HRt][Just:Left][HRt][Hd Center on Marg]Q");
    }

    /// Live WP 8.1: in a cell the end of its text is shown, in a column its own edges and middle count, and a place
    /// below the columns ends them.
    #[test]
    fn cells_columns_and_draft_have_places_too() {
        let cfg = RenderConfig { width_px: 900, height_px: 900, show_cursor: true, ..RenderConfig::default() };
        let mut doc = Document::new();
        doc.insert_str("Before\nlast line");
        let mut draft = AppState::new(doc, cfg);
        draft.set_view_mode(ViewMode::Draft);
        let rect = draft.rendered().page_rects[0];
        let place = draft.shadow_at_px(rect.x + 425, rect.y + 200).unwrap();
        assert!(place.align == ShadowAlign::Both && place.returns > 3, "{place:?}");

        let mut doc = Document::new();
        doc.insert_table(3, 2, None, &[], None);
        let s = AppState::new(doc, cfg);
        let rect = s.rendered().page_rects[0];
        let place = s.shadow_at_px(rect.x + 500, rect.y + 115).unwrap();
        assert_eq!((place.align, place.returns), (ShadowAlign::Mark, 0));

        let mut doc = Document::new();
        doc.insert_columns_define(wp_core::ColumnType::Newspaper, 2, 600, None, 65_536);
        doc.insert_str("One\nTwo words\n");
        let mut s = AppState::new(doc, cfg);
        let rect = s.rendered().page_rects[0];
        // Columns of 3.25 and a half inch between them: the middle of the first is at 2.5 inches.
        let place = s.shadow_at_px(rect.x + 250, rect.y + 108).unwrap();
        assert_eq!((place.align, place.x - rect.x), (ShadowAlign::Both, 250));
        let place = s.shadow_at_px(rect.x + 250, rect.y + 250).unwrap();
        s.go_to_shadow(place);
        s.insert_text("Q");
        let codes = s.document().reveal_codes_string();
        assert_eq!(codes.split_once("words").unwrap().1, format!("[HRt][HCol][Col Def]{}{}Q", "[HRt]".repeat(5), "[Tab]".repeat(3)));
    }

    /// Seen in live WP 8.1 with margins of an inch, on a line behind text and below the text.
    #[test]
    fn a_click_in_empty_space_writes_returns_and_an_alignment() {
        let below = |x| click("one\ntwo", x, 4).replace("one[HRt]two[HRt][HRt][HRt]", "");
        assert_eq!(below(1.06), "Q");
        assert_eq!(below(1.64), "[Tab]Q");
        assert_eq!(below(4.25), "[Hd Center on Marg]Q");
        assert_eq!(below(7.47), "[Hd Flush Right]Q");
        assert_eq!(below(6.94), format!("{}Q", "[Tab]".repeat(12)));
        // On a line with text: nothing within an inch of it, then indents from tab stop to tab stop.
        assert!(click("one\ntwo", 1.9, 0).contains("Qone") || click("one\ntwo", 1.9, 0).ends_with("twoQ"));
        assert_eq!(click("one\ntwo", 2.5, 0), format!("one{}Q[HRt]two", "[Hd Left Ind]".repeat(3)));
        assert!(click("one\ntwo", 4.25, 0).starts_with("one[Hd Center on Marg]Q"));
    }
}
