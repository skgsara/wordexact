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
use wp_core::{MeasureUnit, Wpu};

/// Height of the horizontal Motif Ruler Bar in pixels.
pub const RULER_H: i32 = 24;

/// Snap increment for dragged margin triangles (`150 WPU` = `1/8"`).
const SNAP_WPU: i32 = 150;

/// Hit radius in pixels around each margin triangle.
const HANDLE_HIT_PX: i32 = 6;

/// Which margin marker on the Ruler Bar is being hovered or dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginHandle {
    Left,
    Right,
}

/// Convert a paper-relative WPU coordinate to a ruler-local X pixel coordinate.
pub fn wpu_to_ruler_x(sheet_x: i32, wpu: i32, dpi: u32, scale: f32) -> i32 {
    sheet_x + ((Wpu(wpu).to_pixels(dpi.max(1)) as f32) * scale.max(0.01)).round() as i32
}

/// Convert a ruler-local X pixel coordinate to a snapped paper-relative WPU value (`1/8"` = `150 WPU`).
pub fn ruler_x_to_snapped_wpu(sheet_x: i32, x: i32, dpi: u32, scale: f32) -> i32 {
    let raw = (((x - sheet_x) as f32 / scale.max(0.01)) * (1200.0 / dpi.max(1) as f32)).round() as i32;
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

        let dragging: Rc<Cell<Option<(MarginHandle, i32)>>> = Rc::new(Cell::new(None));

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
                let scale = rv.scale.max(0.01);
                let (page_w_wpu, ml_wpu, mr_wpu) = st.active_page_margins_wpu();
                let unit = st.preferences().display.units_of_measure;

                // Align ruler directly with the inner canvas sheet origin (`CANVAS_BEZEL_PX`).
                let sheet_x = wx + CANVAS_BEZEL_PX + rv.sheet_x_px;
                let paper_w = rv.sheet_w_px.max(1);

                let mut active_ml_wpu = ml_wpu;
                let mut active_mr_wpu = mr_wpu;
                let mut drag_kind = None;
                if let Some((kind, preview_wpu)) = drag_rc.get() {
                    drag_kind = Some(kind);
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
                    let total_mm = ((page_w_wpu as f64 / 1200.0) * 25.4).floor() as i32;
                    for mm in (0..=total_mm).step_by(5) {
                        let wpu = ((mm as f64 / 25.4) * 1200.0).round() as i32;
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

                // Default 0.50" (600 WPU) left tab stop markers along the lower track.
                draw::set_draw_color(Color::from_rgb(80, 80, 80));
                let mut tab_wpu = active_ml_wpu + 600;
                while tab_wpu < page_w_wpu - active_mr_wpu {
                    let tx = wpu_to_ruler_x(sheet_x, tab_wpu, dpi, scale);
                    let ty = track_y + track_h - 2;
                    draw::draw_xyline(tx - 2, ty, tx + 2);
                    draw::draw_yxline(tx, ty - 2, ty);
                    tab_wpu += 600;
                }

                // Left and right draggable margin triangles.
                draw_margin_triangle(left_x, wy + wh - 2, true, drag_kind == Some(MarginHandle::Left));
                draw_margin_triangle(right_x, wy + wh - 2, false, drag_kind == Some(MarginHandle::Right));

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
                match ev {
                    Event::Move => {
                        let hit = ev_state.try_borrow().ok().and_then(|st| {
                            let rv = st.rendered();
                            let dpi = st.config().dpi.max(1);
                            let scale = rv.scale.max(0.01);
                            let (pw, ml, mr) = st.active_page_margins_wpu();
                            let sheet_x = wid.x() + CANVAS_BEZEL_PX + rv.sheet_x_px;
                            let lx = wpu_to_ruler_x(sheet_x, ml, dpi, scale);
                            let rx = wpu_to_ruler_x(sheet_x, pw - mr, dpi, scale);
                            hit_test_margin_handle(local_x, lx, rx)
                        });
                        if let Some(mut win) = wid.top_window() {
                            win.set_cursor(if hit.is_some() {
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
                        let found = ev_state.try_borrow().ok().and_then(|st| {
                            let rv = st.rendered();
                            let dpi = st.config().dpi.max(1);
                            let scale = rv.scale.max(0.01);
                            let (pw, ml, mr) = st.active_page_margins_wpu();
                            let sheet_x = wid.x() + CANVAS_BEZEL_PX + rv.sheet_x_px;
                            let lx = wpu_to_ruler_x(sheet_x, ml, dpi, scale);
                            let rx = wpu_to_ruler_x(sheet_x, pw - mr, dpi, scale);
                            hit_test_margin_handle(local_x, lx, rx).map(|h| {
                                let cur = match h {
                                    MarginHandle::Left => ml,
                                    MarginHandle::Right => mr,
                                };
                                (h, cur)
                            })
                        });
                        if let Some((handle, cur_wpu)) = found {
                            drag_rc.set(Some((handle, cur_wpu)));
                            wid.redraw();
                            return true;
                        }
                        false
                    }
                    Event::Drag => {
                        if let Some((handle, _)) = drag_rc.get() {
                            let preview = ev_state.try_borrow().ok().map(|st| {
                                let rv = st.rendered();
                                let dpi = st.config().dpi.max(1);
                                let scale = rv.scale.max(0.01);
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
                                drag_rc.set(Some((handle, wpu)));
                                wid.redraw();
                            }
                            return true;
                        }
                        false
                    }
                    Event::Released => {
                        if let Some((handle, wpu)) = drag_rc.take() {
                            if let Some(mut win) = wid.top_window() {
                                win.set_cursor(Cursor::Default);
                            }
                            match handle {
                                MarginHandle::Left => dispatch(UiAction::SetLeftMarginWpu(wpu)),
                                MarginHandle::Right => dispatch(UiAction::SetRightMarginWpu(wpu)),
                            }
                            wid.redraw();
                            return true;
                        }
                        false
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
        assert_eq!(wpu_to_ruler_x(10, 1200, 100, 1.0), 110);
        assert_eq!(wpu_to_ruler_x(10, 9000, 100, 1.0), 760);
        assert_eq!(ruler_x_to_snapped_wpu(10, 110, 100, 1.0), 1200);
        // 113 px -> 103 px = 1236 WPU -> snaps to 1200 WPU (1/8" = 150 WPU).
        assert_eq!(ruler_x_to_snapped_wpu(10, 113, 100, 1.0), 1200);
        // 122 px -> 112 px = 1344 WPU -> snaps to 1350 WPU (1.125").
        assert_eq!(ruler_x_to_snapped_wpu(10, 122, 100, 1.0), 1350);

        assert_eq!(hit_test_margin_handle(110, 110, 760), Some(MarginHandle::Left));
        assert_eq!(hit_test_margin_handle(115, 110, 760), Some(MarginHandle::Left));
        assert_eq!(hit_test_margin_handle(755, 110, 760), Some(MarginHandle::Right));
        assert_eq!(hit_test_margin_handle(400, 110, 760), None);
    }
}
