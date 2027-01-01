//! Letters in print with the fonts that come with the project, as in WP 8.1's print.

use wp_core::{layout_document_pages, Attribute, Document, LayoutOptions, OutputDevice};
use wp_render::PageRenderer;

/// Superscript stands 311, 366 and 304 WPU above the baseline at 48 point and subscript 169, 199 and 165
/// below it: the share of the size depends on the face.
#[test]
fn superscript_is_raised_by_a_share_that_depends_on_the_face() {
    let renderer = PageRenderer::new();
    for (face, up, down) in [("Roman-WP", 312, 169), ("Helve-WP", 366, 199), ("Courier-WP", 304, 165)] {
        let mut doc = Document::new();
        doc.insert_font_face(face, Some(2400));
        doc.insert_str("a");
        for (attr, text) in [(Attribute::Superscript, "b"), (Attribute::Subscript, "c")] {
            doc.toggle_attribute(attr);
            doc.insert_str(text);
            doc.toggle_attribute(attr);
        }
        let options = LayoutOptions { device: OutputDevice::Printer, ..LayoutOptions::default() };
        let layout = layout_document_pages(&doc, renderer.catalog(), &options);
        let y: Vec<i32> = layout.pages[0].lines[0].glyphs.iter().map(|g| g.baseline_y_wpu).collect();
        assert!((y[0] - y[1] - up).abs() <= 1 && (y[2] - y[0] - down).abs() <= 1, "{face}: {y:?}");
    }
}

/// Places in the window and in a print after it, on a thread of its own.
fn baselines(devices: &'static [OutputDevice]) -> Option<i32> {
    let work = move || {
        let mut doc = Document::new();
        doc.insert_font_face("Printer Times Bold Italic", Some(2400));
        doc.insert_str("text");
        let renderer = PageRenderer::new();
        let lay = |device| layout_document_pages(&doc, renderer.catalog(), &LayoutOptions { device, ..LayoutOptions::default() });
        devices.iter().map(|&device| lay(device).pages[0].lines[0].baseline_y_wpu).last()
    };
    std::thread::spawn(work).join().ok()?
}

/// The depth of bold italic text was kept by its style alone, so a print took over that of the window.
#[test]
fn a_print_after_the_window_is_like_a_print_alone() {
    use OutputDevice::{PostScriptPrinter, Screen};
    let alone = baselines(&[PostScriptPrinter]);
    assert!(alone.is_some());
    assert_eq!(baselines(&[Screen, PostScriptPrinter]), alone);
    assert_eq!(baselines(&[PostScriptPrinter, Screen]), baselines(&[Screen]));
}
