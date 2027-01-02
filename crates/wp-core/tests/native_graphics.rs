//! WP 8.1's own graphics boxes and lines (`0xDF`). The byte strings follow codes that WP 8.1
//! wrote; see `docs/re/23-native-graphics.md`.

use wp_core::native_graphics::{is_graphics_code, BoxSpec, LineSpec, STYLE_FIGURE, STYLE_TEXT};
use wp_core::{
    decode_wpg2, layout_document_pages, BoxAnchor, LayoutLine, BoxHorizAlign, Document, DocumentLayout, FallbackMetrics, FontLineMetrics,
    FontMetricsProvider, FontStyle, GraphicsBoxDef,
    GraphicsBoxKind, LayoutBoxContent, LayoutOptions, RawVariableFunction, Token, VectorPrimitive,
};

fn layout(doc: &Document) -> DocumentLayout {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default())
}

fn reload(doc: &Document) -> Document {
    Document::from_wpd_bytes(&doc.to_wpd_bytes()).expect("reload")
}

fn codes(doc: &Document) -> Vec<RawVariableFunction> {
    let all = doc.tokens().iter().filter_map(|t| match t {
        Token::RawVariable(r) if is_graphics_code(r) => Some(r.clone()),
        _ => None,
    });
    all.collect()
}

fn code(sub: u8, pids: &[u16], nd: &[u8]) -> Token {
    let mut body = vec![0x80, pids.len() as u8];
    pids.iter().for_each(|p| body.extend(p.to_le_bytes()));
    body.extend((nd.len() as u16).to_le_bytes());
    body.extend(nd);
    Token::RawVariable(RawVariableFunction::new(0xDF, sub, body))
}

fn png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, 40, 20);
    enc.set_color(png::ColorType::Rgb);
    let mut w = enc.write_header().unwrap();
    let px: Vec<u8> = (0..800).flat_map(|i| if i < 400 { [200, 30, 30] } else { [20, 60, 200] }).collect();
    w.write_image_data(&px).unwrap();
    drop(w);
    out
}

fn def(kind: GraphicsBoxKind, width: i32, height: i32) -> GraphicsBoxDef {
    GraphicsBoxDef { kind, width_wpu: width, height_wpu: height, ..GraphicsBoxDef::default() }
}

fn chars(s: &str) -> Vec<Token> {
    s.chars().map(Token::Char).collect()
}

/// A line as the macro command `GraphicsLineCreate` stores it, with position, length and color.
#[test]
fn line_fields_are_read() {
    let mut doc = Document::new();
    doc.ensure_wpd_prefix_mut();
    let mut nd = vec![0; 14];
    nd.extend([0x10, 0, 2, 0, 0x60, 9, 1, 0, 0x10, 0x0E, 60, 0, 0xB0, 4, 0, 0, 0, 0, 5, 0, 1, 255, 0, 0, 100, 0, 0]);
    let Token::RawVariable(rv) = code(3, &[], &nd) else { unreachable!() };
    let l = LineSpec::read(&rv, doc.wpd_prefix().unwrap()).unwrap();
    assert_eq!((l.vertical, l.h_offset, l.v_offset), (false, 2400, 3600));
    assert_eq!((l.thickness, l.length, l.rgb), (60, 1200, [255, 0, 0]));

    // Without its flag, a thickness or color is that of the line style.
    (nd[16], nd[34]) = (0, 0);
    let Token::RawVariable(rv) = code(3, &[], &nd) else { unreachable!() };
    let l = LineSpec::read(&rv, doc.wpd_prefix().unwrap()).unwrap();
    assert_eq!((l.thickness, l.rgb), (16, [0; 3]));
}

#[test]
fn lines_survive_saving_and_are_drawn() {
    let mut doc = Document::new();
    doc.insert_str("Above");
    doc.insert_token(Token::HardReturn);
    let at = |x, y| (Some(x), Some(y));
    let set = LineSpec::new(false, at(2400, 3600), Some(1200), Some(60), [255, 0, 0]);
    doc.insert_graphics_line(&set);
    doc.insert_graphics_line(&LineSpec::new(true, at(3000, 4000), Some(2000), None, [0; 3]));
    let doc = reload(&doc);
    assert_eq!(LineSpec::read(&codes(&doc)[0], doc.wpd_prefix().unwrap()).unwrap(), set);
    let out = layout(&doc);
    let boxes = &out.pages[0].graphics_boxes;
    let rules: Vec<_> = boxes.iter().flat_map(|b| &b.border_rules).collect();
    assert_eq!(rules.len(), 2);
    // The ends of a rule reach half its thickness further.
    let size = |a: i32, b: i32, t: i32| if a == b { 0 } else { (a - b).abs() + t };
    let sizes: Vec<_> = rules
        .iter()
        .map(|r| (size(r.x0_wpu, r.x1_wpu, r.thickness_wpu), size(r.y0_wpu, r.y1_wpu, r.thickness_wpu)))
        .collect();
    assert_eq!(sizes, [(1200, 0), (0, 2000)]);
    assert_eq!((rules[0].thickness_wpu, rules[0].rgb), (60, [255, 0, 0]));
}

/// Text runs through lines at a set position, also those as high as the page that a header has
/// for the rulings of legal paper. They pushed all text off the page.
#[test]
fn lines_at_a_set_position_do_not_move_text() {
    let text = "words and more words ".repeat(400);
    let mut plain = Document::new();
    plain.insert_str(&text);
    let mut ruled = plain.clone();
    let prefix = ruled.ensure_wpd_prefix_mut();
    let line = |x| LineSpec::new(false, (Some(x), Some(0)), Some(12), Some(13_200), [0; 3]);
    let header = [1080, 1140, 5000].map(|x| Token::RawVariable(line(x).write(prefix)));
    ruled.set_cursor(0);
    ruled.insert_header_footer(wp_core::HeaderFooterKind::HeaderA, wp_core::HeaderFooterOccurrence::Every, &header);
    let place = |d: &Document| layout(d).pages.iter().map(|p| p.lines.len()).collect::<Vec<_>>();
    let (plain, ruled) = (place(&plain), layout(&ruled));
    assert_eq!(ruled.pages.len(), plain.len());
    assert!(ruled.pages.iter().all(|p| p.graphics_boxes.len() == 3 && p.graphics_boxes.iter().all(|b| (b.y_wpu, b.height_wpu) == (360, 12_480))));
}

/// A text line that holds nothing but a graphics line is one unit lower than that line is thick: in WP's print the
/// texts above and below a line of 16 stand 239 apart (`row_heights.rs` has other thicknesses).
#[test]
fn line_on_the_baseline_takes_only_its_own_height() {
    let mut doc = Document::new();
    doc.insert_str("Above");
    doc.insert_token(Token::HardReturn);
    doc.insert_graphics_line(&LineSpec::horizontal());
    doc.insert_token(Token::HardReturn);
    doc.insert_str("Below");
    let out = layout(&doc);
    let lines = &out.pages[0].lines;
    assert_eq!(lines[1].line_height_wpu, 15);
    assert_eq!(lines[2].baseline_y_wpu, lines[0].baseline_y_wpu + 239);
}

/// WP writes only what differs from the box style, in the order of the flag bits.
#[test]
fn box_overrides_are_read_in_flag_order() {
    let mut doc = Document::new();
    doc.ensure_wpd_prefix_mut();
    // Position: centered, 600 below, 2400 wide, 1200 high; text goes through.
    let position = [0x00, 0x3C, 9, 0, 0, 1, 1, 1, 0x58, 2, 0, 0x60, 9, 0, 0xB0, 4];
    let wrap = [0x00, 0x40, 0xFF, 6];
    let mut nd = vec![0; 14];
    let len = 2 + 2 + position.len() + 2 + wrap.len();
    nd.extend(((len + 2) as u16).to_le_bytes());
    nd.extend((len as u16).to_le_bytes());
    nd.extend([0x00, 0x42]);
    nd.extend((position.len() as u16).to_le_bytes());
    nd.extend(position);
    nd.extend((wrap.len() as u16).to_le_bytes());
    nd.extend(wrap);
    let Token::RawVariable(rv) = code(1, &[], &nd) else { unreachable!() };
    let b = BoxSpec::read(&rv, doc.wpd_prefix().unwrap()).unwrap();
    assert_eq!((b.h_flags, b.v_flags, b.v_offset), (9, 1, 600));
    assert_eq!((b.width, b.height, b.wrap), ((0, 2400), (0, 1200), 6));
}

#[test]
fn boxes_survive_saving() {
    let mut doc = Document::new();
    doc.insert_str("Text beside");
    let mut text = def(GraphicsBoxKind::TextBox, 1800, 700);
    text.fill_rgb = Some([220, 230, 250]);
    doc.insert_text_box(&chars("Inside"), text, None);
    doc.insert_image_box(&png(), def(GraphicsBoxKind::Image, 1500, 1000), None).unwrap();
    let before = codes(&doc);
    let doc = reload(&doc);
    assert_eq!(codes(&doc), before);
    let prefix = doc.wpd_prefix().unwrap();
    let read = |i: usize| BoxSpec::read(&before[i], prefix).unwrap();
    let (text, image) = (read(0), read(1));
    assert_eq!((text.style, text.fill), (STYLE_TEXT, Some([220, 230, 250])));
    assert_eq!((text.width, text.height), ((0, 1800), (0, 700)));
    assert_eq!((image.style, image.width), (STYLE_FIGURE, (0, 1500)));
    assert_eq!(doc.reveal_codes_string().matches("[Box]").count(), 2);
}

/// WP looks styles up by the name field. With the length missing it read all of them as one, and
/// every box got the fill of the last.
#[test]
fn custom_fills_have_different_names_with_their_length() {
    let mut doc = Document::new();
    for rgb in [[0, 0, 255], [255, 0, 0]] {
        let mut d = def(GraphicsBoxKind::TextBox, 1000, 500);
        d.fill_rgb = Some(rgb);
        doc.insert_text_box(&chars("x"), d, None);
    }
    let prefix = doc.wpd_prefix().unwrap();
    let fills: Vec<_> = prefix.packets.iter().filter(|p| p.packet_type == 0x43).collect();
    assert_eq!(fills.len(), 2);
    let name = |d: &[u8]| {
        let field = &d[6..6 + usize::from(d[4])];
        assert_eq!(usize::from(field[2]), field.len() - 4);
        field[4..].to_vec()
    };
    assert_ne!(name(&fills[0].data), name(&fills[1].data));
}

/// The bytes after the colors are the ones WP 8.1 writes for its gradients and patterns.
#[test]
fn gradient_and_pattern_fills_are_read() {
    use wp_core::fill::{FillKind, GradientShape};
    let mut doc = Document::new();
    let mut d = def(GraphicsBoxKind::TextBox, 1000, 500);
    d.fill_rgb = Some([0; 3]);
    doc.insert_text_box(&chars("x"), d, None);
    let read = |end: &[u8]| {
        let mut prefix = doc.wpd_prefix().unwrap().clone();
        let fill = prefix.packets.iter_mut().find(|p| p.packet_type == 0x43).unwrap();
        let at = fill.data.len() - 14;
        assert_eq!(fill.data[at - 2..at], [14, 0]);
        fill.data[at + 9..].fill(0);
        fill.data.truncate(at + 9);
        fill.data[at + 5..at + 9].copy_from_slice(&[255, 255, 255, 100]);
        fill.data.extend(end);
        let len = (fill.data.len() - at) as u16;
        fill.data[at - 2..at].copy_from_slice(&len.to_le_bytes());
        let spec = BoxSpec::read(&codes(&doc)[0], &prefix).unwrap();
        (spec.fill.unwrap(), spec.fill_pattern.map(|p| p.kind))
    };
    let gradient = read(&[1, 11, 0, 2, 8, 0, 0, 0, 30, 0, 0, 0x80, 0, 0x40]);
    let kind = FillKind::Gradient {
        shape: GradientShape::Rectangular,
        steps: 8,
        degrees: 30,
        center: (0x8000, 0x4000),
    };
    assert_eq!(gradient, ([128; 3], Some(kind)));
    assert_eq!(read(&[0, 2, 0, 0, 18]).1, Some(FillKind::Pattern(18)));
    assert_eq!(read(&[0, 2, 0, 0, 0]), ([0; 3], None));
    // Cut short: one color.
    assert_eq!(read(&[1, 3, 0, 2, 8, 0]), ([0; 3], None));
}

/// Left edges and tops of paragraph boxes, all from the PostScript that WP 8.1 prints. Margins 1200,
/// page 10200 wide, boxes 1200 high from 1200 on.
#[test]
fn boxes_are_aligned_in_the_room_beside_earlier_ones() {
    use BoxHorizAlign::{Center, Full, Left, Right};
    type Case<'a> = (&'a [(BoxHorizAlign, i32, i32)], &'a [(i32, i32)]);
    let cases: [Case; 12] = [
        (&[(Left, 2400, 0), (Center, 2400, 0)], &[(1200, 1200), (5100, 1200)]),
        (&[(Left, 3600, 0), (Center, 4800, 0)], &[(1200, 1200), (4800, 1200)]),
        (&[(Center, 2400, 0), (Center, 2400, 0)], &[(3900, 1200), (1350, 1200)]),
        (&[(Center, 2400, 0), (Right, 2400, 0)], &[(3900, 1200), (1500, 1200)]),
        (&[(Center, 2400, 0), (Left, 2400, 3000)], &[(3900, 1200), (1500, 1200)]),
        (&[(Left, 2400, 0), (Left, 2400, 300)], &[(1200, 1200), (3900, 1200)]),
        (&[(Right, 2400, 0), (Right, 2400, -1000)], &[(6600, 1200), (3200, 1200)]),
        (&[(Left, 7500, 0), (Left, 600, 0)], &[(1200, 1200), (8700, 1200)]),
        // Too narrow: five or six lines of 224 further down.
        (&[(Left, 2400, 100), (Center, 2400, 0)], &[(1300, 1200), (3900, 2544)]),
        (&[(Left, 7800, 0), (Center, 7800, 0)], &[(1200, 1200), (1200, 2544)]),
        (&[(Left, 2400, 0), (Full, 1200, 0)], &[(1200, 1200), (3600, 1200)]),
        (
            &[(Left, 1200, 0), (Center, 2400, 0), (Center, 1200, 0)],
            &[(1200, 1200), (4500, 1200), (2850, 1200)],
        ),
    ];
    for (boxes, places) in cases {
        let mut doc = Document::new();
        for &(align, width, offset) in boxes {
            let d = GraphicsBoxDef {
                anchor: BoxAnchor::Paragraph,
                horiz_align: align,
                x_offset_wpu: offset,
                outside_space_wpu: 0,
                ..def(GraphicsBoxKind::TextBox, width, 1200)
            };
            doc.insert_text_box(&chars("x"), d, None);
        }
        let line = layout(&{
            let mut d = Document::new();
            d.insert_str("x");
            d
        });
        let line = line.pages[0].lines[0].line_height_wpu;
        let found = layout(&doc).pages[0].graphics_boxes.clone();
        for (b, &(x, y)) in found.iter().zip(places) {
            // The line height depends on the font of the test.
            let y = if y == 1200 { y } else { 1200 + (1200 + line - 1) / line * line };
            assert!((b.x_wpu - x).abs() <= 1 && b.y_wpu == y, "{boxes:?}: {} {}, not {x} {y}", b.x_wpu, b.y_wpu);
        }
        if boxes[1].0 == Full {
            assert_eq!(found[1].width_wpu, 5400);
        }
    }
}

/// WP keeps the layout of an equation in a packet of its own. Equations without one all showed
/// the last formula.
#[test]
fn each_equation_has_its_own_layout_packet() {
    let mut doc = Document::new();
    for source in ["a+b", "x OVER y"] {
        doc.insert_equation_box(source, GraphicsBoxDef::default(), false, None);
    }
    let pids: Vec<u16> = codes(&doc)
        .iter()
        .map(|c| BoxSpec::read(c, doc.wpd_prefix().unwrap()).unwrap().equation_pid)
        .collect();
    assert!(pids[0] != 0 && pids[1] != 0 && pids[0] != pids[1]);
}

/// WP 8.1 drew no bitmap, and filled shapes in black, without the class 3 record `0x39`.
#[test]
fn pictures_are_stored_the_way_wp_can_draw_them() {
    let mut doc = Document::new();
    doc.insert_image_box(&png(), GraphicsBoxDef::default(), None).unwrap();
    let prefix = doc.wpd_prefix().unwrap();
    let wpg = &prefix.packets.iter().find(|p| p.packet_type == 0x6F).unwrap().data;
    assert_eq!(wpg[9..11], [0x16, 2]);
    assert!(wpg.windows(9).any(|w| w == [3, 0x39, 0, 5, 6, 3, 0, 0, 1]));
    let picture = decode_wpg2(wpg).unwrap();
    let raster = picture.primitives.iter().find_map(|p| match p {
        VectorPrimitive::Raster { raster, .. } => Some(raster),
        _ => None,
    });
    let raster = raster.expect("bitmap");
    let rgb = raster.composite_over_white_rgb888();
    assert_eq!((raster.width, raster.height), (40, 20));
    assert_eq!((&rgb[..3], &rgb[rgb.len() - 3..]), (&[200, 30, 30][..], &[20, 60, 200][..]));
}

#[test]
fn captions_are_numbered_in_text_order() {
    let mut doc = Document::new();
    let figure = |doc: &mut Document, text: &str| {
        doc.insert_image_box(&png(), def(GraphicsBoxKind::Image, 1000, 500), Some(&chars(text))).unwrap();
    };
    figure(&mut doc, "Second");
    doc.set_cursor(0);
    figure(&mut doc, "First");
    let captions: Vec<String> = codes(&doc)
        .iter()
        .map(|c| {
            let pid = BoxSpec::read(c, doc.wpd_prefix().unwrap()).unwrap().caption_pid;
            doc.subdocument_tokens(pid).unwrap().iter().filter_map(Token::to_plain_text).collect()
        })
        .collect();
    assert_eq!(captions, ["Figure 1 First", "Figure 2 Second"]);
}

/// Files of older versions hold `0xDB 0x80`, which WP shows as unknown.
#[test]
fn old_private_boxes_become_native_ones() {
    let mut doc = Document::new();
    doc.insert_str("Before");
    let prefix = doc.ensure_wpd_prefix_mut();
    let picture = prefix.append_packet(0, 0x6F, 1, png());
    let text = prefix.add_subdocument_packet(&chars("Inside"));
    for (kind, pid) in [(GraphicsBoxKind::Image, picture), (GraphicsBoxKind::TextBox, text)] {
        let old = RawVariableFunction::graphics_box_code(&def(kind, 1500, 800), pid, 0);
        doc.insert_token(Token::RawVariable(old));
    }
    doc.insert_str("After");
    assert!(codes(&doc).is_empty());
    let new = reload(&doc);
    assert_eq!(new.plain_text(), doc.plain_text());
    assert_eq!(codes(&new).len(), 2);
    assert!(!new.tokens().iter().any(|t| matches!(t, Token::RawVariable(r) if r.group == 0xDB && r.subgroup == 0x80)));
    let out = layout(&new);
    let text = out.pages[0].graphics_boxes.iter().find_map(|b| match &b.content {
        LayoutBoxContent::TextBox { lines } => Some(lines),
        _ => None,
    });
    assert_eq!(text.unwrap()[0].glyphs.iter().map(|g| g.ch).collect::<String>(), "Inside");
}

/// The same with a whole file that an older version wrote: pictures, text, formulas, captions.
#[test]
fn file_of_an_older_version_is_converted_once() {
    let old = include_bytes!("../../../tests/fixtures/phase9_m3_old_boxes.wpd");
    let doc = Document::from_wpd_bytes(old).unwrap();
    let kinds: Vec<_> =
        codes(&doc).iter().map(|c| BoxSpec::read(c, doc.wpd_prefix().unwrap()).unwrap().kind()).collect();
    use GraphicsBoxKind::{Equation, Image, InlineEquation, TextBox};
    assert_eq!(kinds[..6], [Image, Image, TextBox, InlineEquation, Equation, Equation]);
    assert!(!doc.tokens().iter().any(|t| matches!(t, Token::RawVariable(r) if r.group == 0xDB && r.subgroup == 0x80)));
    let once = doc.to_wpd_bytes();
    assert_eq!(Document::from_wpd_bytes(&once).unwrap().to_wpd_bytes(), once);
}

/// The code of a box may come after the text that it stands beside.
#[test]
fn text_before_a_box_in_its_paragraph_wraps_too() {
    let mut doc = Document::new();
    let words = "words and more words ".repeat(20);
    doc.insert_str(&words);
    let mut d = def(GraphicsBoxKind::TextBox, 3000, 600);
    d.horiz_align = wp_core::BoxHorizAlign::Right;
    d.wrap = wp_core::BoxWrapType::SquareLeft;
    doc.insert_text_box(&chars("Box"), d, None);
    let out = layout(&doc);
    let b = &out.pages[0].graphics_boxes[0];
    let first = &out.pages[0].lines[0];
    assert_eq!(b.y_wpu, first.y_top_wpu);
    assert!(first.x_start_wpu + first.width_wpu <= b.x_wpu);
}

/// A box in a header stands on every page.
#[test]
fn boxes_in_headers_are_laid_out() {
    let mut doc = Document::new();
    let mut other = Document::new();
    other.insert_image_box(&png(), def(GraphicsBoxKind::Image, 1000, 500), None).unwrap();
    let toks: Vec<Token> = codes(&other).into_iter().map(Token::RawVariable).collect();
    let doc_prefix = doc.ensure_wpd_prefix_mut();
    *doc_prefix = other.wpd_prefix().unwrap().clone();
    let header = wp_core::HeaderFooterKind::HeaderA;
    doc.insert_header_footer(header, wp_core::HeaderFooterOccurrence::Every, &toks);
    doc.insert_str("One");
    doc.insert_token(Token::HardPage);
    doc.insert_str("Two");
    let out = layout(&doc);
    assert_eq!(out.pages.iter().map(|p| p.graphics_boxes.len()).collect::<Vec<_>>(), [1, 1]);
}

/// Metrics that count how often the layout asks for them: a measure of its work that does not
/// depend on the speed of the machine. Too much work fails the test.
struct CountedMetrics {
    asked: std::cell::Cell<u64>,
    limit: u64,
}

impl CountedMetrics {
    fn new(limit: u64) -> Self {
        Self { asked: 0.into(), limit }
    }

    fn ask(&self) -> &FallbackMetrics {
        self.asked.set(self.asked.get() + 1);
        assert!(self.asked.get() <= self.limit, "the layout does too much work");
        &FallbackMetrics
    }
}

impl FontMetricsProvider for CountedMetrics {
    fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32 {
        self.ask().char_advance_wpu(style, ch)
    }
    fn char_width_em(&self, style: &FontStyle, ch: char) -> i32 {
        self.ask().char_width_em(style, ch)
    }
    fn kern_wpu(&self, style: &FontStyle, left: char, right: char) -> i32 {
        self.ask().kern_wpu(style, left, right)
    }
    fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics {
        self.ask().line_metrics_wpu(style)
    }
}

/// A text box whose text holds the same box again must not be laid out for ever.
#[test]
fn a_box_inside_itself_is_bounded() {
    let mut doc = Document::new();
    let pid = doc.ensure_wpd_prefix_mut().add_subdocument_packet(&chars("x"));
    let mut spec = BoxSpec::system(STYLE_TEXT);
    spec.text_pid = pid;
    let again = Token::RawVariable(spec.write(doc.ensure_wpd_prefix_mut()));
    let copies = [vec![again.clone(); 20], chars("x")].concat();
    doc.ensure_wpd_prefix_mut().update_subdocument_packet(pid, &copies);
    for _ in 0..20 {
        doc.insert_token(again.clone());
    }
    let metrics = CountedMetrics::new(400_000);
    assert!(layout_document_pages(&doc, &metrics, &LayoutOptions::default()).pages.len() < 200);
}

/// Damaged codes are read as far as they go, and never panic.
#[test]
fn cut_and_damaged_codes_do_not_panic() {
    let mut doc = Document::new();
    doc.insert_text_box(&chars("Inside"), def(GraphicsBoxKind::TextBox, 1800, 700), Some(&chars("Caption")));
    doc.insert_image_box(&png(), def(GraphicsBoxKind::Image, 900, 700), None).unwrap();
    doc.insert_graphics_line(&LineSpec::horizontal());
    for rv in codes(&doc) {
        for at in 0..rv.body.len() {
            for change in [None, Some(0x7F), Some(0xFF)] {
                let mut rv = rv.clone();
                match change {
                    None => rv.body.truncate(at),
                    Some(v) => rv.body[at] = v,
                }
                let mut d = doc.clone();
                d.insert_token(Token::RawVariable(rv));
                layout(&d);
            }
        }
    }
}

/// WP's macro commands make the same codes as its dialogs.
#[test]
fn macro_commands_make_boxes_and_lines() {
    let mut doc = Document::new();
    let source = "\
BoxCreate (TextBox!)
BoxContentType (Text!)
BoxTextEdit ()
Type (\"Inside\")
BoxTextEditEnd ()
BoxEnd (Save!)
BoxCreate (EquationBox!)
BoxContentEdit ()
Type (\"x OVER y\")
SubstructureExit ()
BoxEnd (Save!)
HLineCreate ()
VLineCreate ()
Type (\"Last\")
";
    let mut host = wp_core::HeadlessMacroHost::new(&mut doc);
    wp_core::execute_macro(source, &mut host, 1000).unwrap();
    // The text of the boxes is not part of the document text.
    assert_eq!(doc.plain_text(), "Last");
    let made = codes(&doc);
    assert_eq!(made.iter().map(|c| c.subgroup).collect::<Vec<_>>(), [1, 1, 3, 3]);
    let prefix = doc.wpd_prefix().unwrap();
    let kinds: Vec<_> = made[..2].iter().map(|c| BoxSpec::read(c, prefix).unwrap().kind()).collect();
    assert_eq!(kinds, [GraphicsBoxKind::TextBox, GraphicsBoxKind::Equation]);
    assert!(LineSpec::read(&made[3], prefix).unwrap().vertical);
}

/// Text turned by a quarter reads upwards; its lines are as long as the box is high.
#[test]
fn turned_text_is_exported_turned() {
    let mut doc = Document::new();
    let mut spec = BoxSpec::system(STYLE_TEXT);
    spec.text_pid = doc.ensure_wpd_prefix_mut().add_subdocument_packet(&chars("Upwards"));
    (spec.width, spec.height, spec.text_turns) = ((0, 700), (0, 2400), 1);
    let code = spec.write(doc.ensure_wpd_prefix_mut());
    doc.insert_token(Token::RawVariable(code));
    let out = layout(&reload(&doc));
    let b = &out.pages[0].graphics_boxes[0];
    assert_eq!((b.width_wpu, b.height_wpu, b.text_turns), (700, 2400, 1));
    let LayoutBoxContent::TextBox { lines } = &b.content else { panic!("no text") };
    assert_eq!(lines[0].glyphs.len(), 7);
    let ps = wp_core::export_postscript_document(&out);
    assert!(String::from_utf8_lossy(ps.as_ref()).contains("gsave [0 1 -1 0 "));
}

fn page_box(anchor: wp_core::BoxAnchor, y: i32, width: i32, height: i32) -> GraphicsBoxDef {
    let base = def(GraphicsBoxKind::TextBox, width, height);
    GraphicsBoxDef { anchor, y_offset_wpu: y, ..base }
}

/// WP 8.1 moves a paragraph box that reaches below the text up, also above its paragraph. With 35,
/// 41 or 45 lines before it and an offset of 3000 or 0 the box stands at the same place.
#[test]
fn a_paragraph_box_that_does_not_fit_moves_up() {
    for (lines, offset) in [(35, 3000), (41, 3000), (45, 0)] {
        let mut doc = Document::new();
        for i in 0..lines {
            doc.insert_str(&format!("Line {i}"));
            doc.insert_token(Token::HardReturn);
        }
        doc.insert_text_box(&chars("Box"), page_box(wp_core::BoxAnchor::Paragraph, offset, 2400, 3600), None);
        doc.insert_str("text of the paragraph");
        let out = layout(&doc);
        assert_eq!(out.pages[0].graphics_boxes.len(), 1, "{lines} {offset}");
        let b = &out.pages[0].graphics_boxes[0];
        assert_eq!(b.y_wpu + b.height_wpu, out.pages[0].body_bottom_wpu, "{lines} {offset}");
    }
}

/// An empty line behind a box as high as the text makes a page of its own before the hard page; without one
/// the next page follows (7 documents printed by live WP 8.1). The box is no larger than the area of the text.
#[test]
fn empty_lines_behind_a_full_box_make_a_page() {
    for (empty, pages) in [(0, 2), (1, 3), (3, 3)] {
        let mut doc = Document::new();
        doc.insert_text_box(&chars("Box"), page_box(wp_core::BoxAnchor::Page, 0, 9840, 13_400), None);
        doc.insert_str(&"\n".repeat(empty));
        doc.insert_token(Token::HardPage);
        doc.insert_str("after");
        let out = layout(&doc);
        assert_eq!(out.pages.len(), pages, "{empty}");
        assert_eq!(out.pages[pages - 1].lines[0].text(), "after");
        let b = &out.pages[0].graphics_boxes[0];
        assert_eq!((b.x_wpu, b.y_wpu, b.width_wpu, b.height_wpu), (1200, 1200, 7800, 10_800));
    }

    // Text has to go to the next page, though.
    let mut doc = Document::new();
    doc.insert_text_box(&chars("Box"), page_box(wp_core::BoxAnchor::Page, 0, 9840, 13_400), None);
    doc.insert_token(Token::HardReturn);
    doc.insert_str("text");
    let out = layout(&doc);
    assert!(out.pages[0].lines.iter().all(|l| l.text() != "text"));
    let second: Vec<String> = out.pages[1].lines.iter().map(|l| l.text()).collect();
    assert_eq!((out.pages.len(), second), (2, vec![String::new(), "text".to_string()]));
}

/// Pages with boxes in the text, a header and a watermark are the same whether they are laid out
/// again after each change or all at once.
#[test]
fn boxes_are_placed_the_same_after_each_change() {
    let mut doc = Document::new();
    let mut boxes = Document::new();
    boxes.insert_image_box(&png(), def(GraphicsBoxKind::Image, 1000, 500), None).unwrap();
    let picture: Vec<Token> = codes(&boxes).into_iter().map(Token::RawVariable).collect();
    *doc.ensure_wpd_prefix_mut() = boxes.wpd_prefix().unwrap().clone();
    let every = wp_core::HeaderFooterOccurrence::Every;
    doc.insert_header_footer(wp_core::HeaderFooterKind::HeaderA, every, &picture);
    doc.insert_watermark(wp_core::WatermarkKind::WatermarkA, every, &[chars("Draft"), picture.clone()].concat(), None);
    for i in 0..6 {
        doc.insert_str(&"words and more words ".repeat(60 + 90 * i));
        doc.insert_text_box(&chars("Beside"), def(GraphicsBoxKind::TextBox, 2400, 1500), Some(&chars("caption")));
        doc.insert_token(Token::HardReturn);
    }
    let mut cache = wp_core::PagedLayout::new();
    let options = LayoutOptions::default();
    let mut check = |doc: &Document, step: usize| {
        let kept = cache.full(doc, &FallbackMetrics, &options);
        assert!(kept == layout(doc), "step {step}");
    };
    check(&doc, 0);
    let marks = layout(&doc);
    assert!(marks.pages.len() > 3);
    let first = &marks.pages[0].watermark_lines;
    assert!(marks.pages.iter().all(|p| std::sync::Arc::ptr_eq(&p.watermark_lines, first)));
    for step in 1..60 {
        let at = doc.min_cursor() + (step * 977) % (doc.tokens().len() - doc.min_cursor());
        doc.set_cursor(at);
        match step % 5 {
            0 => drop(doc.delete_range(at, at + 40)),
            1 => {
                doc.insert_text_box(&chars("New"), def(GraphicsBoxKind::TextBox, 1500, 800), Some(&chars("x")));
            }
            2 => doc.insert_tokens(&picture),
            _ => doc.insert_str("more text "),
        }
        check(&doc, step);
    }
}

/// Copying to another document takes the picture, text and caption packets along; a second copy in
/// the same document gets a caption of its own, and cutting numbers the rest again.
#[test]
fn boxes_keep_their_packets_when_copied_and_cut() {
    let caption = |doc: &Document| -> Vec<String> {
        codes(doc)
            .iter()
            .map(|c| {
                let pid = BoxSpec::read(c, doc.wpd_prefix().unwrap()).unwrap().caption_pid;
                doc.subdocument_tokens(pid).unwrap().iter().filter_map(Token::to_plain_text).collect()
            })
            .collect()
    };
    let shown = |doc: &Document| {
        let out = layout(&reload(doc));
        let all: Vec<_> = out.pages.iter().flat_map(|p| &p.graphics_boxes).map(|b| b.content.clone()).collect();
        assert!(!all.is_empty());
        all.iter().all(|c| match c {
            LayoutBoxContent::TextBox { lines } => lines.iter().any(|l| l.text() == "Inside"),
            c => c.graphic().is_some_and(|g| match &*g {
                wp_core::DecodedGraphic::Raster(r) => r.composite_over_white_rgb888().starts_with(&[200, 30, 30]),
                wp_core::DecodedGraphic::Vector(v) => !v.primitives.is_empty(),
            }),
        })
    };
    let mut from = Document::new();
    from.insert_str("before ");
    from.insert_image_box(&png(), def(GraphicsBoxKind::Image, 1000, 500), Some(&chars("Picture"))).unwrap();
    from.insert_text_box(&chars("Inside"), def(GraphicsBoxKind::Image, 1200, 700), Some(&chars("Text")));
    let copied = from.tokens_range(0, from.tokens().len());
    let packets = |d: &Document, kind: u8| d.wpd_prefix().unwrap().packets.iter().filter(|p| p.packet_type == kind).count();

    // The other document has packets of its own with the same numbers.
    let mut to = Document::new();
    to.insert_text_box(&chars("Inside"), def(GraphicsBoxKind::TextBox, 900, 400), None);
    to.set_cursor(to.tokens().len());
    to.insert_tokens_from(from.wpd_prefix(), &copied);
    assert_eq!(packets(&to, 0x6F), packets(&from, 0x6F));
    assert_eq!(codes(&to).len(), 3);
    assert!(shown(&to));
    for (a, b) in codes(&to)[1..].iter().zip(codes(&from)) {
        let (a, b) = (BoxSpec::read(a, to.wpd_prefix().unwrap()).unwrap(), BoxSpec::read(&b, from.wpd_prefix().unwrap()).unwrap());
        assert_eq!((a.kind(), a.width, a.height), (b.kind(), b.width, b.height));
    }

    // Twice in the same document.
    from.set_cursor(from.tokens().len());
    let prefix = from.wpd_prefix().cloned();
    from.begin_undo_capture();
    from.insert_tokens_from(prefix.as_ref(), &copied);
    let entry = from.finish_undo_capture(None, None).unwrap();
    let four = ["Figure 1 Picture", "1 Text", "Figure 2 Picture", "2 Text"];
    assert_eq!(caption(&from), four);
    assert_eq!(caption(&reload(&from)), four);
    from.apply_undo(&entry);
    assert_eq!(caption(&from), four[..2]);
    from.apply_redo(&entry);
    assert_eq!(caption(&from), four);

    // Cut the first one.
    let first = from.tokens().iter().position(|t| matches!(t, Token::RawVariable(r) if is_graphics_code(r))).unwrap();
    from.begin_undo_capture();
    from.delete_range(first, first + 1);
    let entry = from.finish_undo_capture(None, None).unwrap();
    assert_eq!(caption(&from), ["1 Text", "Figure 1 Picture", "2 Text"]);
    from.apply_undo(&entry);
    assert_eq!(caption(&from), four);
}

/// Live WP 8.1: a watermark without codes is black and starts at the top margin. Shade and Center
/// Page come from codes in it; the shade is not for its pictures and text boxes, the center is.
#[test]
fn watermarks_are_shaded_and_centered_by_their_codes_only() {
    use wp_core::{CenterPageMode, HeaderFooterOccurrence, WatermarkKind};
    let mut boxes = Document::new();
    boxes.insert_image_box(&png(), page_box(wp_core::BoxAnchor::Page, 4000, 3000, 2000), None).unwrap();
    boxes.insert_text_box(&chars("Box"), page_box(wp_core::BoxAnchor::Page, 7000, 4000, 1500), None);
    let boxed: Vec<Token> = codes(&boxes).into_iter().map(Token::RawVariable).collect();
    let page = |codes: Vec<RawVariableFunction>| {
        let mut doc = Document::new();
        *doc.ensure_wpd_prefix_mut() = boxes.wpd_prefix().unwrap().clone();
        let text = [codes.into_iter().map(Token::RawVariable).collect(), chars("Draft"), boxed.clone()].concat();
        doc.insert_watermark(WatermarkKind::WatermarkA, HeaderFooterOccurrence::Every, &text, None);
        let mut page = std::sync::Arc::unwrap_or_clone(layout(&doc).pages.remove(0));
        page.graphics_boxes.sort_by_key(|b| b.y_wpu);
        page
    };
    let shade = RawVariableFunction::text_shading(25);
    let center = RawVariableFunction::center_page_code(CenterPageMode::CurrentOn);
    let plain = page(vec![]);
    let top = |p: &wp_core::PageLayout| p.watermark_lines[0].y_top_wpu;
    let color = |p: &wp_core::PageLayout| p.watermark_lines[0].glyphs[0].color_rgb;
    assert_eq!((top(&plain), color(&plain)), (1200, [0; 3]));
    assert_eq!(plain.graphics_boxes[0].y_wpu, 5200);

    let both = page(vec![shade, center]);
    let moved = top(&both) - top(&plain);
    assert!((1000..1200).contains(&moved), "WP moves this one by about 1090: {moved}");
    assert_eq!(color(&both), [191; 3]);
    for (a, b) in plain.graphics_boxes.iter().zip(&both.graphics_boxes) {
        assert_eq!(b.y_wpu - a.y_wpu, moved);
    }
    assert_eq!(both.graphics_boxes[0].content, plain.graphics_boxes[0].content);
    let LayoutBoxContent::TextBox { lines } = &both.graphics_boxes[1].content else { panic!() };
    assert_eq!(lines[0].glyphs[0].color_rgb, [0; 3]);
}

/// The third byte of a WPG 2.0 record counts the records of class 3 after it that belong to it.
/// WP 8.1 draws nothing of a picture whose start record claims more than there are.
#[test]
fn the_wpg_start_record_counts_its_attribute_records_only() {
    let line = |i: i32| wp_core::VectorShape::Line {
        x0: i * 50, y0: 0, x1: i * 50, y1: 100, stroke_rgb: [0; 3], stroke_wpu: 20, arrow_end: false, dash: 0,
    };
    let scene = wp_core::VectorScene {
        width_wpu: 2000,
        height_wpu: 100,
        shapes: (0..40).map(line).collect(),
        ..Default::default()
    };
    let wpg = scene.to_wpg2_bytes();
    let start = u32::from_le_bytes(wpg[4..8].try_into().unwrap()) as usize;
    assert_eq!(wpg[start..start + 3], [4, 1, 1]);
}

/// WP 8.1 draws an arc record that ends in 0 as a wedge and one that ends in 1 with a chord. The
/// arc runs counterclockwise, also where its end angle is the smaller one.
#[test]
fn the_wedges_of_a_pie_chart_survive_as_wedges() {
    let chart = wp_core::ChartSpec {
        chart_type: wp_core::ChartType::Pie,
        categories: ["A", "B", "C"].map(String::from).to_vec(),
        series: vec![wp_core::ChartSeries { name: "S".into(), values_milli: vec![1000, 3000, 2000], rgb: [0; 3] }],
        title: String::new(),
        x_label: String::new(),
        y_label: String::new(),
        width_wpu: 3000,
        height_wpu: 2000,
        look: Default::default(),
        wp_settings: Vec::new(),
    };
    let drawn = decode_wpg2(&chart.to_wpg2_bytes()).unwrap();
    let sweeps: Vec<_> = drawn
        .primitives
        .iter()
        .filter_map(|p| match p {
            VectorPrimitive::Arc { start_deg10, end_deg10, pie, .. } => Some((end_deg10 - start_deg10, *pie)),
            _ => None,
        })
        .collect();
    // The file has points instead of angles, in 1/1200 inch.
    let near = |(got, pie): &(i32, bool), want: i32| *pie && (got - want).abs() <= 10;
    assert!(sweeps.len() == 3 && [600, 1800, 1200].iter().zip(&sweeps).all(|(w, g)| near(g, *w)), "{sweeps:?}");
}

/// Seen on pages printed by WP 8.1.
#[test]
fn a_box_in_the_text_has_no_space_around_it_and_stands_beside_other_boxes() {
    let mut doc = Document::new();
    let def = GraphicsBoxDef { width_wpu: 1500, height_wpu: 600, ..Default::default() };
    let left = GraphicsBoxDef { anchor: BoxAnchor::Paragraph, horiz_align: BoxHorizAlign::Left, ..def.clone() };
    doc.insert_text_box(&[Token::Char('u')], left, None);
    doc.insert_text_box(&[Token::Char('c')], GraphicsBoxDef { anchor: BoxAnchor::Character, ..def }, None);
    doc.insert_str("x");
    let page = &layout(&doc).pages[0];
    let find = |a: BoxAnchor| page.graphics_boxes.iter().find(|b| b.anchor == a).unwrap();
    let (user, inline) = (find(BoxAnchor::Paragraph), find(BoxAnchor::Character));
    assert!(inline.x_wpu >= user.x_wpu + user.width_wpu, "{} {}", inline.x_wpu, user.x_wpu);
    let x = page.lines.iter().flat_map(|l| &l.glyphs).find(|g| g.ch == 'x').unwrap();
    assert_eq!(x.x_wpu, inline.x_wpu + inline.width_wpu);
}

/// Changing the place, size, text and caption of a box leaves the rest of it alone.
#[test]
fn boxes_can_be_changed_after_they_were_made() {
    let mut doc = Document::new();
    doc.insert_str("text ");
    let def = GraphicsBoxDef {
        width_wpu: 2400,
        height_wpu: 1200,
        fill_rgb: Some([0xF0, 0xF4, 0xFA]),
        ..GraphicsBoxDef::default()
    };
    let body = wp_core::text_with_numbers("Body");
    doc.insert_text_box(&body, def, Some(&wp_core::text_with_numbers("Title")));
    let at = doc.cursor() - 1;
    let before = doc.box_at(at).unwrap();
    assert_eq!(doc.part_text(at).unwrap().1, "Body");
    assert_eq!(doc.caption_text(at).as_deref(), Some("Title"));

    doc.begin_undo_capture();
    let unchanged = doc.tokens().get(at).unwrap().clone();
    assert!(doc.change_box(at, |_| ()));
    assert_eq!(*doc.tokens().get(at).unwrap(), unchanged);
    assert!(doc.change_box(at, |b| {
        (b.h_offset, b.v_offset) = (1200, 600);
        b.width = (0, 3000);
    }));
    assert!(doc.set_part_text(at, "New body"));
    assert!(doc.set_box_caption(at, "New title"));
    assert!(doc.finish_undo_capture(None, None).is_some());

    let check = |doc: &Document| {
        let b = doc.box_at(at).unwrap();
        assert_eq!((b.h_offset, b.v_offset, b.width, b.height), (1200, 600, (0, 3000), before.height));
        assert_eq!((&b.fill, &b.border, b.wrap, b.counter), (&before.fill, &before.border, before.wrap, before.counter));
        assert_eq!(doc.part_text(at).unwrap().1, "New body");
        assert_eq!(doc.caption_text(at).as_deref(), Some("New title"));
    };
    check(&doc);
    check(&Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap());

    assert!(doc.set_box_caption(at, ""));
    assert_eq!(doc.caption_text(at), None);
    assert!(doc.set_box_caption(at, "Again"));
    assert_eq!(doc.caption_text(at).as_deref(), Some("Again"));
}

/// A copy of a text box shares its text packet until one of them is changed.
#[test]
fn changing_a_copied_box_leaves_the_original() {
    let mut doc = Document::new();
    doc.insert_text_box(&wp_core::text_with_numbers("one"), GraphicsBoxDef::default(), None);
    let at = doc.cursor() - 1;
    let code = doc.tokens().get(at).unwrap().clone();
    doc.insert_token(code);
    assert!(doc.set_part_text(at + 1, "two"));
    assert_eq!(doc.part_text(at).unwrap().1, "one");
    assert_eq!(doc.part_text(at + 1).unwrap().1, "two");
}

/// A box that begins its line stays on the page when only the rest of the line finds no room below
/// it. Both heights were printed with WP 8.1: 5000 stays and 5300, which is too high, goes on.
#[test]
fn a_box_that_fits_stays_when_the_text_of_its_line_goes_on() {
    let pages = |height: i32| {
        let mut doc = Document::new();
        for h in [5000, height] {
            doc.insert_token(Token::HardReturn);
            let d = GraphicsBoxDef {
                kind: GraphicsBoxKind::TextBox,
                horiz_align: BoxHorizAlign::Left,
                width_wpu: 7800,
                height_wpu: h,
                outside_space_wpu: 0,
                ..GraphicsBoxDef::default()
            };
            doc.insert_text_box(&chars("x"), d, None);
        }
        doc.insert_tokens(&chars("word"));
        let count = |p: &std::sync::Arc<wp_core::PageLayout>| (p.graphics_boxes.len(), p.lines.iter().any(|l| l.text() == "word"));
        layout(&doc).pages.iter().map(count).collect::<Vec<_>>()
    };
    assert_eq!(pages(5000), [(2, false), (0, true)]);
    assert_eq!(pages(5300), [(1, false), (1, true)]);
}

/// The start record of drawings once claimed all objects, and WP 8.1 left out the first ones.
#[test]
fn drawings_of_early_versions_are_repaired() {
    let mut doc = Document::from_wpd_bytes(include_bytes!(
        "../../../tests/fixtures/phase9_m3_graphics_tables_eq.wpd"
    ))
    .unwrap();
    let counts = |doc: &Document| -> Vec<u8> {
        let packets = doc.wpd_prefix().unwrap().packets.iter();
        packets.filter(|p| p.packet_type == 0x6F).map(|p| p.data[28]).collect()
    };
    assert_eq!(counts(&doc), [1; 4]);
    let good = doc.to_wpd_bytes();
    let mut old = good.clone();
    let starts: Vec<usize> = (0..old.len() - 4).filter(|&i| old[i..].starts_with(&[4, 1, 1, 23])).collect();
    assert_eq!(starts.len(), 4);
    starts.iter().for_each(|&i| old[i + 2] = 31);
    doc = Document::from_wpd_bytes(&old).unwrap();
    assert_eq!(counts(&doc), [1; 4]);
    assert_eq!(doc.to_wpd_bytes(), good);
}

/// Measured in WP 8.1: the gap of 22 WPU between a box and its caption belongs to the box.
#[test]
fn text_stays_clear_of_the_gap_above_a_caption() {
    let text_top = |height_wpu| {
        let mut doc = Document::new();
        doc.insert_str("top\n");
        let def = GraphicsBoxDef {
            wrap: wp_core::BoxWrapType::NeitherSide,
            width_wpu: 2400,
            height_wpu,
            caption_pos: wp_core::CaptionPosition::BottomOutside,
            ..Default::default()
        };
        doc.insert_text_box(&chars("Inside"), def, Some(&chars("capt")));
        doc.insert_str("\nend\n");
        layout(&doc).pages[0].lines.iter().find(|l| l.glyphs.iter().any(|g| g.ch == 'd')).unwrap().y_top_wpu
    };
    let line = 224;
    assert_eq!(text_top(978), text_top(900));
    assert_eq!(text_top(980), text_top(900) + line);
}

fn side_box(align: BoxHorizAlign, width: i32, offset: i32) -> GraphicsBoxDef {
    GraphicsBoxDef {
        anchor: BoxAnchor::Paragraph,
        horiz_align: align,
        x_offset_wpu: offset,
        ..def(GraphicsBoxKind::TextBox, width, 1000)
    }
}

const WORDS: &str = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau ";

/// WP 8.1 fills every room that boxes leave in a row of text, from the left, each with a line of
/// its own (`b_c`, `pg3` and `hr` of docs/re/23-native-graphics.md). A hard return ends the row.
#[test]
fn text_fills_every_room_beside_a_box_from_the_left() {
    let mut doc = Document::new();
    doc.insert_text_box(&chars("b"), side_box(BoxHorizAlign::Center, 2000, 0), None);
    doc.insert_str(&WORDS.repeat(8));
    let out = layout(&doc);
    let (b, lines) = (&out.pages[0].graphics_boxes[0], &out.pages[0].lines);
    // WP's print has it at 4101: a center is half a unit to the right.
    assert_eq!((b.x_wpu, b.y_wpu), (4101, 1200));
    let mut rows = 0;
    for pair in lines.chunks(2).take_while(|p| p[0].y_top_wpu < b.y_wpu + b.height_wpu) {
        let (left, right) = (&pair[0], &pair[1]);
        assert_eq!(left.y_top_wpu, right.y_top_wpu, "both rooms of a row are filled");
        assert_eq!(left.x_start_wpu, 1200);
        assert!(left.x_start_wpu + left.width_wpu <= b.x_wpu - 120);
        assert_eq!(right.x_start_wpu, b.x_wpu + b.width_wpu + 120);
        assert_eq!(left.end_token, right.start_token, "the text goes on in the next room");
        rows += 1;
    }
    assert!(rows >= 4, "{rows} rows beside the box");
    let below: Vec<_> = lines.iter().filter(|l| l.y_top_wpu >= b.y_wpu + b.height_wpu + 120).collect();
    assert!(below.len() >= 2 && below.windows(2).all(|w| w[0].y_top_wpu < w[1].y_top_wpu));
    assert!(below.iter().all(|l| l.x_start_wpu == 1200));

    let mut doc = Document::new();
    doc.insert_text_box(&chars("b"), side_box(BoxHorizAlign::Center, 2000, 0), None);
    doc.insert_str("one\ntwo\nthree");
    let out = layout(&doc);
    let tops: Vec<_> = out.pages[0].lines.iter().map(|l| (l.x_start_wpu, l.y_top_wpu)).collect();
    assert_eq!(tops.len(), 3);
    assert!(tops.iter().all(|t| t.0 == 1200) && tops[0].1 < tops[1].1 && tops[1].1 < tops[2].1, "{tops:?}");
}

/// A row is as high as its highest line (`fs`: 24 point text in the second room).
#[test]
fn a_row_beside_a_box_is_as_high_as_its_highest_line() {
    let mut doc = Document::new();
    doc.insert_text_box(&chars("b"), side_box(BoxHorizAlign::Center, 2000, 0), None);
    doc.insert_str(&WORDS[..40]);
    doc.insert_font_size(1200);
    doc.insert_str(WORDS);
    doc.insert_font_size(600);
    doc.insert_str(&WORDS.repeat(4));
    let out = layout(&doc);
    let lines = &out.pages[0].lines;
    assert_eq!(lines[0].y_top_wpu, lines[1].y_top_wpu);
    assert!(lines[1].line_height_wpu > lines[0].line_height_wpu);
    assert_eq!(lines[2].y_top_wpu, lines[1].y_top_wpu + lines[1].line_height_wpu);
}

/// A room narrower than two average letters of the font stays empty (12 point Times: 165 WPU is
/// left empty and 166 is used; `p165`, `p166`, `s164`, `s200`, and other fonts and sizes).
#[test]
fn a_narrow_room_beside_a_box_stays_empty() {
    let first_start = |room: i32| {
        let mut doc = Document::new();
        doc.insert_text_box(&chars("b"), side_box(BoxHorizAlign::Left, 2000, room + 120), None);
        doc.insert_str(&format!("ii ll ii ll {}", WORDS.repeat(4)));
        let out = layout(&doc);
        let lines = &out.pages[0].lines;
        (lines[0].x_start_wpu, lines[0].y_top_wpu, lines[1].y_top_wpu)
    };
    // The letters of the test font are about as wide as those of Times.
    let least = (100..300).find(|&room| first_start(room).0 == 1200).expect("a room that is used");
    assert!((160..=172).contains(&least), "the narrowest room used is {least}");
    let (x, y0, y1) = first_start(least - 1);
    assert!(x > 3000 && y1 > y0, "a narrower room is left empty: {x}");
    let (_, y0, y1) = first_start(least);
    assert_eq!(y0, y1, "the text goes on beside the box in the same row");
}

/// A word that was taken to the next room is cut where that room ends (`n170`: `la`, `o`).
#[test]
fn a_word_is_cut_at_the_end_of_a_narrow_room() {
    let mut doc = Document::new();
    doc.insert_text_box(&chars("b"), side_box(BoxHorizAlign::Left, 2000, 250 + 120), None);
    doc.insert_str(&WORDS.repeat(4));
    let out = layout(&doc);
    let lines = &out.pages[0].lines;
    let narrow: Vec<_> = lines.iter().filter(|l| l.x_start_wpu == 1200 && l.y_top_wpu < 2200).collect();
    assert!(narrow.len() >= 4);
    for l in narrow {
        assert!(l.width_wpu <= 250, "{:?} is {} wide", l.text(), l.width_wpu);
    }
    let texts: Vec<_> = lines.iter().take(6).map(LayoutLine::text).collect();
    assert_eq!(texts[0], "alp", "the word is cut where the room ends");
    assert!(texts[1].starts_with("ha beta"), "{texts:?}");
    assert_eq!(texts[2], "mu", "a word that fits stays whole: {texts:?}");
}

/// An indent code at the start of a line beside a box is a tab on that line. It was counted twice.
#[test]
fn an_indent_beside_a_box_is_counted_once() {
    let mut doc = Document::new();
    doc.insert_text_box(&chars("b"), side_box(BoxHorizAlign::Right, 2000, 0), None);
    doc.insert_tab_action(wp_core::TabAction::LeftIndent);
    doc.insert_str(&WORDS.repeat(4));
    let out = layout(&doc);
    let lines = &out.pages[0].lines;
    let first_letter = |n: usize| lines[n].glyphs.iter().find(|g| g.ch.is_alphabetic()).map(|g| g.x_wpu);
    assert_eq!(first_letter(0), Some(1800));
    assert_eq!(first_letter(1), Some(1800));
}

/// A box wider than the room left for it gets the width of the room, whatever its alignment. An offset
/// takes it into the margin, up to the edge of the printer. Live WP 8.1: the text right of it starts at
/// 2080, 1900 and 1400 (`w1` to `w4`, `b_2`), and the sides of 360 boxes in WP's print agree.
#[test]
fn a_box_wider_than_its_room_gets_the_width_of_the_room() {
    use BoxHorizAlign::{Center, Left, Right};
    for (align, offset, x, text) in [
        (Right, 0, 1200, 2080),
        (Center, 0, 1200, 2080),
        (Left, 0, 1200, 2080),
        (Right, -300, 900, 1900),
        (Right, -800, 400, 1400),
        (Right, -2000, 348, 1348),
    ] {
        let mut doc = Document::new();
        doc.insert_text_box(&chars("b"), side_box(Left, 1500, 1000), None);
        doc.insert_text_box(&chars("b"), GraphicsBoxDef { height_wpu: 1500, ..side_box(align, 1500, offset) }, None);
        doc.insert_str(&WORDS.repeat(6));
        let out = layout(&doc);
        let b = &out.pages[0].graphics_boxes[1];
        assert_eq!((b.x_wpu, b.width_wpu), (x, 880), "{align:?} {offset}");
        let beside = out.pages[0].lines.iter().find(|l| l.y_top_wpu >= 2320).expect("line below the first box");
        assert_eq!(beside.x_start_wpu, text, "{align:?} {offset}");
    }
}

/// An offset to the right takes a box out of its room only where the room ends at the margin.
#[test]
fn an_offset_moves_a_box_over_the_right_margin_but_not_over_another_box() {
    use BoxHorizAlign::{Left, Right};
    let second = |first: GraphicsBoxDef, align, offset| {
        let mut doc = Document::new();
        doc.insert_text_box(&chars("a"), first, None);
        doc.insert_text_box(&chars("b"), side_box(align, 500, offset), None);
        let out = layout(&doc);
        out.pages[0].graphics_boxes[1].x_wpu
    };
    // WP's print: a box of 1000 at the left, the second at the right margin and 700 further right.
    assert_eq!(second(side_box(Left, 1000, 0), Right, 0), 8500);
    assert_eq!(second(side_box(Left, 1000, 0), Right, 700), 9200);
    assert_eq!(second(side_box(Left, 1000, 0), Left, -900), 2320);
    // A box of 2000 at the right margin: the room ends at 6880.
    assert_eq!(second(side_box(Right, 2000, 0), Right, 700), 6380);
}

/// The caret goes from a row beside a box to the next row, not to the next room of the same row,
/// and stays on the side it is on (WP's line walk reports one stop for each row).
#[test]
fn the_caret_moves_by_rows_beside_a_box() {
    let mut doc = Document::new();
    doc.insert_text_box(&chars("b"), side_box(BoxHorizAlign::Center, 2000, 0), None);
    doc.insert_str(&WORDS.repeat(8));
    let out = layout(&doc);
    let lines = &out.pages[0].lines;
    assert!(out.pages[0].same_row(0, 1) && !out.pages[0].same_row(1, 2));
    // From the left room down: the left room of the next row.
    let from = lines[0].glyphs[3].token_index;
    let (to, _) = out.move_cursor_vertical(from, 1, None, 0).expect("moves");
    assert!(lines[2].start_token <= to && to < lines[2].end_token, "{to} is not in the third line");
    // From the right room down and up again.
    let from = lines[1].glyphs[3].token_index;
    let (to, x) = out.move_cursor_vertical(from, 1, None, 0).expect("moves");
    assert!(lines[3].start_token <= to && to < lines[3].end_token, "{to} is not in the fourth line");
    let (back, _) = out.move_cursor_vertical(to, -1, Some(x), 0).expect("moves");
    assert_eq!(back, from);
    // A selection over both rooms of a row has one rectangle in each.
    let rects = out.pages[0].selection_rects_wpu(lines[0].glyphs[2].token_index, lines[1].glyphs[4].token_index);
    assert_eq!(rects.len(), 2);
    assert_eq!(rects[0].y_top_wpu, rects[1].y_top_wpu);
    assert!(rects[0].x_end_wpu <= 3980 && rects[1].x_start_wpu >= 6220, "{rects:?}");
}

/// The text of a table cell stands in the room a box of the page leaves in the cell, and below the
/// box if there is none (`t1`, `t3`, `t8`: a paragraph box and a table of three columns in WP 8.1).
#[test]
fn cell_text_stays_clear_of_a_box_beside_the_table() {
    let table = |align: BoxHorizAlign, first: &str| {
        let mut doc = Document::new();
        doc.insert_text_box(&chars("b"), side_box(align, 2000, 0), None);
        let cells: Vec<_> = [first, "b", "c", "d", "e", "f"].iter().map(|s| chars(s)).collect();
        assert!(doc.insert_table(3, 2, None, &cells, None));
        let out = layout(&doc);
        let lines: Vec<_> = out.pages[0].lines.iter().map(|l| (l.text(), l.x_start_wpu, l.y_top_wpu)).collect();
        lines
    };
    let find = |lines: &[(String, i32, i32)], text: &str| {
        lines.iter().find(|l| l.0.trim() == text).map(|l| (l.1, l.2)).expect("cell text")
    };
    // A box at the left, 1200 to 3200 with 120 around it: the first column has room from 3320 on.
    let lines = table(BoxHorizAlign::Left, "a");
    assert_eq!(find(&lines, "a"), (3320, 1300));
    assert_eq!(find(&lines, "b"), (3900, 1300));
    assert_eq!(find(&lines, "d"), (3320, 1672), "the row is as high as without the box");
    // A box in the middle leaves 80 on either side of the second column: its text goes below.
    let lines = table(BoxHorizAlign::Center, "a");
    assert_eq!(find(&lines, "a"), (1300, 1300));
    assert_eq!(find(&lines, "b"), (3900, 1300 + 5 * 224));
    assert_eq!(find(&lines, "d"), (1300, 2792));
    // Long text in the first cell runs beside the box and then below it in the whole cell.
    let lines = table(BoxHorizAlign::Left, &"a ".repeat(60));
    let starts: Vec<_> = lines.iter().filter(|l| l.0.starts_with('a')).map(|l| l.1).collect();
    assert_eq!(starts[..6], [3320, 3320, 3320, 3320, 3320, 1300]);
    assert_eq!(find(&lines, "d").1, 3464);
}

/// The space above a paragraph box counts as soon as the box is moved down (boxes 300 to 600 below
/// the top of their paragraph with 120 around them: `y_300` to `y_600` in WP 8.1).
#[test]
fn text_stays_clear_of_the_space_above_a_lowered_box() {
    let starts = |offset: i32| {
        let mut doc = Document::new();
        doc.insert_text_box(&chars("b"), GraphicsBoxDef { y_offset_wpu: offset, ..side_box(BoxHorizAlign::Left, 2000, 0) }, None);
        doc.insert_str(&WORDS.repeat(8));
        let out = layout(&doc);
        out.pages[0].lines.iter().take(3).map(|l| l.x_start_wpu).collect::<Vec<_>>()
    };
    // Lines are 224 high; the room beside the box starts at 3320.
    assert_eq!(starts(0), [3320, 3320, 3320]);
    assert_eq!(starts(330), [3320, 3320, 3320], "the first line ends 14 below the space above the box");
    assert_eq!(starts(350), [1200, 3320, 3320]);
    assert_eq!(starts(560), [1200, 3320, 3320]);
    assert_eq!(starts(600), [1200, 1200, 3320]);
}
