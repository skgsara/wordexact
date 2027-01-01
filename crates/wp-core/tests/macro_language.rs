//! PerfectScript forms that WP's own shipped macros use, and commands checked against live
//! WP 8.1 by playing the same macro in both (docs/re/10-macros-and-preferences.md).

use wp_core::{execute_macro, parse_macro, Document, HeadlessMacroHost, MacroRunResult, Token, DEFAULT_MAX_MACRO_STEPS};

fn play(source: &str) -> (Document, MacroRunResult) {
    let mut doc = Document::new();
    let run = {
        let mut host = HeadlessMacroHost::new(&mut doc);
        execute_macro(source, &mut host, DEFAULT_MAX_MACRO_STEPS).expect("the macro plays")
    };
    (doc, run)
}

fn justification_codes(doc: &Document) -> String {
    let mut out = String::new();
    for t in doc.tokens().iter() {
        match t {
            Token::RawVariable(v) if v.justification_code().is_some() => {
                out.push_str(&format!("[J{}]", v.justification_code().unwrap()));
            }
            Token::RawVariable(v) if v.group == 0xE0 => out.push_str(&format!("[E0.{:02X}]", v.subgroup)),
            t => out.extend(t.to_plain_text()),
        }
    }
    out
}

/// A command the engine does not have used to be skipped without a word, and the run counted
/// as a success.
#[test]
fn an_unknown_command_is_reported() {
    let (doc, run) = play("Type (\"a\")\nBogusCommandXyz (1)\nGrammatik ()\nBogusCommandXyz (2)\nType (\"b\")\n");
    assert_eq!(doc.plain_text(), "ab");
    assert_eq!(run.unknown_commands, ["BogusCommandXyz", "Grammatik"]);
    assert_eq!(run.messages, ["unknown command BogusCommandXyz: skipped", "unknown command Grammatik: skipped"]);
    let (_, run) = play("Type (\"a\")\nHardReturn ()\nDisplay (Off!)\n");
    assert!(run.unknown_commands.is_empty() && run.messages.is_empty(), "{run:?}");
}

/// The forms on which 12 of the 28 macros shipped with WP 8.1 stopped with a syntax error.
#[test]
fn forms_of_the_shipped_macros_parse() {
    for source in [
        // A parameter left out, also the first one.
        "XDialogAddFilenameBox(\"FileDlg\"; \"Fb1\"; 16; 16; 25; 2; 0; DataFile; ; \"*.data\")\n",
        "FileSave(; ; Prompt!)\n",
        "XDialogAddText(\"No51File\";\"Text\";32;20;;;;\"Not specified.\" )\n",
        // A list over several lines.
        "ForEach(Place;{\n\"Top Left\";\n\"Top Right\"\n})\nType(Place)\nEndFor\n",
        // A question mark in a label.
        "Call(EveryThingOK?@)\nQuit\nLabel(EveryThingOK?@)\nReturn\n",
        // Whole-number division, and Declare with sizes.
        "Height:=50 + (20 * (Width DIV 87))\nRest := Width MOD 87\n",
        "Declare Month[1,3]\nMonth[1;2] := \"Jan\"\n",
        // Case Call with a list of values and labels.
        "Case Call(Kind;{\n1; One@;\n2; Two@}; Other@)\nQuit\nLabel(One@)\nReturn\nLabel(Two@)\nReturn\nLabel(Other@)\nReturn\n",
        // Several named values between braces.
        "ColumnsDefinition(ColumnsType:Parallel!;VerticalSpacing:1.0; {Spacing:ColumnWidth; SpacingDef: Fixed!; Spacing:5.9\";SpacingDef:NotFixed!})\n",
    ] {
        if let Err(e) = parse_macro(source) {
            panic!("{source:?}: {e}");
        }
    }
}

#[test]
fn for_each_case_and_div_work() {
    let (doc, _) = play("ForEach(Place;{\n\"a\";\n\"b\";\n\"c\"\n})\nType(Place)\nEndFor\n");
    assert_eq!(doc.plain_text(), "abc");
    let source = "Kind := 2\nCase Call(Kind;{1; One@; 2; Two@}; Other@)\nType(\"!\")\nQuit\n\
                  Label(One@)\nType(\"one\")\nReturn\nLabel(Two@)\nType(\"two\")\nReturn\nLabel(Other@)\nType(\"other\")\nReturn\n";
    assert_eq!(play(source).0.plain_text(), "two!");
    assert_eq!(play(&source.replace("Kind := 2", "Kind := 7")).0.plain_text(), "other!");
    assert_eq!(play("Type(NumStr(200 DIV 87))\nType(NumStr(200 MOD 87))\n").0.plain_text(), "226");
    // An omitted parameter is not given: Type without a text types nothing.
    assert_eq!(play("Type()\nType(\"x\")\n").0.plain_text(), "x");
}

/// Live WP 8.1, macro "just": the code goes to the start of the paragraph, also when the
/// command comes in the middle of a line; WP writes 02 for centre, 03 right, 01 full, 04 all.
#[test]
fn justify_commands_put_their_code_at_the_start_of_the_paragraph() {
    let (doc, run) = play(
        "Type (\"one\")\nHardReturn ()\nJustifyCenter ()\nType (\"two\")\nHardReturn ()\nJustifyRight ()\nType (\"three\")\n\
         HardReturn ()\nJustifyFull ()\nType (\"four\")\nHardReturn ()\nJustifyAll ()\nType (\"five\")\nHardReturn ()\n\
         JustifyLeft ()\nType (\"six\")\nHardReturn ()\nType (\"mid\")\nJustifyCenter ()\nType (\"line\")\n",
    );
    assert!(run.unknown_commands.is_empty(), "{:?}", run.unknown_commands);
    assert_eq!(justification_codes(&doc), "one\n[J2]two\n[J3]three\n[J1]four\n[J4]five\n[J0]six\n[J2]midline");
}

/// Live WP 8.1, macro "line".
#[test]
fn line_and_cursor_commands_follow_wp() {
    let (doc, run) = play(
        "LineCenter ()\nType (\"six\")\nHardReturn ()\nLineFlushRight ()\nType (\"right\")\nHardReturn ()\n\
         Type (\"seven eight\")\nPosLineBegin ()\nType (\"A\")\nPosLineEnd ()\nType (\"Z\")\nHardReturn ()\nType (\"nine\")\n\
         PosDocVeryTop ()\nType (\"T\")\nPosDocBottom ()\nType (\"B\")\nPosLineVeryBegin ()\nType (\"V\")\n\
         PosLineVeryEnd ()\nType (\"W\")\nDisplay (Off!)\nType (\"d\")\nPosDocTop ()\nType (\"t\")\n",
    );
    assert!(run.unknown_commands.is_empty(), "{:?}", run.unknown_commands);
    // WP's QuickCorrect makes the first "t" a capital; the codes and places are the same.
    assert_eq!(justification_codes(&doc), "tT[E0.40]six\n[E0.80]right\nAseven eightZ\nVnineBWd");
}

/// Live WP 8.1, macros "docs", "close" and "closens".
#[test]
fn close_and_switch_doc_go_between_documents() {
    let (doc, run) = play("Type (\"first\")\nFileNew ()\nType (\"second\")\nSwitchDoc (1)\nType (\" one\")\nSwitchDoc (2)\nType (\" two\")\n");
    assert_eq!(doc.plain_text(), "second two");
    assert!(run.messages.is_empty(), "{:?}", run.messages);
    let (doc, _) = play("Type (\"first\")\nFileNew ()\nType (\"second\")\nSwitchDoc (1)\nType (\" one\")\n");
    assert_eq!(doc.plain_text(), "first one");
    for close in ["Close (No!)", "CloseNoSave ()"] {
        let (doc, run) = play(&format!("Type (\"first\")\nFileNew ()\nType (\"second\")\n{close}\nType (\" back\")\n"));
        assert_eq!(doc.plain_text(), "first back", "{close}");
        assert!(run.unknown_commands.is_empty());
    }
    // WP has no document window after the last one is closed; the run says so.
    let (_, run) = play("Type (\"only\")\nClose (No!)\n");
    assert_eq!(run.messages.len(), 1, "{:?}", run.messages);
    // A document that is not there is Not Found, as in live WP.
    let (doc, _) = play("NotFound (Off!)\nSwitchDoc (4)\nType (\"on\")\n");
    assert_eq!(doc.plain_text(), "on");
}

/// `FileSave (name; WordPerfect_60!; Yes!)` is how WP's own macros save. The format used to be
/// taken for a password, and the file came out encrypted.
#[test]
fn the_format_of_file_save_is_not_a_password() {
    let dir = std::env::temp_dir().join(format!("wx-macro-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("out.wpd");
    let source = format!("Type (\"text\")\nFileSave (\"{}\"; WordPerfect_60!; Yes!)\n", path.display());
    play(&source);
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(Document::from_wpd_bytes(&bytes).unwrap().plain_text(), "text");
}

/// The document's codes with `[B+]` `[B-]` `[I+]` `[I-]` for Bold and Italic.
fn attribute_codes(doc: &Document) -> String {
    use wp_core::Attribute;
    let mut out = String::new();
    for t in doc.tokens().iter() {
        match t {
            Token::AttrOn(Attribute::Bold) => out.push_str("[B+]"),
            Token::AttrOff(Attribute::Bold) => out.push_str("[B-]"),
            Token::AttrOn(Attribute::Italic) => out.push_str("[I+]"),
            Token::AttrOff(Attribute::Italic) => out.push_str("[I-]"),
            Token::RawVariable(v) if v.group == 0xE0 => out.push_str(&format!("[E0.{:02X}]", v.subgroup)),
            t => out.extend(t.to_plain_text()),
        }
    }
    out
}

/// Live WP 8.1, each macro played in both programs (docs/re/10, "Blocks and the cursor").
#[test]
fn cursor_commands_extend_the_block_while_select_mode_is_on() {
    // The block stays after a toggle and grows with the next cursor command.
    let (doc, run) = play(
        "Type (\"aaa bbb ccc ddd\")\nPosLineBegin ()\nSelectMode (On!)\nPosWordNext ()\n\
         AttributeAppearanceToggle (Bold!)\nPosWordNext ()\nAttributeAppearanceToggle (Italics!)\n\
         SelectMode (Off!)\nPosLineEnd ()\nType (\"X\")\n",
    );
    assert!(run.unknown_commands.is_empty(), "{run:?}");
    assert_eq!(attribute_codes(&doc), "[I+][B+]aaa [B-]bbb [I-]ccc dddX");
    // Three cursor keys make a block of three letters.
    let (doc, _) = play(
        "Type (\"aaa bbb ccc ddd\")\nPosLineBegin ()\nPosWordNext ()\nSelectMode (On!)\nPosCharNext ()\n\
         PosCharNext ()\nPosCharNext ()\nSelectDelete ()\nType (\"Z\")\n",
    );
    assert_eq!(doc.plain_text(), "aaaZ ccc ddd", "WP takes a space along with a whole word");
    // Text typed while the block is on takes its place.
    let (doc, _) = play(
        "Type (\"aaa bbb ccc ddd\")\nPosLineBegin ()\nSelectMode (On!)\nPosLineEnd ()\nPosWordPrevious ()\n\
         AttributeAppearanceToggle (Bold!)\nType (\"Q\")\n",
    );
    assert_eq!(attribute_codes(&doc), "Qddd");
    // Without SelectMode a cursor command ends the block.
    let (doc, _) = play("Type (\"aaa bbb\")\nSelectAll ()\nPosLineEnd ()\nType (\"Q\")\n");
    assert_eq!(doc.plain_text(), "aaa bbbQ");
}

#[test]
fn doc_top_and_line_begin_stand_behind_the_codes_and_in_front_of_an_alignment_code() {
    let (doc, _) = play(
        "AttributeAppearanceToggle (Bold!)\nType (\"alpha beta\")\nAttributeAppearanceToggle (Bold!)\nHardReturn ()\n\
         LineCenter ()\nType (\"gamma\")\nPosDocTop ()\nType (\"1\")\nPosLineDown ()\nPosLineBegin ()\nType (\"2\")\n\
         PosDocVeryTop ()\nType (\"3\")\nPosLineDown ()\nPosLineVeryBegin ()\nType (\"4\")\nPosLineEnd ()\nType (\"5\")\n",
    );
    assert_eq!(attribute_codes(&doc), "3[B+]1alpha beta[B-]\n42[E0.40]gamma5");
}

#[test]
fn center_and_flush_right_write_no_code_under_the_same_justification() {
    let (doc, _) = play(
        "JustifyRight ()\nType (\"one\")\nLineFlushRight ()\nType (\"two\")\nHardReturn ()\n\
         JustifyLeft ()\nType (\"three\")\nLineFlushRight ()\nType (\"four\")\nHardReturn ()\n\
         JustifyCenter ()\nType (\"five\")\nLineCenter ()\nType (\"six\")\nLineFlushRight ()\nType (\"seven\")\nHardReturn ()\n",
    );
    assert_eq!(justification_codes(&doc), "[J3]onetwo\n[J0]three[E0.80]four\n[J2]fivesix[E0.80]seven\n");
    // The end of aligned text is marked behind `four` only.
    let marks: Vec<usize> =
        doc.tokens().iter().enumerate().filter(|(_, t)| **t == Token::RawSingleByte(0x88)).map(|(i, _)| i).collect();
    assert_eq!(marks.len(), 1);
    assert_eq!(doc.tokens()[marks[0] - 1], Token::Char('r'));
}

/// Commands of WP's shipped macros that are plain document operations; each was played in
/// live WP 8.1 and here (docs/re/10, "Blocks and the cursor").
#[test]
fn plain_commands_of_the_shipped_macros() {
    let base = "Type (\"aaa bbb ccc\")\nHardReturn ()\nType (\"ddd eee fff\")\nHardReturn ()\nType (\"ggg hhh\")\n";
    let after = |rest: &str| {
        let (doc, run) = play(&format!("{base}{rest}"));
        assert!(run.unknown_commands.is_empty(), "{rest}: {:?}", run.unknown_commands);
        doc.plain_text()
    };
    assert_eq!(after("PosDocTop ()\nPosLineDown ()\nPosWordNext ()\nSelectLineBegin ()\nSelectDelete ()\nType (\"Z\")\n"),
        "aaa bbb ccc\nZeee fff\nggg hhh");
    assert_eq!(after("PosDocBottom ()\nPosWordPrevious ()\nSelectParagraphPrevious ()\nSelectParagraphPrevious ()\nSelectDelete ()\nType (\"Z\")\n"),
        "aaa bbb ccc\nZhhh");
    assert_eq!(after("PosDocTop ()\nSelectMode (On!)\nPosWordNext ()\nPosWordNext ()\nPosSelectTop ()\nPosSelectBottom ()\nSelectMode (Off!)\nType (\"Z\")\n"),
        "aaa bbb Zccc\nddd eee fff\nggg hhh");
    assert_eq!(after("PosDocTop ()\nPosWordNext ()\nTypeover (On!)\nType (\"XY\")\nTypeover (Off!)\nType (\"Q\")\nPosLineEnd ()\nPosCharPrevious ()\nTypeover (On!)\nType (\"123\")\n"),
        "aaa XYQb cc123\nddd eee fff\nggg hhh");
    assert_eq!(after("PosDocTop ()\nSelectWordNext ()\nSelectWordNext ()\nSelectDelete ()\n"), "ccc\nddd eee fff\nggg hhh");
    // WP also takes the space in front of a block that ends the line or the document; that is
    // not done here, so only the text behind the cursor is compared.
    assert!(after("PosDocTop ()\nPosLineDown ()\nPosWordNext ()\nSelectDocBottom ()\nSelectDelete ()\nType (\"Z\")\n").ends_with("Z"));
    // `LineCenterEnd ()` writes WP's byte 0x89, shown as `[End Cntr/Align]`; the text behind it
    // gets no end mark.
    let (doc, run) = play("LineCenter ()\nType (\"mid\")\nLineCenterEnd ()\nType (\"after\")\nHardReturn ()\nType (\"next\")\n");
    assert!(run.unknown_commands.is_empty());
    assert!(doc.reveal_codes_string().ends_with("[Hd Center on Marg]mid[End Cntr/Align]after[HRt]next"), "{}", doc.reveal_codes_string());
    assert!(!doc.tokens().iter().any(|t| *t == Token::RawSingleByte(0x88)));
    // A heading of WP's own, and the two file name codes.
    let (doc, run) = play("Type (\"Title\")\nStyleSystemOn (Heading1Style!)\nHardReturn ()\nType (\"body\")\n");
    assert!(run.unknown_commands.is_empty());
    assert!(doc.reveal_codes_string().contains("[Para Style"), "{}", doc.reveal_codes_string());
    assert_eq!(doc.plain_text(), "Title\nbody");
    let (doc, run) = play("Type (\"a\")\nInsertFilename ()\nType (\"b\")\nInsertFilenameWithPath ()\n");
    assert!(run.unknown_commands.is_empty());
    assert_eq!(doc.reveal_codes_string().matches("[Filename]").count(), 2, "{}", doc.reveal_codes_string());
    let (_, run) = play("StyleSystemOn (\"No Such Style\")\n");
    assert_eq!(run.unknown_commands.len(), 1, "a style that is not there is reported");
}

/// The commands that the window records for Insert > Spreadsheet/Database, and FileSave with the
/// names of WP's formats.
#[test]
fn spreadsheets_and_formats_by_macro() {
    let dir = std::env::temp_dir().join(format!("wx_macro_files_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = |n: &str| dir.join(n).display().to_string();
    std::fs::write(at("s.csv"), "Item,Count\nPens,12\n").unwrap();
    let source = format!(
        "ImportSetSource (Spreadsheet!)\nImportSetDestination (TabbedText!)\nImportSetFileName (\"{0}\")\nImportSetRange (\"A1:B2\")\n\
         ImportDoLink ()\nFileSave (\"{1}\"; ASCIIStandard!; Yes!)\nFileSave (\"{2}\"; WordPerfect_51!; Yes!)\nFileSave (\"{3}\")\nImportDoUpdate ()\n",
        at("s.csv"),
        at("o.txt"),
        at("o.wp"),
        at("o.html")
    );
    let (doc, run) = play(&source);
    assert!(run.unknown_commands.is_empty(), "{run:?}");
    assert_eq!(wp_core::sheet_link::links(&doc).len(), 1);
    assert_eq!(std::fs::read_to_string(at("o.txt")).unwrap(), "Item Count\nPens 12\n");
    assert_eq!(std::fs::read(at("o.wp")).unwrap()[10..12], [0, 1]);
    assert!(std::fs::read_to_string(at("o.html")).unwrap().contains("Pens"));
    let mut doc = Document::new();
    let mut host = HeadlessMacroHost::new(&mut doc);
    let wrong = format!("FileSave (\"{}\"; WordStar_40!)\n", at("x.ws"));
    assert!(execute_macro(&wrong, &mut host, DEFAULT_MAX_MACRO_STEPS).is_err(), "a format that is not written");
    let _ = std::fs::remove_dir_all(dir);
}

/// Live WP 8.1 pastes with `PasteSpecial` itself, and the next `EditPaste` has the codes again.
#[test]
fn paste_special_pastes_the_text_alone() {
    let (doc, _) = play(
        "Type (\"a\")\nAttributeAppearanceToggle (Bold!)\nType (\"b\")\nAttributeAppearanceToggle (Bold!)\nType (\"c\")\n\
         SelectAll ()\nEditCopy ()\nPosDocBottom ()\nHardReturn ()\nPasteSpecial (OnlyText!)\nHardReturn ()\n\
         PasteSpecial (OnlyFunctions!)\nEditPaste ()\n",
    );
    let codes = doc.reveal_codes_string();
    assert!(codes.ends_with("[HRt]abc[HRt]a[Bold On]b[Bold Off]c"), "{codes}");
}
