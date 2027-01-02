//! Insert > Shape: the description and the picture of each shape as live WP 8.1 wrote them for
//! shapes drawn with the mouse, and the boxes around them (docs/re/38-graphics.md).

use wp_core::draw_object::*;
use wp_core::native_graphics::{BoxSpec, STYLE_DRAW_OBJECT};
use wp_core::{execute_macro, layout_document_pages, BoxWrapType, Document, FallbackMetrics, HeadlessMacroHost, LayoutOptions, Token};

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
    assert_eq!(count, 52);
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

fn play(source: &str) -> Document {
    let mut doc = Document::new();
    let mut host = HeadlessMacroHost::new(&mut doc);
    execute_macro(source, &mut host, 1000).unwrap();
    doc
}

fn boxes(doc: &Document) -> Vec<BoxSpec> {
    (0..doc.tokens().len()).filter_map(|i| doc.box_at(i)).collect()
}

/// Graphics styles made by macros, as live WP 8.1 stored the same ones.
#[test]
fn macros_make_and_change_graphics_styles() {
    use wp_core::graphics_styles::StyleSort;
    let doc = play(
        "BorderStyleCreate (\"My Round\"; CurrentDoc!)\nBorderCornerRadius (0.2\")\n\
         BorderInsideSpacing (0.1\"; 0.2\"; 0.3\"; 0.4\")\nBorderOutsideSpacing (0.11\"; 0.12\"; 0.13\"; 0.14\")\n\
         BorderDropShadow (LowerRight!; 0.1\"; \"\"; 128; 0; 0; 100)\nBorderStyleEnd (Save!)\n\
         FillStyleCreate (\"My Grad\"; CurrentDoc!)\nFillColors (\"\"; 255; 0; 0; 100; \"\"; 255; 255; 0; 100)\n\
         FillSetGradient (RadialGradient!; 30; 0; 0)\nFillStyleEnd (Save!)\n\
         LineStyleCreate (\"My Line\"; CurrentDoc!)\nLineSegmentCreate (0)\nLineSegmentWidth (0.05\")\n\
         LineSegmentColor (\"\"; 255; 0; 0; 100)\nLineSegmentEnd (Save!)\nLineStyleEnd (Save!)\n\
         BoxStyleEdit (\"Figure\"; CurrentDoc!)\nBoxWidth (2.0\")\nBoxStyleEnd (Save!)\n\
         BoxStyleCreate (\"My Box\"; CurrentDoc!)\nBoxHeight (1.0\")\nBoxStyleEnd (Save!)\n\
         BoxCreate (FigureBox!)\nBoxBorder (\"My Round\")\nBoxFill (\"My Grad\")\nBoxEnd (Save!)\n\
         BoxCreate (FigureBox!)\nBoxChangeStyle (\"My Box\")\nBoxEnd (Save!)\n",
    );
    let packet = |kind: u8, name: &str| {
        let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let all = &doc.wpd_prefix().unwrap().packets;
        let p = all.iter().find(|p| p.packet_type == kind && p.data.windows(name.len()).any(|w| w == name)).unwrap();
        let end = p.data.windows(name.len()).position(|w| w == name).unwrap() + name.len() + 2;
        p.data[end..].to_vec()
    };
    assert_eq!(
        packet(0x44, "My Round"),
        bytes("0f00f0007800f0006801e001840090009c00a8000000006403780080000064"),
    );
    assert_eq!(packet(0x43, "My Grad"), bytes("00ff000064ffff0064010b0001000000001e0000000000"));
    assert_eq!(packet(0x42, "My Line"), bytes("005c00020b00003c001000ff00006400000b000010001000000000640000"));
    let [a, b] = &boxes(&doc)[..] else { panic!() };
    // The changed style of WP's own list, and the new one.
    assert_eq!((a.width, a.border.as_ref().unwrap().radius), ((0, 2400), 240));
    assert_eq!((b.height, doc.graphics_style_names(StyleSort::Box).last().unwrap().as_str()), ((0, 1200), "My Box"));
    // Both still say so after saving.
    let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
    assert_eq!(boxes(&again)[0].width, (0, 2400));
}

#[test]
fn macros_edit_boxes_and_lines_that_are_there() {
    let mut doc = play(
        "BoxCreate (TextBox!)\nBoxTextEdit ()\nType (\"one\")\nBoxTextEditEnd ()\nBoxEnd (Save!)\n\
         GraphicsLineCreate (Horizontal!)\nGraphicsLineStyle (\"Triple 1\")\nGraphicsLineEnd (Save!)\n\
         BoxEdit (1)\nBoxTextAngle (Degrees90!)\nBoxCaptionEdit ()\nType (\"cap\")\nBoxCaptionEditEnd ()\n\
         BoxCaptionRotation (Degrees90!)\nBoxEnd (Save!)\n\
         GraphicsLineEdit (1)\nGraphicsLineThickness (0.1\")\nGraphicsLineEnd (Save!)\nBarcodePOSTNET (\"84057\")\n",
    );
    let b = stored(&doc);
    assert_eq!((b.text_turns, b.caption_turns), (1, 1));
    let at = doc.nearest_graphics_code(true).unwrap();
    let line = doc.graphics_line_at(at).unwrap();
    assert_eq!((line.style_name, line.thickness), (Some("Triple 1"), 120));
    assert!(doc.reveal_codes_string().ends_with("[Bar Code]"), "{}", doc.reveal_codes_string());
    // WP's own style is used by nothing else and can be put back.
    assert!(!doc.delete_graphics_style(wp_core::graphics_styles::StyleSort::Box, "No such style"));
}

/// WP 8.1's print: a box 900 by 1300 at 1500, 1500 with a caption on each side, in each direction.
#[test]
fn a_caption_stands_21_beside_its_box_and_turns_as_a_whole() {
    for side in 0..4u8 {
        for turns in 0..4u8 {
            let mut doc = Document::new();
            let at = doc.insert_box_named("Figure").unwrap();
            doc.change_box(at, |b| {
                b.set_anchor(0);
                (b.h_flags, b.v_flags, b.h_offset, b.v_offset) = (0, 0, 1500, 1500);
                (b.width, b.height) = ((0, 900), (0, 1300));
                (b.caption_flags, b.caption_turns, b.caption_width) = (b.caption_flags & !3 | side, turns, (2, 0xFFFF));
            });
            doc.set_box_caption(at, "Abcd efgh ijkl mnop");
            let out = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
            let boxes = &out.pages[0].graphics_boxes;
            let (frame, rest) = boxes.split_first().unwrap();
            assert_eq!((frame.width_wpu, frame.height_wpu), (900, 1300));
            // The extent of the lines, level or turned.
            let [x, y, w, h] = match rest {
                [turned] => {
                    assert_eq!(turned.text_turns, turns);
                    [turned.x_wpu, turned.y_wpu, turned.width_wpu, turned.height_wpu]
                }
                _ => {
                    assert_eq!(turns, 0);
                    let lines = &frame.caption_lines;
                    let (first, last) = (&lines[0], lines.last().unwrap());
                    let w = lines.iter().map(|l| l.width_wpu).max().unwrap();
                    [first.x_start_wpu, first.y_top_wpu, w, last.y_top_wpu + last.line_height_wpu - first.y_top_wpu]
                }
            };
            match side {
                0 => assert_eq!((x, x + w + 21, y), (1500, frame.x_wpu, 1500)),
                1 => assert_eq!((x, y), (1500 + 900 + 21, 1500)),
                2 => assert_eq!((x, y, y + h + 21), (1500, 1500, frame.y_wpu)),
                _ => assert_eq!((x, y), (1500, 1500 + 1300 + 21)),
            }
            assert!(if turns & 1 == 1 { h <= 1300 } else { w <= 900 }, "{side} {turns}");
        }
    }
}

/// WP 8.1's print: where the line after a box 600 high in a line of text begins, and the box itself.
#[test]
fn a_box_in_a_line_stands_by_its_edge_or_its_middle_on_the_baseline() {
    for (style, place, down, top) in [
        ("Text Box", 1, 600, 0),
        ("Text Box", 1 | 1 << 2, 645, 0),
        ("Text Box", 1 | 2 << 2, 600, 0),
        ("Equation", 1 | 1 << 2, 645, 0),
    ] {
        let mut doc = Document::new();
        doc.insert_str("aaa");
        let at = doc.insert_box_named(style).unwrap();
        doc.change_box(at, |b| {
            b.set_anchor(2);
            (b.v_flags, b.width, b.height) = (place, (0, 1000), (0, 600));
        });
        doc.insert_str("bbb\nAfter");
        let out = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        let page = &out.pages[0];
        let (b, line) = (&page.graphics_boxes[0], &page.lines[0]);
        assert_eq!(b.y_wpu - line.y_top_wpu, top, "{style} {place}");
        let baseline = line.baseline_y_wpu - b.y_wpu;
        let want = match place >> 2 { 1 => 600, 2 => 300, _ => baseline };
        assert_eq!(baseline, want, "{style} {place}");
        assert!((page.lines[1].y_top_wpu - line.y_top_wpu - down).abs() <= 2, "{style} {place}: {}", page.lines[1].y_top_wpu);
    }
}

/// WP 8.1's print of Center Current Page with a box 1500 high and three lines of text: the top of
/// the box and the baseline of the first line.
#[test]
fn a_centered_page_takes_its_boxes_along() {
    use wp_core::CenterPageMode;
    // Anchor, vertical flags and offset, and wrapping.
    for (anchor, v_flags, offset, wrap, box_top, baseline) in [
        (0, 1, 0, 3, 5368, 7341),
        (0, 0, 3000, 3, 6650, 5031),
        (0, 0, 3000, 0, 6650, 5031),
        (0, 1 | 1 << 2, 0, 0, 10_500, 1381),
        (0, 1 | 2 << 2, 0, 0, 8075, 3606),
        (1, 1, 0, 0, 5750, 5931),
    ] {
        let mut doc = Document::new();
        doc.insert_center_page(CenterPageMode::CurrentOn);
        let at = doc.insert_box_named("Figure").unwrap();
        doc.change_box(at, |b| {
            b.set_anchor(anchor);
            (b.h_flags, b.v_flags, b.v_offset, b.wrap) = (1, v_flags, offset, wrap);
            (b.width, b.height) = ((0, 1500), (0, 1500));
        });
        doc.insert_str("Zeile\nzwei\ndrei");
        let out = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        let page = &out.pages[0];
        let got = (page.graphics_boxes[0].y_wpu, page.lines[0].baseline_y_wpu);
        // The letters of this test have other heights than WP's: up to 4 a line.
        assert_eq!(got.0, box_top, "{anchor} {v_flags} {wrap}: {got:?}");
        assert!((got.1 - baseline).abs() < 4, "{anchor} {v_flags} {wrap}: {got:?}");
    }
}
