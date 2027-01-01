//! Insert > Shape: the description and the picture of each shape as live WP 8.1 wrote them for
//! shapes drawn with the mouse, and the boxes around them (docs/re/38-graphics.md).

use wp_core::draw_object::*;
use wp_core::native_graphics::{BoxSpec, STYLE_DRAW_OBJECT};
use wp_core::{layout_document_pages, BoxWrapType, Document, FallbackMetrics, LayoutOptions, Token};

/// Kind, description and picture (from its first record on) of shapes drawn in WP.
const DRAWN: &str = include_str!("data/draw_objects.txt");

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

/// A box code of a shape as WP writes it.
fn stored(doc: &Document) -> BoxSpec {
    let at = (0..doc.tokens().len()).find(|&i| doc.box_at(i).is_some()).unwrap();
    doc.box_at(at).unwrap()
}

#[test]
fn shapes_have_wps_description_and_picture() {
    let mut count = 0;
    for line in DRAWN.lines() {
        let [_, description, picture] = line.split(' ').collect::<Vec<_>>()[..] else { panic!() };
        let description = bytes(description);
        let shape = DrawObject::from_description(&description).expect(line);
        assert_eq!(shape.description(), description, "{line}");
        let mut ours = shape.to_wpg().split_off(26);
        let mut theirs = bytes(picture);
        // A byte WP leaves undefined.
        (ours[27], theirs[27]) = (0, 0);
        assert_eq!(ours, theirs, "{line}");
        count += 1;
    }
    assert_eq!(count, 53);
}

#[test]
fn a_shape_drawn_like_in_wp_is_the_same_shape() {
    // The corners in WPU on the page, as the mouse went in WP.
    let drawn: [(ShapeKind, &[[i32; 2]]); 8] = [
        (ShapeKind::Rectangle, &[[2328, 2412], [4728, 3612]]),
        (ShapeKind::Line, &[[5328, 2412], [7128, 3012]]),
        (ShapeKind::Polyline, &[[7368, 2412], [8088, 3012], [8808, 2532]]),
        (ShapeKind::Polygon, &[[2328, 4212], [3048, 4812], [1848, 5052]]),
        (ShapeKind::RoundedRectangle, &[[3528, 4212], [4728, 5052]]),
        (ShapeKind::Circle, &[[5328, 4212], [6168, 4692]]),
        (ShapeKind::Ellipse, &[[6648, 4212], [8328, 4812]]),
        (ShapeKind::Arrow, &[[2328, 6012], [4128, 5532]]),
    ];
    for ((kind, corners), line) in drawn.into_iter().zip(DRAWN.lines()) {
        let description = bytes(line.split(' ').nth(1).unwrap());
        let d = DrawObject::drawn(kind, corners).unwrap();
        assert_eq!(d.object.description(), description, "{kind:?}");
        assert_eq!(d.corner, [corners.iter().map(|c| c[0]).min().unwrap() - 30, corners.iter().map(|c| c[1]).min().unwrap() - 30]);
    }
}

#[test]
fn a_shape_is_a_box_that_can_be_changed() {
    let mut doc = Document::new();
    doc.insert_str("Text");
    let at = doc.insert_shape(ShapeKind::Rectangle, &[[2400, 2400], [3600, 3000]]).unwrap();
    let b = stored(&doc);
    assert_eq!((b.style, b.h_offset, b.v_offset, b.width, b.height), (STYLE_DRAW_OBJECT, 2370, 1170, (0, 1285), (0, 685)));
    assert_eq!((b.wrap_type(), b.layer), (BoxWrapType::NoWrapInFront, (LAYER_IN_FRONT, 1)));
    doc.insert_shape(ShapeKind::Line, &[[3000, 2400], [3600, 3000]]).unwrap();
    assert_eq!(doc.next_layer(), 3);

    // A thicker line and a shadow make the box larger; the shape itself stays where it is.
    doc.change_box(at, |b| {
        b.change_shape(|s| {
            s.line = Some(ShapeLine { width: 72, dash: 5, rgb: [255, 0, 0] });
            s.shadow = Some(ShapeShadow { side: ShadowSide::TopLeft, dx: 120, dy: 120, rgb: SHADOW_RGB });
        });
    });
    let c = stored(&doc);
    assert_eq!((c.h_offset, c.v_offset, c.width, c.height), (2370 - 150, 1170 - 150, (0, 1465), (0, 865)));
    let bytes = doc.to_wpd_bytes();
    let again = Document::from_wpd_bytes(&bytes).unwrap();
    let d = stored(&again);
    assert_eq!(d.shape, c.shape);
    assert!(again.reveal_codes_string().contains("[Box]"));

    // The layout has both, the line over the rectangle.
    let layout = layout_document_pages(&again, &FallbackMetrics, &LayoutOptions::default());
    let boxes = &layout.pages[0].graphics_boxes;
    assert_eq!(boxes.iter().map(|b| b.layer).collect::<Vec<_>>(), [1, 2]);
    assert!(again.tokens().iter().any(|t| matches!(&*t, Token::RawVariable(v) if v.group == 0xDF && v.subgroup == 2)));
}

#[test]
fn damaged_descriptions_are_refused_without_a_panic() {
    for line in DRAWN.lines() {
        let description = bytes(line.split(' ').nth(1).unwrap());
        for n in 0..description.len() {
            DrawObject::from_description(&description[..n]);
            for v in [0, 1, 0x7F, 0xFF] {
                let mut d = description.clone();
                d[n] = v;
                if let Some(s) = DrawObject::from_description(&d) {
                    s.to_wpg();
                    s.resized(5, 90000);
                }
            }
        }
    }
}
