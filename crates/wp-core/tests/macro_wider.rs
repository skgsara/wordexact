//! Macro commands that move, select, change text, tables and styles. What each leaves was read from files that live
//! WP 8.1 saved after the same macro.

use wp_core::macro_engine::{execute_macro, HeadlessMacroHost};
use wp_core::{Document, StyleEnter, StyleKind, Token};

const TEXT: &str = "Type (\"Q one two. Three four. Five six\")\nHardReturn ()\nType (\"Seven eight\")\nPosDocTop ()\nPosWordNext ()\nPosWordNext ()\nPosWordNext ()\nPosWordNext ()\nPosCharNext ()\n";

fn run(source: &str) -> Document {
    let mut doc = Document::new();
    let mut host = HeadlessMacroHost::new(&mut doc);
    let run = execute_macro(source, &mut host, 10_000).unwrap_or_else(|e| panic!("{source}: {e}"));
    assert!(run.unknown_commands.is_empty(), "{:?}", run.unknown_commands);
    drop(host);
    doc
}

fn at(command: &str) -> String {
    run(&format!("{TEXT}{command}\nType (\"^\")")).plain_text()
}

#[test]
fn words_sentences_and_case() {
    let first = "Q one two. Three ";
    assert_eq!(at("DeleteWord ()"), format!("{first}^Five six\nSeven eight"));
    assert_eq!(at("DeleteToEndOfWord ()"), format!("{first}f^Five six\nSeven eight"));
    assert_eq!(at("DeleteToBeginningOfWord ()"), format!("{first}^our. Five six\nSeven eight"));
    assert_eq!(at("PosGoPrevious ()"), format!("{first}^four. Five six\nSeven eight"));
    assert_eq!(at("PosScreenRight ()"), format!("{first}four. Five six^\nSeven eight"));
    assert_eq!(at("SelectSentence ()"), "Q one two. ^Five six\nSeven eight");
    assert_eq!(at("SelectSentenceNext ()\nSelectSentenceNext ()"), format!("{first}four. ^\nSeven eight"));
    let case = |c: &str| run(&format!("{TEXT}{c} ()")).plain_text();
    assert_eq!(case("CaseToggle"), format!("{first}FOUR. Five six\nSeven eight"));
    assert_eq!(case("ConvertCaseInitialCaps"), format!("{first}Four. Five six\nSeven eight"));
}

#[test]
fn the_clipboard_grows_with_append() {
    let copied = "Type (\"Q one two\")\nPosDocTop ()\nSelectWordNext ()\nEditCopy ()\nPosWordNext ()\nSelectWordNext ()\nAppend ()\nSelectOff ()\nPosDocBottom ()\nEditPaste ()";
    assert_eq!(run(copied).plain_text(), "Q one twoQ two");
    // A word that is pasted beside another gets a space.
    assert_eq!(run("Type (\"Q one two\")\nPosDocTop ()\nPosWordNext ()\nSelectWord ()\nCopy ()\nSelectOff ()\nPosDocTop ()\nPaste ()").plain_text(), "one Q one two");
}

#[test]
fn cells_columns_and_numbers() {
    let table = "TableCreate (3; 3)\nType (\"1\")\nPosTableCellNext ()\nType (\"2\")\nPosTableCell (\"B2\")\n";
    let grid = |rest: &str| run(&format!("{table}{rest}")).first_table_grid_text().unwrap();
    for (go, row, col) in [("PosTableRowEnd", 1, 2), ("PosTableBegin", 0, 0), ("PosTableColumnBottom", 2, 1), ("PosTableEnd", 2, 2), ("PosTableTopCellPrevious", 1, 0)] {
        assert_eq!(grid(&format!("{go} ()\nType (\"^\")"))[row][col].trim_end_matches(['1', '2']), "^", "{go}");
    }
    assert_eq!(grid("PosTableCell (\"B1\")\nTableColumnNumberFormat (Currency!)")[0], ["1", "$2.00", ""]);
    assert_eq!(grid("TableNumberNegativeNumber (CRDR!)")[0], ["1 CR", "2 CR", ""]);
    assert_eq!(grid("PosTableCell (\"A1\")\nTableCellCopy (Down!; 2)").iter().map(|r| &r[0][..]).collect::<Vec<_>>(), ["1", "1", "1"]);
    let formula = grid("TableFormula (\"A1+1\")\nTableCopyFormula (Down!; 1)\nTableCalculate ()");
    assert_eq!((&formula[1][1][..], &formula[2][1][..]), ("2", "1"), "the references of a copied formula move");
    let split = run(&format!("{table}TableSplit ()"));
    assert_eq!(split.tokens().iter().filter(|t| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xD4, 0x2A))).count(), 2);
}

#[test]
fn sorting_with_keys() {
    let lines = "Type (\"b 2\")\nHardReturn ()\nType (\"a 10\")\nHardReturn ()\nType (\"c 1\")\nHardReturn ()\nType (\"a 2\")\nHardReturn ()\nSortType (LineSort!)\n";
    let sorted = |rest: &str| run(&format!("{lines}{rest}\nSort ()")).plain_text();
    assert_eq!(sorted("SortKeys (1; 1; 1; Alphanumeric!; Ascending!; 1; 1; 2; Numeric!; Ascending!)"), "a 2\na 10\nb 2\nc 1\n");
    assert_eq!(sorted("SortKeys (1; 1; 2; Numeric!; Descending!)"), "a 10\nb 2\na 2\nc 1\n");
    assert_eq!(sorted("SortKeys (1; 1; 1; Alphanumeric!; Ascending!)\nSortSelectString (\"key1>a\")\nSortAction (SelectOnly!)"), "b 2\nc 1\n");
}

const STYLE: &str = "StyleCreate (\"My\"; KIND!)\nStyleEditBegin (\"My\"; CurrentDoc!)\nStyleDescription (\"what it is\")\nStyleEnterKeySetting (ENTER!)\nStyleCodes (WithoutOffCodes!; CurrentDoc!)\nAttributeAppearanceOn (Bold!)\nSubstructureExit ()\nStyleEditEnd (Save!)\nStyleOn (\"My\")\nType (\"one\")\n";

fn style(kind: &str, enter: &str, rest: &str) -> Document {
    run(&format!("{}{rest}", STYLE.replace("KIND", kind).replace("ENTER", enter)))
}

fn styled(doc: &Document) -> usize {
    use wp_core::codes::StyleMarkerKind as K;
    doc.tokens().iter().filter(|t| matches!(t, Token::RawVariable(v) if matches!(v.style_marker(), Some((K::ParaBeginOn1 | K::CharBeginOn, _))))).count()
}

#[test]
fn the_enter_key_of_a_style() {
    let next = "HardReturn ()\nType (\"two\")";
    for (kind, enter, text, uses) in [
        ("ParagraphStyle", "StyleOffOn", "one\ntwo", 2),
        ("ParagraphStyle", "StyleOff", "one\ntwo", 1),
        ("ParagraphStyle", "HardReturn", "one\ntwo", 1),
        ("CharacterStyle", "StyleOffOn", "onetwo", 2),
        ("CharacterStyle", "StyleOff", "onetwo", 1),
        ("CharacterStyle", "HardReturn", "one\ntwo", 1),
    ] {
        let doc = style(kind, enter, next);
        assert_eq!((doc.plain_text(), styled(&doc)), (text.to_string(), uses), "{kind} {enter}");
    }
    let doc = style("CharacterStyle", "StyleOff", "");
    let pid = doc.styles().into_iter().find(|s| s.name == "My").unwrap().pid;
    let saved = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
    let found = saved.style_properties(pid).unwrap();
    assert_eq!((&found.description[..], found.kind, found.enter), ("what it is", StyleKind::Character, StyleEnter::Off));
}

#[test]
fn a_deleted_style_leaves_its_codes_or_takes_them() {
    let bold = |doc: &Document| doc.tokens().iter().any(|t| matches!(t, Token::AttrOn(_)));
    for kind in ["ParagraphStyle", "CharacterStyle", "OpenStyle"] {
        let gone = style(kind, "StyleOffOn", "StyleDelete (\"My\"; IncludingCodes!; CurrentDoc!)");
        assert!(!bold(&gone) && styled(&gone) == 0 && gone.styles().iter().all(|s| s.name != "My"), "{kind}");
        let left = style(kind, "StyleOffOn", "StyleDelete (\"My\"; LeavingCodes!; CurrentDoc!)");
        assert!(bold(&left) && styled(&left) == 0, "{kind}");
        // WP keeps the packet with another type.
        assert!(left.wpd_prefix().unwrap().packets.iter().any(|p| p.packet_type == 0x2E && p.data[26] == 5));
    }
}

/// Counters by macro, with the codes and numbers live WP 8.1 wrote for the same commands.
#[test]
fn counters_are_made_changed_and_deleted() {
    use wp_core::Token;
    let codes = |source: &str| {
        let doc = run(source);
        let doc = wp_core::Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        let groups: Vec<u8> = doc.tokens().iter().filter_map(|t| if let Token::RawVariable(v) = t { (v.group >= 0xD8 && v.subgroup == 0).then_some(v.group) } else { None }).collect();
        (doc.plain_text(), groups)
    };
    assert_eq!(codes("CounterCreate (\"Cc\"; UpLetter!)\nCounterIncrement (\"Cc\"; 1)\nCounterDisplay (\"Cc\"; 1)"), ("B".into(), vec![0xDB, 0xDA]));
    assert_eq!(
        codes("CounterCreate (\"Cc\"; Numbers!)\nCounterEditLevel (\"Cc\"; 3)\nCounterEditLevelMethod (\"Cc\"; 2; LowLetter!)\nCounterDisplay (\"Cc\"; 2)"),
        ("a".into(), vec![0xDA])
    );
    let method = "CounterCreate (\"Cc\"; Numbers!)\nCounterDisplay (\"Cc\"; 1)\nCounterSetMethod (\"Cc\"; 1; UpperRoman!)\nCounterDisplay (\"Cc\"; 1)";
    assert_eq!(codes(method), ("1I".into(), vec![0xDA, 0xD9, 0xDA]));
    assert_eq!(codes("CounterCreate (\"Cc\"; Numbers!)\nCounterSetValue (\"Cc\"; 7)\nCounterDisplay (\"Cc\"; 1)"), ("7".into(), vec![0xD8, 0xDA]));
    let gone = "CounterCreate (\"Cc\"; Numbers!)\nCounterEditName (\"Cc\"; \"Dd\")\nCounterDisplay (\"Dd\"; 1)\nCounterDelete (\"Dd\")";
    assert_eq!(codes(gone).0, "1");
}
