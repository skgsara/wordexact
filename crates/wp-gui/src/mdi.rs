//! Classic Motif MDI tab bar and cascaded multi-document workspace widgets.
//!
//! Layout and hit-testing math is isolated in pure functions so it is unit-tested
//! without X11. Single-document `Maximized` mode adds `0 px` of chrome overhead,
//! preserving exact Phase 3 and Phase 6 canvas coordinates.

use crate::canvas::UiAction;
use crate::state::{AppState, MdiMode};
use crate::SCROLL_W;
use fltk::app;
use fltk::button::Button;
use fltk::draw;
use fltk::enums::{Align, Color, ColorDepth, Damage, Event, Font, FrameType};
use fltk::frame::Frame;
use fltk::group::{Flex, Group};
use fltk::prelude::*;
use fltk::widget::Widget;
use std::cell::RefCell;
use std::rc::Rc;

/// Height of the Motif document tab strip when visible (`0 px` in single-doc default).
pub const DOC_TAB_H: i32 = 22;

/// Height of the classic `#000080` navy titlebar inside each cascaded MDI child frame.
pub const CASCADE_TITLE_H: i32 = 22;

/// Outer Motif bevel thickness around a cascaded MDI child frame.
pub const CASCADE_BEVEL: i32 = 2;

const MOTIF_BG: Color = Color::from_rgb(211, 211, 211);
const MOTIF_DARK: Color = Color::from_rgb(116, 116, 116);
const MOTIF_BACKDROP: Color = Color::from_rgb(128, 128, 128);
const MOTIF_NAVY: Color = Color::from_rgb(0, 0, 128);

/// Integer pixel rectangle (top-left origin).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// Geometry of a single tab inside `MdiTabBar`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabRect {
    pub index: usize,
    pub rect: Rect,
    pub close_rect: Rect,
}

/// Hit-test outcome for `MdiTabBar`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabBarHit {
    Tab(usize),
    CloseTab(usize),
    NewTab,
    None,
}

/// Geometry of a single MDI child window frame in `MdiMode::Cascaded`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CascadeFrameRect {
    pub doc_index: usize,
    pub rect: Rect,
    pub title_rect: Rect,
    pub body_rect: Rect,
    pub active: bool,
}

/// Compute per-tab rectangles and the trailing `[+]` button rectangle inside `bar_w`.
pub fn compute_tab_rects(bar_w: i32, labels: &[String]) -> (Vec<TabRect>, Rect) {
    let n = labels.len();
    let new_btn_w = 24;
    let pad_x = 2;
    let gap = 2;
    let avail = (bar_w - pad_x * 2 - new_btn_w - gap).max(1);
    let mut tabs = Vec::with_capacity(n);

    if n > 0 {
        let natural_w: Vec<i32> = labels
            .iter()
            .map(|lbl| ((lbl.chars().count() as i32) * 7 + 34).clamp(96, 190))
            .collect();
        let total_nat: i32 = natural_w.iter().sum::<i32>() + gap * (n.saturating_sub(1) as i32);
        let max_per_tab = ((avail - gap * (n.saturating_sub(1) as i32)) / n as i32).max(40);
        let mut x = pad_x;
        for (i, nw) in natural_w.into_iter().enumerate() {
            let tw = if total_nat <= avail {
                nw
            } else {
                nw.min(max_per_tab).max(40)
            };
            let close_w = 14;
            let close_h = 14;
            let close_rect = Rect {
                x: (x + tw - close_w - 4).max(x + 2),
                y: (DOC_TAB_H - close_h) / 2,
                w: close_w,
                h: close_h,
            };
            tabs.push(TabRect {
                index: i,
                rect: Rect {
                    x,
                    y: 2,
                    w: tw,
                    h: DOC_TAB_H - 2,
                },
                close_rect,
            });
            x += tw + gap;
        }
        let plus_x = x.min((bar_w - new_btn_w - pad_x).max(pad_x));
        let plus_rect = Rect {
            x: plus_x,
            y: 2,
            w: new_btn_w,
            h: DOC_TAB_H - 4,
        };
        (tabs, plus_rect)
    } else {
        (
            tabs,
            Rect {
                x: pad_x,
                y: 2,
                w: new_btn_w,
                h: DOC_TAB_H - 4,
            },
        )
    }
}

/// Pure hit-test function for `MdiTabBar` local coordinates.
pub fn hit_test_tab_bar(
    x: i32,
    y: i32,
    bar_w: i32,
    bar_h: i32,
    labels: &[String],
) -> TabBarHit {
    if bar_h <= 0 || x < 0 || y < 0 || x >= bar_w || y >= bar_h {
        return TabBarHit::None;
    }
    let (tabs, plus_rect) = compute_tab_rects(bar_w, labels);
    if plus_rect.contains(x, y) {
        return TabBarHit::NewTab;
    }
    for tr in &tabs {
        if tr.rect.contains(x, y) {
            if tr.close_rect.contains(x, y) {
                return TabBarHit::CloseTab(tr.index);
            }
            return TabBarHit::Tab(tr.index);
        }
    }
    TabBarHit::None
}

/// Compute z-ordered cascade child frame rectangles (active frame is always emitted last/on top).
pub fn compute_cascade_frames(
    area_w: i32,
    area_h: i32,
    count: usize,
    active: usize,
) -> Vec<CascadeFrameRect> {
    if count == 0 {
        return Vec::new();
    }
    let active_clamped = active.min(count - 1);
    let step_x = 22;
    let step_y = 24;
    let margin = 8;
    let max_slots = (((area_h - 260).max(0) / step_y).min((area_w - 420).max(0) / step_x) + 1)
        .max(1) as usize;
    let visible_slots = count.min(max_slots);
    let frame_w = (area_w - margin * 2 - step_x * (visible_slots.saturating_sub(1) as i32))
        .max(420.min(area_w.max(1)))
        .min(area_w.max(1));
    let frame_h = (area_h - margin * 2 - step_y * (visible_slots.saturating_sub(1) as i32))
        .max(260.min(area_h.max(1)))
        .min(area_h.max(1));

    let mut order: Vec<usize> = (0..count).filter(|&i| i != active_clamped).collect();
    order.push(active_clamped);

    order
        .into_iter()
        .enumerate()
        .map(|(z, doc_index)| {
            let slot = z % max_slots;
            let fx = (margin + step_x * slot as i32).min((area_w - frame_w).max(0));
            let fy = (margin + step_y * slot as i32).min((area_h - frame_h).max(0));
            let inner_x = fx + CASCADE_BEVEL;
            let inner_y = fy + CASCADE_BEVEL;
            let inner_w = (frame_w - CASCADE_BEVEL * 2).max(1);
            let inner_h = (frame_h - CASCADE_BEVEL * 2).max(1);
            let title_h = CASCADE_TITLE_H.min(inner_h);
            CascadeFrameRect {
                doc_index,
                rect: Rect {
                    x: fx,
                    y: fy,
                    w: frame_w,
                    h: frame_h,
                },
                title_rect: Rect {
                    x: inner_x,
                    y: inner_y,
                    w: inner_w,
                    h: title_h,
                },
                body_rect: Rect {
                    x: inner_x,
                    y: inner_y + title_h,
                    w: inner_w,
                    h: (inner_h - title_h).max(1),
                },
                active: doc_index == active_clamped,
            }
        })
        .collect()
}

/// The frames of the documents for an arrangement of the Window menu. The active frame comes
/// last (it is drawn on top and holds the live canvas), except in `Minimized`, where no
/// document is shown and the frames are the titles in document order.
pub fn compute_frames(
    mode: MdiMode,
    area_w: i32,
    area_h: i32,
    count: usize,
    active: usize,
) -> Vec<CascadeFrameRect> {
    if count == 0 {
        return Vec::new();
    }
    let active = active.min(count - 1);
    let frame = |doc_index: usize, x: i32, y: i32, w: i32, h: i32, is_active: bool| {
        let (w, h) = (w.max(1), h.max(1));
        let inner_w = (w - CASCADE_BEVEL * 2).max(1);
        let inner_h = (h - CASCADE_BEVEL * 2).max(1);
        let title_h = CASCADE_TITLE_H.min(inner_h);
        CascadeFrameRect {
            doc_index,
            rect: Rect { x, y, w, h },
            title_rect: Rect {
                x: x + CASCADE_BEVEL,
                y: y + CASCADE_BEVEL,
                w: inner_w,
                h: title_h,
            },
            body_rect: Rect {
                x: x + CASCADE_BEVEL,
                y: y + CASCADE_BEVEL + title_h,
                w: inner_w,
                h: (inner_h - title_h).max(1),
            },
            active: is_active,
        }
    };
    let n = count as i32;
    let mut frames: Vec<CascadeFrameRect> = match mode {
        MdiMode::Maximized | MdiMode::Cascaded => {
            return compute_cascade_frames(area_w, area_h, count, active)
        }
        // The last frame takes the pixels the division leaves over.
        MdiMode::TiledRows => (0..count)
            .map(|i| {
                let (top, bottom) = (area_h * i as i32 / n, area_h * (i as i32 + 1) / n);
                frame(i, 0, top, area_w, bottom - top, i == active)
            })
            .collect(),
        MdiMode::TiledColumns => (0..count)
            .map(|i| {
                let (left, right) = (area_w * i as i32 / n, area_w * (i as i32 + 1) / n);
                frame(i, left, 0, right - left, area_h, i == active)
            })
            .collect(),
        MdiMode::Minimized => {
            let (icon_w, icon_h) = (MINIMIZED_W, CASCADE_TITLE_H + CASCADE_BEVEL * 2);
            let per_row = (area_w / icon_w).max(1) as usize;
            return (0..count)
                .map(|i| {
                    let (col, row) = ((i % per_row) as i32, (i / per_row) as i32);
                    frame(i, col * icon_w, area_h - (row + 1) * icon_h, icon_w, icon_h, false)
                })
                .collect();
        }
    };
    let top = frames.remove(active);
    frames.push(top);
    frames
}

/// Width of the title a minimized document is shown as.
pub const MINIMIZED_W: i32 = 160;

/// Classic Motif document tab strip (hidden at `0 px` when only one document is open).
#[derive(Clone)]
pub struct MdiTabBar {
    inner: Widget,
}

fltk::widget_extends!(MdiTabBar, Widget, inner);

impl MdiTabBar {
    pub fn new(
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        state: Rc<RefCell<AppState>>,
        dispatch: Rc<dyn Fn(UiAction)>,
    ) -> Self {
        let mut inner = Widget::new(x, y, w, h, "");
        inner.set_frame(FrameType::NoBox);
        inner.visible_focus(false);

        {
            let st_rc = Rc::clone(&state);
            inner.draw(move |wid| {
                if !wid.visible() || wid.h() <= 0 {
                    return;
                }
                let wx = wid.x();
                let wy = wid.y();
                let ww = wid.w();
                let wh = wid.h();
                let (labels, active_idx) = match st_rc.try_borrow() {
                    Ok(st) => (st.document_tab_labels(), st.active_document_index()),
                    Err(_) => return,
                };
                draw::draw_rect_fill(wx, wy, ww, wh, MOTIF_BG);
                draw::set_draw_color(MOTIF_DARK);
                draw::draw_line(wx, wy + wh - 1, wx + ww, wy + wh - 1);

                let (tabs, plus_rect) = compute_tab_rects(ww, &labels);
                for tr in &tabs {
                    let is_active = tr.index == active_idx;
                    let tx = wx + tr.rect.x;
                    let ty = wy + tr.rect.y;
                    let tw = tr.rect.w;
                    let th = tr.rect.h;
                    draw::draw_box(
                        if is_active {
                            FrameType::UpBox
                        } else {
                            FrameType::ThinUpBox
                        },
                        tx,
                        ty,
                        tw,
                        if is_active { th + 1 } else { th },
                        if is_active {
                            MOTIF_BG
                        } else {
                            Color::from_rgb(196, 196, 196)
                        },
                    );
                    if is_active {
                        draw::set_draw_color(MOTIF_BG);
                        draw::draw_line(tx + 1, wy + wh - 1, tx + tw - 2, wy + wh - 1);
                    }
                    let lbl = &labels[tr.index];
                    draw::set_font(
                        if is_active {
                            Font::HelveticaBold
                        } else {
                            Font::Helvetica
                        },
                        11,
                    );
                    draw::set_draw_color(Color::Black);
                    let text_w = (tr.close_rect.x - tr.rect.x - 8).max(8);
                    draw::push_clip(tx + 5, ty + 1, text_w, th - 2);
                    draw::draw_text2(
                        lbl,
                        tx + 5,
                        ty + 1,
                        text_w,
                        th - 2,
                        Align::Left | Align::Inside,
                    );
                    draw::pop_clip();

                    // Close [x] box.
                    let cx = wx + tr.close_rect.x;
                    let cy = wy + tr.close_rect.y;
                    let cw = tr.close_rect.w;
                    let ch = tr.close_rect.h;
                    draw::draw_box(FrameType::ThinUpBox, cx, cy, cw, ch, MOTIF_BG);
                    draw::set_draw_color(Color::Black);
                    draw::draw_line(cx + 4, cy + 4, cx + cw - 5, cy + ch - 5);
                    draw::draw_line(cx + cw - 5, cy + 4, cx + 4, cy + ch - 5);
                }

                // Trailing [+] New Tab button.
                let px = wx + plus_rect.x;
                let py = wy + plus_rect.y;
                draw::draw_box(
                    FrameType::UpBox,
                    px,
                    py,
                    plus_rect.w,
                    plus_rect.h,
                    MOTIF_BG,
                );
                draw::set_font(Font::HelveticaBold, 12);
                draw::set_draw_color(Color::Black);
                draw::draw_text2(
                    "+",
                    px,
                    py,
                    plus_rect.w,
                    plus_rect.h,
                    Align::Center | Align::Inside,
                );
            });
        }

        {
            let st_rc = Rc::clone(&state);
            let d = Rc::clone(&dispatch);
            inner.handle(move |wid, ev| {
                if ev != Event::Push || !wid.visible() || wid.h() <= 0 {
                    return false;
                }
                let lx = app::event_x() - wid.x();
                let ly = app::event_y() - wid.y();
                let labels = match st_rc.try_borrow() {
                    Ok(st) => st.document_tab_labels(),
                    Err(_) => return false,
                };
                let btn = app::event_button();
                match hit_test_tab_bar(lx, ly, wid.w(), wid.h(), &labels) {
                    TabBarHit::CloseTab(idx) => {
                        d(UiAction::CloseDocumentAt(idx));
                        true
                    }
                    TabBarHit::Tab(idx) if btn == 2 => {
                        d(UiAction::CloseDocumentAt(idx));
                        true
                    }
                    TabBarHit::Tab(idx) => {
                        d(UiAction::SwitchDocument(idx));
                        true
                    }
                    TabBarHit::NewTab => {
                        d(UiAction::NewDoc);
                        true
                    }
                    TabBarHit::None => false,
                }
            });
        }

        Self { inner }
    }
}

/// Container hosting the active document viewport (`mid_row` + `hscroll_row`).
///
/// In `MdiMode::Maximized`, adds `0 px` of chrome overhead. In `MdiMode::Cascaded`,
/// paints a `#808080` Motif backdrop with clickable inactive cascaded frames behind
/// a `#000080` navy titlebar attached to the active editor pane.
#[derive(Clone)]
pub struct MdiWorkspace {
    group: Group,
    title_bar: Group,
    title_label: Frame,
    btn_max: Button,
    btn_close: Button,
    mid_row: Flex,
    hscroll_row: Flex,
}

impl MdiWorkspace {
    pub fn begin_new(x: i32, y: i32, w: i32, h: i32) -> Group {
        let mut group = Group::new(x, y, w, h, "");
        group.set_frame(FrameType::NoBox);
        group.set_clip_children(true);
        group.make_resizable(false);
        group
    }

    pub fn new(
        mut group: Group,
        mid_row: Flex,
        hscroll_row: Flex,
        state: Rc<RefCell<AppState>>,
        dispatch: Rc<dyn Fn(UiAction)>,
    ) -> Self {
        let mut title_bar = Group::new(0, 0, 100, CASCADE_TITLE_H, "");
        title_bar.set_frame(FrameType::FlatBox);
        title_bar.set_color(MOTIF_NAVY);
        title_bar.make_resizable(false);
        let mut title_label = Frame::new(6, 0, 60, CASCADE_TITLE_H, "");
        title_label.set_align(Align::Left | Align::Inside | Align::Clip);
        title_label.set_label_color(Color::White);
        title_label.set_label_font(Font::HelveticaBold);
        title_label.set_label_size(12);
        let mut btn_max = Button::new(66, 2, 18, CASCADE_TITLE_H - 4, "[]");
        btn_max.set_frame(FrameType::UpBox);
        btn_max.set_label_size(10);
        btn_max.visible_focus(false);
        btn_max.set_tooltip("Maximize / Tabbed Mode");
        let mut btn_close = Button::new(84, 2, 18, CASCADE_TITLE_H - 4, "X");
        btn_close.set_frame(FrameType::UpBox);
        btn_close.set_label_size(10);
        btn_close.visible_focus(false);
        btn_close.set_tooltip("Close Document (Ctrl+F4)");
        title_bar.end();
        title_bar.hide();
        group.add(&title_bar);

        {
            let d = Rc::clone(&dispatch);
            btn_max.set_callback(move |_| d(UiAction::SetMdiMaximized));
        }
        {
            let d = Rc::clone(&dispatch);
            btn_close.set_callback(move |_| d(UiAction::CloseDoc));
        }

        // Keep button handles anchored inside title_bar when resizing.
        let mut tb_max = btn_max.clone();
        let mut tb_close = btn_close.clone();
        let mut tb_lbl = title_label.clone();
        title_bar.resize_callback(move |_tb, tx, ty, tw, th| {
            layout_title_bar_children(tx, ty, tw, th, &mut tb_lbl, &mut tb_max, &mut tb_close);
        });

        {
            let st_rc = Rc::clone(&state);
            let mut mr = mid_row.clone();
            let mut hr = hscroll_row.clone();
            let mut tb = title_bar.clone();
            let mut tl = title_label.clone();
            let mut bmax = btn_max.clone();
            let mut bclose = btn_close.clone();
            // Pictures of the documents in the frames that are not the active one.
            type Preview = ((usize, Option<(u64, u64, i32, i32)>, i32, i32), Vec<u8>);
            let previews: Rc<RefCell<Vec<Preview>>> = Rc::new(RefCell::new(Vec::new()));
            group.draw(move |grp| {
                let (mode, count, active, labels) = match st_rc.try_borrow() {
                    Ok(st) => (
                        st.mdi_mode(),
                        st.document_count(),
                        st.active_document_index(),
                        st.document_tab_labels(),
                    ),
                    Err(_) => {
                        grp.draw_children();
                        return;
                    }
                };
                if mode == MdiMode::Maximized || grp.damage_type() == Damage::Child {
                    grp.draw_children();
                    return;
                }
                let gx = grp.x();
                let gy = grp.y();
                let gw = grp.w();
                let gh = grp.h();
                draw::draw_rect_fill(gx, gy, gw, gh, MOTIF_BACKDROP);
                let frames = compute_frames(mode, gw, gh, count, active);
                for f in &frames {
                    let fx = gx + f.rect.x;
                    let fy = gy + f.rect.y;
                    let fw = f.rect.w;
                    let fh = f.rect.h;
                    draw::draw_box(FrameType::UpBox, fx, fy, fw, fh, MOTIF_BG);
                    if !f.active {
                        let tx = gx + f.title_rect.x;
                        let ty = gy + f.title_rect.y;
                        let tw = f.title_rect.w;
                        let th = f.title_rect.h;
                        draw::draw_rect_fill(tx, ty, tw, th, MOTIF_BACKDROP);
                        draw::set_draw_color(MOTIF_DARK);
                        draw::draw_line(tx, ty + th - 1, tx + tw, ty + th - 1);
                        let lbl = labels.get(f.doc_index).map(String::as_str).unwrap_or("");
                        draw::set_font(Font::Helvetica, 11);
                        draw::set_draw_color(Color::from_rgb(230, 230, 230));
                        draw::push_clip(tx + 6, ty, (tw - 12).max(1), th);
                        draw::draw_text2(
                            lbl,
                            tx + 6,
                            ty,
                            (tw - 12).max(1),
                            th,
                            Align::Left | Align::Inside,
                        );
                        draw::pop_clip();
                        // The frame's own document, drawn by wp-render and kept until it changes.
                        if mode != MdiMode::Minimized {
                            let (bx, by) = (gx + f.body_rect.x, gy + f.body_rect.y);
                            let (bw, bh) = (f.body_rect.w.max(1), f.body_rect.h.max(1));
                            let stamp = st_rc.try_borrow().ok().and_then(|st| st.document_stamp(f.doc_index));
                            let key = (f.doc_index, stamp, bw, bh);
                            let mut cache = previews.borrow_mut();
                            if !cache.iter().any(|(k, _)| *k == key) {
                                cache.retain(|(k, _)| k.0 != f.doc_index);
                                let drawn = st_rc
                                    .try_borrow()
                                    .ok()
                                    .and_then(|st| st.render_inactive_view(f.doc_index, bw as u32, bh as u32));
                                if let Some(buf) = drawn {
                                    cache.push((key, buf.as_bytes().to_vec()));
                                }
                                // No more pictures than frames.
                                let extra = cache.len().saturating_sub(count.max(1));
                                cache.drain(..extra);
                            }
                            match cache.iter().find(|(k, _)| *k == key) {
                                Some((_, rgba)) => {
                                    let _ = draw::draw_image(rgba, bx, by, bw, bh, ColorDepth::Rgba8);
                                }
                                None => draw::draw_rect_fill(bx, by, bw, bh, Color::White),
                            }
                        }
                    }
                }
                if mode == MdiMode::Minimized {
                    // No document is shown: only the titles drawn above.
                    return;
                }
                // Keep active children positioned and titlebar label updated inside active frame.
                if let Some(af) = frames.last() {
                    let expected_x = gx + af.title_rect.x;
                    let expected_y = gy + af.title_rect.y;
                    let expected_lbl = labels.get(af.doc_index).map(String::as_str).unwrap_or("");
                    if tl.label() != expected_lbl {
                        tl.set_label(expected_lbl);
                    }
                    if tb.x() != expected_x
                        || tb.y() != expected_y
                        || tb.w() != af.title_rect.w
                        || !tb.visible()
                    {
                        tb.show();
                        tb.resize(expected_x, expected_y, af.title_rect.w, af.title_rect.h);
                        layout_title_bar_children(
                            expected_x,
                            expected_y,
                            af.title_rect.w,
                            af.title_rect.h,
                            &mut tl,
                            &mut bmax,
                            &mut bclose,
                        );
                        let mid_h = (af.body_rect.h - SCROLL_W).max(1);
                        mr.resize(gx + af.body_rect.x, gy + af.body_rect.y, af.body_rect.w, mid_h);
                        mr.layout();
                        hr.resize(
                            gx + af.body_rect.x,
                            gy + af.body_rect.y + mid_h,
                            af.body_rect.w,
                            SCROLL_W.min(af.body_rect.h),
                        );
                        hr.layout();
                    }
                }
                grp.draw_children();
            });
        }

        {
            let st_rc = Rc::clone(&state);
            let mut ws_mid = mid_row.clone();
            let mut ws_hscroll = hscroll_row.clone();
            let mut ws_tb = title_bar.clone();
            let mut ws_tl = title_label.clone();
            let mut ws_bmax = btn_max.clone();
            let mut ws_bclose = btn_close.clone();
            group.resize_callback(move |_grp, gx, gy, gw, gh| {
                if let Ok(st) = st_rc.try_borrow() {
                    position_children(
                        gx,
                        gy,
                        gw,
                        gh,
                        st.mdi_mode(),
                        st.document_count(),
                        st.active_document_index(),
                        &st.document_tab_labels(),
                        &mut ws_tb,
                        &mut ws_tl,
                        &mut ws_bmax,
                        &mut ws_bclose,
                        &mut ws_mid,
                        &mut ws_hscroll,
                    );
                }
            });
        }

        {
            let st_rc = Rc::clone(&state);
            let d = Rc::clone(&dispatch);
            group.handle(move |grp, ev| {
                if ev == Event::Push && app::event_button() == 1 {
                    let (mode, count, active) = match st_rc.try_borrow() {
                        Ok(st) => (st.mdi_mode(), st.document_count(), st.active_document_index()),
                        Err(_) => return false,
                    };
                    if mode == MdiMode::Maximized {
                        return false;
                    }
                    let lx = app::event_x() - grp.x();
                    let ly = app::event_y() - grp.y();
                    let frames = compute_frames(mode, grp.w(), grp.h(), count, active);
                    if mode == MdiMode::Minimized {
                        // A click on a title brings that document back.
                        return match frames.iter().find(|f| f.rect.contains(lx, ly)) {
                            Some(f) => {
                                d(UiAction::RestoreDocument(f.doc_index));
                                true
                            }
                            None => false,
                        };
                    }
                    if let Some(af) = frames.last() {
                        if af.rect.contains(lx, ly) {
                            return false;
                        }
                    }
                    for f in frames.iter().rev() {
                        if !f.active && f.rect.contains(lx, ly) {
                            d(UiAction::SwitchDocument(f.doc_index));
                            return true;
                        }
                    }
                }
                false
            });
        }

        Self {
            group,
            title_bar,
            title_label,
            btn_max,
            btn_close,
            mid_row,
            hscroll_row,
        }
    }

    pub fn layout_children(&mut self, state: &AppState) {
        position_children(
            self.group.x(),
            self.group.y(),
            self.group.w(),
            self.group.h(),
            state.mdi_mode(),
            state.document_count(),
            state.active_document_index(),
            &state.document_tab_labels(),
            &mut self.title_bar,
            &mut self.title_label,
            &mut self.btn_max,
            &mut self.btn_close,
            &mut self.mid_row,
            &mut self.hscroll_row,
        );
    }

    pub fn redraw(&mut self) {
        self.group.redraw();
    }
}

fn layout_title_bar_children(
    tx: i32,
    ty: i32,
    tw: i32,
    th: i32,
    title_label: &mut Frame,
    btn_max: &mut Button,
    btn_close: &mut Button,
) {
    let bh = (th - 4).max(12);
    btn_close.resize(tx + tw - 20, ty + 2, 18, bh);
    btn_max.resize(tx + tw - 40, ty + 2, 18, bh);
    title_label.resize(tx + 6, ty, (tw - 50).max(10), th);
}

#[allow(clippy::too_many_arguments)]
fn position_children(
    gx: i32,
    gy: i32,
    gw: i32,
    gh: i32,
    mode: MdiMode,
    count: usize,
    active: usize,
    labels: &[String],
    title_bar: &mut Group,
    title_label: &mut Frame,
    btn_max: &mut Button,
    btn_close: &mut Button,
    mid_row: &mut Flex,
    hscroll_row: &mut Flex,
) {
    match mode {
        MdiMode::Minimized => {
            // No document is shown. The canvas keeps its place in the widget tree with no
            // height: hiding it here would move the focus while the caller holds the state.
            title_bar.hide();
            mid_row.resize(gx, gy + gh, gw.max(1), 0);
            hscroll_row.resize(gx, gy + gh, gw.max(1), 0);
        }
        MdiMode::Maximized => {
            title_bar.hide();
            let mid_h = (gh - SCROLL_W).max(1);
            mid_row.resize(gx, gy, gw.max(1), mid_h);
            mid_row.layout();
            hscroll_row.resize(gx, gy + mid_h, gw.max(1), SCROLL_W.min(gh.max(1)));
            hscroll_row.layout();
        }
        MdiMode::Cascaded | MdiMode::TiledRows | MdiMode::TiledColumns => {
            let frames = compute_frames(mode, gw, gh, count, active);
            if let Some(af) = frames.last() {
                title_label.set_label(labels.get(af.doc_index).map(String::as_str).unwrap_or(""));
                title_bar.show();
                title_bar.resize(
                    gx + af.title_rect.x,
                    gy + af.title_rect.y,
                    af.title_rect.w,
                    af.title_rect.h,
                );
                layout_title_bar_children(
                    gx + af.title_rect.x,
                    gy + af.title_rect.y,
                    af.title_rect.w,
                    af.title_rect.h,
                    title_label,
                    btn_max,
                    btn_close,
                );
                let mid_h = (af.body_rect.h - SCROLL_W).max(1);
                mid_row.resize(gx + af.body_rect.x, gy + af.body_rect.y, af.body_rect.w, mid_h);
                mid_row.layout();
                hscroll_row.resize(
                    gx + af.body_rect.x,
                    gy + af.body_rect.y + mid_h,
                    af.body_rect.w,
                    SCROLL_W.min(af.body_rect.h),
                );
                hscroll_row.layout();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiling_gives_every_document_a_frame_and_covers_the_workspace() {
        for (mode, across) in [(MdiMode::TiledRows, false), (MdiMode::TiledColumns, true)] {
            let frames = compute_frames(mode, 866, 584, 3, 1);
            assert_eq!(frames.len(), 3);
            assert_eq!(frames.last().map(|f| (f.doc_index, f.active)), Some((1, true)));
            let mut by_doc = frames.clone();
            by_doc.sort_by_key(|f| f.doc_index);
            let mut at = 0;
            for f in &by_doc {
                let (start, len, other, full) = if across {
                    (f.rect.x, f.rect.w, f.rect.h, 584)
                } else {
                    (f.rect.y, f.rect.h, f.rect.w, 866)
                };
                assert_eq!((start, other), (at, full), "{mode:?}: frames touch and span the area");
                at += len;
                assert!(f.body_rect.h > 100 && f.body_rect.w > 100);
            }
            assert_eq!(at, if across { 866 } else { 584 }, "{mode:?}: nothing is left over");
        }
    }

    #[test]
    fn minimized_documents_are_titles_at_the_bottom() {
        let frames = compute_frames(MdiMode::Minimized, 400, 300, 3, 2);
        assert_eq!(frames.iter().map(|f| f.doc_index).collect::<Vec<_>>(), [0, 1, 2]);
        assert!(frames.iter().all(|f| !f.active && f.rect.w == MINIMIZED_W));
        let h = CASCADE_TITLE_H + CASCADE_BEVEL * 2;
        // Two fit next to each other in 400 px; the third starts a row above.
        assert_eq!((frames[0].rect.x, frames[0].rect.y), (0, 300 - h));
        assert_eq!((frames[1].rect.x, frames[1].rect.y), (MINIMIZED_W, 300 - h));
        assert_eq!((frames[2].rect.x, frames[2].rect.y), (0, 300 - 2 * h));
        assert_eq!(compute_frames(MdiMode::Cascaded, 866, 584, 3, 1).len(), 3);
    }

    #[test]
    fn tab_rects_and_hit_testing_work_without_x11() {
        let labels = vec!["alpha.wpd".to_string(), "beta.wpd *".to_string()];
        let (tabs, plus) = compute_tab_rects(850, &labels);
        assert_eq!(tabs.len(), 2);
        assert!(tabs[0].rect.x < tabs[1].rect.x);
        assert!(tabs[1].rect.x + tabs[1].rect.w <= plus.x);

        assert_eq!(
            hit_test_tab_bar(tabs[0].rect.x + 10, 10, 850, DOC_TAB_H, &labels),
            TabBarHit::Tab(0)
        );
        assert_eq!(
            hit_test_tab_bar(
                tabs[1].close_rect.x + 4,
                tabs[1].close_rect.y + 4,
                850,
                DOC_TAB_H,
                &labels
            ),
            TabBarHit::CloseTab(1)
        );
        assert_eq!(
            hit_test_tab_bar(plus.x + 4, plus.y + 4, 850, DOC_TAB_H, &labels),
            TabBarHit::NewTab
        );
        assert_eq!(hit_test_tab_bar(840, 10, 850, DOC_TAB_H, &labels), TabBarHit::None);
        assert_eq!(hit_test_tab_bar(10, 10, 850, 0, &labels), TabBarHit::None);
    }

    #[test]
    fn cascade_frames_place_active_on_top_and_offset_cleanly() {
        let frames = compute_cascade_frames(866, 584, 3, 1);
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[2].doc_index, 1);
        assert!(frames[2].active);
        assert!(!frames[0].active);
        assert!(!frames[1].active);
        assert_eq!(frames[1].rect.x - frames[0].rect.x, 22);
        assert_eq!(frames[1].rect.y - frames[0].rect.y, 24);
        assert!(frames[2].rect.w >= 420);
        assert!(frames[2].rect.h >= 260);
    }
}
