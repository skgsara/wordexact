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
    let (_, run) = play("SwitchDoc (4)\n");
    assert_eq!(run.messages, ["SwitchDoc: there is no document 4"]);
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
