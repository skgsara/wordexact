//! Damaged drawings, charts and codes: nothing may panic, hang or grow without end.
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
        (self.next() >> 11) as usize % n.max(1)
    }
    fn number(&mut self) -> i32 {
        match self.below(8) {
            0 => i32::MAX,
            1 => i32::MIN,
            2 => 0,
            3 => -1,
            _ => self.next() as i32 % 40_000,
        }
    }
    fn damage(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut b = bytes.to_vec();
        for _ in 0..1 + self.below(6) {
            let at = self.below(b.len());
            match self.below(4) {
                0 => b[at] = self.next() as u8,
                1 => b[at] = [0, 1, 0x7F, 0x80, 0xFF][self.below(5)],
                2 => b.truncate(at.max(40).min(b.len())),
                _ => {
                    let end = (at + self.below(40)).min(b.len());
                    let part = b[at..end].to_vec();
                    b.splice(at..at, part);
                }
            }
        }
        b
    }
}

fn shape(r: &mut Rng, depth: usize) -> VectorShape {
    let (fill_rgb, stroke_rgb) = (Some([1, 2, 3]).filter(|_| r.below(2) == 0), Some([9; 3]).filter(|_| r.below(3) > 0));
    let dash = r.next() as u8;
    let mut n = || r.number();
    let (x, y, w, h, stroke_wpu) = (n(), n(), n(), n(), n());
    let points: Vec<[i32; 2]> = (0..w.rem_euclid(5)).map(|_| [n(), n()]).collect();
    let (start_deg10, end_deg10) = (n(), n());
    match r.below(if depth > 3 { 8 } else { 9 }) {
        0 => VectorShape::Line { x0: x, y0: y, x1: w, y1: h, stroke_rgb: [0; 3], stroke_wpu, arrow_end: true, dash },
        1 => VectorShape::Polyline { points, stroke_rgb: [0; 3], stroke_wpu, dash },
        2 => VectorShape::Rect { x, y, w, h, radius_wpu: stroke_wpu, fill_rgb, stroke_rgb, stroke_wpu, dash },
        3 => VectorShape::Ellipse { cx: x, cy: y, rx: w, ry: h, fill_rgb, stroke_rgb, stroke_wpu, dash },
        4 => VectorShape::Arc { cx: x, cy: y, rx: w, ry: h, start_deg10, end_deg10, pie: dash > 99, fill_rgb, stroke_rgb, stroke_wpu, dash },
        5 => VectorShape::Polygon { points, fill_rgb, stroke_rgb, stroke_wpu, dash },
        6 => VectorShape::curve_through(&points.iter().map(|p| p.map(|v| v % 1_000_000)).collect::<Vec<_>>(), dash > 99, fill_rgb, stroke_rgb, stroke_wpu, dash).unwrap_or(VectorShape::Group { shapes: vec![] }),
        7 => VectorShape::Text { x, y, text: "a\u{6F22}b".into(), size_50pt: w as u32, rgb: [0; 3], bold: false },
        _ => VectorShape::Group { shapes: (0..r.below(4)).map(|_| shape(r, depth + 1)).collect() },
    }
}

#[test]
fn drawings_with_any_numbers() {
    let mut r = Rng(0x1234_5678_9ABC);
    for _ in 0..1000 {
        let scene = VectorScene { width_wpu: r.number(), height_wpu: r.number(), bg_rgb: None, shapes: (0..3).map(|_| shape(&mut r, 0)).collect() };
        let bytes = scene.to_wpg2_bytes();
        let _ = scene.to_vector_graphic();
        let Some(again) = VectorScene::from_wpg2_bytes(&bytes) else { continue };
        for s in &again.shapes {
            let a = s.area();
            let turned = s.turned([(a[0] + a[2]) / 2, (a[1] + a[3]) / 2], r.number() % 3600);
            for mut t in [s.clone(), turned] {
                t.flip(a, r.below(2) == 0);
                t.fit(a, [0, 0, r.below(5000) as i32, 0]);
                let _ = t.outline();
            }
        }
    }
}

#[test]
fn damaged_drawings_and_charts() {
    let mut r = Rng(0xFACE_0FF5);
    let mut from: Vec<Vec<u8>> = (0..12)
        .map(|_| VectorScene { width_wpu: 4000, height_wpu: 3000, bg_rgb: Some([255; 3]), shapes: (0..5).map(|_| shape(&mut r, 0)).collect() }.to_wpg2_bytes())
        .collect();
    let grid: Vec<Vec<String>> = ["|One|Two", "Ann|5|-7", "Bob|10|3.5"].iter().map(|l| l.split('|').map(str::to_string).collect()).collect();
    for kind in [ChartType::Bar, ChartType::StackedBar, ChartType::Line, ChartType::Area, ChartType::Pie, ChartType::Scatter] {
        for three_d in [false, true] {
            let mut c = ChartSpec::from_table_grid(kind, "Title", &grid);
            c.look = ChartLook { three_d, horizontal: three_d, data_labels: true, lowest_milli: Some(-1), step_milli: Some(3), ..ChartLook::default() };
            from.push(c.to_wpg2_bytes());
        }
    }
    for _ in 0..60 {
        for b in &from {
            let bad = r.damage(b);
            if let Some(s) = VectorScene::from_wpg2_bytes(&bad) {
                let again = s.to_wpg2_bytes();
                assert!(again.len() < 40 * bad.len() + 10_000);
                s.shapes.iter().for_each(|s| _ = s.turned([5, 5], 333).area());
            }
            if let Some(c) = ChartSpec::from_wpg2_bytes(&bad) {
                let drawn = c.to_vector_graphic();
                assert!(drawn.primitives.len() < 100_000);
                let _ = c.to_wpg2_bytes();
            }
        }
    }
}

#[test]
fn damaged_documents_with_the_new_codes() {
    let mut doc = Document::new();
    for (i, (level, text)) in [(1, "First"), (2, "Under"), (3, "Deep"), (1, "Second"), (2, "Below")].into_iter().enumerate() {
        if i > 0 {
            doc.insert_token(Token::HardReturn);
        }
        doc.insert_outline_item(level, false, "");
        doc.insert_str(text);
    }
    doc.move_cursor_doc_start();
    doc.hide_outline_family();
    doc.set_web_page(true);
    doc.set_web_title(Some("t"), "http://a/");
    doc.move_cursor_doc_end();
    doc.insert_token(Token::HardReturn);
    doc.insert_overstrike("a[Bold On]/");
    doc.insert_paper(&paper::Paper::standard()[2]);
    doc.insert_bullet_style(5, Some(3), 1, true);
    doc.insert_str("x");
    doc.insert_selected_bookmark("m", 3, 6);
    let bytes = doc.to_wpd_bytes();
    let mut r = Rng(0xBEEF_BEEF);
    for _ in 0..600 {
        let Ok(mut d) = Document::from_wpd_bytes(&r.damage(&bytes)) else { continue };
        d.set_cursor(r.below(d.tokens().len() + 1));
        let _ = (d.web_title(), d.web_colors(), d.count_text(), d.table_places(), d.paper_name_at_cursor(), d.quick_sum_formula(), d.code_names());
        match r.below(7) {
            0 => _ = d.show_outline_levels(r.below(9) as u8),
            1 => _ = d.move_outline_family(r.below(2) == 0),
            2 => _ = d.show_outline_family(),
            3 => _ = d.rename_bookmark("m", "n"),
            4 => _ = d.toggle_outline_body_text(),
            5 => _ = d.replace_with_codes("[HRt]", "", FindOptions::default(), None, 50),
            _ => {
                let pids: Vec<u16> = d.styles().iter().map(|s| s.pid).collect();
                for p in pids {
                    let _ = (d.set_style_names(p, "zz", "about"), d.delete_style(p, r.below(2) == 0));
                }
            }
        }
        let _ = layout::layout_document(&d, &layout::FallbackMetrics::default(), &Default::default());
        Document::from_wpd_bytes(&d.to_wpd_bytes()).unwrap();
    }
}
