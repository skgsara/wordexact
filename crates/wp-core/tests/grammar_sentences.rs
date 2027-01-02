//! How many mistakes of sentence structure the checker finds in sentences of our own, and how many right sentences it
//! marks (docs/re/40-tools-menu.md). `cargo test -p wp-core --test grammar_sentences -- --nocapture` prints both.

use wp_core::grammar::{check_grammar, GrammarOptions, RuleClass as C, RuleGroup};
use wp_core::Document;

fn found(text: &str) -> Vec<(C, String, String)> {
    let mut doc = Document::new();
    doc.insert_str(text);
    let options = GrammarOptions { off: C::ALL.into_iter().filter(|c| c.group() == RuleGroup::Style).collect(), ..Default::default() };
    check_grammar(&doc, 0..usize::MAX, &options).into_iter().map(|i| (i.class, i.text, i.suggestions.join("|"))).collect()
}

/// Found and all, by kind of mistake.
fn rates(list: &str) -> Vec<(&'static str, usize, usize)> {
    const KINDS: [(&str, &[C]); 7] = [
        ("agree", &[C::SubjectVerbAgreement]),
        ("splice", &[C::CommaSplice]),
        ("runon", &[C::RunOnSentence]),
        ("part", &[C::IncompleteSentence]),
        ("tense", &[C::TenseShift]),
        ("noun", &[C::NounPhrase]),
        ("verb", &[C::IncorrectVerbForm]),
    ];
    let mut out: Vec<(&str, usize, usize)> = KINDS.iter().map(|k| (k.0, 0, 0)).collect();
    for line in list.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let mut parts = line.splitn(3, '|').map(str::trim);
        let (Some(kind), Some(place), Some(text)) = (parts.next(), parts.next(), parts.next()) else { panic!("{line}") };
        let at = KINDS.iter().position(|k| k.0 == kind).unwrap();
        let all = found(text);
        let sentence = KINDS[at].0 != "agree" && KINDS[at].0 != "tense" && KINDS[at].0 != "noun" && KINDS[at].0 != "verb";
        let hit = all.iter().any(|i| KINDS[at].1.contains(&i.0) && (sentence || i.1 == place));
        out[at].2 += 1;
        out[at].1 += usize::from(hit);
        if !hit {
            println!("missed {kind}: {text} {all:?}");
        }
    }
    out
}

fn false_alarms(list: &str) -> (usize, usize) {
    let (mut alarms, mut sentences) = (0, 0);
    for line in list.lines() {
        sentences += line.split_inclusive(['.', '?', '!', ';']).count();
        for i in found(line) {
            println!("false alarm: {line} {i:?}");
            alarms += 1;
        }
    }
    (alarms, sentences)
}

fn measure(wrong: &str, right: &str) -> (usize, usize, usize, usize) {
    let rates = rates(wrong);
    let (alarms, sentences) = false_alarms(right);
    let (hits, all) = rates.iter().fold((0, 0), |a, r| (a.0 + r.1, a.1 + r.2));
    println!("found {hits} of {all}: {rates:?}; {alarms} false alarms in {sentences} right sentences");
    (hits, all, alarms, sentences)
}

/// The sentences the rules were made with.
#[test]
fn mistakes_of_structure_are_found_and_right_sentences_stay_silent() {
    let (hits, all, alarms, _) = measure(include_str!("data/grammar_wrong.txt"), include_str!("data/grammar_right.txt"));
    assert!(hits * 10 >= all * 9 && alarms == 0);
}

/// Sentences written afterwards, which say more about other text.
#[test]
fn a_second_list_of_sentences() {
    let (hits, all, alarms, _) = measure(include_str!("data/grammar_wrong_2.txt"), include_str!("data/grammar_right_2.txt"));
    assert!(hits * 10 >= all * 7 && alarms == 0);
}
