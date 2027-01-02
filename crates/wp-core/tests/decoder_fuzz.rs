//! Malformed images and foreign documents must be rejected or read, never panic, hang or exhaust memory.
//!
//! Longer run: `WE_FUZZ_CASES=5000 cargo test --release -p wp-core --test decoder_fuzz -- --nocapture`
//! (cases per seed; set `WE_FUZZ_SEED` for another sequence).

#[path = "support/malformed.rs"]
mod malformed;

use malformed::{
    bmp, document_seeds, image_seeds, mutate, ole2_with_mini_stream, tiff, wpg1, wpg1_bitmap_body, Rng,
};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};
use wp_core::{
    decode_eps, decode_graphic, decode_jpeg, decode_tiff, decode_wpg1, encode_wpg2, export_pdf,
    extract_ole2_wpd_stream, import_document, import_html, import_rtf, layout_document_pages,
    layout_equation_wpu, parse_equation, wrap_ole2_wpd_stream, DecodedGraphic, Document,
    DocumentFormat, FallbackMetrics, FontStyle, GraphicsBoxDef, LayoutOptions, RawVariableFunction,
    Token, VectorPrimitive,
};

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn run(seeds: Vec<(&'static str, Vec<u8>)>, quick_cases: u64, case: impl Fn(&str, &[u8]) -> bool) {
    let cases = env("WE_FUZZ_CASES", quick_cases);
    for (k, (name, seed)) in seeds.iter().enumerate() {
        assert!(case(name, seed), "{name}: the unmodified seed must be accepted");
        let mut rng = Rng::new(env("WE_FUZZ_SEED", 1) * 1000 + k as u64);
        let (mut accepted, mut slowest) = (0u64, Duration::ZERO);
        for n in 0..cases {
            let input = mutate(seed, &mut rng);
            let start = Instant::now();
            match catch_unwind(AssertUnwindSafe(|| case(name, &input))) {
                Ok(ok) => accepted += u64::from(ok),
                Err(_) => panic!("{name} case {n} panicked; input = {input:02X?}"),
            }
            slowest = slowest.max(start.elapsed());
        }
        println!("{name}: {cases} cases, {accepted} accepted, slowest {slowest:?}");
    }
}

/// A document holding `bytes` as an image box, as if read from a damaged file.
fn document_with_image(bytes: &[u8]) -> Document {
    let mut doc = Document::new();
    doc.insert_str("before");
    let pid = doc.add_graphics_data_packet_public(bytes);
    doc.insert_token(Token::RawVariable(RawVariableFunction::graphics_box_code(
        &GraphicsBoxDef::default(),
        pid,
        0,
    )));
    doc.insert_str("after");
    doc
}

#[test]
fn mutated_images_never_panic_and_never_stop_the_document() {
    run(image_seeds(), 120, |_, bytes| {
        let decoded = decode_graphic(bytes);
        // Exporting a maximum-size raster as hex text is slow and not what is tested here.
        if decoded.as_ref().map_or(0, raster_bytes) <= 1 << 20 {
            let doc = document_with_image(bytes);
            let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
            assert_eq!(layout.pages.iter().map(|p| p.graphics_boxes.len()).sum::<usize>(), 1);
            assert!(!export_pdf(&layout.pages[0]).is_empty());
        }
        decoded.is_ok()
    });
}

fn raster_bytes(graphic: &DecodedGraphic) -> usize {
    match graphic {
        DecodedGraphic::Raster(r) => r.rgba.len(),
        DecodedGraphic::Vector(v) => v
            .primitives
            .iter()
            .map(|p| match p {
                VectorPrimitive::Raster { raster, .. } => raster.rgba.len(),
                _ => 0,
            })
            .sum(),
    }
}

#[test]
fn mutated_foreign_documents_never_panic() {
    run(document_seeds(), 200, |name, bytes| {
        let format = match name {
            "ole2" | "ole2-mini" => DocumentFormat::WpdOle2,
            "wp5" | "wp5-plain" => DocumentFormat::Wp51,
            "wp42" => DocumentFormat::Wp42,
            "rtf" | "rtf-export" => DocumentFormat::Rtf,
            _ => DocumentFormat::Html,
        };
        import_document(bytes, Some(format), None, Some("KEY")).is_ok()
    });
}

fn seed(name: &str) -> Vec<u8> {
    let all = image_seeds().into_iter().chain(document_seeds());
    all.into_iter().find(|(n, _)| *n == name).unwrap().1
}

/// release-7: the scan header's Huffman selectors indexed a 4-entry array unchecked.
#[test]
fn jpeg_with_out_of_range_huffman_selector_is_rejected() {
    let good = seed("jpeg");
    let sos = good.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
    for selector in [0x70, 0x07, 0x44, 0xFF] {
        let mut bad = good.clone();
        bad[sos + 6] = selector;
        assert!(decode_jpeg(&bad).is_err(), "selector {selector:#x}");
        let layout = layout_document_pages(
            &document_with_image(&bad),
            &FallbackMetrics,
            &LayoutOptions::default(),
        );
        assert_eq!(layout.pages[0].graphics_boxes.len(), 1, "placeholder box is kept");
    }
}

/// release-8: a tag count of up to 4 billion was read in full, past the end of the file.
#[test]
fn tiff_with_huge_counts_reads_only_what_the_file_holds() {
    let good = seed("tiff-raw");
    let expected = decode_tiff(&good).unwrap();
    let ifd = u32::from_le_bytes(good[4..8].try_into().unwrap()) as usize;
    let entries = good[ifd] as usize;
    for e in 0..entries {
        let mut bad = good.clone();
        let count_at = ifd + 2 + e * 12 + 4;
        bad[count_at..count_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        // The value is now an out-of-line offset, so most tags become wrong; none may exhaust memory.
        if let Ok(r) = decode_tiff(&bad) {
            assert!(r.rgba.len() <= 1 << 26);
        }
    }
    // Same entry repeated for every tag slot must not multiply the work either.
    let many = tiff(&[7; 64], &vec![(273, 4, u32::MAX, 0); 5_000]);
    assert!(decode_tiff(&many).is_err());
    assert_eq!(decode_tiff(&good).unwrap(), expected);
}

#[test]
fn tiff_with_huge_samples_per_pixel_or_overlapping_strips_is_bounded() {
    let base = [(256, 4, 1, 4096), (257, 4, 1, 4096), (262, 3, 1, 1), (273, 4, 1, 8)];
    let spp = tiff(&[0; 64], &[&base[..], &[(277, 4, 1, u32::MAX)]].concat());
    assert!(decode_tiff(&spp).is_err());
    let rps = tiff(&[8, 0, 0, 0, 8, 0, 0, 0, 8, 0, 0, 0], &[
        (256, 4, 1, 2), (257, 4, 1, 2), (262, 3, 1, 1), (273, 4, 3, 8), (278, 4, 1, u32::MAX),
    ]);
    assert!(decode_tiff(&rps).is_ok());
}

#[test]
fn many_tiny_wpg_bitmaps_share_one_raster_budget() {
    let record = (0x0B, wpg1_bitmap_body(4096, 4096, 8, &[]));
    let g = decode_wpg1(&wpg1(&vec![record; 200])).unwrap();
    assert_eq!(g.primitives.len(), 1);
}

#[test]
fn extreme_wpg_and_eps_coordinates_are_clamped() {
    let mut scene = malformed::vector_scene();
    scene.primitives.push(VectorPrimitive::Rect {
        x: i32::MAX, y: i32::MAX, w: i32::MAX, h: i32::MAX, radius_wpu: i32::MAX, fill_rgb: Some([1; 3]),
        stroke_rgb: Some([1; 3]), stroke_wpu: 9,
    });
    scene.primitives.push(VectorPrimitive::Arc {
        cx: i32::MIN, cy: i32::MAX, rx: i32::MIN, ry: i32::MIN, start_deg10: i32::MIN,
        end_deg10: i32::MAX, pie: true, fill_rgb: None, stroke_rgb: Some([1; 3]), stroke_wpu: 9,
    });
    let doc = document_with_image(&encode_wpg2(&scene));
    let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    assert!(!export_pdf(&layout.pages[0]).is_empty());

    let eps = b"%!PS\n%%BoundingBox: -99999999999 -99999999999 99999999999 99999999999\n\
        9e 9223372036854775 9223372036854775 scale 9223372036854775 9223372036854775 scale\n\
        9223372036854775 9223372036854775 translate 9223372036854775 9223372036854775 translate\n\
        9223372036854775 9223372036854775 moveto 9223372036854775 9223372036854775 rlineto\n\
        1 1 9223372036854775 -9223372036854775 9223372036854775 arc stroke\n\
        9223372036854775 9223372036854775 9223372036854775 9223372036854775 rectfill\n";
    assert!(decode_eps(eps).is_ok());
}

#[test]
fn bmp_with_huge_header_size_is_rejected() {
    let mut b = bmp(24, 0, 4, 4, &[0; 48]);
    b[14..18].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(decode_graphic(&b).is_err());
}

#[test]
fn deeply_nested_equations_do_not_exhaust_the_stack() {
    let n = 200_000;
    let sources = [
        "{".repeat(n), "sqrt ".repeat(n), "left ( ".repeat(n), "a over ".repeat(n), "a^".repeat(n),
        "matrix{".repeat(n), "x_{".repeat(n),
    ];
    for src in sources {
        let _ = parse_equation(&src);
        let eq = layout_equation_wpu(&src, &FontStyle::default(), &FallbackMetrics);
        assert!(eq.width_wpu >= 120);
    }
}

#[test]
fn box_geometry_from_a_file_is_clamped_before_layout() {
    for v in [i32::MAX, i32::MIN] {
        let def = GraphicsBoxDef {
            x_offset_wpu: v, y_offset_wpu: v, width_wpu: v, height_wpu: v, outside_space_wpu: v,
            inside_pad_wpu: v, ..GraphicsBoxDef::default()
        };
        let mut doc = Document::new();
        let pid = doc.add_graphics_data_packet_public(b"not an image");
        doc.insert_token(Token::RawVariable(RawVariableFunction::graphics_box_code(&def, pid, 0)));
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        assert!(!layout.pages.is_empty());
    }
}

#[test]
fn ole2_reads_mini_streams_and_rejects_loops_and_false_sizes() {
    let wpd = Document::new().to_wpd_bytes();
    let mini = ole2_with_mini_stream(&wpd);
    assert_eq!(extract_ole2_wpd_stream(&mini).unwrap(), wpd);

    // A stream size of nearly 4 GiB below the mini-stream cutoff used to be allocated up front.
    let mut huge = mini.clone();
    huge[56..60].copy_from_slice(&u32::MAX.to_le_bytes());
    huge[1024 + 128 + 120..][..4].copy_from_slice(&(u32::MAX - 1).to_le_bytes());
    assert_eq!(extract_ole2_wpd_stream(&huge).unwrap()[..wpd.len()], wpd[..]);

    // DIFAT, FAT and mini-FAT chains that point back at themselves.
    let mut difat = wrap_ole2_wpd_stream(&wpd);
    difat[68..72].copy_from_slice(&0u32.to_le_bytes());
    difat[72..76].copy_from_slice(&u32::MAX.to_le_bytes());
    difat[44..48].copy_from_slice(&u32::MAX.to_le_bytes());
    difat[512..1024].fill(0);
    assert!(extract_ole2_wpd_stream(&difat).is_err());
    let mut dir_loop = mini.clone();
    dir_loop[512 + 4..512 + 8].copy_from_slice(&1u32.to_le_bytes());
    assert!(extract_ole2_wpd_stream(&dir_loop).is_err());
    let mut mini_loop = huge;
    mini_loop[1536..1540].copy_from_slice(&0u32.to_le_bytes());
    assert!(extract_ole2_wpd_stream(&mini_loop).is_err());
}

/// A `<` with no later `>` made the HTML tokenizer loop forever.
#[test]
fn html_unclosed_angle_bracket_is_text() {
    assert_eq!(import_html(b"<p>1 < 2").plain_text(), "1 < 2");
    assert_eq!(import_html(b"a <b").plain_text(), "a <b");
    assert_eq!(import_html(b"<<").plain_text(), "<<");
    // Linear time: this would take hours if every `<` searched for a `>`.
    assert_eq!(import_html(&b"<".repeat(300_000)).plain_text().len(), 300_000);
}

#[test]
fn html_css_with_multibyte_color_or_nan_size_is_ignored() {
    let html = "<p style='color:#\u{e9}\u{e9}\u{e9}; color:#a\u{e9}bcd; font-size:nanpt'>ok</p>";
    let doc = import_html(html.as_bytes());
    assert_eq!(doc.plain_text().trim(), "ok");
    assert!(!doc.reveal_codes_string().contains("Font Size"), "{}", doc.reveal_codes_string());
}

#[test]
fn rtf_extreme_parameters_do_not_overflow() {
    for v in ["9223372036854775807", "-9223372036854775807"] {
        let words = ["fs", "margl", "margr", "margt", "margb", "paperw", "paperh", "sl", "uc", "u", "f", "cf"];
        let body: String = words.iter().map(|w| format!("\\{w}{v} ")).collect();
        let doc = import_rtf(format!("{{\\rtf1 {body}?????????ok}}").as_bytes()).unwrap();
        assert!(doc.plain_text().contains("ok"));
    }
}

/// One wide row among many short ones would pad to `rows * cols` cells.
#[test]
fn ragged_tables_keep_their_text_without_multiplying_memory() {
    let n = 20_000;
    let rtf = format!(
        "{{\\rtf1 \\trowd first\\cell {}last\\cell\\row {}\\pard end}}",
        "\\cell ".repeat(n),
        "\\trowd x\\cell\\row ".repeat(n)
    );
    let doc = import_rtf(rtf.as_bytes()).unwrap();
    assert!(doc.tokens().len() < 200_000);
    let text = doc.plain_text();
    assert!(text.contains("first") && text.contains("last") && text.contains("end"));

    let html = format!(
        "<table><tr>{}</tr>{}</table>end",
        "<td colspan=255>w</td>".repeat(500),
        "<tr><td>x</td></tr>".repeat(n)
    );
    let doc = import_html(html.as_bytes());
    assert!(doc.tokens().len() < 200_000);
    assert_eq!(doc.plain_text().matches('w').count(), 500);
}

/// A copy of a .docx file with its parts stored as they are, so that changed bytes reach the XML.
fn stored_zip(bytes: &[u8]) -> Vec<u8> {
    use wp_core::exchange::zip::{Archive, Writer};
    let zip = Archive::open(bytes).expect("a zip file");
    let mut out = Writer::stored();
    let names: Vec<String> = zip.names().map(str::to_string).collect();
    for n in names {
        out.add(&n, &zip.file(&n).expect("a part"));
    }
    out.finish()
}

#[test]
fn mutated_word_files_and_others_never_panic() {
    let at = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/exchange/rich.");
    let file = |e: &str| std::fs::read(format!("{at}{e}")).expect("fixture");
    let wordstar = b".he Title #\x0D\x0A.lm 5\x0D\x0A\x02Bol\xE4\x02 \x13tex\xF4\x13 sof\xF4\x8D\x0Alin\xE5\xA0\xA0her\xE5\x0D\x0A\
        \x1D\x10\0\x03\x01\0\0\0Note.\x10\0\x1Dx\x1B\x82\x1C end\x0D\x0A.pa\x0D\x0A\x1A";
    let seeds = vec![
        ("doc", file("doc")),
        ("docx", stored_zip(&file("docx"))),
        ("docx-packed", file("docx")),
        ("rtf", file("rtf")),
        ("html", file("html")),
        ("ws", wordstar.to_vec()),
        ("csv", b"\"a\",\"b\"\"c\"\n1,\"two\nlines\"\n".to_vec()),
    ];
    run(seeds, 150, |name, bytes| {
        let format = DocumentFormat::from_name(name.split('-').next().unwrap());
        let Ok((doc, _)) = import_document(bytes, format, None, None) else { return false };
        for to in ["docx", "rtf", "html", "wp51", "wp50", "wp42", "ascii", "csv"] {
            let to = DocumentFormat::from_name(to).unwrap();
            assert!(wp_core::export_document(&doc, to, None).is_ok(), "{to:?}");
        }
        true
    });
}

/// Documents with each kind of WP's graphics.
fn graphics_documents() -> Vec<(&'static str, Vec<u8>)> {
    use wp_core::draw_object::ShapeKind;
    use wp_core::graphics_styles::BoxLooks;
    let make = |fill: fn(&mut Document)| {
        let mut doc = Document::new();
        doc.insert_str("Text ");
        fill(&mut doc);
        doc.to_wpd_bytes()
    };
    let shapes = make(|doc| {
        for (i, kind) in ShapeKind::ALL.into_iter().enumerate() {
            let y = 1300 + 800 * i as i32;
            doc.insert_shape(kind, &[[1500, y], [2500, y + 300], [3000, y + 600]]);
        }
    });
    let chart = make(|doc| {
        let grid = [["", "a", "b"], ["x", "1", "2.5"], ["y", "-3", "40"]].map(|r| r.map(String::from).to_vec());
        for kind in [wp_core::ChartType::Bar, wp_core::ChartType::Pie, wp_core::ChartType::Line] {
            let at = doc.insert_box_named("Image").unwrap();
            let chart = wp_core::ChartSpec::from_table_grid(kind, "Title", &grid);
            doc.set_box_picture(at, Some(&chart.to_wpg2_bytes()));
            doc.change_box(at, |b| (b.turn, b.contrast, b.caption_turns) = (30 << 16, 9000, 1));
            doc.set_box_caption(at, "Caption");
        }
    });
    let styles = make(|doc| {
        let mut border = doc.border_style_look("Thin Thick 1").or_else(|| doc.border_style_look("Double")).unwrap();
        (border.radius, border.shadow) = (200, (2, 90, [9, 9, 9]));
        doc.save_border_style("Mine", &border);
        let at = doc.insert_box_named("Text Box").unwrap();
        doc.set_part_text(at, "Words");
        doc.set_box_looks(at, &BoxLooks { border: Some("Mine".into()), fill: Some("Waves".into()), fill_colors: None });
        doc.insert_bar_code("12345");
        let at = doc.insert_box_named("Inline Equation").unwrap();
        doc.set_part_text(at, "{a OVER b}^2 + SUM FROM i TO n LEFT ( STACK {a # b} RIGHT )");
    });
    vec![("shapes", shapes), ("chart", chart), ("styles", styles)]
}

/// Lay a document out, then change and delete what it has of graphics.
fn show_and_change(bytes: &[u8]) -> bool {
    use wp_core::graphics_styles::StyleSort;
    let Ok(mut doc) = Document::from_wpd_bytes(bytes) else { return false };
    let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    layout.pages.iter().take(3).for_each(|p| _ = export_pdf(p));
    let boxes: Vec<usize> = (0..doc.tokens().len()).filter(|&i| doc.box_at(i).is_some()).collect();
    for at in boxes {
        let (chart, drawing) = (doc.box_chart(at), doc.box_drawing(at));
        doc.change_box(at, |b| b.change_shape(|s| s.size.0 = s.size.0.wrapping_add(50)));
        doc.change_box(at, |b| b.h_offset = b.h_offset.wrapping_add(100));
        if let Some(chart) = chart {
            doc.set_box_picture(at, Some(&chart.to_wpg2_bytes()));
        } else if let Some(drawing) = drawing {
            doc.set_box_picture(at, Some(&drawing.to_wpg2_bytes()));
        }
        doc.move_layer(at, wp_core::draw_object::LayerMove::Back);
    }
    for name in doc.graphics_style_names(StyleSort::Box) {
        if let Some(look) = doc.box_style_look(&name) {
            doc.save_box_style(&name, &look);
        }
    }
    for sort in StyleSort::ALL {
        for name in doc.graphics_style_names(sort) {
            if doc.is_own_graphics_style(sort, &name) {
                doc.delete_graphics_style(sort, &name);
            }
        }
    }
    layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    Document::from_wpd_bytes(&doc.to_wpd_bytes()).is_ok()
}

#[test]
fn mutated_documents_with_graphics_can_be_shown_and_changed() {
    run(graphics_documents(), 40, |_, bytes| show_and_change(bytes));
}

/// The same with an index that is whole, so that the damage reaches the codes and packets.
#[test]
fn damaged_graphics_packets_can_be_shown_and_changed() {
    let mut rng = Rng::new(env("WE_FUZZ_SEED", 1));
    for (name, seed) in graphics_documents() {
        let index = usize::from(u16::from_le_bytes([seed[14], seed[15]]));
        let packets = index + 14 * usize::from(u16::from_le_bytes([seed[index + 2], seed[index + 3]]));
        for n in 0..env("WE_FUZZ_CASES", 60) {
            let mut bytes = seed.clone();
            for _ in 0..rng.below(6) + 1 {
                let at = packets + rng.below(seed.len() - packets);
                bytes[at] = match rng.below(4) {
                    0 => 0,
                    1 => 0xFF,
                    2 => bytes[at] ^ 1 << rng.below(8),
                    _ => rng.below(256) as u8,
                };
            }
            let changed: Vec<_> = (0..seed.len()).filter(|&i| seed[i] != bytes[i]).map(|i| (i, bytes[i])).collect();
            let done = catch_unwind(AssertUnwindSafe(|| show_and_change(&bytes)));
            assert!(done.is_ok(), "{name} case {n} panicked; changed bytes: {changed:?}");
        }
    }
}

#[test]
fn equations_of_any_words_are_set_or_refused() {
    use wp_core::equation::{set_equation, ACCENTS, COMMANDS, LARGE};
    let mut words: Vec<&str> = COMMANDS.to_vec();
    words.extend(LARGE.iter().map(|l| l.0).chain(ACCENTS.iter().map(|a| a.0)));
    words.extend(["a", "b", "12", "900", "-", "(", ")", "^", "_", "alpha", "'", "{", "}", "{", "}", "ö", "\u{2192}"]);
    let mut rng = Rng::new(env("WE_FUZZ_SEED", 1));
    for size_50pt in [50, 600, 36_000] {
        for _ in 0..env("WE_FUZZ_CASES", 400) * 10 {
            let source: Vec<&str> = (0..rng.below(40) + 1).map(|_| words[rng.below(words.len())]).collect();
            let source = source.join(" ");
            let style = FontStyle { size_50pt, ..FontStyle::default() };
            if set_equation(&source, &style, &FallbackMetrics).is_ok() {
                layout_equation_wpu(&source, &style, &FallbackMetrics);
            }
        }
    }
}
