//! Faults that an independent review of the macro commands, the styles and the table functions found. What is
//! expected here was seen in live WP 8.1 (docs/re/10, 25 and 40).

use wp_core::macro_engine::{execute_macro, HeadlessMacroHost, MacroError, MacroRunResult};
use wp_core::{Document, StyleKind, Token};

fn play_on(doc: &mut Document, source: &str) -> Result<MacroRunResult, MacroError> {
    execute_macro(source, &mut HeadlessMacroHost::new(doc), 100_000)
}

fn play(source: &str) -> Document {
    let mut doc = Document::new();
    let run = play_on(&mut doc, source).unwrap();
    assert!(run.unknown_commands.is_empty(), "{:?}", run.unknown_commands);
    doc
}

/// Text, and codes as group and subgroup with the value they set.
fn codes(doc: &Document) -> String {
    let show = |t: &Token| match t {
        Token::RawVariable(v) => format!("<{:02X} {:02X}>", v.group, v.subgroup),
        Token::AttrOn(a) => format!("[{a:?}"),
        Token::AttrOff(a) => format!("{a:?}]"),
        t => t.to_plain_text().map_or(format!("{t:?}"), String::from),
    };
    doc.tokens().iter().skip(doc.min_cursor()).map(show).collect()
}

fn justifications(doc: &Document) -> Vec<u8> {
    doc.tokens().iter().filter_map(|t| if let Token::RawVariable(v) = t { v.justification_code() } else { None }).collect()
}

fn sizes(doc: &Document) -> Vec<u32> {
    doc.tokens().iter().filter_map(|t| if let Token::RawVariable(v) = t { v.font_size_50pt() } else { None }).collect()
}

fn style(name: &str, kind: &str, body: &str) -> String {
    format!("StyleCreate (\"{name}\"; {kind}Style!)\nStyleEditBegin (\"{name}\"; CurrentDoc!)\nStyleCodes ()\n{body}\nSubstructureExit ()\nStyleEditEnd (Save!)\n")
}

#[test]
fn a_style_gives_back_what_it_has_changed() {
    let doc = play(&format!("{}Type (\"a\")\nStyleOn (\"Big\")\nType (\"b\")\nStyleOff ()\nType (\"c\")", style("Big", "Character", "FontSize (20p)\nJustifyCenter ()")));
    assert_eq!(codes(&doc), "a<DD 00><D4 1B><D3 05><DD 01>b<DD 02><D4 1B><D3 05><DD 03>c");
    assert_eq!((justifications(&doc), sizes(&doc)), (vec![2, 0], vec![1000, 600]));

    // What was in force before counts, also if it is changed later.
    let source = format!("{}FontSize (14p)\nType (\"a\")\nHardReturn ()\nStyleOn (\"Big\")\nType (\"b\")\nHardReturn ()", style("Big", "Paragraph", "FontSize (20p)"));
    let mut doc = play(&source);
    assert_eq!(sizes(&doc)[..3], [700, 1000, 700]);
    play_on(&mut doc, "PosDocTop ()\nPosCharNext ()\nFontSize (16p)").unwrap();
    assert_eq!(sizes(&doc)[..4], [700, 800, 1000, 800]);
    let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
    assert_eq!(sizes(&again), sizes(&doc));

    let numbers = play(&format!("{}Type (\"a\")\nStyleOn (\"N\")\nHardReturn ()", style("N", "Paragraph", "PageNumberPosition (TopLeft!; UseDefaultValues!)")));
    let places: Vec<String> = numbers.tokens().iter().filter_map(|t| if let Token::RawVariable(v) = t { v.page_number_position().map(|p| format!("{:?}", p.0)) } else { None }).collect();
    assert_eq!(places[..2], ["TopLeft", "None"]);

    // A style that is changed afterwards.
    play_on(&mut doc, &style("Big", "Paragraph", "JustifyRight ()").split_once('\n').unwrap().1).unwrap();
    assert_eq!(justifications(&doc)[..2], [3, 0]);
}

#[test]
fn a_deleted_style_leaves_the_right_values() {
    let mut doc = play(&format!("{}Type (\"a \")\nStyleOn (\"Big\")\nType (\"b\")\nStyleOff ()\nType (\" c\")\nStyleDelete (\"Big\"; LeavingCodes!)", style("Big", "Character", "FontSize (20p)")));
    assert_eq!(codes(&doc), "a <D4 1B>b<D4 1B> c");
    assert_eq!(sizes(&doc), [1000, 600]);
    play_on(&mut doc, "PosDocBottom ()\nType (\"d\")").unwrap();
    // Two paragraphs one behind the other: nothing is ended and begun again between them.
    let doc = play(&format!("{}Type (\"a\")\nStyleOn (\"Big\")\nHardReturn ()\nType (\"b\")\nStyleDelete (\"Big\"; LeavingCodes!)", style("Big", "Paragraph", "FontSize (20p)")));
    assert_eq!(codes(&doc), "<D4 1B>a\nb<D4 1B>");
}

#[test]
fn styles_have_names_of_one_letter() {
    let source = "StyleCreate (\"A\"; CharacterStyle!)\nStyleEditBegin (\"A\"; CurrentDoc!)\nStyleDescription (\"Hello\")\nStyleEditEnd (Save!)";
    let doc = play(source);
    let doc = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
    let own = doc.own_styles();
    assert_eq!(own.iter().map(|s| (&s.name[..], s.kind)).collect::<Vec<_>>(), [("A", StyleKind::Character)]);
    let mut properties = doc.style_properties(own[0].pid).unwrap();
    assert_eq!(properties.description, "Hello");
    let mut doc = doc;
    properties.name = "x".repeat(50_000);
    assert!(doc.set_style_properties(own[0].pid, &properties));
    assert_eq!(doc.own_styles()[0].name.len(), 1000);
}

#[test]
fn enter_goes_on_with_the_linked_style() {
    let link = "StyleEditBegin (\"Cd\"; CurrentDoc!)\nStyleLinkTo (\"Ab\")\nStyleEditEnd (Save!)\n";
    let doc = play(&format!(
        "{}{}{link}Type (\"a\")\nStyleOn (\"Cd\")\nHardReturn ()\nType (\"b\")",
        style("Ab", "Paragraph", "FontSize (20p)"),
        style("Cd", "Paragraph", "JustifyCenter ()")
    ));
    assert_eq!((justifications(&doc), sizes(&doc)[0]), (vec![2, 0], 1000));
}

#[test]
fn a_new_code_takes_the_place_of_the_old_one() {
    let doc = play("LineSpacing (2.0)\nLineSpacing (1.5)\nType (\"a\")");
    let spacing: Vec<u32> = doc.tokens().iter().filter_map(|t| if let Token::RawVariable(v) = t { v.line_spacing_fp16() } else { None }).collect();
    assert_eq!(spacing, [0x1_8000], "the last one counts");
    for (source, want) in [
        ("LineSpacing (2.0)\nLineSpacing (1.0)\nType (\"a\")", "a"),
        ("MarginLeft (2.0\")\nMarginRight (2.0\")\nLineSpacing (2.0)\nMarginLeft (1.5\")\nType (\"a\")", "MarginRight(Wpu(2400))MarginLeft(Wpu(1800))<D3 01>a"),
        ("ForcePage (Odd!)\nForcePage (New!)\nType (\"a\")", "<D3 13>a"),
        ("TabAdd (2.25\"; TabRight!)\nTabDelete (1.5\")\nType (\"a\")", "<D3 04>a"),
        ("AttributeAppearanceOn (Bold!)\nJustifyCenter ()\nType (\"a\")", "[Bold<D3 05>aBold]"),
        ("BookmarkCreate (\"Ab\")\nMarginLeft (2.0\")\nJustifyCenter ()\nType (\"a\")", "<D4 25>MarginLeft(Wpu(2400))<D3 05>a"),
        ("HeaderA (Create!; AllPages!)\nType (\"h\")\nClose ()\nHeaderA (Create!; OddPages!)\nType (\"i\")\nClose ()\nType (\"a\")", "<D6 00>a"),
        // Nothing is switched off where nothing is on.
        ("Type (\"a\")\nHeaderA (Off!)\nWatermarkA (Off!)", "a"),
        ("HeaderA (Create!; AllPages!)\nType (\"h\")\nClose ()\nType (\"a\")\nHeaderA (Off!)", "a"),
        ("HeaderA (Create!; AllPages!)\nType (\"h\")\nClose ()\nType (\"a\")\nHardReturn ()\nHeaderA (Off!)", "<D6 00>a\n<D6 00>"),
    ] {
        assert_eq!(codes(&play(source)), want, "{source}");
    }
    let doc = play("HeaderA (Create!; OddPages!)\nType (\"h\")\nClose ()");
    let odd = |t: &Token| matches!(t, Token::RawVariable(v) if v.header_footer_def().is_some_and(|d| d.1 == wp_core::HeaderFooterOccurrence::Odd));
    assert!(doc.tokens().iter().any(odd));
}

#[test]
fn a_file_is_not_written_from_inside_a_note() {
    let dir = std::env::temp_dir().join(format!("wordexact-review-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let mut doc = Document::new();
    let source = format!("Type (\"Body\")\nFootnoteCreate ()\nType (\"Note\")\nFileSave (\"{}\")", path("a.wpd"));
    assert!(play_on(&mut doc, &source).is_err());
    assert!(!dir.join("a.wpd").exists());
    assert!(doc.plain_text().starts_with("Body"), "the document is back");

    // A copy onto itself would empty the file.
    std::fs::write(dir.join("keep.txt"), "keep").unwrap();
    assert!(play_on(&mut doc, &format!("FileCopy (\"{0}\"; \"{0}\")", path("keep.txt"))).is_err());
    assert_eq!(std::fs::read(dir.join("keep.txt")).unwrap(), b"keep");

    // Names without a folder mean the one of FileChangeDir.
    play_on(&mut doc, &format!("FileChangeDir (\"{}\")\nFileCopy (\"keep.txt\"; \"two.txt\")\nFileDelete (\"keep.txt\")", dir.to_string_lossy())).unwrap();
    assert!(!dir.join("keep.txt").exists() && dir.join("two.txt").exists());
    assert!(play_on(&mut doc, "FileChangeDir (\"/no/such/folder\")").is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn text_of_a_cell_does_not_become_a_table() {
    let text = "TableCreate (2;2)\nType (\"one\")\nHardReturn ()\nType (\"two\")\nSelectMode (On!)\nPosLineUp ()\nTableConvertFrom ()";
    assert_eq!(play(text).plain_text(), "one\ntwo");
}

#[test]
fn a_split_table_keeps_the_cursor_at_its_text() {
    let doc = play("TableCreate (2;3)\nPosTableCellDown ()\nType (\"b\")\nTableSplit ()\nType (\"c\")");
    assert_eq!(doc.plain_text(), "bc");
}

#[test]
fn a_typed_number_gets_the_form_of_its_cell() {
    let typed = |kind: &str, text: &str| play(&format!("TableCreate (1;2)\nTableNumberFormat ({kind}!)\nType (\"{text}\")\nPosTableCellNext ()\nType (\"z\")")).plain_text();
    for (kind, text, want) in [
        ("Fixed2", "7", "7.00"), ("Fixed2", "1,234", "1234.00"), ("Fixed2", "(5)", "-5.00"), ("Fixed2", "5%", "5%"), ("Fixed2", "$5", "$5"), ("Fixed2", "Q7", "Q7"),
        ("Percent", "0.256", "0.26%"), ("Percent", "5%", "5.00%"), ("Currency", "$5", "$5.00"), ("Currency", "-7.5", "($7.50)"),
        ("Commas", "1234567", "1,234,567.00"), ("Integer", "12.345", "12"), ("General", "007", "007"), ("TextOnly", "7", "7"), ("Fixed2", " 7 ", " 7.00 "),
    ] {
        assert_eq!(typed(kind, text), format!("{want}z"), "{kind} {text}");
    }
    // Moves inside of the cell change nothing; codes stay.
    let doc = play("TableCreate (1;2)\nTableNumberFormat (Fixed2!)\nType (\"12\")\nPosCharPrevious ()\nType (\"3\")\nPosTableCellNext ()");
    assert_eq!(doc.plain_text(), "132.00");
    let doc = play("TableCreate (1;2)\nTableNumberFormat (Fixed2!)\nAttributeAppearanceOn (Bold!)\nType (\"7\")\nAttributeAppearanceOff (Bold!)\nPosTableCellNext ()");
    assert!(codes(&doc).contains("[Bold7.00Bold]"), "{}", codes(&doc));
}

fn formula(text: &str) -> String {
    let source = format!("TableCreate (2;2)\nPosTableCellDown ()\nTableFormula (\"{}\")", text.replace('"', "\"\""));
    play(&source).plain_text()
}

#[test]
fn formulas_cannot_fill_the_memory_or_the_stack() {
    assert_eq!(formula("REPLACE(\"abc\",2,99999999999999999999999,\"x\")"), "ax");
    assert_eq!(formula("LENGTH(REPEAT(REPEAT(REPEAT(REPEAT(\"xxxxxxxxxx\",1000),1000),1000),1000))"), "??");
    assert_eq!(formula(&vec!["1"; 9000].join("^")), "??");
    assert_eq!(formula("1e309"), "", "no number of a cell");
}

#[test]
fn functions_give_what_wp_gives() {
    for (text, want) in [
        ("VAR(1)", ""), ("STDEV(5)", ""), ("VARP(5)", "0"), ("PRODUCT()", "0"), ("IF(1,\"a\",)", "??"), ("FV(0.01,100,12,0)", "100"), ("FV(0.01,100,12,0,0)", "-100"),
        ("MDY(13,3,2001)", "37258"), ("MDY(14,3,2001)", "??"), ("DATEVALUE(\"15/3/2001\")", "??"), ("MID(\"abcdef\",2,-2)", "bcd"), ("MID(\"abcdef\",2,-4)", "b"),
        ("TEXT(1234.567,-1)", "1234.567"), ("TEXT(2.5,-2)", "??"), ("1e21", "1000000000000000000000"), ("1e22", "1.00000000000e+22"), ("100!", "9.33262154439e+157"),
        ("12345678901.25", "12345678901.3"), ("NPV(0.1)", "??"), ("MEDIAN(1,2,3)", "??"), ("CHAR(255)", "??"), ("CHAR(3)", "\u{2665}"),
    ] {
        assert_eq!(formula(text), want, "{text}");
    }
}

#[test]
fn a_bold_word_is_replaced_without_an_empty_pair_behind_it() {
    let source = "Type (\"a \")\nAttributeAppearanceOn (Bold!)\nType (\"a\")\nAttributeAppearanceOff (Bold!)\nType (\" a\")\nPosDocTop ()\nSearchString (\"a\")\nReplaceString (\"z\")\nMatchWithAttributes (Yes!; Bold!)\nReplaceWithAttributes (Yes!; Underline!)\nReplaceAll ()";
    assert_eq!(codes(&play(source)), "a [BoldBold][UnderlinezUnderline] a");
}

#[test]
fn the_comment_in_front_of_the_cursor_becomes_text() {
    assert_eq!(play("Type (\"a\")\nCommentCreate ()\nType (\"n\")\nClose ()\nCommentConvert ()\nType (\"b\")").plain_text(), "anb");
}

#[test]
fn a_block_that_was_made_backwards_is_marked() {
    for mark in ["ListMark (\"Figs\")", "ToCMark (1)"] {
        let doc = play(&format!("Type (\"One word\")\nSelectMode (On!)\nPosWordPrevious ()\n{mark}"));
        let text = codes(&doc);
        assert!(text.starts_with("One <D4") && text.contains(">word<D4"), "{text}");
    }
}

#[test]
fn pasted_items_get_their_numbers() {
    let doc = play("OutlineParagraphNumber (1)\nType (\"a\")\nHardReturn ()\nType (\"b\")\nHardReturn ()\nType (\"c\")\nPosLineUp ()\nOutlineFamilyCut ()\nPosDocBottom ()\nHardReturn ()\nEditPaste ()");
    let text = codes(&doc);
    let numbers: Vec<&str> = text.split("<DA 0C>").skip(1).map(|n| &n[..1]).collect();
    assert_eq!(numbers, ["1", "2", "3"], "{text}");
}

#[test]
fn text_with_tabs_becomes_a_table_with_the_cursor_in_it() {
    let doc = play("Type (\"a\")\nTab ()\nType (\"b\")\nHardReturn ()\nType (\"c\")\nTab ()\nType (\"d\")\nSelectMode (On!)\nPosDocTop ()\nTableConvertFrom (TabularColumns!)\nType (\"z\")");
    assert_eq!(doc.plain_text(), "zabcd");
}

#[test]
fn an_attribute_that_is_put_in_front_in_a_style_holds_for_its_text() {
    let edit = "StyleEditBegin (\"Ab\"; CurrentDoc!)\nStyleCodes ()\nAttributeAppearanceOn (Bold!)\nSubstructureExit ()\nStyleEditEnd (Save!)\n";
    let doc = play(&format!("{}{edit}StyleOn (\"Ab\")\nType (\"a\")", style("Ab", "Character", "FontSize (20p)")));
    assert_eq!(codes(&doc), "<DD 00>[Bold<D4 1B><DD 01>a<DD 02>Bold]<D4 1B><DD 03>");
}

#[test]
fn a_macro_plays_others() {
    let dir = std::env::temp_dir().join(format!("wordexact-nest-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str, source: &str| {
        std::fs::write(dir.join(name), wp_core::encode_wcm_bytes(source)).unwrap();
        dir.join(name).to_string_lossy().into_owned()
    };
    let b = file("b.wcm", "Type (\"B\")\nv := \"K\"\n");
    for command in ["Run", "Nest", "MacroFilePlay"] {
        assert_eq!(play(&format!("v := \"P\"\nType (\"A\")\n{command} (\"{b}\")\nType (\"C\")\nType (v)")).plain_text(), "ABCP", "{command}");
    }
    assert_eq!(play(&format!("Type (\"A\")\nChain (\"{b}\")\nType (\"C\")")).plain_text(), "ACB");
    // One that plays itself, or itself again at its end, comes to an end.
    let me = dir.join("me.wcm").to_string_lossy().into_owned();
    file("me.wcm", &format!("Type (\"x\")\nRun (\"{me}\")"));
    assert!(play_on(&mut Document::new(), &format!("Run (\"{me}\")")).is_err());
    file("me.wcm", &format!("Type (\"x\")\nChain (\"{me}\")"));
    assert!(play_on(&mut Document::new(), &format!("Run (\"{me}\")")).is_err());
    // A note stays a note for the other macro too.
    let save = file("save.wcm", &format!("FileSave (\"{}\")", dir.join("out.wpd").to_string_lossy()));
    assert!(play_on(&mut Document::new(), &format!("FootnoteCreate ()\nRun (\"{save}\")")).is_err());
    assert!(!dir.join("out.wpd").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_style_with_text_goes_on_in_the_next_paragraph() {
    let doc = play(&format!("{}Type (\"a\")\nStyleOn (\"Nb\")\nHardReturn ()\nType (\"b\")\nHardReturn ()\nType (\"c\")", style("Nb", "Paragraph", "Type (\"z\")")));
    assert_eq!(doc.plain_text(), "za\nzb\nzc");
}
