//! Places of letters in print, as WP 8.1 prints them (docs/re/09, section 1.6), and the widths of small
//! capitals.

use wp_core::*;

fn lay(doc: &Document, device: OutputDevice) -> DocumentLayout {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions { device, ..LayoutOptions::default() })
}

/// First place and end of the letters of each line.
fn sides(layout: &DocumentLayout) -> Vec<(i32, i32)> {
    let letters = |l: &LayoutLine| l.glyphs.iter().filter(|g| !g.is_space).map(|g| (g.x_wpu, g.x_wpu + g.advance_wpu)).collect::<Vec<_>>();
    layout.pages[0].lines.iter().map(letters).filter(|g| !g.is_empty()).map(|g| (g[0].0, g[g.len() - 1].1)).collect()
}

/// Letters are wider in whole dots. WP pushes the lines that have become too wide together, but not with
/// left justification: there they run over the margin.
#[test]
fn only_left_lines_run_over_the_margin() {
    for just in [Justification::Left, Justification::Center, Justification::Right, Justification::Full] {
        let mut doc = Document::new();
        doc.insert_font_size(500);
        doc.insert_justification(just);
        for n in 0..12 {
            // 79.2 WPU a letter, 80 in print: 97 to 98 letters fit.
            doc.insert_str(&"a".repeat(87 + n));
            doc.insert_str("\n");
        }
        let window = lay(&doc, OutputDevice::Screen);
        assert!(sides(&window).iter().all(|&(a, b)| a >= 1200 && b <= 9000), "{just:?}");
        let print = sides(&lay(&doc, OutputDevice::Printer));
        let most = print.iter().map(|s| s.1).max().unwrap();
        if just == Justification::Left {
            assert_eq!(most, 1200 + 98 * 80);
        } else {
            assert!(print.iter().all(|&(a, b)| a >= 1196 && b <= 9004), "{just:?} {print:?}");
        }
    }
}

/// WP's window moves text that would begin left of the paper to 348. Its print lets it run off.
#[test]
fn aligned_text_runs_off_the_paper_in_print_only() {
    for action in [codes::TabAction::CenterTab { dot_leader: false }, codes::TabAction::RightTab { dot_leader: false }] {
        let mut doc = Document::new();
        doc.insert_str("zz ");
        doc.insert_tab_action(action);
        doc.insert_str(&"overdue ".repeat(12));
        let first = |device| lay(&doc, device).pages[0].lines[0].glyphs.iter().find(|g| g.ch == 'o').unwrap().x_wpu;
        assert_eq!(first(OutputDevice::Screen), 348, "{action:?}");
        assert!(first(OutputDevice::Printer) < 0, "{action:?}");
        assert!(lay(&doc, OutputDevice::Printer).off_page_warning().is_some());
    }
}

/// Live WP 8.1 at 36 point: a space among small capitals is 160 wide instead of 200, and a line with
/// nothing else is as high as any other.
#[test]
fn small_capitals_have_narrow_spaces_and_full_lines() {
    let line = |small: bool, text: &str| {
        let mut doc = Document::new();
        doc.insert_font_size(1800);
        if small {
            doc.toggle_attribute(Attribute::SmallCaps);
        }
        doc.insert_str(text);
        lay(&doc, OutputDevice::Screen).pages[0].lines[0].clone()
    };
    assert_eq!(line(false, "A A").width_wpu - line(true, "A A").width_wpu, 40);
    assert_eq!(line(true, "aaa").line_height_wpu, line(false, "AAA").line_height_wpu);
    assert!(line(true, "aaa").width_wpu < line(false, "AAA").width_wpu);
}
