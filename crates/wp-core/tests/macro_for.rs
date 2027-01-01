//! `For` as WP 8.1's own macros use it, and `ForNext`.

use wp_core::{execute_macro, Document, HeadlessMacroHost};

fn text_of(source: &str) -> String {
    let mut doc = Document::new();
    let mut host = HeadlessMacroHost::new(&mut doc);
    execute_macro(source, &mut host, 1000).unwrap();
    doc.plain_text()
}

/// The third value is a condition and the fourth the next value of the variable.
#[test]
fn for_repeats_while_its_condition_holds() {
    assert_eq!(text_of("For (i; 1; i <= 3; i + 1)\nType (i)\nEndFor\n"), "123");
    assert_eq!(text_of("For (i; 6; i > 0; i - 2)\nType (i)\nEndFor\n"), "642");
    assert_eq!(text_of("For (i; 5; i <= 3; i + 1)\nType (i)\nEndFor\nType (\"end\")\n"), "end");
}

#[test]
fn fornext_counts_to_its_end() {
    assert_eq!(text_of("ForNext (i; 1; 3)\nType (i)\nEndFor\n"), "123");
    assert_eq!(text_of("ForNext (i; 1; 7; 3)\nType (i)\nEndFor\n"), "147");
}
