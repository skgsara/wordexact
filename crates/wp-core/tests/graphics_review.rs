//! Graphics: damaged and extreme input, and what one change must not do to the rest of a document.

use wp_core::draw_object::{DrawObject, ShapeKind};
use wp_core::equation::set_equation;
use wp_core::graphics_styles::{BoxLooks, StyleSort};
use wp_core::layout::{FallbackMetrics, FontStyle};
use wp_core::{decode_graphic, layout_document_pages, Document, LayoutOptions, VectorScene, VectorShape};

fn reload(doc: &Document) -> Document {
    Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap()
}

/// A code names its packets by their place in the file, so none may move when one is deleted.
#[test]
fn a_deleted_style_leaves_all_other_packets_in_their_place() {
    let mut doc = Document::new();
    let line = doc.line_style_look("Double").unwrap();
    doc.save_line_style("Mine", &line);
    let at = doc.insert_box_named("Text Box").unwrap();
    doc.set_part_text(at, "Words in the box");
    doc.set_box_looks(at, &BoxLooks { border: Some("Thick".into()), fill: Some("10% Fill".into()), fill_colors: None });
    let (before, looks) = (doc.part_text(at), doc.box_looks(at));
    assert!(doc.delete_graphics_style(StyleSort::Line, "Mine"));
    // A packet made afterwards must not take the number of another one either.
    let second = doc.insert_box_named("Text Box").unwrap();
    doc.set_part_text(second, "Others");
    let first = (0..doc.tokens().len()).find(|&i| doc.part_text(i) == before).expect("the first box");
    assert_eq!(doc.box_looks(first), looks);
    let again = reload(&doc);
    assert!(!again.graphics_style_names(StyleSort::Line).contains(&"Mine".to_string()));
    let texts: Vec<String> = (0..again.tokens().len()).filter_map(|i| Some(again.part_text(i)?.1)).collect();
    assert_eq!(texts.len(), 2);
    assert!(texts.contains(&"Words in the box".to_string()) && texts.contains(&"Others".to_string()), "{texts:?}");
    assert_eq!(again.box_looks(first), looks);
}

#[test]
fn a_style_that_a_header_uses_is_not_deleted() {
    let mut inner = Document::new();
    let fill = inner.fill_style_look("10% Fill").unwrap();
    inner.save_fill_style("Mine", &fill);
    let at = inner.insert_box_named("Text Box").unwrap();
    inner.set_box_looks(at, &BoxLooks { border: None, fill: Some("Mine".into()), fill_colors: None });
    // The code of the box, moved into a header of the same document.
    let code = inner.tokens().get(at).map(|t| t.clone()).unwrap();
    inner.remove_code(at);
    inner.insert_header_footer(wp_core::HeaderFooterKind::HeaderA, wp_core::HeaderFooterOccurrence::Every, &[code]);
    assert!(!inner.delete_graphics_style(StyleSort::Fill, "Mine"));
    assert!(reload(&inner).graphics_style_names(StyleSort::Fill).contains(&"Mine".to_string()));
}

/// Box styles with parts that are too short: an error or a repair, but no panic.
#[test]
fn damaged_box_styles_can_be_saved_and_deleted() {
    for field in 0..9usize {
        for length in [0usize, 1, 2] {
            let mut doc = Document::new();
            let at = doc.insert_box_named("Image").unwrap();
            let pid = doc.box_at(at).unwrap().style_pid;
            let packets = &mut doc.ensure_wpd_prefix_mut().packets;
            let data = &mut packets.iter_mut().find(|p| p.id == pid).unwrap().data;
            let kids = usize::from(u16::from_le_bytes([data[0], data[1]]));
            let mut start = 2 + 2 * kids + 2;
            let size = |d: &[u8], at: usize| usize::from(u16::from_le_bytes([d[at], d[at + 1]]));
            for _ in 0..field {
                start += 2 + size(data, start);
            }
            let old = size(data, start);
            if length > old {
                continue;
            }
            data.drain(start + 2 + length..start + 2 + old);
            data[start..start + 2].copy_from_slice(&(length as u16).to_le_bytes());
            let look = doc.box_style_look("Image").unwrap();
            doc.save_box_style("Image", &look);
            doc.delete_graphics_style(StyleSort::Box, "Image");
            reload(&doc);
        }
    }
}

/// A picture one pixel wide and very long must not need room for its length squared when it is turned.
#[test]
fn a_turned_thin_picture_needs_little_memory() {
    let (w, h) = (1u32, 4_000u32);
    let mut bmp = b"BM".to_vec();
    let size = 54 + 4 * h;
    bmp.extend(size.to_le_bytes());
    bmp.extend([0; 4]);
    for v in [54u32, 40, w, h, 1 | 24 << 16, 0, 4 * h, 0, 0, 0, 0] {
        bmp.extend(v.to_le_bytes());
    }
    bmp.resize(size as usize, 0x40);
    let picture = decode_graphic(&bmp).unwrap();
    let change = wp_core::picture_change::PictureChange { turn: 45 << 16, ..Default::default() };
    let wp_core::DecodedGraphic::Vector(v) = change.apply(&picture) else { panic!() };
    let wp_core::VectorPrimitive::Raster { raster, .. } = &v.primitives[0] else { panic!() };
    assert!(raster.rgba.len() <= 16 * 1024 * 1024, "{} bytes", raster.rgba.len());
    // The ends of the numbers a file can hold.
    for scale in [(1, 655_360), (i32::MIN, i32::MAX), (0, 0), (1, 1)] {
        for shift in [(i32::MAX, i32::MIN), (0, 0)] {
            for turn in [0, 1, 45 << 16, i32::MIN, i32::MAX] {
                let change = wp_core::picture_change::PictureChange { scale, shift, turn, ..Default::default() };
                change.apply(&picture);
            }
        }
    }
}

/// The size of a record and of a code has 16 bits.
#[test]
fn a_polygon_has_no_more_corners_than_its_code_can_hold() {
    let corners = |n: i32| (0..n).map(|i| [1200 + i % 5000, 1200 + i * 7 % 3000]).collect::<Vec<_>>();
    assert!(DrawObject::drawn(ShapeKind::Polygon, &corners(20_000)).is_none());
    let mut doc = Document::new();
    assert_eq!(doc.insert_shape(ShapeKind::Polyline, &corners(40_000)), None);
    let at = doc.insert_shape(ShapeKind::Polygon, &corners(4000)).unwrap();
    let again = reload(&doc);
    assert_eq!(again.box_at(at).unwrap().shape.unwrap().points.len(), 4000);
    // One from a file may have more; its picture has to stay readable.
    let mut shape = *again.box_at(at).unwrap().shape.unwrap();
    shape.points = corners(12_000);
    let picture = wp_core::decode_wpg2(&shape.to_wpg()).unwrap();
    assert_eq!(picture.primitives.len(), 1);
}

#[test]
fn equations_of_enormous_size_are_errors() {
    let style = FontStyle { size_50pt: 36_000, ..FontStyle::default() };
    let set = |source: &str| set_equation(source, &style, &FallbackMetrics);
    assert!(set(&format!("{} a", "SCALESYM 1000 ".repeat(12))).is_err());
    assert!(set(&format!("LEFT ( {} STACK {{a # b}} RIGHT )", "LINESPACE 1000 ".repeat(11))).is_err());
    assert!(set(&"HORZ 10000 ".repeat(1400)).is_err());
    assert!(set(&"VERT 10000 ".repeat(1400)).is_err());
    assert!(set(&"VERT -10000 a ".repeat(1100)).is_err());
    let _ = set(&"a # ".repeat(4000));
    let _ = set(&format!("LEFT ( STACK {{a {}}} RIGHT )", "# a ".repeat(4000)));
    let _ = set(&"SQRT ".repeat(40));
    let _ = set(&format!("{}a", "SQRT SCALESYM 1000 ".repeat(7)));
    assert!(set("SCALESYM 300 a").is_ok());
}

/// The pieces of dashed lines are no lines of their own: what the editor cannot keep it does not open.
#[test]
fn a_drawing_with_dashed_lines_is_kept_or_not_opened() {
    let line = |dashed| VectorShape::Line {
        x0: 0, y0: 0, x1: 3000, y1: 1500, stroke_rgb: [0; 3], stroke_wpu: 24, arrow_end: false, dashed,
    };
    let scene = |dashed| VectorScene { width_wpu: 4000, height_wpu: 2000, bg_rgb: None, shapes: vec![line(dashed)] };
    assert_eq!(VectorScene::from_wpg2_bytes(&scene(false).to_wpg2_bytes()), Some(scene(false)));
    let again = VectorScene::from_wpg2_bytes(&scene(true).to_wpg2_bytes());
    assert!(again.is_none_or(|s| s == scene(true)));
}

/// Anything a macro or a file says about a box has to be laid out without an overflow.
#[test]
fn boxes_with_extreme_numbers_are_laid_out() {
    for style in ["Figure", "Text Box", "Image", "Equation", "Inline Equation", "Draw Object Text", "Watermark"] {
        for (flags, size, offset) in [(0u8, 0xFFFFu16, i16::MIN), (0x0F, 1, i16::MAX), (0x2D, 0xFFFF, i16::MAX), (2, 0, 0)] {
            for general in 0..3u8 {
                let mut doc = Document::new();
                let at = doc.insert_box_named(style).unwrap();
                doc.set_box_caption(at, "A caption");
                doc.change_box(at, |b| {
                    b.general = b.general & !7 | general;
                    (b.h_flags, b.v_flags, b.h_offset, b.v_offset) = (flags, flags, offset, offset);
                    (b.width, b.height) = ((0, size), (0, size));
                    (b.caption_offset, b.caption_width, b.caption_turns) = (offset, (flags & 1, size), flags & 3);
                    b.caption_flags = flags | 0x40;
                    let mut border = b.border.clone().unwrap_or_default();
                    (border.radius, border.shadow, border.exact_spacing) = (size, (3, size, [1, 2, 3]), true);
                    (border.inside, border.outside) = ([size; 4], [size; 4]);
                    b.border = Some(border);
                });
                doc.insert_str("Text");
                layout_document_pages(&reload(&doc), &FallbackMetrics, &LayoutOptions::default());
            }
        }
    }
}

/// Live WP 8.1: `BoxBorder` alone leaves the fill of a button, `BoxFill` alone the lines of a figure, and a line
/// made with `GraphicsLineCreate` has the color of its style.
#[test]
fn a_macro_changes_only_the_part_of_the_look_it_names() {
    let mut doc = Document::new();
    let source = "BoxCreate (ButtonBox!)\nBoxBorder (\"Thick\")\nBoxEnd (Save!)\nBoxCreate (FigureBox!)\n\
                  BoxFill (\"20% Fill\")\nBoxEnd (Save!)\nBoxEdit (1)\nBoxFill (\"10% Fill\")\nBoxEnd (Save!)\n\
                  GraphicsLineCreate ()\nGraphicsLineEnd (Save!)\n";
    let mut host = wp_core::HeadlessMacroHost::new(&mut doc);
    wp_core::execute_macro(source, &mut host, 1000).unwrap();
    let boxes: Vec<usize> = (0..doc.tokens().len()).filter(|&i| doc.box_at(i).is_some()).collect();
    let [button, figure] = boxes[..] else { panic!() };
    let looks = doc.box_looks(button).unwrap();
    assert_eq!((looks.border.as_deref(), looks.fill.as_deref()), (Some("Thick"), Some("10% Fill")));
    let b = doc.box_at(figure).unwrap();
    assert!(b.border.unwrap().has_lines() && b.fill.is_some());
    let line = (0..doc.tokens().len()).find_map(|i| doc.graphics_line_at(i)).unwrap();
    assert!(line.style_color);
}

/// A border made for one box has a name that no list shows, but the dialogs have to keep it.
#[test]
fn a_change_of_the_fill_keeps_a_border_of_its_own() {
    let mut doc = Document::new();
    let at = doc.insert_box_named("Text Box").unwrap();
    doc.change_box(at, |b| {
        let mut border = b.border.clone().unwrap();
        border.radius = 77;
        (b.border, b.border_pid) = (Some(border), 0);
    });
    let now = doc.box_looks(at).unwrap();
    assert!(now.border.is_some());
    assert!(doc.set_box_looks(at, &BoxLooks { fill: Some("30% Fill".into()), ..now }));
    let b = doc.box_at(at).unwrap();
    assert_eq!((b.border.unwrap().radius, b.fill.is_some()), (77, true));
}

/// Live WP 8.1, boxes with text that is too long or turned: only the lines with room are shown, but always the
/// first, and the place of the text is that in the box as it stands on the page.
#[test]
fn text_in_a_box_shows_the_lines_that_have_room() {
    use wp_core::LayoutBoxContent;
    let lines = |turns: u8, align: u8, deep: u16| {
        let mut doc = Document::new();
        let at = doc.insert_box_named("User").unwrap();
        doc.set_box_source(at, &wp_core::text_with_numbers("a\nb\nc\nd"), false);
        doc.change_box(at, |b| {
            b.set_anchor(0);
            (b.text_turns, b.content_align) = (turns, b.content_align & !0x0F | align);
            (b.width, b.height) = if turns & 1 == 1 { ((0, deep), (0, 2000)) } else { ((0, 2000), (0, deep)) };
        });
        let out = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        let b = &out.pages[0].graphics_boxes[0];
        let LayoutBoxContent::TextBox { lines } = &b.content else { panic!() };
        (lines.len(), lines[0].y_top_wpu - b.content_y_wpu)
    };
    let high = {
        let (_, first) = lines(0, 0, 3000);
        assert_eq!(first, 0);
        let free = lines(0, 1 << 2, 3000).1;
        (3000 - 200 - free) / 4
    };
    for (deep, count) in [(3 * high + 200, 3), (3 * high + 199, 2), (high + 199, 1), (210, 1)] {
        assert_eq!(lines(0, 0, deep as u16).0, count, "{deep}");
        assert_eq!(lines(3, 0, deep as u16).0, count, "{deep} turned");
    }
    let free = 3000 - 200 - 4 * high;
    // Left or top, right or bottom, center: for text turned by 0 to 3 quarters.
    for (turns, places) in [(0, [0, free, free / 2]), (1, [0, free, free / 2]), (2, [free, 0, free / 2]), (3, [free, 0, free / 2])] {
        for (align, want) in places.into_iter().enumerate() {
            let align = if turns & 1 == 1 { align } else { align << 2 };
            assert_eq!(lines(turns, align as u8, 3000).1, want, "{turns} {align}");
        }
    }
}

/// Values under zero go down from a zero line between the marks of the axis.
#[test]
fn charts_show_values_below_zero() {
    use wp_core::{ChartSpec, ChartType, VectorPrimitive};
    let chart = |kind, values: [[&str; 2]; 2]| {
        let [a, b] = values;
        let grid = [["", "s", "t"], ["p", a[0], a[1]], ["q", b[0], b[1]]].map(|r| r.map(String::from).to_vec());
        ChartSpec::from_table_grid(kind, "", &grid)
    };
    let bars = |spec: &ChartSpec| -> Vec<(i32, i32)> {
        let all = spec.to_vector_graphic().primitives;
        let own = |rgb: [u8; 3]| spec.series.iter().any(|s| s.rgb == rgb);
        let bar = |p: &VectorPrimitive| match p {
            VectorPrimitive::Rect { y, h, w, fill_rgb: Some(rgb), .. } if own(*rgb) && *w != 120 => Some((*y, y + h)),
            _ => None,
        };
        all.iter().filter_map(bar).collect()
    };
    for kind in [ChartType::Bar, ChartType::StackedBar] {
        let spec = chart(kind, [["40", "-40"], ["-80", "20"]]);
        let all = bars(&spec);
        assert_eq!(all.len(), 4);
        // The zero line is the edge of every first bar; the longest bar goes down.
        let zero = all[0].1;
        let down = all.iter().filter(|b| b.0 >= zero).count();
        assert_eq!(down, 2, "{kind:?} {all:?} {zero}");
        let deepest = all.iter().map(|b| b.1).max().unwrap();
        assert!(deepest - zero >= 2 * (zero - all.iter().map(|b| b.0).min().unwrap()) * 9 / 10);
        // It is still a chart for WP.
        assert_eq!(ChartSpec::from_wpg2_bytes(&spec.to_wpg2_bytes()).unwrap().series, spec.series);
    }
    for kind in [ChartType::Bar, ChartType::StackedBar, ChartType::Line, ChartType::Area, ChartType::Scatter, ChartType::Pie] {
        for values in [[["-1", "-2"], ["-3", "-4"]], [["0", "0"], ["0", "0"]], [["9", "-0.001"], ["", ""]]] {
            chart(kind, values).to_wpg2_bytes();
        }
        let mut huge = chart(kind, [["1", "2"], ["3", "4"]]);
        huge.series[0].values_milli = vec![i64::MAX, i64::MIN];
        huge.series[1].values_milli = vec![i64::MAX, i64::MIN];
        huge.to_wpg2_bytes();
    }
}

/// Every command takes its packets along when it is undone, and brings them back.
#[test]
fn all_graphics_commands_can_be_undone() {
    use wp_core::draw_object::LayerMove;
    type Step = fn(&mut Document);
    let steps: [(&str, Step); 12] = [
        ("shape", |d| _ = d.insert_shape(ShapeKind::Arrow, &[[2000, 2000], [3000, 2600]])),
        ("box", |d| _ = d.insert_box_named("Sticky Note Text")),
        ("bar code", |d| _ = d.insert_bar_code("12345")),
        ("text", |d| _ = d.set_box_source(first_box(d), &wp_core::text_with_numbers("x"), false)),
        ("equation", |d| _ = d.set_box_source(first_box(d), &wp_core::text_with_numbers("a OVER b"), true)),
        ("font", |d| _ = d.set_equation_font(first_box(d), Some("Courier"), Some(900), Some([1, 2, 3, 100]))),
        ("caption", |d| _ = d.set_box_caption(first_box(d), "cap")),
        ("looks", |d| {
            let looks = BoxLooks { border: Some("Thick".into()), fill: Some("Waves".into()), fill_colors: Some([[1; 4], [2; 4]]) };
            d.set_box_looks(first_box(d), &looks);
        }),
        ("style", |d| _ = d.set_box_style_named(first_box(d), "Table")),
        ("layer", |d| _ = d.move_layer(first_box(d), LayerMove::Back)),
        ("line style", |d| {
            let look = d.line_style_look("Double").unwrap();
            d.save_line_style("Mine", &look);
        }),
        ("delete", |d| _ = d.delete_graphics_style(StyleSort::Line, "Mine")),
    ];
    fn first_box(d: &Document) -> usize {
        (0..d.tokens().len()).find(|&i| d.box_at(i).is_some()).unwrap()
    }
    let mut doc = Document::new();
    doc.insert_str("Text");
    let _ = doc.ensure_wpd_prefix_mut();
    let mut done = Vec::new();
    for (name, step) in steps {
        let before = doc.to_wpd_bytes();
        doc.begin_undo_capture();
        step(&mut doc);
        let entry = doc.finish_undo_capture(None, None).unwrap_or_else(|| panic!("{name} did nothing"));
        done.push((name, before, entry, doc.to_wpd_bytes()));
    }
    for (name, before, entry, _) in done.iter().rev() {
        doc.apply_undo(entry);
        assert!(doc.to_wpd_bytes() == *before, "{name} undone");
    }
    for (name, _, entry, after) in &done {
        doc.apply_redo(entry);
        assert!(doc.to_wpd_bytes() == *after, "{name} done again");
    }
}

/// Circles are drawn as rectangles with round corners and must not show their corners, whatever their size.
#[test]
fn large_circles_are_round() {
    for r in [40i32, 299, 300, 1200, 6000] {
        let points = wp_core::rounded_rect_polygon_points(0, 0, 2 * r, 2 * r, r);
        for pair in points.windows(2) {
            // The middle of a side is nearer to the center than its ends.
            let [x, y] = [0, 1].map(|i| f64::from(pair[0][i] + pair[1][i]) / 2.0 - f64::from(r));
            let off = f64::from(r) - x.hypot(y);
            assert!(off < 7.5, "{r}: {off}");
        }
    }
}
