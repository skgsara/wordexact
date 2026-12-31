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
use wp_core::{MeasureUnit, TabAlign, TabSetDef, TabStop, Wpu};
use wp_render::ScaleRatio;

/// Height of the horizontal Motif Ruler Bar in pixels.
pub const RULER_H: i32 = 24;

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
    sheet_x + scale.scale_i32(Wpu(wpu).to_pixels(dpi.max(1)))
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

fn draw_margin_triangle(cx: i32, y_bot: i32, facing_right: bool, active: bool) {
    let fill = if active {
        Color::from_rgb(0, 0, 192)
    } else {
        Color::from_rgb(64, 64, 96)
    };
    draw::set_draw_color(fill);
    if facing_right {
        // Classic left-margin right-pointing half-chevron bracket / triangle.
        draw::draw_polygon(cx, y_bot - 1, cx - 5, y_bot - 1, cx, y_bot - 9);
        draw::set_draw_color(Color::Black);
        draw::draw_loop(cx, y_bot - 1, cx - 5, y_bot - 1, cx, y_bot - 9);
    } else {
        draw::draw_polygon(cx, y_bot - 1, cx + 5, y_bot - 1, cx, y_bot - 9);
        draw::set_draw_color(Color::Black);
        draw::draw_loop(cx, y_bot - 1, cx + 5, y_bot - 1, cx, y_bot - 9);
    }
}

fn draw_tab_marker(tx: i32, ty: i32, align: TabAlign, dot_leader: bool, active: bool) {
    let col = if active {
        Color::from_rgb(0, 0, 192)
    } else {
        Color::from_rgb(32, 32, 64)
    };
    draw::set_draw_color(col);
    match align {
        TabAlign::Left => {
            draw::draw_yxline(tx, ty - 5, ty);
            draw::draw_xyline(tx, ty, tx + 4);
        }
        TabAlign::Right => {
            draw::draw_yxline(tx, ty - 5, ty);
            draw::draw_xyline(tx - 4, ty, tx);
        }
        TabAlign::Center => {
            draw::draw_yxline(tx, ty - 5, ty);
            draw::draw_xyline(tx - 3, ty, tx + 3);
        }
        TabAlign::Decimal => {
            draw::draw_yxline(tx, ty - 5, ty);
            draw::draw_xyline(tx - 3, ty, tx + 3);
            draw::draw_point(tx + 2, ty - 2);
        }
    }
    if dot_leader {
        draw::draw_point(tx - 2, ty - 2);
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

                // Motif grey bar backdrop + crisp dark bottom border.
                draw::draw_rect_fill(wx, wy, ww, wh, Color::from_rgb(211, 211, 211));
                draw::set_draw_color(Color::from_rgb(255, 255, 255));
                draw::draw_xyline(wx, wy, wx + ww - 1);
                draw::set_draw_color(Color::from_rgb(116, 116, 116));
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

                // Shaded margin bands + white printable column region.
                let track_y = wy + 3;
                let track_h = wh - 6;
                draw::draw_rect_fill(sheet_x, track_y, paper_w, track_h, Color::from_rgb(193, 193, 193));
                if right_x > left_x {
                    draw::draw_rect_fill(left_x, track_y, right_x - left_x, track_h, Color::White);
                }
                draw::draw_rect_with_color(sheet_x, track_y, paper_w, track_h, Color::from_rgb(128, 128, 128));

                // Ruler ticks & labels in inches (default) or centimeters.
                draw::set_font(Font::Helvetica, 9);
                draw::set_draw_color(Color::Black);
                let is_metric = matches!(unit, MeasureUnit::Centimeters | MeasureUnit::Millimeters);
                if is_metric {
                    let total_mm = ((i64::from(page_w_wpu.max(0)) * 254) / 12_000) as i32;
                    for mm in (0..=total_mm).step_by(5) {
                        let wpu = ((i64::from(mm) * 12_000 + 127) / 254) as i32;
                        let tx = wpu_to_ruler_x(sheet_x, wpu, dpi, scale);
                        if mm % 10 == 0 {
                            let cm = mm / 10;
                            draw::draw_yxline(tx, track_y + 1, track_y + track_h - 6);
                            if cm > 0 && cm * 10 < total_mm {
                                let lbl = cm.to_string();
                                draw::draw_text2(&lbl, tx - 4, track_y, 12, track_h - 4, fltk::enums::Align::Left | fltk::enums::Align::Inside);
                            }
                        } else {
                            draw::draw_yxline(tx, track_y + track_h - 8, track_y + track_h - 5);
                        }
                    }
                } else {
                    let total_eighths = page_w_wpu / 150;
                    for e in 0..=total_eighths {
                        let wpu = e * 150;
                        let tx = wpu_to_ruler_x(sheet_x, wpu, dpi, scale);
                        let rem = e % 8;
                        if rem == 0 {
                            let inch = e / 8;
                            draw::draw_yxline(tx, track_y + 1, track_y + track_h - 5);
                            if inch > 0 && e < total_eighths {
                                let lbl = inch.to_string();
                                draw::draw_text2(&lbl, tx + 2, track_y, 12, track_h - 5, fltk::enums::Align::Left | fltk::enums::Align::Inside);
                            }
                        } else if rem == 4 {
                            draw::draw_yxline(tx, track_y + track_h - 9, track_y + track_h - 4);
                        } else if rem == 2 || rem == 6 {
                            draw::draw_yxline(tx, track_y + track_h - 7, track_y + track_h - 4);
                        } else {
                            draw::draw_yxline(tx, track_y + track_h - 5, track_y + track_h - 4);
                        }
                    }
                }

                // Active TabSetDef markers (L/C/R/D + dot leader indicator).
                let ty = track_y + track_h - 2;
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

                // Left and right draggable margin triangles.
                draw_margin_triangle(left_x, wy + wh - 2, true, drag_margin == Some(MarginHandle::Left));
                draw_margin_triangle(right_x, wy + wh - 2, false, drag_margin == Some(MarginHandle::Right));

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
                            if let Some(h) = hit_test_margin_handle(local_x, lx, rx) {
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
                            if local_y >= wid.y() + wid.h() - 10 && local_x > lx + 4 && local_x < rx - 4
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
