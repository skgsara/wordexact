//! Dialogs for pages, lines and paragraphs, laid out like captures of live WP 8.1
//! (docs/re/42-menu-gate.md).

use crate::dialogs::{self, AdvanceDialogResult, HyphenationDialogResult, KeepTogetherDialogResult, TabSetDialogResult};
use crate::format_forms::{whole, wpu, Form};
use fltk::button::CheckButton;
use fltk::draw;
use fltk::enums::{CallbackTrigger, Color};
use fltk::frame::Frame;
use fltk::input::Input;
use fltk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wp_core::codes::ForcedPage;
use wp_core::{
    AdvanceKind, CenterPageMode, ColumnType, TabAlign, TabSetDef, TabStop, SUPPRESS_FOOTER_A, SUPPRESS_FOOTER_B, SUPPRESS_HEADER_A,
    SUPPRESS_HEADER_B, SUPPRESS_PAGE_NUMBER, SUPPRESS_PRINT_BOTTOM_CENTER, SUPPRESS_WATERMARK_A, SUPPRESS_WATERMARK_B,
};

/// A sheet of paper with a shadow. Returns its inner place.
pub(crate) fn sheet(x: i32, y: i32, w: i32, h: i32) {
    draw::draw_rect_fill(x + 4, y + 4, w - 4, h - 4, Color::Black);
    draw::draw_rect_fill(x, y, w - 4, h - 4, Color::White);
    draw::set_draw_color(Color::Black);
    draw::draw_rect(x, y, w - 4, h - 4);
}

/// Lines of text in a rectangle, each `step` rows below the last.
pub(crate) fn lines(x: i32, y: i32, w: i32, h: i32, step: i32, color: Color) {
    draw::set_draw_color(color);
    for row in (0..h.max(0)).step_by(step.max(1) as usize) {
        // The last line of every fifth paragraph is shorter.
        let short = if (row / step.max(1)) % 6 == 5 { w / 3 } else { 0 };
        if w > short {
            draw::draw_xyline(x, y + row, x + w - short - 1);
        }
    }
}

/// Runs `redraw` whenever one of the fields changes.
fn redraw_on(fields: &[&Input], picture: &Frame) {
    for f in fields {
        let (mut f, mut p) = ((*f).clone(), picture.clone());
        f.set_trigger(CallbackTrigger::Changed);
        f.set_callback(move |_| p.redraw());
    }
}

/// WP's Margins dialog. `now` and the answer are left, right, top and bottom in WPU; `paper` is the size of the page.
pub fn margins(now: [i32; 4], paper: (i32, i32)) -> Option<[i32; 4]> {
    let form = Form::new("Margins", 202, 175);
    let names = ["Left:", "Right:", "Top:", "Bottom:"];
    let fields: Vec<Input> = (0..4).map(|i| form.spin_length(54, 10 + 27 * i as i32, 54, names[i], now[i], (0, 12000))).collect();
    let values = {
        let fields = fields.clone();
        move || -> [i32; 4] { std::array::from_fn(|i| wpu(&fields[i], 0, 30000, now[i])) }
    };
    let shown = values.clone();
    let picture = form.preview(118, 8, 78, 110, move |x, y, w, h| {
        let scale = f64::from(w - 4) / f64::from(paper.0.max(1));
        let scale = scale.min(f64::from(h - 4) / f64::from(paper.1.max(1)));
        let (pw, ph) = ((f64::from(paper.0) * scale) as i32, (f64::from(paper.1) * scale) as i32);
        sheet(x, y, pw + 4, ph + 4);
        let m = shown().map(|v| (f64::from(v) * scale) as i32);
        lines(x + m[0], y + m[2], pw - m[0] - m[1], ph - m[2] - m[3], 3, Color::Black);
    });
    redraw_on(&fields.iter().collect::<Vec<_>>(), &picture);
    form.run(126).then(values)
}

/// WP's Subdivide Page dialog. The answer 1 by 1 ends it.
pub fn subdivide(now: (u8, u8)) -> Option<(u8, u8)> {
    let form = Form::new("Subdivide Page", 328, 212);
    form.frame(6, 18, 146, 80, "Subdivide Page Into");
    let cols = form.spin(104, 30, 46, "Number of Columns:", now.0.max(1).into(), (1, 50));
    let rows = form.spin(104, 63, 46, "Number of Rows:", now.1.max(1).into(), (1, 50));
    let values = {
        let (cols, rows) = (cols.clone(), rows.clone());
        move || (whole(&cols, 1, 50, 1) as u8, whole(&rows, 1, 50, 1) as u8)
    };
    let shown = values.clone();
    let picture = form.preview(182, 6, 120, 150, move |x, y, w, h| {
        sheet(x, y, w, h);
        let (c, r) = (i32::from(shown().0), i32::from(shown().1));
        for i in 1..c {
            draw::draw_yxline(x + (w - 4) * i / c, y, y + h - 5);
        }
        for i in 1..r {
            draw::draw_xyline(x, y + (h - 4) * i / r, x + w - 5);
        }
    });
    for mut f in [cols, rows] {
        let mut p = picture.clone();
        f.set_trigger(CallbackTrigger::Changed);
        f.set_callback(move |_| p.redraw());
    }
    let off = form.end_button_if(now != (1, 1), 100, 175, 46, "Off");
    let ok = form.run_at(164, 184);
    if off.get() {
        return Some((1, 1));
    }
    ok.then(values)
}

/// WP's Line Spacing dialog.
pub fn line_spacing(now: f64) -> Option<f64> {
    let form = Form::new("Line Spacing", 193, 150);
    let shown = format!("{now:.2}");
    let field = form.text(52, 38, 40, "Spacing:", shown.trim_end_matches('0').trim_end_matches('.'));
    form.step(&field, 0.1, (0.5, 160.0));
    let value = {
        let field = field.clone();
        move || field.value().trim().parse::<f64>().ok().map(|v| v.clamp(0.5, 160.0))
    };
    let shown = value.clone();
    let picture = form.preview(136, 5, 52, 92, move |x, y, w, h| {
        sheet(x, y, w, h);
        let step = (2.0 * shown().unwrap_or(1.0)).round() as i32;
        lines(x + 5, y + 7, w - 14, h - 18, step.max(2), Color::Black);
    });
    redraw_on(&[&field], &picture);
    form.run(101).then(value).flatten()
}

/// WP's Line Height dialog. The answer is in WPU, 0 for Auto.
pub fn line_height(now: u16) -> Option<u16> {
    let form = Form::new("Line Height", 210, 90);
    let kind = form.radios(&[(8, 8, "Auto"), (62, 8, "Fixed")], usize::from(now != 0));
    // WP offers the height of a 12 point line when none is set.
    let old = if now == 0 { 224 } else { i32::from(now) };
    let height = form.spin_length(130, 8, 64, "", old, (1, 0xFFFF));
    let choose = kind.clone();
    let mut f = height.clone();
    f.set_trigger(CallbackTrigger::Changed);
    f.set_callback(move |_| choose.choose(1));
    form.run(40).then(|| if kind.chosen() == 0 { 0 } else { wpu(&height, 1, 0xFFFF, old) as u16 })
}

/// WP's Force Page dialog. `Some(None)` is "None".
pub fn force_page() -> Option<Option<ForcedPage>> {
    let form = Form::new("Force Page", 193, 188);
    form.frame(6, 18, 181, 118, "Force");
    let rows = [(12, 24, "None"), (12, 50, "Current Page Odd"), (12, 76, "Current Page Even"), (12, 102, "New Page")];
    let choice = form.radios(&rows, 0);
    form.run(142).then(|| [None, Some(ForcedPage::Odd), Some(ForcedPage::Even), Some(ForcedPage::New)][choice.chosen()])
}

/// WP's Center Page(s) dialog. `now`: whether one page (1) or this and the following ones (2) are centered.
pub fn center_page(now: usize) -> Option<CenterPageMode> {
    let form = Form::new("Center Page(s)", 214, 155);
    form.frame(6, 18, 202, 82, "Center");
    let rows = [(12, 22, "Current Page"), (12, 48, "Current and Subsequent Pages"), (12, 74, "No Centering")];
    let choice = form.radios(&rows, [2, 0, 1][now.min(2)]);
    form.run(106).then(|| [CenterPageMode::CurrentOn, CenterPageMode::PagesOn, CenterPageMode::PagesOff][choice.chosen()])
}

/// WP's Suppress dialog. The answer is the mask of `D1 02`.
pub fn suppress(now: u8) -> Option<u8> {
    let form = Form::new("Suppress", 240, 238);
    form.frame(6, 18, 228, 124, "Suppress On Current Page");
    let rows = [
        (12, 26, "Header A", SUPPRESS_HEADER_A),
        (12, 55, "Header B", SUPPRESS_HEADER_B),
        (12, 84, "Footer A", SUPPRESS_FOOTER_A),
        (12, 113, "Footer B", SUPPRESS_FOOTER_B),
        (104, 26, "Watermark A", SUPPRESS_WATERMARK_A),
        (104, 55, "Watermark B", SUPPRESS_WATERMARK_B),
        (104, 84, "Page Numbering", SUPPRESS_PAGE_NUMBER),
    ];
    let boxes: Vec<(CheckButton, u8)> = rows.iter().map(|r| (form.check(r.0, r.1, r.2, now & r.3 != 0), r.3)).collect();
    let mut all = form.check(104, 113, "All", boxes.iter().all(|b| b.0.value()));
    {
        let boxes = boxes.clone();
        all.set_callback(move |all| boxes.iter().for_each(|b| b.0.clone().set_value(all.value())));
    }
    let bottom = form.check(8, 150, "Print Page Number at Bottom Center on Current Page", now & SUPPRESS_PRINT_BOTTOM_CENTER != 0);
    let mut label = bottom.clone();
    label.set_size(226, 34);
    label.set_label("Print Page Number at Bottom Center\non Current Page");
    form.run(188).then(|| {
        let mask = boxes.iter().filter(|b| b.0.value()).fold(0, |m, b| m | b.1);
        mask | if bottom.value() { SUPPRESS_PRINT_BOTTOM_CENTER } else { 0 }
    })
}

/// WP's Delay Codes dialog: the number of pages. The codes are put in afterwards.
pub fn delay_codes() -> Option<u16> {
    let form = Form::new("Delay Codes", 216, 84);
    let pages = form.spin(160, 8, 46, "Number of Pages to Delay:", 1, (1, 32767));
    form.run(38).then(|| whole(&pages, 1, 32767, 1) as u16)
}

/// WP's Paragraph Format dialog.
pub fn paragraph_format(
    now: &wp_core::format_codes::ParagraphFormatSpec,
) -> Option<wp_core::format_codes::ParagraphFormatSpec> {
    let form = Form::new("Paragraph Format", 378, 244);
    let range = (-32000, 32000);
    let first = form.spin_length(164, 16, 54, "First Line Indent:", now.first_line_wpu.into(), range);
    let lines_now = f64::from(now.spacing_fp16) / 65536.0;
    let shown = format!("{lines_now:.3}");
    let spacing = form.text(164, 46, 41, "Spacing Between Paragraphs:", shown.trim_end_matches('0').trim_end_matches('.'));
    form.step(&spacing, 0.1, (0.5, 100.0));
    form.frame(10, 84, 216, 74, "Paragraph Adjustments");
    let left = form.spin_length(164, 98, 54, "Left Margin Adjustment:", now.left_adjust_wpu.into(), range);
    let right = form.spin_length(164, 129, 54, "Right Margin Adjustment:", now.right_adjust_wpu.into(), range);
    let old = *now;
    let values = {
        let (first, spacing, left, right) = (first.clone(), spacing.clone(), left.clone(), right.clone());
        move || wp_core::format_codes::ParagraphFormatSpec {
            first_line_wpu: wpu(&first, -32000, 32000, old.first_line_wpu.into()) as i16,
            spacing_fp16: (spacing.value().trim().parse().unwrap_or(lines_now).clamp(0.5, 100.0) * 65536.0).round() as u32,
            left_adjust_wpu: wpu(&left, -32000, 32000, old.left_adjust_wpu.into()) as i16,
            right_adjust_wpu: wpu(&right, -32000, 32000, old.right_adjust_wpu.into()) as i16,
        }
    };
    let shown = values.clone();
    let picture = form.preview(236, 28, 130, 164, move |x, y, w, h| {
        sheet(x, y, w, h);
        let v = shown();
        // 8.5 inches of paper, with margins of an inch.
        let px = |wpu: i32| wpu * (w - 4) / 10200;
        let (x0, x1) = (x + px(1200), x + w - 4 - px(1200));
        let gap = (f64::from(v.spacing_fp16) / 65536.0 * 3.0) as i32;
        let mut row = y + px(1200);
        lines(x0, row, x1 - x0, 15, 3, Color::from_rgb(150, 150, 150));
        row += 15 + gap;
        while row < y + h - 4 - px(1200) - 30 {
            let (a, b) = (x0 + px(v.left_adjust_wpu.into()), x1 - px(v.right_adjust_wpu.into()));
            let first = a + px(v.first_line_wpu.into());
            draw::set_draw_color(Color::Black);
            if b > first {
                draw::draw_xyline(first, row, b);
            }
            lines(a, row + 3, b - a, 18, 3, Color::Black);
            row += 21 + gap;
        }
    });
    redraw_on(&[&first, &spacing, &left, &right], &picture);
    {
        let mut reset = form.button(120, 203, 46, "Reset");
        let fields = [first, left, right];
        let (mut spacing, mut p) = (spacing, picture);
        reset.set_callback(move |_| {
            fields.iter().for_each(|f| f.clone().set_value("0\""));
            spacing.set_value("1");
            p.redraw();
        });
    }
    form.run_at(194, 218).then(values)
}

/// WP's Line Hyphenation dialog.
pub fn hyphenation(now: HyphenationDialogResult) -> Option<HyphenationDialogResult> {
    let form = Form::new("Line Hyphenation", 262, 210);
    let on = form.check(8, 8, "Hyphenation On", now.enabled);
    form.frame(6, 46, 136, 66, "Hyphenation Zone");
    let left = form.spin(86, 56, 50, "Percent Left:", now.left_pct.into(), (0, 100));
    let right = form.spin(86, 83, 50, "Percent Right:", now.right_pct.into(), (0, 100));
    let values = {
        let (left, right) = (left.clone(), right.clone());
        move || (whole(&left, 0, 100, 10) as u8, whole(&right, 0, 100, 4) as u8)
    };
    let shown = values.clone();
    let picture = form.preview(150, 8, 106, 142, move |x, y, w, h| {
        sheet(x, y, w, h);
        let middle = x + w / 2;
        draw::draw_yxline(middle, y, y + h - 5);
        draw::set_line_style(draw::LineStyle::Dash, 1);
        draw::draw_yxline(middle - i32::from(shown().0) * w / 200, y, y + h - 5);
        draw::draw_yxline(middle + i32::from(shown().1) * w / 200, y, y + h - 5);
        draw::set_line_style(draw::LineStyle::Solid, 0);
    });
    for mut f in [left, right] {
        let mut p = picture.clone();
        f.set_trigger(CallbackTrigger::Changed);
        f.set_callback(move |_| p.redraw());
    }
    form.run(158).then(|| {
        let (left_pct, right_pct) = values();
        HyphenationDialogResult { enabled: on.value(), left_pct, right_pct }
    })
}

/// WP's Keep Text Together dialog. `now`: widow/orphan on, block protect around the selection.
/// An answer of `None` in a field means that it was left as it is.
pub fn keep_together(widow_orphan: bool, selected: bool) -> Option<KeepTogetherDialogResult> {
    let form = Form::new("Keep Text Together", 262, 200);
    form.frame(4, 18, 254, 36, "Widow/Orphan");
    let mut wo = form.check(8, 19, "Prevent the first and last lines", widow_orphan);
    wo.set_size(246, 34);
    wo.set_label("Prevent the first and last lines of paragraphs\nfrom being separated across pages");
    form.frame(4, 72, 254, 26, "Block Protect");
    let mut protect = form.check(8, 74, "Keep selected text together on same page", false);
    if !selected {
        protect.set_tooltip("Without a selection this begins protected text at the cursor");
    }
    form.frame(4, 116, 254, 28, "Conditional End of Page");
    let eop = form.check(8, 119, "Number of lines to keep together", false);
    let lines = form.spin(208, 119, 46, "", 2, (1, 255));
    {
        let mut eop = eop.clone();
        let mut lines = lines.clone();
        lines.set_trigger(CallbackTrigger::Changed);
        lines.set_callback(move |_| eop.set_value(true));
    }
    form.run(152).then(|| KeepTogetherDialogResult {
        widow_orphan: (wo.value() != widow_orphan).then(|| wo.value()),
        cond_eop_lines: eop.value().then(|| whole(&lines, 1, 255, 2) as u8),
        block_protect: protect.value().then_some(true),
    })
}

/// WP's Advance dialog: one way across and one up or down. The second part of the answer is for
/// *Text Above Position* with From Top of Page.
pub fn advance() -> Option<Vec<AdvanceDialogResult>> {
    let form = Form::new("Advance", 212, 400);
    form.frame(4, 18, 204, 132, "Horizontal Position");
    let across = form.radios(
        &[(10, 20, "None"), (10, 43, "Left From Insertion Point"), (10, 66, "Right From Insertion Point"), (10, 89, "From Left Edge of Page")],
        0,
    );
    let x = form.spin_length(126, 122, 60, "Horizontal Distance:", 1200, (0, 32000));
    form.frame(4, 168, 204, 162, "Vertical Position");
    let down = form.radios(
        &[(10, 170, "None"), (10, 193, "Up From Insertion Point"), (10, 216, "Down From Insertion Point"), (10, 239, "From Top of Page")],
        0,
    );
    let mut above = form.check(10, 266, "Text Above Position", true);
    let y = form.spin_length(126, 302, 60, "Vertical Distance:", 1200, (0, 32000));
    let enable = |fields: Vec<Box<dyn Fn(bool)>>| move |on: bool| fields.iter().for_each(|f| f(on));
    let set = |f: &Input| {
        let f = f.clone();
        Box::new(move |on| if on { f.clone().activate() } else { f.clone().deactivate() }) as Box<dyn Fn(bool)>
    };
    let (fx, fy) = (Rc::new(enable(vec![set(&x)])), Rc::new(enable(vec![set(&y)])));
    fx(false);
    fy(false);
    above.deactivate();
    across.on_any(move |which| fx(which != 0));
    {
        let above = above.clone();
        down.on_any(move |which| {
            fy(which != 0);
            let mut above = above.clone();
            if which == 3 { above.activate() } else { above.deactivate() }
        });
    }
    if !form.run(338) {
        return None;
    }
    let mut out = Vec::new();
    let ways = [AdvanceKind::Left, AdvanceKind::Right, AdvanceKind::FromLeftEdge];
    if let Some(kind) = across.chosen().checked_sub(1).map(|i| ways[i]) {
        out.push(AdvanceDialogResult { kind, amount_wpu: wpu(&x, 0, 32000, 1200), text_above: false });
    }
    let ways = [AdvanceKind::Up, AdvanceKind::Down, AdvanceKind::FromTopEdge];
    if let Some(kind) = down.chosen().checked_sub(1).map(|i| ways[i]) {
        out.push(AdvanceDialogResult { kind, amount_wpu: wpu(&y, 0, 32000, 1200), text_above: above.value() });
    }
    Some(out)
}

const TAB_KINDS: [&str; 8] = [
    "Left", "Center", "Right", "Decimal", "Dot leader left", "Dot leader center", "Dot leader right", "Dot leader decimal",
];

/// WP's Tabs dialog, with a list of the stops that are set beside WP's buttons: WP shows them in its ruler.
pub fn tab_set(now: &TabSetDef, align_char: char, leader: (char, u8)) -> Option<TabSetDialogResult> {
    let form = Form::new("Tabs", 420, 400);
    let draft = Rc::new(RefCell::new(now.clone()));
    form.frame(4, 18, 354, 70, "Settings");
    let kind = form.choice(48, 42, 140, "Type:", &TAB_KINDS, 0);
    let position = form.spin_length(290, 26, 58, "Position:", 0, (0, 0xFFFF));
    let repeat = form.check(200, 60, "Repeat Every:", false);
    let every = form.spin_length(290, 60, 58, "", 600, (60, 0xFFFF));
    {
        let mut repeat = repeat.clone();
        let mut every = every.clone();
        every.set_trigger(CallbackTrigger::Changed);
        every.set_callback(move |_| repeat.set_value(true));
    }
    form.frame(4, 108, 354, 28, "Position From");
    let from = form.radios(
        &[(10, 111, "Left Margin (Relative)"), (196, 111, "Left Edge of Paper (Absolute)")],
        usize::from(!now.relative),
    );
    form.frame(4, 156, 210, 66, "Dot Leader Options");
    let leader_char = form.text(162, 164, 44, "Dot Leader Character:", &leader.0.to_string());
    let spaces = form.spin(162, 194, 46, "Spaces Between Characters:", leader.1.into(), (0, 255));
    form.frame(218, 156, 140, 66, "Align Character");
    let align = form.text(296, 180, 34, "Character:", &align_char.to_string());
    form.frame(4, 244, 354, 96, "Tab Stops");
    let list = form.list::<&str>(8, 248, 346, 88, &[], 0);
    let show = {
        let (list, draft) = (list.clone(), Rc::clone(&draft));
        Rc::new(move || {
            let mut l = list.clone();
            l.clear();
            for s in &draft.borrow().stops {
                let name = TAB_KINDS[s.align as usize + 4 * usize::from(s.dot_leader)];
                l.add(&format!("{}   {name}", dialogs::wpu_to_inches(s.pos_wpu.into())));
            }
        })
    };
    show();
    {
        // A click in the list puts the stop into the fields.
        let (draft, mut kind, mut position) = (Rc::clone(&draft), kind.clone(), position.clone());
        list.clone().set_callback(move |l| {
            let chosen = usize::try_from(l.value() - 1).ok();
            if let Some(s) = chosen.and_then(|i| draft.borrow().stops.get(i).cloned()) {
                kind.set_value(s.align as i32 + 4 * i32::from(s.dot_leader));
                position.set_value(&dialogs::wpu_to_inches(s.pos_wpu.into()));
            }
        });
    }
    let at = {
        let position = position.clone();
        move || wpu(&position, 0, 0xFFFF, 0) as u16
    };
    let change = |label: &str, y: i32, act: Box<dyn Fn(&mut TabSetDef)>| {
        let mut b = form.button(366, y, 48, label);
        let (draft, show) = (Rc::clone(&draft), Rc::clone(&show));
        b.set_callback(move |_| {
            act(&mut draft.borrow_mut());
            show();
        });
    };
    let set = {
        let (at, kind) = (at.clone(), kind.clone());
        move |d: &mut TabSetDef| {
            let n = kind.value().clamp(0, 7);
            let align = [TabAlign::Left, TabAlign::Center, TabAlign::Right, TabAlign::Decimal][(n % 4) as usize];
            let step = if repeat.value() { wpu(&every, 60, 0xFFFF, 600) as usize } else { usize::MAX };
            // WP keeps 40 stops.
            for pos_wpu in (usize::from(at())..0xFFFF).step_by(step).take(40) {
                let pos_wpu = pos_wpu as u16;
                d.stops.retain(|s| s.pos_wpu != pos_wpu);
                if d.stops.len() < 40 {
                    d.stops.push(TabStop { pos_wpu, align, dot_leader: n > 3 });
                }
            }
            d.stops.sort_by_key(|s| s.pos_wpu);
        }
    };
    change("Set", 30, Box::new(set));
    change("Clear", 74, Box::new(move |d| d.stops.retain(|s| s.pos_wpu != at())));
    change("Clear All", 118, Box::new(|d| d.stops.clear()));
    change("Default", 160, Box::new(|d| d.stops = TabSetDef::default().stops));
    form.run(348).then(|| {
        let mut tab_set = draft.borrow().clone();
        tab_set.relative = from.chosen() == 0;
        let first = |f: &Input| f.value().chars().find(|c| !c.is_whitespace());
        let new_leader = (first(&leader_char).unwrap_or(leader.0), whole(&spaces, 0, 255, leader.1.into()) as u8);
        TabSetDialogResult {
            tab_set,
            decimal_char: first(&align).filter(|c| *c != align_char),
            dot_leader: Some(new_leader).filter(|l| *l != leader),
        }
    })
}

/// What the Define Columns dialog is set to.
#[derive(Debug, Clone, PartialEq)]
pub struct Columns {
    pub kind: ColumnType,
    /// Width of each column, or `None` for a share of the room that is left.
    pub widths: Vec<(i32, bool)>,
    /// Space behind each column but the last, and whether it is fixed.
    pub spaces: Vec<(i32, bool)>,
    /// Lines between rows of parallel columns.
    pub row_lines: f64,
}

impl Columns {
    pub fn even(kind: ColumnType, count: usize, space: i32, room: i32, row_lines: f64) -> Self {
        let n = count.clamp(2, 24);
        let width = ((room - space * (n as i32 - 1)) / n as i32).max(120);
        Self { kind, widths: vec![(width, false); n], spaces: vec![(space, true); n - 1], row_lines }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ColumnsAnswer {
    Define(Columns),
    Discontinue,
    /// The Border/Fill button, after the columns were defined as shown.
    Border(Columns),
}

/// WP's Define Columns dialog. `room` is the width between the margins.
pub fn columns(now: &Columns, active: bool, room: i32) -> Option<ColumnsAnswer> {
    let form = Form::new("Define Columns", 356, 404);
    form.frame(4, 18, 154, 34, "Number of Columns");
    let count = form.spin(108, 24, 46, "Columns:", now.widths.len() as i64, (2, 24));
    form.frame(4, 72, 154, 108, "Type");
    let kinds = [ColumnType::Newspaper, ColumnType::BalancedNewspaper, ColumnType::Parallel, ColumnType::ParallelBlockProtect];
    let rows = [(8, 76, "Newspaper"), (8, 102, "Balanced Newspaper"), (8, 128, "Parallel"), (8, 154, "Parallel w/ Block Protect")];
    let kind = form.radios(&rows, kinds.iter().position(|k| *k == now.kind).unwrap_or(0));
    form.frame(4, 200, 154, 152, "Column Spacing");
    form.note(8, 204, 146, 18, "Spacing Between Columns:");
    let space = form.spin_length(10, 226, 56, "", now.spaces.first().map_or(600, |s| s.0), (0, 12000));
    form.note(8, 262, 146, 34, "Line Spacing Between Rows in Parallel Columns:");
    let row_lines = form.text(10, 300, 42, "", &format!("{}", now.row_lines));
    form.step(&row_lines, 0.1, (0.0, 160.0));
    form.frame(166, 200, 184, 152, "Column Widths");
    form.note(312, 202, 36, 16, "Fixed");
    let mut border = form.button(284, 166, 64, "Border/Fill...");

    let state = Rc::new(RefCell::new(now.clone()));
    // One row for a column or a space; the arrows below the rows move through them.
    let top = Rc::new(Cell::new(0usize));
    let shown_rows: Vec<(Input, CheckButton)> = (0..5)
        .map(|i| {
            let y = 220 + 24 * i;
            let f = form.spin_length(252, y, 56, "Column 1:", 0, (0, 0xFFFF));
            (f, form.check(318, y, "", false))
        })
        .collect();
    for (_, c) in &shown_rows {
        let mut c = c.clone();
        c.set_size(24, 22);
    }
    let mut more = form.button(172, 326, 22, "@-28>");
    let mut less = form.button(172, 220, 22, "@-22>");
    more.set_tooltip("Next columns");
    less.set_tooltip("Columns before");
    let picture = {
        let state = Rc::clone(&state);
        form.preview(184, 18, 108, 140, move |x, y, w, h| {
            sheet(x, y, w, h);
            let gray = Color::from_rgb(150, 150, 150);
            lines(x + 12, y + 8, w - 28, 12, 3, gray);
            lines(x + 12, y + h - 20, w - 28, 12, 3, gray);
            let s = state.borrow();
            let total: i32 = s.widths.iter().chain(&s.spaces).map(|v| v.0).sum();
            let mut left = x + 12;
            for (i, v) in s.widths.iter().enumerate() {
                let px = v.0 * (w - 28) / total.max(1);
                let short = i + 1 == s.widths.len() && s.kind != ColumnType::BalancedNewspaper;
                lines(left, y + 26, px, if short { (h - 60) / 2 } else { h - 60 }, 3, Color::Black);
                left += px + s.spaces.get(i).map_or(0, |v| v.0) * (w - 28) / total.max(1);
            }
        })
    };
    let fill: Rc<dyn Fn()> = {
        let (state, top, rows, picture) = (Rc::clone(&state), Rc::clone(&top), shown_rows.clone(), picture.clone());
        let (more, less) = (more.clone(), less.clone());
        Rc::new(move || {
            let s = state.borrow();
            let all = s.widths.len() * 2 - 1;
            top.set(top.get().min(all.saturating_sub(rows.len())));
            for (i, (f, c)) in rows.iter().enumerate() {
                let (mut f, mut c) = (f.clone(), c.clone());
                let n = top.get() + i;
                let v = if n % 2 == 0 { s.widths.get(n / 2) } else { s.spaces.get(n / 2) };
                let Some(v) = v.filter(|_| n < all) else {
                    f.deactivate();
                    f.set_value("");
                    c.clone().deactivate();
                    c.set_value(false);
                    continue;
                };
                f.activate();
                c.clone().activate();
                f.set_label(&if n % 2 == 0 { format!("Column {}:", n / 2 + 1) } else { "Space:".into() });
                f.set_value(&dialogs::wpu_to_inches(v.0));
                c.set_value(v.1);
            }
            let set = |b: &fltk::button::Button, on: bool| if on { b.clone().activate() } else { b.clone().deactivate() };
            set(&more, top.get() + rows.len() < all);
            set(&less, top.get() > 0);
            if let Some(mut w) = picture.window() {
                w.redraw();
            }
        })
    };
    fill();
    {
        let (top, fill) = (Rc::clone(&top), Rc::clone(&fill));
        more.set_callback(move |_| {
            top.set(top.get() + 2);
            fill();
        });
    }
    {
        let (top, fill) = (Rc::clone(&top), Rc::clone(&fill));
        less.set_callback(move |_| {
            top.set(top.get().saturating_sub(2));
            fill();
        });
    }
    {
        // Another number or space makes even columns again.
        let (state, fill, n, gap) = (Rc::clone(&state), Rc::clone(&fill), count.clone(), space.clone());
        let even = move || {
            let n = whole(&n, 2, 24, 2) as usize;
            let (kind, row_lines) = (state.borrow().kind, state.borrow().row_lines);
            *state.borrow_mut() = Columns::even(kind, n, wpu(&gap, 0, 12000, 600), room, row_lines);
            fill();
        };
        let (mut count, mut space, again) = (count, space, even.clone());
        count.set_trigger(CallbackTrigger::Changed);
        count.set_callback(move |_| again());
        space.set_trigger(CallbackTrigger::Changed);
        space.set_callback(move |_| even());
    }
    for (i, (f, c)) in shown_rows.iter().enumerate() {
        let (state, top, f2, c2, picture) = (Rc::clone(&state), Rc::clone(&top), f.clone(), c.clone(), picture.clone());
        let change = move || {
            let n = top.get() + i;
            let mut s = state.borrow_mut();
            let slot = if n % 2 == 0 { s.widths.get_mut(n / 2) } else { s.spaces.get_mut(n / 2) };
            if let Some(slot) = slot {
                *slot = (wpu(&f2, 0, 0xFFFF, slot.0), c2.value());
            }
            drop(s);
            picture.clone().redraw();
        };
        let (mut f, mut c, again) = (f.clone(), c.clone(), change.clone());
        f.set_trigger(CallbackTrigger::Changed);
        f.set_callback(move |_| again());
        c.set_callback(move |_| change());
    }
    {
        let (state, picture) = (Rc::clone(&state), picture);
        kind.on_any(move |which| {
            state.borrow_mut().kind = kinds[which];
            picture.clone().redraw();
        });
    }
    let bordered = Rc::new(Cell::new(false));
    {
        let (bordered, mut win) = (Rc::clone(&bordered), form.window());
        border.set_callback(move |_| {
            bordered.set(true);
            win.hide();
        });
    }
    let off = form.end_button_if(active, 104, 369, 70, "Discontinue");
    let ok = form.run_at(360, 190);
    if off.get() {
        return Some(ColumnsAnswer::Discontinue);
    }
    let mut out = state.borrow().clone();
    out.row_lines = row_lines.value().trim().parse().unwrap_or(now.row_lines).clamp(0.0, 160.0);
    match (ok, bordered.get()) {
        (_, true) => Some(ColumnsAnswer::Border(out)),
        (true, _) => Some(ColumnsAnswer::Define(out)),
        _ => None,
    }
}
