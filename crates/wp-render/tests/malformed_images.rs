//! Drawing a document that holds a malformed image must never panic.
//!
//! `WE_FUZZ_CASES` / `WE_FUZZ_SEED` lengthen or vary the run; `WE_FUZZ_DIR` adds real files as seeds.

#[path = "../../wp-core/tests/support/malformed.rs"]
#[allow(dead_code)]
mod malformed;

use malformed::{image_seeds, mutate, vector_scene, Rng};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};
use wp_core::{encode_wpg2, Document, GraphicsBoxDef, RawVariableFunction, Token, VectorPrimitive};
use wp_render::{PageRenderer, RenderConfig};

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn document_with_image(bytes: &[u8]) -> Document {
    let mut doc = Document::new();
    let pid = doc.add_graphics_data_packet_public(bytes);
    let def = GraphicsBoxDef::default();
    doc.insert_token(Token::RawVariable(RawVariableFunction::graphics_box_code(&def, pid, 0)));
    doc.insert_str("after");
    doc
}

fn config() -> RenderConfig {
    RenderConfig { width_px: 400, height_px: 300, ..RenderConfig::default() }
}

#[test]
fn documents_with_mutated_images_always_render() {
    let mut seeds: Vec<(String, Vec<u8>)> =
        image_seeds().into_iter().map(|(n, b)| (n.to_string(), b)).collect();
    if let Some(dir) = env("WE_FUZZ_DIR") {
        let mut paths: Vec<_> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_file()).collect();
        paths.sort();
        seeds.extend(paths.iter().map(|p| (p.display().to_string(), std::fs::read(p).unwrap())));
    }
    let cases = env("WE_FUZZ_CASES").map_or(40, |v| v.parse().unwrap());
    let base = env("WE_FUZZ_SEED").map_or(7, |v| v.parse::<u64>().unwrap());
    let renderer = PageRenderer::with_font_dirs(&[]);
    let mut slowest = (Duration::ZERO, String::new());
    for (k, (name, seed)) in seeds.iter().enumerate() {
        let mut rng = Rng::new(base * 100_000 + k as u64);
        for n in 0..cases {
            let input = mutate(seed, &mut rng);
            let start = Instant::now();
            let drawn = catch_unwind(AssertUnwindSafe(|| {
                renderer.render(&document_with_image(&input), &config())
            }));
            assert!(drawn.is_ok(), "{name} case {n} panicked; input = {input:02X?}");
            slowest = slowest.max((start.elapsed(), format!("{name} case {n}")));
        }
    }
    println!("{} seeds x {cases} cases, slowest {slowest:?}", seeds.len());
}

#[test]
fn extreme_vector_coordinates_render_without_overflow() {
    let mut scene = vector_scene();
    scene.width_wpu = 1;
    let fill_rgb = Some([1; 3]);
    // As far out as `encode_wpg2` itself can write.
    const FAR: i32 = 1_000_000_000;
    for (a, b) in [(FAR, -FAR), (-FAR, FAR), (FAR, FAR)] {
        let stroke_rgb = Some([2; 3]);
        scene.primitives.extend([
            VectorPrimitive::Line { x0: a, y0: b, x1: b, y1: a, stroke_rgb: [0; 3], stroke_wpu: a, dashed: true },
            VectorPrimitive::Rect { x: a, y: b, w: a, h: a, radius_wpu: a, fill_rgb, stroke_rgb, stroke_wpu: a },
            VectorPrimitive::Rect { x: a, y: b, w: a, h: a, radius_wpu: 0, fill_rgb, stroke_rgb, stroke_wpu: a },
            VectorPrimitive::Ellipse { cx: a, cy: b, rx: a, ry: b, fill_rgb, stroke_rgb, stroke_wpu: 1 },
            VectorPrimitive::Arc {
                cx: a, cy: b, rx: b, ry: a, start_deg10: a, end_deg10: b, pie: true, fill_rgb, stroke_rgb,
                stroke_wpu: 1,
            },
            VectorPrimitive::Polygon {
                points: vec![[a, b], [b, a], [a, a]], closed: true, fill_rgb, stroke_rgb, stroke_wpu: 1,
            },
            VectorPrimitive::PolyCurve {
                start: [a, b], segments: vec![[a, b, b, a, a, a]], closed: true, fill_rgb, stroke_rgb, stroke_wpu: 1,
            },
            VectorPrimitive::Text { x: a, y: b, text: "x".into(), size_50pt: 7200, rgb: [0; 3], outline_rgb: None, bold: false },
        ]);
    }
    let doc = document_with_image(&encode_wpg2(&scene));
    PageRenderer::with_font_dirs(&[]).render(&doc, &config());
}
