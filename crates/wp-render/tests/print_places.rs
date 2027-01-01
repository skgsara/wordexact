//! Letters in print with the fonts that come with the project, as in WP 8.1's print.

use wp_core::{
    layout_document_pages, Attribute, Document, FontLineMetrics, FontMetricsProvider, FontStyle, Justification, LayoutOptions,
    OutputDevice,
};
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

/// `doc` with the descriptor of `Times New` as a printer driver wrote it: 24 bytes before the length and the name.
fn with_printer_font(doc: &Document) -> Document {
    let mut bytes = doc.to_wpd_bytes();
    let name: Vec<u8> = "Times New".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let hex = "1b00f41a5c121a0900001109000000600018110000102400";
    let places: Vec<usize> = (24..bytes.len() - name.len()).filter(|&i| bytes[i..].starts_with(&name)).collect();
    for at in places {
        for i in 0..22 {
            bytes[at - 24 + i] = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
        }
    }
    Document::from_wpd_bytes(&bytes).unwrap()
}

/// The fonts without the letters of the window.
struct LayoutOnly<'a>(&'a dyn FontMetricsProvider);

impl FontMetricsProvider for LayoutOnly<'_> {
    fn char_width_em(&self, style: &FontStyle, ch: char) -> i32 {
        self.0.char_width_em(style, ch)
    }
    fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32 {
        self.0.char_advance_wpu(style, ch)
    }
    fn kern_wpu(&self, style: &FontStyle, left: char, right: char) -> i32 {
        self.0.kern_wpu(style, left, right)
    }
    fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics {
        self.0.line_metrics_wpu(style)
    }
    fn is_fixed_pitch(&self, style: &FontStyle) -> bool {
        self.0.is_fixed_pitch(style)
    }
}

/// The position WP shows for a caret is that of the layout, in every kind of line.
#[test]
fn positions_shown_are_those_of_the_layout() {
    let mut doc = Document::new();
    doc.insert_font_face("Times New", Some(600));
    for just in [Justification::Left, Justification::Center, Justification::Right, Justification::Full, Justification::All] {
        doc.insert_justification(just);
        doc.insert_str(&"Three TREES Fell Over A Road Where MINERS WORKED ".repeat(6));
        doc.insert_str("\n");
        doc.insert_token(wp_core::Token::Tab);
        doc.insert_str("UNSPACED\n");
        doc.insert_token(wp_core::Token::Tab);
        doc.insert_str("After A TAB ");
        doc.insert_token(wp_core::Token::Tab);
        doc.insert_str(&"WORDS Too Many For A Line ".repeat(5));
        doc.insert_str("\n");
    }
    let doc = with_printer_font(&doc);
    let renderer = PageRenderer::new();
    let options = LayoutOptions::default();
    let window = layout_document_pages(&doc, renderer.catalog(), &options);
    let layout = layout_document_pages(&doc, &LayoutOnly(renderer.catalog()), &options);
    let (mut same, mut moved) = (0, 0);
    for (a, b) in window.pages[0].lines.iter().zip(&layout.pages[0].lines) {
        assert_eq!((a.start_token, a.end_token, &a.tab_ends), (b.start_token, b.end_token, &b.tab_ends));
        for (g, plain) in a.glyphs.iter().zip(&b.glyphs) {
            assert_eq!(a.position_wpu(g.token_index), Some(plain.x_wpu), "{}", a.text());
            same += 1;
            moved += usize::from(g.x_wpu != plain.x_wpu);
        }
    }
    assert!(same > 1500 && moved > 1000, "{same} {moved}");
}

/// WP ends lines by the widths of the printer's font. Its window draws the letters of another one, each as wide
/// as that one has it, and the position in the application bar is that of the layout. Live, 12 point: 20
/// `T` are 2520 WPU by the cursor and 2440 on the screen; flush right they end at the margin.
#[test]
fn the_window_draws_printer_fonts_with_letters_of_its_own() {
    let mut doc = Document::new();
    doc.insert_font_face("Times New", Some(600));
    doc.insert_str(&"T".repeat(20));
    doc.insert_str("\n");
    doc.insert_justification(Justification::Right);
    doc.insert_str(&"T".repeat(20));
    let doc = with_printer_font(&doc);
    let renderer = PageRenderer::new();
    let lay = |device| layout_document_pages(&doc, renderer.catalog(), &LayoutOptions { device, ..LayoutOptions::default() });
    let window = lay(OutputDevice::Screen);
    let lines: Vec<_> = window.pages[0].lines.iter().filter(|l| l.glyphs.len() == 20).collect();
    let (left, right) = (lines[0], lines[1]);
    assert_eq!((left.glyphs[0].style.family.as_str(), left.glyphs[0].style.family.screen()), ("Printer Times", Some("Roman-WP")));
    assert_eq!(left.glyphs[19].x_wpu, 1200 + 19 * 122);
    assert_eq!(left.position_wpu(left.glyphs[19].token_index), Some(1200 + 19 * 126));
    assert_eq!(left.position_wpu(usize::MAX), Some(1200 + 20 * 126));
    assert_eq!((right.glyphs[0].x_wpu, right.glyphs[19].x_wpu + 122), (9000 - 20 * 122, 9000));
    // Print has nothing of it.
    let print = lay(OutputDevice::Printer);
    assert!(print.pages[0].lines.iter().all(|l| l.position_wpu(0).is_none()));
}

/// In a PostScript printer's fonts each style has a baseline of its own, so that a line which mixes them is
/// higher. Distances of the baselines in WP's print at 12 point: Times, its italic, both mixed, again;
/// bold italic; Helvetica and its bold.
#[test]
fn lines_that_mix_styles_of_a_postscript_printer_are_higher() {
    let rows = |family: &str, rows: &[&[Option<Attribute>]]| {
        let mut doc = Document::new();
        doc.insert_font_face(family, Some(600));
        for row in rows {
            for attr in *row {
                let _ = attr.map(|a| doc.toggle_attribute(a));
                doc.insert_str("xx");
                let _ = attr.map(|a| doc.toggle_attribute(a));
            }
            doc.insert_str("\n");
        }
        let renderer = PageRenderer::new();
        let options = LayoutOptions { device: OutputDevice::PostScriptPrinter, ..LayoutOptions::default() };
        let layout = layout_document_pages(&doc, renderer.catalog(), &options);
        let y: Vec<i32> = layout.pages[0].lines.iter().take(rows.len()).map(|l| l.baseline_y_wpu).collect();
        y.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>()
    };
    let (plain, italic, bold): (&[_], &[_], &[_]) = (&[None], &[Some(Attribute::Italic)], &[Some(Attribute::Bold)]);
    let (with_italic, with_bold): (&[_], &[_]) = (&[Some(Attribute::Italic), None], &[Some(Attribute::Bold), None]);
    assert_eq!(rows("Printer Times", &[plain, italic, italic, with_italic, with_italic, plain]), [226, 224, 224, 226, 224]);
    assert_eq!(rows("Printer Times", &[plain, bold, with_bold, with_bold, plain]), [224; 4]);
    assert_eq!(rows("Printer Univers", &[plain, bold, bold, with_bold, with_bold, plain]), [226, 224, 224, 226, 224]);
}
