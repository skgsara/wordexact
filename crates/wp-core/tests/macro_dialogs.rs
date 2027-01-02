//! Macro commands of WP 8.1 that ask the person, search, and work inside notes and styles. What is
//! expected here was read from files live WP 8.1 saved after the same macros (docs/re/40).

use wp_core::macro_dialogs::DialogAnswer;
use wp_core::macro_engine::{execute_macro, HeadlessMacroHost, MacroRunResult};
use wp_core::Document;

fn play_with(source: &str, answers: &str) -> (Document, Result<MacroRunResult, String>) {
    let mut doc = Document::new();
    let answers: Vec<DialogAnswer> = serde_json::from_str(answers).unwrap();
    let mut host = HeadlessMacroHost::new(&mut doc);
    host.answers = answers.into();
    let run = execute_macro(source, &mut host, 100_000).map_err(|e| e.to_string());
    (doc, run)
}

fn play(source: &str) -> String {
    let (doc, run) = play_with(source, "[]");
    let run = run.unwrap();
    assert_eq!(run.unknown_commands, Vec::<String>::new(), "{source}");
    doc.plain_text()
}

const DIALOG: &str = r#"
Chk := 1
Txt := "abc"
Rad1 := 0
Rad2 := 1
Lst := "Two"
Cnt := 5
Declare Pop[2]
i := 2
Pop[i] := "B"
XDialogDefine ("D"; 50; 50; 300; 200; 1+2+16; "Title")
XDialogAddEditBox ("D"; "E1"; 120; 8; 20; 1; 32; Txt; 80)
XDialogAddCheckBox ("D"; "C1"; 10; 30; 80; 12; "Check it"; Chk)
XDialogAddGroupBox ("D"; "G1"; 10; 50; 120; 50; "Group")
XDialogAddRadioButton ("G1"; "R1"; 8; 8; 50; 12; "First"; Rad1)
XDialogAddRadioButton ("G1"; "R2"; 8; 28; 50; 12; "Second"; Rad2)
XDialogAddListBox ("D"; "L1"; 150; 30; 80; 4; 1; Lst)
XDialogAddListItem ("D"; "L1"; "One")
XDialogAddListItem ("D"; "L1"; "Two")
XDialogAddListItem ("D"; "L1"; "Three")
XDialogAddCounter ("D"; "N1"; 10; 110; 40; 14; 0; Cnt; 0; 10; 1)
XDialogAddPopUpButton ("D"; "P1"; 10; 130; 60; 14; Pop[i])
i := 1
XDialogAddPushButton ("D"; "PB"; 220; 130; 60; 20; 0; "Push")
XDialogDisplay ("D"; "E1")
R := MacroDialogResult
XDialogDestroy ("D")
Type ("[" + R + "][" + Txt + "][" + Chk + "][" + Rad1 + Rad2 + "][" + Lst + "][" + Cnt + "][" + Pop[2] + "]")
"#;

#[test]
fn a_dialog_gives_its_values_back() {
    let text = |answers: &str| play_with(DIALOG, answers).0.plain_text();
    // As in the live program: the box cleared, First and Three chosen, the counter one up.
    let answer = r#"[{"button": "OK", "values": {"C1": "0", "R1": "1", "L1": "Three", "N1": "6"}}]"#;
    assert_eq!(text(answer), "[1][abc][0][10][Three][6][B]");
    assert_eq!(text(r#"[{"button": "PB"}]"#), "[PB][abc][1][01][Two][5][B]");
    assert_eq!(text(r#"[{"button": "Cancel", "values": {"E1": "lost"}}]"#), "[2][abc][1][01][Two][5][B]");
    // Nobody answers: cancelled, and the run says so.
    let (doc, run) = play_with(DIALOG, "[]");
    assert!(doc.plain_text().starts_with("[2]"));
    assert!(run.unwrap().messages[0].contains("was not answered"));
}

#[test]
fn get_string_and_other_commands_with_variables() {
    let source = "GetString (a; \"Enter:\"; \"T\")\nType (a)\nFileExists (b; \"/no/such/file\")\nIf (b = False) Type (\"-\") EndIf\n\
                  If (Exists (a) > 0) Type (\"1\") EndIf\nDiscard (a)\nIf (Exists (a) = 0) Type (\"0\") EndIf";
    assert_eq!(play_with(source, r#"[{"button": "xyz"}]"#).0.plain_text(), "xyz-10");
}

#[test]
fn searches_stop_call_and_place_the_cursor_as_in_wp() {
    let start = "Type (\"one two three two\")\nPosDocTop ()\n";
    let find = |rest: &str| play(&format!("{start}SearchString (\"two\")\n{rest}\nSearchNext ()\nType (\"A\")"));
    assert_eq!(find("MatchPositionAfter ()"), "one twoA three two");
    assert_eq!(find("MatchPositionBefore ()"), "one Atwo three two");
    assert_eq!(find("MatchSelection ()"), "one A three two");
    assert_eq!(find("MatchExtendSelection ()"), "A three two");
    let miss = |rest: &str| play(&format!("{start}SearchString (\"zz\")\n{rest}"));
    assert_eq!(miss("OnNotFound (Gone@)\nSearchNext ()\nType (\"A\")\nLabel (Gone@)\nType (\"B\")"), "Bone two three two");
    assert_eq!(miss("OnNotFound Call (Gone@)\nSearchNext ()\nType (\"A\")\nQuit\nLabel (Gone@)\nType (\"B\")\nReturn"), "BAone two three two");
    assert_eq!(miss("NotFound (Off!)\nSearchNext ()\nType (\"A\")"), "Aone two three two");
    // Without either the macro ends there.
    let (doc, run) = play_with(&format!("{start}SearchString (\"zz\")\nSearchNext ()\nType (\"A\")"), "[]");
    assert!(run.is_err() && doc.plain_text() == "one two three two");
    assert_eq!(play("Type (\"twofold two\")\nPosDocTop ()\nSearchString (\"two\")\nMatchPositionAfter ()\nSearchFindWholeWordsOnly (Yes!)\nSearchNext ()\nType (\"A\")"), "twofold twoA");
}

#[test]
fn undo_takes_back_what_wp_takes_back() {
    for (source, want) in [
        // Texts that WP's QuickCorrect leaves alone: a letter it makes a capital is a step of its own.
        ("Type (\"Q a\")\nHardReturn ()\nType (\"b\")\nUndo ()\nType (\"x\")", "x"),
        ("Type (\"Q a\")\nPosLineBeg ()\nType (\"b\")\nUndo ()\nType (\"x\")", "xQ a"),
        ("Type (\"Q a\")\nPosLineBeg ()\nType (\"b\")\nUndo ()\nUndo ()\nType (\"x\")", "x"),
        ("Type (\"Q a\")\nUndo ()\nRedo ()\nType (\"x\")", "Q ax"),
        ("Type (\"Q a\")\nUndo ()\nType (\"b\")\nRedo ()", "b"),
        ("Type (\"Q a\")\nAttributeAppearanceOn (Bold!)\nType (\"b\")\nUndo ()\nType (\"x\")", "x"),
        ("Type (\"Q abc\")\nDeleteCharPrevious ()\nDeleteCharPrevious ()\nUndo ()", "Q abc"),
        ("Type (\"Q abc\")\nSelectWord ()\nType (\"X\")\nUndo ()", "Q abc"),
        ("Type (\"a\")\nLineSpacing (2.0)\nType (\"b\")\nUndo ()", "a"),
        ("Type (\"one two\")\nPosLineBeg ()\nDeleteWord ()\nUndo ()\nType (\"X\")", "oneX two"),
    ] {
        assert_eq!(play(source), want, "{source}");
    }
}

#[test]
fn text_goes_into_notes_headers_and_styles_until_they_are_left() {
    let note = "Type (\"one\")\nFootnoteCreate ()\nType (\"note\")\nSubstructureExit ()\nType (\"two\")\nFootnoteEdit (1)\nType (\"X\")\nSubstructureExit ()\nType (\"three\")";
    let (doc, run) = play_with(note, "[]");
    run.unwrap();
    assert_eq!(doc.plain_text().replace('1', ""), "onetwothree");
    let notes: Vec<String> = (0..doc.tokens().len()).filter_map(|i| Some(doc.part_text(i)?.1)).collect();
    assert_eq!(notes, ["Xnote"], "in front of the text, as in live WP 8.1");

    let head = "Type (\"one\")\nHeaderA (Create!)\nType (\"head\")\nSubstructureExit ()\nType (\"two\")\nHeaderA (Edit!)\nType (\"Y\")";
    let (doc, run) = play_with(head, "[]");
    run.unwrap();
    assert_eq!(doc.plain_text(), "onetwo");
    let parts: Vec<String> = (0..doc.tokens().len()).filter_map(|i| Some(doc.part_text(i)?.1)).collect();
    assert_eq!(parts, ["Yhead"], "a macro that ends inside keeps what it wrote");

    let style = "StyleCreate (\"Mine\"; ParagraphStyle!)\nStyleEditBegin (\"Mine\"; CurrentDoc!)\nStyleCodes (WithoutOffCodes!; CurrentDoc!)\nAttributeAppearanceOn (Bold!)\nSubstructureExit ()\nStyleEditEnd (Save!)\nType (\"x\")";
    let (doc, run) = play_with(style, "[]");
    run.unwrap();
    assert_eq!(doc.plain_text(), "x");
    let mine = doc.styles().into_iter().find(|s| s.name == "Mine").unwrap();
    assert!(mine.on_part1.iter().chain(&mine.on_part2).any(|t| format!("{t}").contains("Bold On")), "{mine:?}");
}

#[test]
fn cells_are_found_by_place() {
    let source = "TableCreate (3; 2)\nPosTableCell (\"B2\")\nType (\"x\")\nPosCellNext ()\nType (\"y\")\nPosTableCellPrevious ()\nSelectCell ()\nSelectDelete ()\nType (\"z\")";
    let (doc, run) = play_with(source, "[]");
    run.unwrap();
    assert_eq!(doc.first_table_grid_text().unwrap()[1], ["", "z", "y"]);
    assert!(play_with("PosTableCell (\"B2\")", "[]").1.is_err());
}

/// What live WP 8.1 wrote behind the 14 zero bytes of a Paragraph Border code.
#[test]
fn the_spacing_of_a_border_has_wps_bytes() {
    let changes = |commands: &str| {
        let source = format!("Type (\"one\")\nTextBorderCreate (SingleBorder!; NoFill!; ParagraphBorder!)\n{commands}\nTextBorderEnd (Save!)");
        let (doc, run) = play_with(&source, "[]");
        assert_eq!(run.unwrap().unknown_commands, Vec::<String>::new());
        let code = doc.tokens().iter().find_map(|t| match t {
            wp_core::Token::RawVariable(v) if (v.group, v.subgroup) == (0xD3, 0x0F) => Some(v.clone()),
            _ => None,
        });
        let data = code.unwrap().non_deletable_and_deletable().unwrap().0.to_vec();
        data[14..].to_vec()
    };
    let inside = "BorderInsideSpacing (Bottom: 0.1\"; Left: 0.2\"; Right: 0.3\"; Top: 0.4\")";
    let outside = "BorderOutsideSpacing (Left: 0.5\"; Right: 0.6\"; Top: 0.7\"; Bottom: 0.8\")";
    assert_eq!(
        changes(&format!("BorderSetSpacing (No!)\n{inside}\n{outside}")),
        [0x18, 0, 0, 0x80, 0x14, 0, 0, 0x58, 2, 0, 0x78, 0, 0xF0, 0, 0x68, 1, 0xE0, 1, 0x58, 2, 0xD0, 2, 0x48, 3, 0xC0, 3]
    );
    assert_eq!(changes(inside), [0x0E, 0, 0, 0x80, 0x0A, 0, 0, 0x10, 0x78, 0, 0xF0, 0, 0x68, 1, 0xE0, 1]);
    assert_eq!(changes(outside), [0x0E, 0, 0, 0x80, 0x0A, 0, 0, 8, 0x58, 2, 0xD0, 2, 0x48, 3, 0xC0, 3]);
    assert_eq!(changes("BorderSetSpacing (No!)"), [8, 0, 0, 0x80, 4, 0, 0, 0x40, 2, 0]);
}

/// Undo belongs to the document the macro is in: a note that was left is taken back as a whole,
/// and never takes the place of the text. Both played in live WP 8.1.
#[test]
fn undo_behind_a_note_keeps_the_text() {
    let note = "Type (\"one\")\nFootnoteCreate ()\nType (\"note\")\nSubstructureExit ()\n";
    assert_eq!(play(&format!("{note}Undo ()\nType (\"X\")")), "oneX");
    assert_eq!(play(&format!("{note}Type (\"two\")\nUndo ()\nUndo ()\nType (\"X\")")), "oneX");
    let head = "Type (\"one\")\nHeaderA (Create!)\nType (\"head\")\nSubstructureExit ()\nType (\"two\")\nUndo ()";
    assert_eq!(play(head), "one");
    // Another document: nothing of the first one may come into it.
    assert_eq!(play("Type (\"first\")\nFileNew ()\nUndo ()\nUndo ()\nType (\"second\")"), "second");
}

/// As live WP 8.1 did it.
#[test]
fn a_block_grows_with_the_search_and_takes_a_space_along() {
    let twice = "Type (\"one two three two end\")\nPosDocTop ()\nSearchString (\"two\")\nMatchExtendSelection ()\nSearchNext ()\nSearchNext ()\nSelectDelete ()\nType (\"A\")";
    assert_eq!(play(twice), "Aend");
    let chars = |at: &str, n: usize| play(&format!("Type (\"one two three\")\nPosDocTop ()\n{at}\n{}SelectDelete ()\nType (\"A\")", "SelectCharNext ()\n".repeat(n)));
    assert_eq!(chars("PosWordNext ()", 3), "oneA three");
    assert_eq!(chars("PosWordNext ()", 4), "one Athree");
    assert_eq!(chars("", 3), "Atwo three");
    assert_eq!(chars("", 2), "Ae two three");
    let second = "PosLineBeg ()\nSelectCharNext ()\nSelectCharNext ()\nSelectCharNext ()\nSelectDelete ()\nType (\"Z\")";
    assert_eq!(play(&format!("Type (\"aaa\")\nHardReturn ()\nType (\"bbb ccc\")\n{second}")), "aaa\nZccc");
    assert_eq!(play(&format!("Type (\"aaa bbb, ccc\")\nPosDocTop ()\nPosWordNext ()\n{}", &second[14..])), "aaaZ, ccc");
}

/// A block in several languages gets the chosen one, also when it begins in it.
#[test]
fn a_language_holds_for_the_whole_block() {
    let source = "Type (\"one \")\nLanguage (\"DE\")\nType (\"two \")\nLanguage (\"FR\")\nType (\"three four\")\nPosDocTop ()\nSelectWordNext ()\nSelectWordNext ()\nSelectWordNext ()\nLanguage (\"US\")";
    let (doc, run) = play_with(source, "[]");
    run.unwrap();
    let end = doc.tokens().len();
    let codes = doc.tokens().iter().filter(|t| matches!(t, wp_core::Token::RawVariable(v) if v.language().is_some())).count();
    assert_eq!((codes, doc.writing_at(end).language, doc.writing_at(end - 5).language), (1, *b"FR", *b"US"));
}

/// The seven outlines of WP with the texts live WP 8.1 wrote for these commands.
#[test]
fn the_outlines_of_wp_go_through_their_levels() {
    let text = |style: &str| {
        let down: String = (2..=8).map(|l| format!("HardReturn ()\nOutlineParagraphDemote ()\nType (\"{l}\")\n")).collect();
        let up = "OutlineParagraphPromote ()\n".repeat(5);
        let (doc, run) = play_with(&format!("OutlineBeginNew ({style}!)\nType (\"1\")\n{down}HardReturn ()\n{up}Type (\"z\")"), "[]");
        assert!(run.unwrap().unknown_commands.is_empty());
        let doc = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        doc.plain_text().replace('\n', "|")
    };
    assert_eq!(text("ParagraphOutlnStyle"), "1.1|a.2|i.3|(1)4|(a)5|(i)6|1)7|a)8|ii.z");
    assert_eq!(text("OutlineStyle"), "I.1|A.2|1.3|a.4|(1)5|(a)6|i)7|a)8|2.z");
    assert!(text("LegalOutlnStyle").starts_with("11|1.12|1.1.13|1.1.1.14|"));
    assert!(text("Legal_2OutlnStyle").ends_with("1.01.01.01.01.01.01.018|1.01.02z"));
    assert_eq!(text("BulletsOutlnStyle"), "•1|◦2|-3|▪4|*5|+6|∙7|x8|-z");
    assert_eq!(text("HeadingsOutlnStyle"), "1|2|3|4|5|1.6|a.7|1)8|z");
    assert_eq!(text("NumbersOutlnStyle"), "1.1|a.2|i.3|(1)4|(a)5|(i)6|1)7|a)8|(2)z");
}

/// What the shipped macros REVERSE and PARABRK need, with the codes live WP 8.1 wrote for them: a
/// color holds for the block, a box without text can be cut and pasted, and nothing stands behind
/// the end of centred text.
#[test]
fn colors_hold_for_a_block_and_boxes_can_be_moved() {
    use wp_core::Token;
    let source = "Type (\"one two three\")\nPosDocTop ()\nPosWordNext ()\nSelectWordNext ()\nTextColor (; 255; 255; 127)\nSelectOff ()\nType (\"x\")";
    let (doc, run) = play_with(source, "[]");
    run.unwrap();
    let colors: Vec<(usize, [u8; 3])> = doc.tokens().iter().enumerate()
        .filter_map(|(i, t)| match t { Token::RawVariable(v) => Some((i, v.text_color_rgb()?)), _ => None }).collect();
    assert_eq!(colors.iter().map(|c| c.1).collect::<Vec<_>>(), [[255, 255, 127], [0, 0, 0]]);
    let inside: String = doc.tokens().iter_range(colors[0].0..colors[1].0).filter_map(|t| t.to_plain_text()).collect();
    assert_eq!((&inside[..], &doc.plain_text()[..]), ("two ", "one two xthree"));

    let source = "Type (\"ab\")\nTextBoxCreate ()\nBoxAttachTo (Character!)\nBoxEnd (Save!)\nSelectCharPrevious ()\nEditCut ()\nPosDocTop ()\nEditPaste ()";
    let (doc, run) = play_with(source, "[]");
    run.unwrap();
    let kinds: Vec<bool> = (doc.min_cursor()..doc.tokens().len()).map(|i| matches!(doc.tokens().get(i), Some(Token::RawVariable(v)) if v.group == 0xDF)).collect();
    assert_eq!(kinds, [true, false, false], "{doc:?}");

    let (doc, _) = play_with("Type (\"b\")\nPosDocTop ()\nHardReturn ()\nPosDocTop ()\nLineCenter ()\nType (\"a\")\nLineCenterEnd ()", "[]");
    let codes: Vec<u8> = doc.tokens().iter().filter_map(|t| if let Token::RawSingleByte(b) = t { Some(*b) } else { None }).collect();
    assert_eq!(codes, [0x89]);
}

/// Fonts, colors, languages and borders leave the block as it was, with its hard return; text typed
/// next takes the place of all of it. 12 cases of live WP 8.1.
#[test]
fn a_block_stays_after_a_change_of_its_looks() {
    for command in ["FontSize (20p)", "Font (\"Courier\")", "TextColor (; 255; 0; 0)", "Language (\"DE\")", "AttributeAppearanceOn (Bold!)"] {
        let source = format!("Type (\"one two three\")\nPosDocTop ()\nSelectWordNext ()\n{command}\nType (\"x\")");
        assert_eq!(play(&source), "xtwo three", "{command}");
    }
    let lines = "Type (\"one\")\nHardReturn ()\nType (\"two\")\n";
    let end = "TextColor (; 255; 0; 0)\nTextBorderCreate (SingleBorder!; NoFill!; ParagraphBorder!)\nTextBorderEnd (Save!)\nSelectOff ()\nType (\"x\")";
    let codes = |doc: &Document| -> String {
        (doc.min_cursor()..doc.tokens().len()).filter_map(|i| match doc.tokens().get(i) {
            Some(wp_core::Token::RawVariable(v)) => Some(match (v.group, v.subgroup) { (0xD3, 0x0F) => '#', (0xD4, 0x18) => '*', _ => '?' }),
            t => t.and_then(|t| t.to_plain_text()),
        }).collect()
    };
    assert_eq!(codes(&play_with(&format!("{lines}PosDocTop ()\nSelectParagraph ()\n{end}"), "[]").0), "#*one\n*#xtwo");
    assert_eq!(codes(&play_with(&format!("{lines}SelectParagraph ()\n{end}"), "[]").0), "one\n#*two*\n#x");
}

/// A style made from the text at the cursor, a number without an outline, and the codes an Undo
/// leaves empty, as live WP 8.1 does them.
#[test]
fn styles_from_the_text_and_numbers_without_an_outline() {
    use wp_core::codes::Attribute;
    use wp_core::Token;
    let source = "Type (\"a\")\nFontSize (20p)\nAttributeAppearanceOn (Bold!)\nType (\"b\")\nStyleCreate (\"Mine\"; ParagraphStyle!; CreateFromCurrent!; CurrentDoc!)";
    let (doc, run) = play_with(source, "[]");
    assert!(run.unwrap().unknown_commands.is_empty());
    let mine = doc.styles().into_iter().find(|s| s.name == "Mine").unwrap();
    assert!(mine.on_part1.contains(&Token::AttrOn(Attribute::Bold)));
    assert!(mine.on_part1.iter().any(|t| matches!(t, Token::RawVariable(v) if v.font_size_50pt() == Some(1000))), "{mine:?}");

    let (doc, run) = play_with("Type (\"one\")\nHardReturn ()\nOutlineParagraphNumber (2)\nType (\"two\")\nHardReturn ()\nType (\"three\")", "[]");
    run.unwrap();
    assert_eq!(doc.plain_text(), "one\na.two\nb.three");
    assert!(doc.outline_definitions().is_empty());

    let (doc, _) = play_with("LineSpacing (2.0)\nType (\"Q a\")\nAttributeAppearanceOn (Bold!)\nType (\"two\")\nUndo ()\nType (\"X\")", "[]");
    assert_eq!(doc.plain_text(), "X");
    assert!(!doc.tokens().iter().any(|t| matches!(t, Token::AttrOn(_) | Token::AttrOff(_))));
    // A font with its size is two codes: text typed over the block takes both away.
    let (doc, _) = play_with("Type (\"one two\")\nPosDocTop ()\nSelectWordNext ()\nFont (\"Courier\"; Size: 20)\nType (\"x\")", "[]");
    assert_eq!(doc.plain_text(), "xtwo");
    assert!(!doc.tokens().iter().any(|t| matches!(t, Token::RawVariable(v) if matches!((v.group, v.subgroup), (0xD4, 0x1A | 0x1B)))));
}

/// Sizes in tenths of a point, as live WP 8.1 wrote them, and no code for the size that is there.
#[test]
fn font_sizes_of_macros_are_those_of_wp() {
    for (size, want) in [("10p", Some(500)), ("11p", Some(550)), ("10.5p", Some(525)), ("14p", Some(700)), ("20p", Some(1000)), ("13.3p", Some(665)), ("0.2\"", Some(720)), ("200w", None)] {
        let (doc, _) = play_with(&format!("FontSize ({size})\nType (\"x\")"), "[]");
        let codes: Vec<u32> = doc.tokens().iter().filter_map(|t| match t { wp_core::Token::RawVariable(v) => v.font_size_50pt(), _ => None }).collect();
        assert_eq!(codes, Vec::from_iter(want), "{size}");
    }
}
