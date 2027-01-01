//! `For` and `ForNext`, `Next`, `NumStr` and `StrNum`. Every expected text is what live WP 8.1 typed for the
//! same lines (2027-01-01).

use wp_core::{execute_macro, Document, HeadlessMacroHost};

fn text_of(source: &str) -> String {
    let mut doc = Document::new();
    let mut host = HeadlessMacroHost::new(&mut doc);
    execute_macro(source, &mut host, 1000).unwrap();
    doc.plain_text()
}

/// The loop, and the value the variable has after it.
fn turns(head: &str) -> String {
    text_of(&format!("{head}\nType (NumStr (i; 0) + \" \")\nEndFor\nType (\"after=\" + NumStr (i; 0))\n"))
}

/// The third value is a condition and the fourth the next value of the variable.
#[test]
fn for_repeats_while_its_condition_holds() {
    assert_eq!(turns("For (i; 1; i <= 3; i + 1)"), "1 2 3 after=4");
    assert_eq!(turns("For (i; 1; i <= 10; i * 2)"), "1 2 4 8 after=16");
    assert_eq!(turns("For (i; 1; (i <= 3) And (i <> 3); i + 1)"), "1 2 after=3");
    assert_eq!(turns("For (i; 1; Not (i > 2); i + 1)"), "1 2 after=3");
    assert_eq!(turns("For (i; 5; i <= 3; i + 1)"), "after=5");
    let flag = "flag := True\nFor (i; 1; flag; i + 1)\nType (i)\nIf (i = 3)\nflag := False\nEndIf\nEndFor\n";
    assert_eq!(text_of(flag), "123");
}

#[test]
fn fornext_counts_past_its_end() {
    assert_eq!(turns("ForNext (i; 1; 3)"), "1 2 3 after=4");
    assert_eq!(turns("ForNext (i; 1; 7; 3)"), "1 4 7 after=10");
    assert_eq!(turns("ForNext (i; 5; 1)"), "5 4 3 2 1 after=0");
    assert_eq!(turns("ForNext (i; 3; 3)"), "3 after=2");
    assert_eq!(turns("ForNext (i; 5; 1; 1)"), "after=5");
    assert_eq!(turns("ForNext (i; 1; 5; -2)"), "after=1");
}

/// The body may change the variable, the end and the step.
#[test]
fn the_body_has_a_say_in_the_loop() {
    let body = |change: &str, head: &str| {
        text_of(&format!("{head}\nType (NumStr (i; 0) + \" \")\n{change}\nEndFor\nType (i)\n"))
    };
    assert_eq!(body("i := i + 2", "For (i; 1; i <= 9; i + 1)"), "1 4 7 10");
    assert_eq!(body("i := i + 2", "ForNext (i; 1; 9; 1)"), "1 4 7 10");
    assert_eq!(body("e := 9\ns := 2", "e := 5\ns := 1\nForNext (i; 1; e; s)"), "1 3 5 7 9 11");
    assert_eq!(body("If (i = 3)\ne := 9\nEndIf", "e := 1\nForNext (i; 5; e)"), "5 4 3 2");
}

#[test]
fn next_goes_on_with_the_following_turn() {
    for head in ["For (i; 1; i <= 5; i + 1)", "ForNext (i; 1; 5)"] {
        assert_eq!(text_of(&format!("{head}\nIf (i = 2)\nNext\nEndIf\nType (i)\nEndFor\n")), "1345");
    }
    let source = "n := 0\nWhile (n < 5)\nn := n + 1\nIf (n = 2)\nNext\nEndIf\nType (n)\nEndWhile\n";
    assert_eq!(text_of(source), "1345");
}

#[test]
fn strnum_gives_a_number() {
    assert_eq!(text_of("Type (StrNum (\"5\") + 1)\nType (\" \")\nType (StrNum (\"2.5\") + 1)\n"), "6 3.5");
}

#[test]
fn numstr_writes_the_decimals_asked_for() {
    for (value, text) in [
        ("2; 1", "2"),
        ("1.5 + 0.5; 1", "2.0"),
        ("1.5; 3", "1.500"),
        ("2.25; 1", "2.2"),
        ("7 / 2; 0", "4"),
        ("6 / 2; 2", "3.00"),
        ("1.5", "1.500000"),
    ] {
        assert_eq!(text_of(&format!("Type (NumStr ({value}))\n")), text, "{value}");
    }
}

/// The interpreter's own functions, which WP does not have: not a date of long ago.
#[test]
fn the_date_functions_give_the_present_date() {
    let date = text_of("Type (DateString ())\n");
    assert!(date.len() == 10 && date != "2026-01-01", "{date}");
}
