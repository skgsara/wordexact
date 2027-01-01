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
