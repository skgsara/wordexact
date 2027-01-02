//! A checker for English grammar, punctuation and style, for Tools > Grammatik and
//! Grammar-As-You-Go (docs/re/40-tools-menu.md). The rules and texts are ours; only the names of
//! the rule classes and of the writing styles are those of WP's dialog. The rules here look at a few
//! neighbouring words, those in `structure` at clauses; both stay silent where such a look cannot decide.

mod structure;

use crate::codes::Token;
use crate::document::Document;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering::{Equal, Greater, Less};
use std::ops::Range;

/// A kind of problem, which can be switched off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleClass {
    // Style
    Abbreviation,
    Archaic,
    Cliche,
    Colloquial,
    EndOfSentencePreposition,
    Formalisms,
    GenderSpecific,
    LongSentence,
    PassiveVoice,
    Redundant,
    SecondPersonAddress,
    SplitInfinitive,
    VagueAdverb,
    Wordy,
    // Grammar
    Article,
    Comparative,
    DoubleNegative,
    Homonym,
    IncorrectVerbForm,
    Infinitive,
    PossessiveForm,
    PronounCase,
    SubjectVerbAgreement,
    CommaSplice,
    IncompleteSentence,
    NounPhrase,
    RunOnSentence,
    TenseShift,
    // Mechanical
    Capitalization,
    DoubledWord,
    Punctuation,
    QuestionMark,
    SplitWords,
    Unbalanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleGroup {
    Style,
    Grammar,
    Mechanical,
}

use RuleClass as C;

impl RuleClass {
    pub const ALL: [RuleClass; 34] = [
        C::Abbreviation, C::Archaic, C::Cliche, C::Colloquial, C::EndOfSentencePreposition, C::Formalisms,
        C::GenderSpecific, C::LongSentence, C::PassiveVoice, C::Redundant, C::SecondPersonAddress, C::SplitInfinitive,
        C::VagueAdverb, C::Wordy, C::Article, C::Comparative, C::DoubleNegative, C::Homonym, C::IncorrectVerbForm,
        C::Infinitive, C::PossessiveForm, C::PronounCase, C::SubjectVerbAgreement, C::CommaSplice, C::IncompleteSentence,
        C::NounPhrase, C::RunOnSentence, C::TenseShift, C::Capitalization, C::DoubledWord,
        C::Punctuation, C::QuestionMark, C::SplitWords, C::Unbalanced,
    ];

    /// The name in WP's dialog.
    pub fn name(self) -> &'static str {
        match self {
            C::Abbreviation => "Abbreviation",
            C::Archaic => "Archaic",
            C::Cliche => "Cliche",
            C::Colloquial => "Colloquial",
            C::EndOfSentencePreposition => "End-of-Sentence Preposition",
            C::Formalisms => "Formalisms",
            C::GenderSpecific => "Gender-Specific",
            C::LongSentence => "Long Sentence",
            C::PassiveVoice => "Passive Voice",
            C::Redundant => "Redundant",
            C::SecondPersonAddress => "Second-Person Address",
            C::SplitInfinitive => "Split Infinitive",
            C::VagueAdverb => "Vague Adverb",
            C::Wordy => "Wordy",
            C::Article => "Article",
            C::Comparative => "Comparative/Superlative",
            C::DoubleNegative => "Double Negative",
            C::Homonym => "Homonym",
            C::IncorrectVerbForm => "Incorrect Verb Form",
            C::Infinitive => "Infinitive",
            C::PossessiveForm => "Possessive Form",
            C::PronounCase => "Pronoun Case",
            C::SubjectVerbAgreement => "Subject-Verb Agreement",
            C::CommaSplice => "Comma Splice or Fused Sentence",
            C::IncompleteSentence => "Incomplete Sentence",
            C::NounPhrase => "Noun Phrase",
            C::RunOnSentence => "Run-on Sentence",
            C::TenseShift => "Tense Shift",
            C::Capitalization => "Capitalization",
            C::DoubledWord => "Doubled Word or Punctuation",
            C::Punctuation => "Punctuation",
            C::QuestionMark => "Question Mark",
            C::SplitWords => "Split Words",
            C::Unbalanced => "Unbalanced () or []",
        }
    }

    pub fn group(self) -> RuleGroup {
        if self < C::Article {
            RuleGroup::Style
        } else if self < C::Capitalization {
            RuleGroup::Grammar
        } else {
            RuleGroup::Mechanical
        }
    }
}

/// WP's writing styles. What each of them checks is our choice.
pub const WRITING_STYLES: [&str; 10] = [
    "General", "Advertising", "Business Letter", "Documentation", "Fiction", "Journalism", "Memo", "Proposal", "Report",
    "Technical",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Formality {
    #[default]
    Standard,
    Formal,
    Informal,
}

/// What is checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrammarOptions {
    /// Classes that are switched off.
    #[serde(default)]
    pub off: Vec<RuleClass>,
    /// A sentence with more words than this is long.
    pub long_sentence: usize,
    /// Passive sentences that may stand among ten.
    pub passive_of_ten: usize,
    /// Words that may stand between `to` and its verb.
    pub split_words: usize,
}

impl Default for GrammarOptions {
    fn default() -> Self {
        Self::for_style("General", Formality::Standard)
    }
}

impl GrammarOptions {
    /// The settings of one of [`WRITING_STYLES`].
    pub fn for_style(style: &str, formality: Formality) -> Self {
        let mut off = vec![C::EndOfSentencePreposition, C::SecondPersonAddress, C::Abbreviation];
        let (mut long_sentence, mut passive_of_ten) = (40, 3);
        match style {
            "Advertising" | "Fiction" => {
                off.extend([C::Cliche, C::Colloquial, C::PassiveVoice, C::VagueAdverb, C::LongSentence, C::Archaic]);
            }
            "Journalism" => long_sentence = 30,
            "Documentation" | "Technical" => passive_of_ten = 5,
            "Report" | "Proposal" => (long_sentence, passive_of_ten) = (45, 4),
            _ => {}
        }
        match formality {
            Formality::Standard => {}
            Formality::Formal => {
                off.retain(|c| !matches!(c, C::Colloquial | C::Abbreviation | C::SecondPersonAddress | C::EndOfSentencePreposition));
                off.push(C::Formalisms);
            }
            Formality::Informal => off.extend([C::Colloquial, C::SplitInfinitive, C::VagueAdverb, C::Wordy]),
        }
        off.sort();
        off.dedup();
        Self { off, long_sentence, passive_of_ten, split_words: 1 }
    }

    /// What is marked while typing: mistakes, not matters of taste.
    pub fn as_you_go() -> Self {
        let mut all = Self::default();
        all.off.extend(C::ALL.into_iter().filter(|c| c.group() == RuleGroup::Style));
        // A repeated word has the mark of the spell checker, and a half-typed sentence has open
        // brackets.
        all.off.extend([C::DoubledWord, C::Unbalanced, C::QuestionMark, C::IncompleteSentence]);
        all
    }

    pub fn checks(&self, class: RuleClass) -> bool {
        !self.off.contains(&class)
    }
}

/// One thing found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GrammarIssue {
    pub class: RuleClass,
    /// Places of the first and behind the last token it is about.
    pub start_tok: usize,
    pub end_tok: usize,
    pub text: String,
    pub message: String,
    /// What can stand there instead; empty for advice without one answer.
    pub suggestions: Vec<String>,
    /// The sentence it stands in.
    #[serde(skip)]
    pub sentence: Range<usize>,
}

/// Stands for something shown whose text is not known, such as a merge field.
const UNKNOWN: char = '\u{FFFC}';

#[derive(Debug, Clone)]
struct Word {
    /// Places in the characters of the paragraph.
    at: Range<usize>,
    text: String,
    low: String,
    /// What stands between the word before and this one.
    gap: String,
}

struct Sentence<'a> {
    w: &'a [Word],
    /// What follows the last word, up to the next sentence.
    end: String,
}

/// A paragraph: its characters with the places of their tokens.
struct Paragraph {
    chars: Vec<(usize, char)>,
    words: Vec<Word>,
}

impl Paragraph {
    fn new(chars: Vec<(usize, char)>) -> Self {
        let mut words: Vec<Word> = Vec::new();
        let (mut i, mut gap) = (0, String::new());
        let letter = |i: usize| chars.get(i).is_some_and(|c| c.1.is_alphanumeric() || c.1 == UNKNOWN);
        while i < chars.len() {
            if !letter(i) {
                gap.push(chars[i].1);
                i += 1;
                continue;
            }
            let from = i;
            while letter(i) || (matches!(chars.get(i), Some((_, '\'' | '’' | '-'))) && letter(i + 1)) {
                i += 1;
            }
            let text: String = chars[from..i].iter().map(|c| if c.1 == '’' { '\'' } else { c.1 }).collect();
            words.push(Word { at: from..i, low: text.to_lowercase(), text, gap: std::mem::take(&mut gap) });
        }
        Self { chars, words }
    }

    /// Sentences as ranges of words, with the text that follows each.
    fn sentences(&self) -> Vec<Sentence<'_>> {
        let mut out = Vec::new();
        let mut from = 0;
        for i in 1..=self.words.len() {
            let end = match self.words.get(i) {
                None => self.chars[self.words[i - 1].at.end..].iter().map(|c| c.1).collect(),
                Some(next) if ends_sentence(&self.words[i - 1], next) => next.gap.clone(),
                Some(_) => continue,
            };
            out.push(Sentence { w: &self.words[from..i], end });
            from = i;
        }
        out
    }
}

const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "vs", "etc", "no", "nos", "vol", "pp", "fig", "figs", "eq", "ca", "cf",
    "al", "inc", "ltd", "co", "corp", "dept", "est", "approx", "ave", "blvd", "rd", "tel", "ext", "ed", "eds", "rev", "gen",
    "col", "capt", "lt", "sgt", "gov", "sen", "rep", "hon", "jan", "feb", "mar", "apr", "jun", "jul", "aug", "sep", "sept",
    "oct", "nov", "dec", "mon", "tue", "wed", "thu", "fri", "sat", "sun", "art", "sec", "par", "para", "ch", "chap", "app",
    "min", "max", "misc", "ie", "eg", "viz", "ibid", "op", "cit", "seq", "ft", "lb", "lbs", "oz", "hr", "hrs", "mt", "pres",
    "dist", "div", "assn", "bros", "mfg", "intl", "natl", "univ", "ref", "refs", "supp", "stat", "cir", "ct", "cal", "mass",
    "conn", "calif", "tex", "fla", "wash", "penn", "ill", "mich", "minn", "wis", "ore", "ariz", "colo", "va", "pa", "ny",
    "ext", "incl", "excl", "resp", "temp", "spp", "var", "vars", "val", "vals", "corr", "args", "param", "params", "avg", "std", "orig", "anon", "trans", "subd", "cont", "attn", "asst", "sect",
];

fn ends_sentence(last: &Word, next: &Word) -> bool {
    let Some(at) = next.gap.find(['.', '!', '?']) else { return false };
    if !next.gap[at..].contains(char::is_whitespace) || next.text.starts_with(char::is_lowercase) {
        return false;
    }
    !(next.gap.starts_with('.') && (last.low.chars().count() == 1 || ABBREVIATIONS.contains(&&last.low[..])))
}

/// The paragraphs of `doc` in the tokens `range`, without deleted text and hidden codes.
fn paragraphs(doc: &Document, range: Range<usize>) -> Vec<Paragraph> {
    let mut out = Vec::new();
    let mut chars: Vec<(usize, char)> = Vec::new();
    let mut deleted = 0usize;
    let tokens = doc.tokens();
    let mut writing = doc.writing_at(range.start);
    for at in range.start..range.end.min(tokens.len()) {
        let Some(tok) = tokens.get(at) else { break };
        if let Token::RawFixed { code: 0xF1, payload } = &*tok {
            match payload.first() {
                Some(0) => deleted += 1,
                Some(1) => deleted = deleted.saturating_sub(1),
                _ => {}
            }
        }
        if deleted > 0 {
            continue;
        }
        writing.pass(&tok);
        // A part in another language, or without writing tools, is not read.
        if writing.tools_off || !crate::language::is_english(writing.language) {
            if !chars.is_empty() {
                out.push(Paragraph::new(std::mem::take(&mut chars)));
            }
            continue;
        }
        let shown = match &*tok {
            Token::RawVariable(v) if v.merge_code().is_some() => Some(UNKNOWN),
            // A number that is shown: that of a note stands right behind a word and is not read.
            Token::RawVariable(v) if v.group == 0xDA => chars.last().is_none_or(|c| c.1.is_whitespace()).then_some(UNKNOWN),
            tok => tok.to_plain_text(),
        };
        match shown {
            // A tab separates columns as often as it indents.
            Some('\n' | '\t') => out.push(Paragraph::new(std::mem::take(&mut chars))),
            Some(c) => chars.push((at, c)),
            None => {}
        }
    }
    out.push(Paragraph::new(chars));
    out.retain(|p| !p.words.is_empty());
    out
}

/// Words that are frequent in English and rare elsewhere.
const ENGLISH: &[&str] = &[
    "the", "and", "of", "to", "is", "are", "was", "were", "have", "has", "had", "that", "this", "with", "for", "not", "you",
    "they", "he", "she", "it", "we", "be", "been", "will", "would", "can", "could", "should", "from", "by", "which", "there",
    "their", "what", "when", "how", "your", "our", "his", "her", "its", "my", "i", "don't", "didn't", "doesn't", "than", "then",
    "these", "those", "an", "into", "who", "did", "does", "do", "must", "may", "if", "or", "as", "at",
];
const FOREIGN: &[&str] = &[
    "der", "die", "das", "und", "ist", "nicht", "mit", "ein", "eine", "auf", "für", "le", "la", "les", "des", "est", "et", "que",
    "une", "dans", "pour", "pas", "el", "los", "las", "por", "una", "con", "il", "di", "che", "het", "een", "van", "og", "att",
    "och", "som", "são", "não", "uma",
];

/// Whether the sentence reads as English prose, not as a heading, a list of names or another language.
fn is_english(w: &[Word]) -> bool {
    let count = |list: &[&str]| w.iter().filter(|x| list.contains(&&x.low[..])).count();
    let (own, other) = (count(ENGLISH), count(FOREIGN));
    own > other && own * 8 >= w.len() && !shouts(w)
}

/// All in capitals: a heading, where the rules about small letters fail.
fn shouts(w: &[Word]) -> bool {
    w.iter().filter(|x| x.text.chars().count() > 1).all(|x| !x.text.chars().any(char::is_lowercase))
}

struct Finder<'a> {
    options: &'a GrammarOptions,
    out: Vec<GrammarIssue>,
    /// Whether each of the last sentences was passive.
    passive: std::collections::VecDeque<bool>,
    /// A paragraph before left a round or a square bracket open.
    open_before: [bool; 2],
}

fn any(word: &str, list: &[&str]) -> bool {
    list.contains(&word)
}

/// `new` with a capital if `old` had one.
fn like(old: &str, new: &str) -> String {
    match new.chars().next() {
        Some(first) if old.starts_with(char::is_uppercase) && old != "I" => first.to_uppercase().collect::<String>() + &new[first.len_utf8()..],
        _ => new.to_string(),
    }
}

impl Finder<'_> {
    /// Report the words `r` of a sentence, unless their class is off.
    fn report(&mut self, p: &Paragraph, s: &Sentence, class: RuleClass, r: Range<usize>, new: &[&str], message: &str) {
        let (Some(a), Some(b)) = (s.w.get(r.start), s.w.get(r.end - 1)) else { return };
        let new: Vec<String> = new.iter().map(|n| like(&a.text, n)).collect();
        self.report_chars(p, class, a.at.start..b.at.end, new, message, s);
    }

    fn report_chars(&mut self, p: &Paragraph, class: RuleClass, at: Range<usize>, new: Vec<String>, message: &str, s: &Sentence) {
        if !self.options.checks(class) || at.is_empty() {
            return;
        }
        let tokens = |r: Range<usize>| p.chars[r.start].0..p.chars[r.end - 1].0 + 1;
        let sentence = match (s.w.first(), s.w.last()) {
            (Some(a), Some(b)) => tokens(a.at.start..b.at.end),
            _ => tokens(0..p.chars.len()),
        };
        let text = p.chars[at.clone()].iter().map(|c| c.1).collect();
        let Range { start, end } = tokens(at);
        self.out.push(GrammarIssue { class, start_tok: start, end_tok: end, text, message: message.to_string(), suggestions: new, sentence });
    }

    fn sentence(&mut self, p: &Paragraph, s: &Sentence) {
        let w = s.w;
        // Words are neighbours when only spaces stand between them.
        let next_to = |i: usize| i > 0 && i < w.len() && w[i].gap.chars().all(|c| c == ' ') && !w[i].gap.is_empty();
        let low = |i: usize| w.get(i).map_or("", |x| &x.low[..]);
        // The following word, if it is a neighbour.
        let after = |i: usize| if next_to(i + 1) { low(i + 1) } else { "" };
        let before = |i: usize| if next_to(i) { low(i - 1) } else { "" };
        for i in 0..w.len() {
            self.article(p, s, i, next_to(i + 1));
            // The subject opens a clause: nothing can stand in front that would take the verb.
            let opens = i == 0
                || w[i].gap.starts_with([',', ';', ':'])
                || any(before(i), &["because", "but", "when", "while", "although", "since", "so", "where", "whereas", "unless"]);
            if opens {
                self.agreement(p, s, i, after(i), i == 0);
            }
            self.verbs(p, s, i, &after, &before);
            self.homonyms(p, s, i, &after, &before);
            self.phrases(p, s, i, &next_to);
        }
        self.whole(p, s, &after);
        self.structure(p, s);
    }

    fn article(&mut self, p: &Paragraph, s: &Sentence, i: usize, neighbour: bool) {
        let (Some(a), Some(n)) = (s.w.get(i), s.w.get(i + 1)) else { return };
        if !neighbour || !matches!(&a.text[..], "a" | "an" | "A" | "An") || !n.text.starts_with(|c: char| c.is_ascii_lowercase()) {
            return;
        }
        // "Class A explosive": only at the start of a sentence is a capital A surely the article.
        if a.text == "A" && i > 0 {
            return;
        }
        // "an nth", "an x-ray": the name of the letter is spoken.
        let mut letters = n.low.chars();
        let spelled = letters.next().is_some_and(|c| "fhlmnrsx".contains(c)) && letters.next().is_some_and(|c| !"aeiouy".contains(c));
        if a.low == "an" && spelled {
            return;
        }
        // "Section A is", "a in the formula": the letter, not the article.
        const NO_NOUN: &[&str] = &[
            "in", "is", "as", "and", "are", "at", "or", "of", "on", "if", "it", "i", "un", "una", "am", "an", "along", "also", "all",
            "any", "after", "at", "above", "a", "ad", "et", "est", "en", "el", "al", "either", "about", "again", "into", "its",
        ];
        if any(&n.low, NO_NOUN) || n.low.chars().count() < 2 || !n.low.chars().all(|c| c.is_ascii_alphabetic() || c == '-' || c == '\'') {
            return;
        }
        // Without a vowel it is an abbreviation, and is spelled out.
        if !n.low.contains(['a', 'e', 'i', 'o', 'u', 'y']) {
            return;
        }
        const LIKE_Y_OR_W: &[&str] = &["uni", "use", "usa", "usu", "uti", "ute", "ura", "uro", "uri", "unanim", "ubi", "uki", "eu", "ewe", "one", "once", "ouija", "ufo"];
        const NOT_YOO: &[&str] = &["unin", "unim", "unid", "unil", "uniss"];
        const SILENT_H: &[&str] = &["hour", "honest", "honor", "honour", "heir"];
        let begins = |list: &[&str]| list.iter().any(|b| n.low.starts_with(b));
        let vowel = if begins(SILENT_H) {
            true
        } else if n.low.starts_with('h') {
            // Both "a historic" and "an historic" are written.
            if a.low == "an" && ["hi", "ho", "he", "ha", "hy"].iter().any(|b| n.low.starts_with(b)) && n.low.len() > 7 {
                return;
            }
            false
        } else if begins(LIKE_Y_OR_W) && !begins(NOT_YOO) {
            n.low.starts_with("one") && !matches!(&n.low[..], "one" | "one's" | "ones") && !n.low.starts_with("one-")
        } else {
            n.low.starts_with(['a', 'e', 'i', 'o', 'u'])
        };
        let want = if vowel { "an" } else { "a" };
        if a.low != want {
            let message = format!("The word \"{}\" begins with the sound of a {}, so \"{want}\" stands before it.", n.text, if vowel { "vowel" } else { "consonant" });
            self.report(p, s, C::Article, i..i + 1, &[want], &message);
        }
    }

    fn agreement(&mut self, p: &Paragraph, s: &Sentence, i: usize, verb: &str, first: bool) {
        let subject = &s.w[i].low[..];
        let wrong: &[(&str, &str)] = match subject {
            "he" | "she" | "it" => &[("are", "is"), ("am", "is"), ("have", "has"), ("do", "does"), ("don't", "doesn't"), ("haven't", "hasn't"), ("aren't", "isn't")],
            "i" => &[("is", "am"), ("are", "am"), ("has", "have"), ("does", "do"), ("doesn't", "don't"), ("hasn't", "haven't")],
            "we" | "they" | "you" => &[
                ("is", "are"), ("am", "are"), ("was", "were"), ("has", "have"), ("does", "do"), ("doesn't", "don't"), ("hasn't", "haven't"),
                ("isn't", "aren't"), ("wasn't", "weren't"),
            ],
            "this" | "that" if first => &[("are", "is"), ("were", "was"), ("have", "has"), ("aren't", "isn't"), ("don't", "doesn't")],
            "these" | "those" if first => &[("is", "are"), ("was", "were"), ("has", "have"), ("isn't", "aren't"), ("doesn't", "don't")],
            _ => return,
        };
        let Some((_, right)) = wrong.iter().find(|x| x.0 == verb) else { return };
        // "It do" can follow a subjunctive only inside a clause, and that is no opening. "I" can be a number.
        if subject == "i" && s.w[i].text != "I" {
            return;
        }
        let many = !matches!(subject, "he" | "she" | "it" | "this" | "that" | "i");
        let what = if subject == "i" { "\"I\"".to_string() } else { format!("\"{}\" ({})", s.w[i].text, if many { "plural" } else { "singular" }) };
        self.report(p, s, C::SubjectVerbAgreement, i + 1..i + 2, &[right], &format!("The subject {what} goes with the verb \"{right}\"."));
    }

    fn verbs<'s>(&mut self, p: &Paragraph, s: &'s Sentence, i: usize, after: &dyn Fn(usize) -> &'s str, before: &dyn Fn(usize) -> &'s str) {
        /// Past form, form after "have", plain form. Forms that are nouns too are left out.
        const IRREGULAR: &[(&str, &str, &str)] = &[
            ("went", "gone", "go"), ("ate", "eaten", "eat"), ("began", "begun", "begin"), ("broke", "broken", "break"),
            ("chose", "chosen", "choose"), ("drank", "drunk", "drink"), ("drove", "driven", "drive"), ("flew", "flown", "fly"),
            ("froze", "frozen", "freeze"), ("gave", "given", "give"), ("grew", "grown", "grow"), ("knew", "known", "know"),
            ("sang", "sung", "sing"), ("shook", "shaken", "shake"), ("spoke", "spoken", "speak"), ("swam", "swum", "swim"),
            ("took", "taken", "take"), ("threw", "thrown", "throw"), ("tore", "torn", "tear"), ("wrote", "written", "write"),
            ("came", "come", "come"), ("became", "become", "become"), ("did", "done", "do"),
        ];
        let word = &s.w[i].low[..];
        let next = after(i);
        let Some((_, done, plain)) = IRREGULAR.iter().find(|v| v.0 == next) else {
            if any(word, &["didn't", "doesn't", "don't", "couldn't", "wouldn't", "can't", "won't", "shouldn't"]) && any(next, &["got", "had", "was", "were", "has"]) {
                let right = match next {
                    "got" => "get",
                    "had" | "has" => "have",
                    _ => "be",
                };
                self.report(p, s, C::IncorrectVerbForm, i + 1..i + 2, &[right], &format!("After \"{word}\" the verb has its plain form, \"{right}\"."));
            }
            return;
        };
        if word == "not" && any(before(i), &["did", "does", "do"]) {
            self.report(p, s, C::IncorrectVerbForm, i + 1..i + 2, &[plain], &format!("After \"{} not\" the verb has its plain form, \"{plain}\".", before(i)));
            return;
        }
        let have = any(word, &["have", "has", "had", "haven't", "hasn't", "hadn't", "having", "i've", "we've", "they've", "you've"]);
        // "All the money they had went to him": another verb stands there already.
        let relative = word == "had" && any(before(i), &["he", "she", "it", "we", "they", "i", "you", "who", "that"]) && i > 1;
        // "What they have did not help": the verb of another clause.
        let clause = next == "did" && any(after(i + 1), &["not", "the", "it", "a", "so", "they", "he", "she", "you", "we", "i"]);
        if have && !relative && !clause && !any(before(i), &["to", "what"]) {
            self.report(p, s, C::IncorrectVerbForm, i + 1..i + 2, &[done], &format!("After \"{word}\" stands \"{done}\", not \"{next}\"."));
        } else if any(word, &["didn't", "doesn't", "don't", "couldn't", "wouldn't", "can't", "won't", "shouldn't", "could", "would", "should", "must"]) {
            self.report(p, s, C::IncorrectVerbForm, i + 1..i + 2, &[plain], &format!("After \"{word}\" the verb has its plain form, \"{plain}\"."));
        } else if word == "to" && next != "did" && !any(before(i), &["according", "came", "back", "went", "got", "person", "used"]) {
            self.report(p, s, C::Infinitive, i + 1..i + 2, &[plain], &format!("After \"to\" the verb has its plain form, \"{plain}\"."));
        }
    }

    fn homonyms<'s>(&mut self, p: &Paragraph, s: &'s Sentence, i: usize, after: &dyn Fn(usize) -> &'s str, before: &dyn Fn(usize) -> &'s str) {
        const DETERMINER: &[&str] = &["the", "a", "an", "my", "your", "his", "her", "our", "their", "this", "that", "these", "those"];
        let word = &s.w[i].low[..];
        let (next, second) = (after(i), if after(i).is_empty() { "" } else { after(i + 1) });
        let opens = i == 0 || any(before(i), &["because", "but", "that", "if", "when", "think", "know", "believe", "so"]);
        match word {
            "could" | "should" | "would" | "might" | "must" | "couldn't" | "shouldn't" | "wouldn't"
                if next == "of" && !any(second, &["course", "necessity", "the", ""]) =>
            {
                self.report(p, s, C::Homonym, i + 1..i + 2, &["have"], &format!("\"{word} of\" sounds like \"{word} have\", which is meant here."));
            }
            "their" if any(next, &["is", "are", "was", "were", "isn't", "aren't", "wasn't", "weren't"]) => {
                self.report(p, s, C::Homonym, i..i + 1, &["there"], "\"Their\" shows who owns something. Before this verb stands \"there\".");
            }
            "there" if any(next, &["own", "selves"]) => {
                self.report(p, s, C::Homonym, i..i + 1, &["their"], "\"There\" is a place. Who owns something is shown by \"their\".");
            }
            "your" if opens && (any(next, &["welcome", "not", "the", "a", "an", "very"]) || (next == "going" && second == "to")) => {
                self.report(p, s, C::Homonym, i..i + 1, &["you're"], "\"Your\" shows who owns something. \"You are\" is shortened to \"you're\".");
            }
            "its" if opens && any(next, &["the", "a", "an", "not", "been", "too", "very"]) => {
                self.report(p, s, C::Homonym, i..i + 1, &["it's"], "\"Its\" shows who owns something. \"It is\" and \"it has\" are shortened to \"it's\".");
            }
            "it's" if next == "own" => {
                self.report(p, s, C::PossessiveForm, i..i + 1, &["its"], "\"It's\" means \"it is\". Who owns something is shown by \"its\".");
            }
            "then" if any(before(i), &["more", "less", "rather", "larger", "smaller", "higher", "lower", "greater", "older", "younger", "faster", "better", "worse", "longer", "shorter"])
                && (any(next, DETERMINER) || any(next, &["he", "she", "it", "we", "they", "i", "you", "one", "two", "ever"]) || next.starts_with(|c: char| c.is_ascii_digit()))
                && !next.is_empty() =>
            {
                // "It got better then the next day": only with a verb can the time be meant.
                if !any(before(i), &["better", "worse", "longer", "shorter"]) || any(next, &["i", "he", "she", "you", "ever"]) {
                    self.report(p, s, C::Homonym, i..i + 1, &["than"], "\"Then\" is a time. A comparison has \"than\".");
                }
            }
            "then" if any(before(i), &["taller", "bigger", "smarter", "stronger", "larger", "smaller", "older", "younger", "faster", "better", "worse"])
                && any(next, &["me", "him", "them", "us"]) =>
            {
                self.report(p, s, C::Homonym, i..i + 1, &["than"], "\"Then\" is a time. A comparison has \"than\".");
            }
            "affect" if any(before(i), &["an", "any", "no", "the"]) && next == "on" => {
                self.report(p, s, C::Homonym, i..i + 1, &["effect"], "The noun is \"effect\"; \"affect\" is a verb.");
            }
            "to" if next == "much" && !any(second, &["of", "the", ""]) && any(before(i), &["is", "was", "are", "were", "far", "way", "spend", "spent"]) => {
                self.report(p, s, C::Homonym, i..i + 1, &["too"], "More than enough is \"too much\".");
            }
            _ => {}
        }
    }

    fn phrases(&mut self, p: &Paragraph, s: &Sentence, i: usize, next_to: &dyn Fn(usize) -> bool) {
        for (class, message, list) in PHRASES {
            for (phrase, new) in *list {
                let n = phrase.split(' ').count();
                let fits = phrase.split(' ').enumerate().all(|(k, part)| {
                    s.w.get(i + k).is_some_and(|w| w.low == part) && (k == 0 || next_to(i + k))
                });
                // "Chairman Smith" is a title.
                if fits && !(*class == C::GenderSpecific && s.w[i].text != s.w[i].low) {
                    let new: Vec<&str> = new.split('|').filter(|x| !x.is_empty()).collect();
                    self.report(p, s, *class, i..i + n, &new, message);
                    return;
                }
            }
        }
    }

    /// Rules about more than a few words.
    fn whole<'s>(&mut self, p: &Paragraph, s: &'s Sentence, after: &dyn Fn(usize) -> &'s str) {
        let w = s.w;
        let low = |i: usize| w.get(i).map_or("", |x| &x.low[..]);
        for i in 0..w.len() {
            let (word, next) = (low(i), after(i));
            // Two words that deny.
            if any(word, &["don't", "didn't", "doesn't", "can't", "couldn't", "won't", "wouldn't", "ain't", "haven't", "never"])
                && any(next, &["have", "need", "want", "know", "see", "do", "get", "got", "say", "said", "make", "give", "had"])
            {
                let deny = after(i + 1);
                if any(deny, &["no", "nothing", "nobody", "none"]) && after(i + 2) != "but" && !(deny == "no" && any(after(i + 2), &["such", "longer", "one", "more", "matter", ""])) {
                    let right = match deny {
                        "no" | "none" => "any",
                        "nothing" => "anything",
                        _ => "anybody",
                    };
                    self.report(p, s, C::DoubleNegative, i + 2..i + 3, &[right], &format!("\"{word}\" and \"{deny}\" both deny. Together they say the opposite."));
                }
            }
            if any(word, &["more", "most"]) {
                const MORE: &[(&str, &str)] = &[
                    ("better", "better"), ("worse", "worse"), ("easier", "easier"), ("simpler", "simpler"), ("happier", "happier"), ("bigger", "bigger"),
                    ("faster", "faster"), ("cheaper", "cheaper"), ("best", "best"), ("worst", "worst"), ("easiest", "easiest"), ("biggest", "biggest"), ("fastest", "fastest"),
                ];
                let most = next.ends_with("st");
                if let Some((_, right)) = MORE.iter().find(|m| m.0 == next && (word == "most") == most) {
                    self.report(p, s, C::Comparative, i..i + 2, &[right], &format!("\"{next}\" is a comparison by itself, without \"{word}\"."));
                }
            }
            if word == "between" && next == "you" && after(i + 1) == "and" && after(i + 2) == "i" {
                self.report(p, s, C::PronounCase, i + 3..i + 4, &["me"], "After \"between\" stands \"me\", not \"I\".");
            }
            if word == "i" && w[i].text == "i" && any(next, &["am", "was", "have", "had", "will", "would", "can", "could", "think", "know", "want", "don't", "didn't", "can't"]) {
                self.report(p, s, C::Capitalization, i..i + 1, &["I"], "The word \"I\" has a capital.");
            }
            if any(&w[i].text, &["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "january", "february", "april", "september", "october", "november", "december", "english", "french", "german", "european", "american"]) {
                let big = like("X", word);
                self.report(p, s, C::Capitalization, i..i + 1, &[&big], &format!("\"{big}\" has a capital."));
            }
            if w[i].low == low(i + 1) && !after(i).is_empty() && w[i].low.chars().all(char::is_alphabetic) && w[i].low.chars().count() > 1
                && !any(word, &["that", "had", "very", "many", "so", "much", "no", "yes", "ha", "bye", "blah", "really", "is", "in", "on", "do", "her", "there", "now", "with", "from", "for"])
                // "As they need to to support it", "I tried this this morning".
                && !(word == "to" && any(after(i + 1), PLAIN_VERBS))
                && !(word == "this" && any(after(i + 1), &["morning", "afternoon", "evening", "week", "month", "year", "time"]))
                // "Walla Walla", "Rattus rattus", "the program PROGRAM" and other names; "rumor has it it may".
                && w[i + 1].text == w[i + 1].low && (w[i].text == w[i].low || (i == 0 && any(word, ENGLISH))) && !any(word, &["it", "one"])
            {
                let once = w[i].text.clone();
                self.report(p, s, C::DoubledWord, i..i + 2, &[&once], "This word stands here twice.");
            }
            if word == "to" && any(after(i + 1), PLAIN_VERBS) && next.ends_with("ly") && next.len() > 4
                && !any(next, &["only", "family", "supply", "apply", "reply", "early", "daily", "july", "italy", "assembly", "comply", "rely", "multiply", "fly", "imply"])
                && self.options.split_words == 0
            {
                self.report(p, s, C::SplitInfinitive, i..i + 3, &[], "A word stands between \"to\" and its verb.");
            }
            if word == "to" && self.options.split_words > 0 {
                // More words than are allowed, all of them adverbs.
                let n = (1..=4).take_while(|k| { let x = low(i + k); w.get(i + k).is_some_and(|y| y.gap.trim().is_empty()) && x.len() > 4 && x.ends_with("ly") }).count();
                if n > self.options.split_words && any(low(i + n + 1), PLAIN_VERBS) {
                    self.report(p, s, C::SplitInfinitive, i..i + n + 2, &[], "Several words stand between \"to\" and its verb.");
                }
            }
        }
        if w.len() > self.options.long_sentence {
            let n = w.len();
            self.report(p, s, C::LongSentence, 0..n, &[], &format!("This sentence has {n} words. Shorter ones are easier to read."));
        }
        let passive = (0..w.len()).find_map(|i| passive_at(w, i, after));
        if s.end.trim_start_matches(['"', '”', ')']).starts_with(['.', '!', '?']) && w.len() > 3 {
            self.passive.push_back(passive.is_some());
            if self.passive.len() > 10 {
                self.passive.pop_front();
            }
            let now = self.passive.iter().filter(|x| **x).count();
            if let Some(r) = passive.filter(|_| now > self.options.passive_of_ten) {
                self.report(p, s, C::PassiveVoice, r, &[], &format!("{now} of the last {} sentences are passive. Say who does it.", self.passive.len()));
            }
        }
        let last = low(w.len() - 1);
        if s.end.starts_with('.') && w.len() > 4 && any(last, &["of", "with", "for", "from", "at", "to"]) {
            self.report(p, s, C::EndOfSentencePreposition, w.len() - 1..w.len(), &[], &format!("The sentence ends with \"{last}\". Formal English puts it before the word it belongs to."));
        }
        // "Where is it." A question that begins with its verb and has one clause.
        if s.end.trim_end() == "." && (3..=12).contains(&w.len()) && any(low(0), &["how", "why", "where", "when", "who", "what"])
            && any(after(0), &["do", "does", "did", "is", "are", "can", "could", "will", "would", "should"])
            && any(after(1), &["you", "he", "she", "it", "they", "we", "i"])
            && !(low(0) == "what" && any(after(0), &["is", "are"]))
            && !w[1..].iter().any(|x| x.gap.contains([',', ';', ':', '?', '!', '.']))
        {
            let at = w[w.len() - 1].at.end;
            self.report_chars(p, C::QuestionMark, at..at + 1, vec!["?".into()], "This reads as a question, which ends with a question mark.", s);
        }
    }

    /// Spaces, commas and brackets.
    fn marks(&mut self, p: &Paragraph) {
        let none = Sentence { w: &[], end: String::new() };
        let c = |i: usize| p.chars.get(i).map_or(' ', |c| c.1);
        let word_at = |i: usize| p.words.binary_search_by(|w| if w.at.end <= i { Less } else if w.at.start > i { Greater } else { Equal }).ok();
        for i in 1..p.chars.len() {
            match c(i) {
                ',' | ';' if c(i - 1) == ' ' && i > 1 && c(i - 2).is_alphabetic() && c(i + 1) == ' ' => {
                    self.report_chars(p, C::Punctuation, i - 1..i + 1, vec![c(i).to_string()], "No space stands before this mark.", &none);
                }
                ',' if c(i + 1) == ',' && c(i - 1).is_alphabetic() && c(i + 2) == ' ' => {
                    self.report_chars(p, C::DoubledWord, i..i + 2, vec![",".into()], "This mark stands here twice.", &none);
                }
                ',' if c(i - 1).is_lowercase() && c(i + 1).is_lowercase() => {
                    // Lists of names in programs have no spaces at all.
                    let (Some(a), Some(b)) = (word_at(i - 1), word_at(i + 1)) else { continue };
                    let prose = |w: &Word| w.low.len() > 2 && w.low.chars().all(char::is_alphabetic);
                    let spaced = |k: Option<&Word>| k.is_some_and(|w| w.gap.trim_start_matches([',', '.']) == " ");
                    if prose(&p.words[a]) && prose(&p.words[b]) && spaced(p.words.get(a)) && spaced(p.words.get(b + 1)) {
                        self.report_chars(p, C::Punctuation, i..i + 1, vec![", ".into()], "A space stands after a comma.", &none);
                    }
                }
                _ => {}
            }
        }
        for w in p.words.windows(2) {
            // The next sentence begins with a small letter.
            let known = w[0].text.chars().all(char::is_lowercase) && w[0].low.len() > 2 && !any(&w[0].low, ABBREVIATIONS);
            // "spp. and", "var. from": only behind a whole word does the full stop end a sentence.
            let known = known && crate::SpellDictionary::new().check_word(&w[0].text);
            if matches!(&w[1].gap[..], ". " | ".  ") && known && w[1].text.chars().all(char::is_lowercase) && w[1].low.len() > 1 && any(&w[1].low, ENGLISH) {
                let new = like("X", &w[1].text);
                self.report_chars(p, C::Capitalization, w[1].at.clone(), vec![new], "A sentence begins with a capital.", &none);
            }
        }
        for (kind, (open, close)) in [('(', ')'), ('[', ']')].into_iter().enumerate() {
            let mut stack: Vec<usize> = Vec::new();
            let mut extra = None;
            for i in 0..p.chars.len() {
                if c(i) == open {
                    stack.push(i);
                } else if c(i) == close && stack.pop().is_none() && extra.is_none() {
                    extra = Some(i);
                }
            }
            // "a)" and "12)" number the parts of a list; ":)" and a lone bracket are signs.
            let numbered = |i: usize| {
                let from = (0..i).rev().find(|&k| !c(k).is_alphanumeric() && c(k) != '.').map_or(0, |k| k + 1);
                i - from <= 4
            };
            // A line of a typed table or address ends anywhere; the partner stands in the next one.
            let whole = p.chars.iter().rev().map(|c| c.1).find(|c| !c.is_whitespace()).is_some_and(|c| matches!(c, '.' | '!' | '?'));
            let carried = self.open_before[kind];
            self.open_before[kind] = !stack.is_empty() || (carried && extra.is_none());
            let message = format!("This \"{open}\" or \"{close}\" has no partner in the paragraph.");
            if let Some(i) = extra.filter(|&i| i > 0 && whole && !carried && !numbered(i) && p.words.len() > 5) {
                self.report_chars(p, C::Unbalanced, i..i + 1, Vec::new(), &message, &none);
            } else if let Some(&i) = stack.first().filter(|&&i| whole && p.words.len() > 5 && c(i + 1).is_alphanumeric() && i > 0) {
                self.report_chars(p, C::Unbalanced, i..i + 1, Vec::new(), &message, &none);
            }
        }
    }
}

/// A form of "be" and the verb after it, as in "was written".
fn passive_at<'s>(w: &[Word], i: usize, after: &dyn Fn(usize) -> &'s str) -> Option<Range<usize>> {
    const STATES: &[&str] = &[
        "need", "interested", "concerned", "supposed", "used", "tired", "excited", "pleased", "married", "united", "advanced", "limited",
        "detailed", "experienced", "qualified", "located", "indeed", "red", "hundred", "sacred", "scared", "worried", "bored", "delighted",
        "satisfied", "involved", "related", "convinced", "determined", "committed", "dedicated", "prepared", "opposed", "embarrassed",
    ];
    const DONE: &[&str] = &[
        "written", "taken", "given", "made", "done", "seen", "known", "shown", "found", "held", "kept", "sent", "told", "built", "brought",
        "bought", "sold", "paid", "chosen", "driven", "eaten", "broken", "stolen", "thrown", "drawn", "begun", "caught", "taught", "heard",
    ];
    if !any(&w[i].low, &["is", "are", "was", "were", "be", "been", "being"]) {
        return None;
    }
    let mut at = i + 1;
    let mut verb = after(i);
    if verb == "not" || (verb.ends_with("ly") && verb.len() > 4) {
        (verb, at) = (after(at), at + 1);
    }
    let passive = any(verb, DONE) || (verb.ends_with("ed") && verb.len() > 4 && !any(verb, STATES));
    passive.then(|| i..at + 1)
}

/// Verbs that are common after "to".
const PLAIN_VERBS: &[&str] = &[
    "be", "have", "do", "make", "take", "give", "get", "go", "see", "find", "use", "work", "help", "show", "keep", "bring", "write",
    "provide", "understand", "change", "move", "improve", "increase", "reduce", "support", "develop", "consider", "explain", "examine",
    "follow", "learn", "believe", "discuss", "review", "create", "remove", "destroy", "answer", "say", "tell", "think", "know", "read",
];

type Phrases = (RuleClass, &'static str, &'static [(&'static str, &'static str)]);

/// Expressions and what can stand for them, divided by `|`.
const PHRASES: &[Phrases] = &[
    (C::Wordy, "Fewer words say the same.", &[
        ("in order to", "to"), ("due to the fact that", "because"), ("in spite of the fact that", "although"), ("at this point in time", "now"),
        ("at the present time", "now"), ("at that point in time", "then"), ("in the event that", "if"), ("for the purpose of", "for|to"),
        ("in the near future", "soon"), ("with regard to", "about"), ("with reference to", "about"), ("in regard to", "about"),
        ("a large number of", "many"), ("a great number of", "many"), ("the majority of", "most"), ("is able to", "can"), ("are able to", "can"),
        ("has the ability to", "can"), ("have the ability to", "can"), ("on a daily basis", "daily"), ("on a weekly basis", "weekly"),
        ("on a monthly basis", "monthly"), ("on a regular basis", "regularly"), ("by means of", "by|with"), ("prior to", "before"),
        ("subsequent to", "after"), ("until such time as", "until"), ("in the process of", ""), ("the fact that", ""),
    ]),
    (C::Redundant, "One of these words already says it.", &[
        ("past history", "history"), ("free gift", "gift"), ("end result", "result"), ("final outcome", "outcome"), ("close proximity", "proximity"),
        ("advance planning", "planning"), ("advance warning", "warning"), ("completely eliminate", "eliminate"), ("completely finished", "finished"),
        ("each and every", "each|every"), ("return back", "return"), ("returned back", "returned"), ("repeat again", "repeat"), ("combine together", "combine"),
        ("join together", "join"), ("merge together", "merge"), ("refer back", "refer"), ("basic fundamentals", "fundamentals"), ("new innovation", "innovation"),
        ("unexpected surprise", "surprise"), ("mutual cooperation", "cooperation"), ("added bonus", "bonus"), ("true fact", "fact"), ("true facts", "facts"),
        ("future plans", "plans"), ("first and foremost", "first"), ("still remains", "remains"), ("absolutely essential", "essential"),
        ("totally unique", "unique"), ("very unique", "unique"), ("reason is because", "reason is that"),
        ("twelve noon", "noon"), ("twelve midnight", "midnight"), ("exact same", "same"), ("general consensus", "consensus"),
    ]),
    (C::Cliche, "This expression is worn by much use.", &[
        ("at the end of the day", ""), ("last but not least", ""), ("few and far between", ""), ("tip of the iceberg", ""), ("think outside the box", ""),
        ("easier said than done", ""), ("needless to say", ""), ("when all is said and done", ""), ("leave no stone unturned", ""), ("in this day and age", "now"),
        ("the bottom line", ""), ("better late than never", ""), ("crystal clear", "clear"), ("by leaps and bounds", ""), ("state of the art", ""),
        ("a level playing field", ""), ("dead as a doornail", ""), ("white as a sheet", ""), ("in the nick of time", ""), ("food for thought", ""),
    ]),
    (C::Archaic, "This word is out of use.", &[
        ("amongst", "among"), ("whilst", "while"), ("betwixt", "between"), ("hath", "has"), ("doth", "does"), ("forsooth", ""), ("methinks", "I think"),
        ("whence", "from where"), ("whither", "where"), ("ere", "before"), ("oft", "often"), ("perchance", "perhaps"), ("verily", "truly"),
    ]),
    (C::Formalisms, "A plainer word does.", &[
        ("aforementioned", ""), ("heretofore", "until now"), ("hereinafter", "from here on"), ("herewith", ""), ("notwithstanding the fact that", "although"),
        ("pursuant to", "under|by"), ("thereof", ""), ("therein", "in it"), ("wherein", "in which|where"), ("whereof", ""), ("utilize", "use"), ("utilizes", "uses"),
        ("utilized", "used"), ("utilizing", "using"), ("commence", "begin|start"), ("commenced", "began|started"), ("ascertain", "find out"), ("endeavor to", "try to"),
        ("per annum", "a year"), ("enclosed please find", "enclosed is"), ("as per", "as|by"),
    ]),
    (C::Colloquial, "This belongs to speech.", &[
        ("gonna", "going to"), ("wanna", "want to"), ("gotta", "have to"), ("kinda", "rather"), ("sorta", "rather"), ("ain't", "isn't|aren't"), ("alot", "a lot"),
        ("a whole lot", "much|many"), ("a bunch of", "many"), ("dunno", "don't know"), ("lemme", "let me"), ("y'all", "you"), ("irregardless", "regardless"),
        ("anyways", "anyway"), ("could care less", "couldn't care less"), ("alright", "all right"), ("try and", "try to"),
    ]),
    (C::GenderSpecific, "This word leaves out half of the people, unless one man is meant.", &[
        ("chairman", "chair|chairperson"), ("fireman", "firefighter"), ("firemen", "firefighters"), ("policeman", "police officer"), ("policemen", "police officers"),
        ("mailman", "mail carrier"), ("mankind", "humanity|people"), ("manpower", "staff|workers"), ("salesman", "salesperson"), ("salesmen", "salespeople"),
        ("spokesman", "spokesperson"), ("businessman", "business person"), ("businessmen", "business people"), ("stewardess", "flight attendant"),
        ("workman", "worker"), ("workmen", "workers"), ("congressman", "representative"), ("foreman", "supervisor"), ("man-made", "artificial"), ("housewife", "homemaker"),
    ]),
    (C::VagueAdverb, "This word adds little.", &[
        ("basically", ""), ("really very", "very"), ("very very", "very"), ("literally", ""), ("quite a bit", "much"), ("pretty much", "mostly|almost"), ("totally", ""),
    ]),
    (C::Abbreviation, "Formal text has the whole word.", &[
        ("asap", "as soon as possible"), ("fyi", "for your information"), ("btw", "by the way"), ("dept", "department"), ("govt", "government"), ("approx", "about"),
    ]),
    (C::SecondPersonAddress, "This speaks to the reader.", &[("you", ""), ("your", ""), ("yours", ""), ("yourself", ""), ("you're", ""), ("you'll", "")]),
    (C::PossessiveForm, "This form does not exist.", &[
        ("hisself", "himself"), ("theirselves", "themselves"), ("theirself", "themselves"), ("themself", "themselves"), ("ourself", "ourselves"), ("her's", "hers"),
        ("their's", "theirs"), ("our's", "ours"), ("your's", "yours"),
    ]),
    (C::SplitWords, "This is one word.", &[
        ("with out", "without"), ("them selves", "themselves"), ("him self", "himself"), ("my self", "myself"),
        ("it self", "itself"), ("her self", "herself"), ("our selves", "ourselves"), ("your self", "yourself"), ("how ever", "however"), ("what ever", "whatever"),
        ("when ever", "whenever"), ("never the less", "nevertheless"), ("an other", "another"), ("some how", "somehow"),
    ]),
];

/// Check the tokens `range` of `doc`, in order of their place.
pub fn check_grammar(doc: &Document, range: Range<usize>, options: &GrammarOptions) -> Vec<GrammarIssue> {
    let mut finder = Finder { options, out: Vec::new(), passive: Default::default(), open_before: [false; 2] };
    let range = range.start.max(doc.min_cursor())..range.end;
    for p in paragraphs(doc, range) {
        let mut english = false;
        for s in p.sentences().iter().filter(|s| is_english(s.w)) {
            english = true;
            finder.sentence(&p, s);
        }
        // A line of a table or of an address can hold the partner of a bracket.
        let found = finder.out.len();
        finder.marks(&p);
        if !english {
            finder.out.truncate(found);
        }
    }
    let mut out = finder.out;
    out.sort_by_key(|i| (i.start_tok, i.end_tok));
    out
}

/// The paragraphs that the tokens `range` are part of: what has to be checked for them.
pub fn paragraphs_around(doc: &Document, range: Range<usize>) -> Range<usize> {
    let t = doc.tokens();
    let stops = |i: &usize| matches!(t.get(*i).and_then(|t| t.to_plain_text()), Some('\n' | '\t'));
    let from = (0..range.start.min(t.len())).rev().find(stops).map_or(0, |i| i + 1);
    let to = (range.end..t.len()).find(stops).unwrap_or(t.len());
    from..to
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, options: &GrammarOptions) -> Vec<(RuleClass, String, String)> {
        let mut doc = Document::new();
        doc.insert_str(text);
        let all = check_grammar(&doc, 0..usize::MAX, options);
        all.into_iter().map(|i| (i.class, i.text, i.suggestions.first().cloned().unwrap_or_default())).collect()
    }

    #[test]
    fn mistakes_are_found_with_their_answer() {
        for (text, class, wrong, right) in [
            ("This are a test of the checker.", C::SubjectVerbAgreement, "are", "is"),
            ("He don't know the way.", C::SubjectVerbAgreement, "don't", "doesn't"),
            ("They was at home, but we has to go.", C::SubjectVerbAgreement, "was", "were"),
            ("He have went to the house.", C::IncorrectVerbForm, "went", "gone"),
            ("She didn't went to the house.", C::IncorrectVerbForm, "went", "go"),
            ("An book is on the table.", C::Article, "An", "A"),
            ("It took a hour and an half.", C::Article, "a", "an"),
            ("He is an unicorn of the team.", C::Article, "an", "a"),
            ("I could of gone with them.", C::Homonym, "of", "have"),
            ("Their is a dog in the house.", C::Homonym, "Their", "There"),
            ("It has more then the other one.", C::Homonym, "then", "than"),
            ("The dog licked it's own nose.", C::PossessiveForm, "it's", "its"),
            ("I don't have no money for it.", C::DoubleNegative, "no", "any"),
            ("This is more better than that.", C::Comparative, "more better", "better"),
            ("It stays between you and I.", C::PronounCase, "I", "me"),
            ("He wanted to went with them.", C::Infinitive, "went", "go"),
            ("The the dog barked at us.", C::DoubledWord, "The the", "The"),
            ("This is the end. then it began again.", C::Capitalization, "then", "Then"),
            ("We meet on monday at the office.", C::Capitalization, "monday", "Monday"),
            ("It was big , and it was red.", C::Punctuation, " ,", ","),
            ("It spoke to to the issue of the day.", C::DoubledWord, "to to", "to"),
            ("She is taller then me.", C::Homonym, "then", "than"),
            ("He did not went there.", C::IncorrectVerbForm, "went", "go"),
            ("How do you know that.", C::QuestionMark, ".", "?"),
            ("The list (with all of the names is here.", C::Unbalanced, "(", ""),
            ("We met in order to talk to them.", C::Wordy, "in order to", "to"),
            ("He did it all by him self that day.", C::SplitWords, "him self", "himself"),
        ] {
            let all = found(text, &GrammarOptions::default());
            assert!(all.iter().any(|i| i.0 == class && i.1 == wrong && i.2 == right), "{text}: {all:?}");
        }
    }

    #[test]
    fn right_sentences_stay_silent() {
        for text in [
            "If he were here, he would have known. One of them is late.",
            "The people with him are friends. Does he have a car? Let him do it.",
            "I recommend that he have it. John and he are brothers.",
            "An hour ago a university opened a one-way street for a European.",
            "Section A is long, and vitamin A in it is an honest word.",
            "All the money they had went to him. What they have did not help.",
            "It was there, and then the day ended. He would, of course, come.",
            "You could of course do that. He gave its a name to the note.",
            "Mr. Smith arrived at 5 p.m. and left. See fig. 3 for it.",
            "He said that that was all he had had to do with it.",
            "We do: a) this, b) that and c) the rest of it.",
            "To whom it may concern: the more the better, and more older people came.",
            "Der Hund ist in die Stadt gegangen und a alte Frau war da.",
            "What I do is my business. What does it have to do with you?",
            "Your going there was a mistake. \"Who did it?\" they have asked.",
            "He got better then and told me. They did not go.",
            "They raise it as they need to to support them. I tried this this morning. We had an hypothesis.",
            "That is something we have to work with with the others.",
        ] {
            let all = found(text, &GrammarOptions { off: C::ALL.into_iter().filter(|c| c.group() == RuleGroup::Style).collect(), ..Default::default() });
            assert!(all.is_empty(), "{text}: {all:?}");
        }
    }

    #[test]
    fn places_are_those_of_the_document() {
        let mut doc = Document::new();
        doc.insert_str("Fine here.\nHe ");
        doc.insert_token(Token::AttrOn(crate::codes::Attribute::Bold));
        doc.insert_str("have");
        doc.insert_token(Token::AttrOff(crate::codes::Attribute::Bold));
        doc.insert_str(" a dog.");
        let all = check_grammar(&doc, 0..usize::MAX, &GrammarOptions::default());
        assert_eq!(all.len(), 1, "{all:?}");
        let text: String = doc.tokens().iter_range(all[0].start_tok..all[0].end_tok).filter_map(|t| t.to_plain_text()).collect();
        assert_eq!((&text[..], &all[0].suggestions[0][..]), ("have", "has"));
        assert_eq!(paragraphs_around(&doc, all[0].start_tok..all[0].end_tok).end, doc.tokens().len());
    }
}
