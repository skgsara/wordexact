//! Interactive classic Motif horizontal Ruler Bar aligned to paper geometry.
//!
//! Pure geometry helpers (`wpu_to_ruler_x`, `ruler_x_to_snapped_wpu`,
//! `hit_test_margin_handle`) are unit-testable without X11/display access.

use crate::canvas::{UiAction, CANVAS_BEZEL_PX};
use crate::state::AppState;
use fltk::app;
use fltk::draw;
use fltk::enums::{Color, Cursor, Event, Font, FrameType};
use fltk::prelude::*;
use fltk::widget::Widget;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wp_core::{MeasureUnit, TabAlign, TabSetDef, TabStop};
use wp_render::ScaleRatio;

/// Height of the horizontal Motif Ruler Bar in pixels.
pub const RULER_H: i32 = 46;

/// Snap increment for dragged margin triangles and tab stops (`150 WPU` = `1/8"`).
const SNAP_WPU: i32 = 150;

/// Hit radius in pixels around each margin triangle.
const HANDLE_HIT_PX: i32 = 6;

/// Hit radius in pixels around each tab stop marker.
const TAB_HIT_PX: i32 = 5;

/// Which margin marker on the Ruler Bar is being hovered or dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginHandle {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragState {
    Margin(MarginHandle, i32),
    Tab {
        stop_index: usize,
        preview_pos_wpu: u16,
        delete: bool,
    },
}

/// Convert a paper-relative WPU coordinate to a ruler-local X pixel coordinate.
pub fn wpu_to_ruler_x(sheet_x: i32, wpu: i32, dpi: u32, scale: ScaleRatio) -> i32 {
    sheet_x + scale.wpu_to_px(wpu, dpi.max(1))
}

/// Convert a ruler-local X pixel coordinate to a snapped paper-relative WPU value (`1/8"` = `150 WPU`).
pub fn ruler_x_to_snapped_wpu(sheet_x: i32, x: i32, dpi: u32, scale: ScaleRatio) -> i32 {
    let raw = scale.unscale_px_to_wpu(x - sheet_x, dpi.max(1));
    let snapped = if raw >= 0 {
        ((raw + SNAP_WPU / 2) / SNAP_WPU) * SNAP_WPU
    } else {
        ((raw - SNAP_WPU / 2) / SNAP_WPU) * SNAP_WPU
    };
    snapped.max(0)
}

/// Hit-test whether `local_x` falls within `±6 px` of either margin triangle.
pub fn hit_test_margin_handle(local_x: i32, left_x: i32, right_x: i32) -> Option<MarginHandle> {
    let dl = (local_x - left_x).abs();
    let dr = (local_x - right_x).abs();
    if dl <= HANDLE_HIT_PX && dl <= dr {
        Some(MarginHandle::Left)
    } else if dr <= HANDLE_HIT_PX {
        Some(MarginHandle::Right)
    } else {
        None
    }
}

/// Convert a `TabStop` inside `def` to an absolute paper-left WPU coordinate.
pub fn tab_stop_abs_wpu(def: &TabSetDef, stop: TabStop, ml_wpu: i32) -> i32 {
    if def.relative {
        ml_wpu + i32::from(stop.pos_wpu) - i32::from(def.origin_wpu)
    } else {
        i32::from(stop.pos_wpu)
    }
}

/// Convert an absolute paper-left snapped WPU position back into `def`'s stop coordinate space.
pub fn abs_wpu_to_tab_pos(def: &TabSetDef, abs_wpu: i32, ml_wpu: i32) -> u16 {
    let rel = if def.relative {
        abs_wpu - ml_wpu + i32::from(def.origin_wpu)
    } else {
        abs_wpu
    };
    rel.clamp(SNAP_WPU, u16::MAX as i32) as u16
}

/// Hit-test whether `local_x` is within `±5 px` of any stop in `def`.
pub fn hit_test_tab_stop(
    def: &TabSetDef,
    ml_wpu: i32,
    sheet_x: i32,
    local_x: i32,
    dpi: u32,
    scale: ScaleRatio,
) -> Option<usize> {
    let mut best: Option<(i32, usize)> = None;
    for (idx, &stop) in def.stops.iter().enumerate() {
        let tx = wpu_to_ruler_x(sheet_x, tab_stop_abs_wpu(def, stop, ml_wpu), dpi, scale);
        let dist = (local_x - tx).abs();
        if dist <= TAB_HIT_PX && best.is_none_or(|(bd, _)| dist < bd) {
            best = Some((dist, idx));
        }
    }
    best.map(|(_, idx)| idx)
}

/// Return `true` when a dragged tab stop has moved vertically outside the ruler delete threshold.
pub fn is_tab_drag_delete(local_y: i32, bar_y: i32, bar_h: i32) -> bool {
    local_y < bar_y - 6 || local_y > bar_y + bar_h + 6
}

/// The bar above the numbers: its top and height.
const BAND: (i32, i32) = (7, 11);
/// The line under the numbers, from the top.
const SCALE_Y: i32 = 31;

/// WP's sign for a margin: a thick line and a triangle beside it, pointing into the text.
fn draw_margin_sign(x: i32, top: i32, facing_right: bool, active: bool) {
    draw::set_draw_color(if active { Color::from_rgb(0, 0, 192) } else { Color::Black });
    let (way, h) = (if facing_right { 1 } else { -1 }, BAND.1);
    draw::draw_rectf(if facing_right { x } else { x - 1 }, top, 2, h);
    draw::draw_polygon(x + 3 * way, top + 1, x + 8 * way, top + h / 2, x + 3 * way, top + h - 2);
}

/// The triangles WP draws for tab stops, under the line of the scale.
fn draw_tab_marker(x: i32, y: i32, align: TabAlign, dot_leader: bool, active: bool) {
    draw::set_draw_color(if active { Color::from_rgb(0, 0, 192) } else { Color::Black });
    match align {
        TabAlign::Left => draw::draw_polygon(x, y, x, y + 6, x + 6, y + 6),
        TabAlign::Right => draw::draw_polygon(x, y, x, y + 6, x - 6, y + 6),
        TabAlign::Center | TabAlign::Decimal => draw::draw_polygon(x, y, x - 5, y + 6, x + 5, y + 6),
    }
    if align == TabAlign::Decimal {
        draw::set_draw_color(Color::White);
        draw::draw_rectf(x, y + 3, 2, 2);
        draw::set_draw_color(Color::Black);
    }
    if dot_leader {
        for i in -2..=2 {
            draw::draw_point(x + 2 * i, y + 8);
        }
    }
}

/// Custom FLTK widget rendering the classic WP 8.1 horizontal Ruler Bar.
#[derive(Clone)]
pub struct RulerBar {
    inner: Widget,
}

fltk::widget_extends!(RulerBar, Widget, inner);

impl RulerBar {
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

        let dragging: Rc<Cell<Option<DragState>>> = Rc::new(Cell::new(None));

        {
            let draw_state = Rc::clone(&state);
            let drag_rc = Rc::clone(&dragging);
            inner.draw(move |wid| {
                let wx = wid.x();
                let wy = wid.y();
                let ww = wid.w();
                let wh = wid.h();
                if wh <= 1 {
                    return;
                }

                draw::draw_rect_fill(wx, wy, ww, wh, Color::White);
                draw::set_draw_color(Color::from_rgb(116, 116, 116));
                draw::draw_xyline(wx, wy, wx + ww - 1);
                draw::set_draw_color(Color::Black);
                draw::draw_xyline(wx, wy + wh - 1, wx + ww - 1);

                let Ok(st) = draw_state.try_borrow() else {
                    return;
                };
                let rv = st.rendered();
                let dpi = st.config().dpi.max(1);
                let scale = rv.scale;
                let (page_w_wpu, ml_wpu, mr_wpu) = st.active_page_margins_wpu();
                let unit = st.preferences().display.units_of_measure;
                let tab_set = st.active_tab_set_at_cursor();

                // Align ruler directly with the inner canvas sheet origin (`CANVAS_BEZEL_PX`).
                let sheet_x = wx + CANVAS_BEZEL_PX + rv.sheet_x_px;
                let paper_w = rv.sheet_w_px.max(1);

                let mut active_ml_wpu = ml_wpu;
                let mut active_mr_wpu = mr_wpu;
                let mut drag_margin = None;
                let drag_state = drag_rc.get();
                if let Some(DragState::Margin(kind, preview_wpu)) = drag_state {
                    drag_margin = Some(kind);
                    match kind {
                        MarginHandle::Left => active_ml_wpu = preview_wpu,
                        MarginHandle::Right => active_mr_wpu = preview_wpu,
                    }
                }

                let left_x = wpu_to_ruler_x(sheet_x, active_ml_wpu, dpi, scale);
                let right_x = wpu_to_ruler_x(sheet_x, page_w_wpu - active_mr_wpu, dpi, scale);

                draw::push_clip(wx, wy, ww, wh - 1);

                // The margins are dotted, the text between them white.
                let (track_y, track_h) = (wy + BAND.0, BAND.1);
                draw::set_draw_color(Color::Black);
                for (from, to) in [(sheet_x, left_x), (right_x, sheet_x + paper_w)] {
                    for y in track_y..track_y + track_h {
                        for x in ((from + (from + y) % 2)..to).step_by(2) {
                            draw::draw_point(x, y);
                        }
                    }
                }
                draw::draw_rect_with_color(sheet_x, track_y, paper_w, track_h, Color::Black);

                // Ruler ticks & labels in inches (default) or centimeters.
                draw::set_font(Font::Helvetica, 11);
                draw::set_draw_color(Color::Black);
                let scale_y = wy + SCALE_Y;
                draw::draw_xyline(sheet_x, scale_y, sheet_x + paper_w);
                let is_metric = matches!(unit, MeasureUnit::Centimeters | MeasureUnit::Millimeters);
                // Ticks: how many make a number, and their height.
                let parts = if is_metric { 2 } else { 8 };
                let place = |n: i32| if is_metric { ((i64::from(n) * 12_000 * 5 + 127) / 254) as i32 } else { n * 150 };
                for n in (0..).take_while(|n| place(*n) <= page_w_wpu) {
                    let x = wpu_to_ruler_x(sheet_x, place(n), dpi, scale);
                    let h = match n % parts {
                        0 => 10,
                        r if 2 * r == parts => 6,
                        _ => 4,
                    };
                    draw::draw_yxline(x, scale_y - h, scale_y);
                    if n % parts == 0 {
                        draw::draw_text(&(n / parts).to_string(), x + 2, scale_y - 4);
                    }
                }

                // Active TabSetDef markers (L/C/R/D + dot leader indicator).
                let ty = scale_y + 4;
                for (idx, &stop) in tab_set.stops.iter().enumerate() {
                    let (draw_stop, active) = match drag_state {
                        Some(DragState::Tab {
                            stop_index,
                            preview_pos_wpu,
                            delete,
                        }) if stop_index == idx => {
                            if delete {
                                continue;
                            }
                            (
                                TabStop {
                                    pos_wpu: preview_pos_wpu,
                                    ..stop
                                },
                                true,
                            )
                        }
                        _ => (stop, false),
                    };
                    let abs_wpu = tab_stop_abs_wpu(&tab_set, draw_stop, active_ml_wpu);
                    if abs_wpu > 0 && abs_wpu < page_w_wpu {
                        let tx = wpu_to_ruler_x(sheet_x, abs_wpu, dpi, scale);
                        draw_tab_marker(tx, ty, draw_stop.align, draw_stop.dot_leader, active);
                    }
                }

                draw_margin_sign(left_x, track_y, true, drag_margin == Some(MarginHandle::Left));
                draw_margin_sign(right_x, track_y, false, drag_margin == Some(MarginHandle::Right));

                draw::pop_clip();
            });
        }

        {
            let ev_state = Rc::clone(&state);
            let drag_rc = Rc::clone(&dragging);
            let dispatch = Rc::clone(&dispatch);
            inner.handle(move |wid, ev| {
                if wid.h() <= 1 {
                    return false;
                }
                let local_x = app::event_x();
                let local_y = app::event_y();
                match ev {
                    Event::Move => {
                        let hit = ev_state.try_borrow().ok().is_some_and(|st| {
                            let rv = st.rendered();
                            let dpi = st.config().dpi.max(1);
                            let scale = rv.scale;
                            let (pw, ml, mr) = st.active_page_margins_wpu();
                            let sheet_x = wid.x() + CANVAS_BEZEL_PX + rv.sheet_x_px;
                            let lx = wpu_to_ruler_x(sheet_x, ml, dpi, scale);
                            let rx = wpu_to_ruler_x(sheet_x, pw - mr, dpi, scale);
                            if hit_test_margin_handle(local_x, lx, rx).is_some() {
                                return true;
                            }
                            let ts = st.active_tab_set_at_cursor();
                            hit_test_tab_stop(&ts, ml, sheet_x, local_x, dpi, scale).is_some()
                        });
                        if let Some(mut win) = wid.top_window() {
                            win.set_cursor(if hit {
                                Cursor::WE
                            } else {
                                Cursor::Default
                            });
                        }
                        true
                    }
                    Event::Leave => {
                        if drag_rc.get().is_none() {
                            if let Some(mut win) = wid.top_window() {
                                win.set_cursor(Cursor::Default);
                            }
                        }
                        true
                    }
                    Event::Push => {
                        if app::event_button() != 1 {
                            return false;
                        }
                        let action = ev_state.try_borrow().ok().and_then(|st| {
                            let rv = st.rendered();
                            let dpi = st.config().dpi.max(1);
                            let scale = rv.scale;
                            let (pw, ml, mr) = st.active_page_margins_wpu();
                            let sheet_x = wid.x() + CANVAS_BEZEL_PX + rv.sheet_x_px;
                            let lx = wpu_to_ruler_x(sheet_x, ml, dpi, scale);
                            let rx = wpu_to_ruler_x(sheet_x, pw - mr, dpi, scale);
                            if let Some(h) = hit_test_margin_handle(local_x, lx, rx).filter(|_| local_y < wid.y() + SCALE_Y) {
                                let cur = match h {
                                    MarginHandle::Left => ml,
                                    MarginHandle::Right => mr,
                                };
                                return Some(Ok(DragState::Margin(h, cur)));
                            }
                            let mut ts = st.active_tab_set_at_cursor();
                            if let Some(idx) =
                                hit_test_tab_stop(&ts, ml, sheet_x, local_x, dpi, scale)
                            {
                                return Some(Ok(DragState::Tab {
                                    stop_index: idx,
                                    preview_pos_wpu: ts.stops[idx].pos_wpu,
                                    delete: false,
                                }));
                            }
                            // Click in lower ruler track adds a new Left tab stop at snapped WPU.
                            if local_y >= wid.y() + SCALE_Y && local_x > lx + 4 && local_x < rx - 4
                            {
                                let abs_wpu = ruler_x_to_snapped_wpu(sheet_x, local_x, dpi, scale);
                                let pos_wpu = abs_wpu_to_tab_pos(&ts, abs_wpu, ml);
                                if !ts.stops.iter().any(|s| s.pos_wpu == pos_wpu) {
                                    ts.stops.push(TabStop {
                                        pos_wpu,
                                        align: TabAlign::Left,
                                        dot_leader: false,
                                    });
                                    ts.stops.sort_by_key(|s| s.pos_wpu);
                                    return Some(Err(ts));
                                }
                            }
                            None
                        });
                        match action {
                            Some(Ok(ds)) => {
                                drag_rc.set(Some(ds));
                                wid.redraw();
                                true
                            }
                            Some(Err(new_ts)) => {
                                dispatch(UiAction::ApplyTabSet(new_ts));
                                wid.redraw();
                                true
                            }
                            None => false,
                        }
                    }
                    Event::Drag => {
                        match drag_rc.get() {
                            Some(DragState::Margin(handle, _)) => {
                                let preview = ev_state.try_borrow().ok().map(|st| {
                                    let rv = st.rendered();
                                    let dpi = st.config().dpi.max(1);
                                    let scale = rv.scale;
                                    let (pw, _, _) = st.active_page_margins_wpu();
                                    let sheet_x = wid.x() + CANVAS_BEZEL_PX + rv.sheet_x_px;
                                    let max_m = (pw / 2 - 600).max(300);
                                    let raw = ruler_x_to_snapped_wpu(sheet_x, local_x, dpi, scale);
                                    match handle {
                                        MarginHandle::Left => raw.clamp(300, max_m),
                                        MarginHandle::Right => (pw - raw).clamp(300, max_m),
                                    }
                                });
                                if let Some(wpu) = preview {
                                    drag_rc.set(Some(DragState::Margin(handle, wpu)));
                                    wid.redraw();
                                }
                                true
                            }
                            Some(DragState::Tab { stop_index, .. }) => {
                                let delete = is_tab_drag_delete(local_y, wid.y(), wid.h());
                                let preview = ev_state.try_borrow().ok().map(|st| {
                                    let rv = st.rendered();
                                    let dpi = st.config().dpi.max(1);
                                    let scale = rv.scale;
                                    let (_, ml, _) = st.active_page_margins_wpu();
                                    let sheet_x = wid.x() + CANVAS_BEZEL_PX + rv.sheet_x_px;
                                    let ts = st.active_tab_set_at_cursor();
                                    let raw = ruler_x_to_snapped_wpu(sheet_x, local_x, dpi, scale);
                                    abs_wpu_to_tab_pos(&ts, raw, ml)
                                });
                                if let Some(pos_wpu) = preview {
                                    drag_rc.set(Some(DragState::Tab {
                                        stop_index,
                                        preview_pos_wpu: pos_wpu,
                                        delete,
                                    }));
                                    wid.redraw();
                                }
                                true
                            }
                            None => false,
                        }
                    }
                    Event::Released => {
                        match drag_rc.take() {
                            Some(DragState::Margin(handle, wpu)) => {
                                if let Some(mut win) = wid.top_window() {
                                    win.set_cursor(Cursor::Default);
                                }
                                match handle {
                                    MarginHandle::Left => dispatch(UiAction::SetLeftMarginWpu(wpu)),
                                    MarginHandle::Right => dispatch(UiAction::SetRightMarginWpu(wpu)),
                                }
                                wid.redraw();
                                true
                            }
                            Some(DragState::Tab {
                                stop_index,
                                preview_pos_wpu,
                                delete,
                            }) => {
                                if let Some(mut win) = wid.top_window() {
                                    win.set_cursor(Cursor::Default);
                                }
                                let updated = ev_state.try_borrow().ok().map(|st| {
                                    let mut ts = st.active_tab_set_at_cursor();
                                    if stop_index < ts.stops.len() {
                                        if delete {
                                            ts.stops.remove(stop_index);
                                        } else {
                                            ts.stops[stop_index].pos_wpu = preview_pos_wpu;
                                            ts.stops.sort_by_key(|s| s.pos_wpu);
                                            ts.stops.dedup_by_key(|s| s.pos_wpu);
                                        }
                                    }
                                    ts
                                });
                                if let Some(ts) = updated {
                                    dispatch(UiAction::ApplyTabSet(ts));
                                }
                                wid.redraw();
                                true
                            }
                            None => false,
                        }
                    }
                    _ => false,
                }
            });
        }

        Self { inner }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruler_wpu_pixel_and_hit_test_helpers_roundtrip() {
        assert_eq!(wpu_to_ruler_x(10, 1200, 100, ScaleRatio::ONE), 110);
        assert_eq!(wpu_to_ruler_x(10, 9000, 100, ScaleRatio::ONE), 760);
        assert_eq!(ruler_x_to_snapped_wpu(10, 110, 100, ScaleRatio::ONE), 1200);
        // 113 px -> 103 px = 1236 WPU -> snaps to 1200 WPU (1/8" = 150 WPU).
        assert_eq!(ruler_x_to_snapped_wpu(10, 113, 100, ScaleRatio::ONE), 1200);
        // 122 px -> 112 px = 1344 WPU -> snaps to 1350 WPU (1.125").
        assert_eq!(ruler_x_to_snapped_wpu(10, 122, 100, ScaleRatio::ONE), 1350);

        assert_eq!(hit_test_margin_handle(110, 110, 760), Some(MarginHandle::Left));
        assert_eq!(hit_test_margin_handle(115, 110, 760), Some(MarginHandle::Left));
        assert_eq!(hit_test_margin_handle(755, 110, 760), Some(MarginHandle::Right));
        assert_eq!(hit_test_margin_handle(400, 110, 760), None);

        let ts = TabSetDef {
            relative: true,
            origin_wpu: 0,
            stops: vec![
                TabStop { pos_wpu: 600, align: TabAlign::Left, dot_leader: false },
                TabStop { pos_wpu: 1800, align: TabAlign::Right, dot_leader: true },
            ],
        };
        assert_eq!(tab_stop_abs_wpu(&ts, ts.stops[0], 1200), 1800);
        assert_eq!(abs_wpu_to_tab_pos(&ts, 3000, 1200), 1800);
        assert_eq!(hit_test_tab_stop(&ts, 1200, 10, 162, 100, ScaleRatio::ONE), Some(0));
        assert_eq!(hit_test_tab_stop(&ts, 1200, 10, 260, 100, ScaleRatio::ONE), Some(1));
        assert_eq!(hit_test_tab_stop(&ts, 1200, 10, 400, 100, ScaleRatio::ONE), None);
        assert!(is_tab_drag_delete(10, 20, 24));
        assert!(is_tab_drag_delete(60, 20, 24));
        assert!(!is_tab_drag_delete(32, 20, 24));
    }
}
