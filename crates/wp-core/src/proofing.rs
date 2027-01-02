//! Clean-room proofing engine: Spell Checker, QuickCorrect, and Thesaurus.
//!
//! Zero external crates, zero OS/GUI dependencies, and 100% deterministic output.
//! QuickCorrect entries and thesaurus clusters are clean-room; the built-in word list is SCOWL
//! (see `lexicon.rs`), never anything taken from WordPerfect.

use crate::document::Document;
use crate::lexicon;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

/// Classification of a spelling or grammar-lite issue found by `SpellDictionary`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpellIssueKind {
    Misspelled,
    DuplicateWord,
    IrregularCase,
}

/// A flagged word span inside a `Document`'s token stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpellIssue {
    pub start_tok: usize,
    pub end_tok: usize,
    pub word: String,
    pub kind: SpellIssueKind,
    pub suggestions: Vec<String>,
}

/// Options controlling document spell-checking rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpellCheckOptions {
    pub check_duplicate_words: bool,
    pub check_irregular_caps: bool,
    pub ignore_words_with_numbers: bool,
    pub ignore_all_caps: bool,
}

impl Default for SpellCheckOptions {
    fn default() -> Self {
        Self {
            check_duplicate_words: true,
            check_irregular_caps: true,
            ignore_words_with_numbers: false,
            ignore_all_caps: true,
        }
    }
}

/// Clean-room Hunspell-style affix rule (`PFX` or `SFX`).
#[derive(Debug, Clone)]
struct AffixRule {
    strip: String,
    add: String,
    condition: String,
}

/// Clean-room Spell Dictionary with built-in English lexicon, morphology, and Hunspell `.dic`/`.aff` loading.
#[derive(Debug, Clone)]
pub struct SpellDictionary {
    /// The static SCOWL list in `lexicon` is consulted when set.
    builtin: bool,
    /// Words loaded from external word lists / Hunspell dictionaries.
    words: BTreeSet<String>,
    user_words: BTreeSet<String>,
    skip_all: BTreeSet<String>,
    replace_all_map: BTreeMap<String, String>,
    /// Lists for other languages than English, by their code. `None`: there is none.
    foreign: RefCell<BTreeMap<[u8; 2], Option<Rc<SpellDictionary>>>>,
    /// Folders with hunspell lists for other languages; none are looked for without them.
    pub list_folders: Vec<std::path::PathBuf>,
    pub options: SpellCheckOptions,
}

impl Default for SpellDictionary {
    fn default() -> Self {
        Self::new()
    }
}

impl SpellDictionary {
    /// Construct a dictionary backed by the built-in English lexicon.
    pub fn new() -> Self {
        Self {
            builtin: true,
            ..Self::empty()
        }
    }

    /// Construct an empty dictionary (useful for deterministic unit tests or custom-only dicts).
    pub fn empty() -> Self {
        Self {
            builtin: false,
            words: BTreeSet::new(),
            user_words: BTreeSet::new(),
            skip_all: BTreeSet::new(),
            replace_all_map: BTreeMap::new(),
            foreign: RefCell::default(),
            list_folders: Vec::new(),
            options: SpellCheckOptions::default(),
        }
    }

    /// Total base word count (excluding user words).
    pub fn base_word_count(&self) -> usize {
        let builtin = if self.builtin { lexicon::word_count() } else { 0 };
        builtin + self.words.len()
    }

    /// Read-only view of the user supplementary dictionary.
    pub fn user_words(&self) -> &BTreeSet<String> {
        &self.user_words
    }

    /// Add a word to the user supplementary dictionary.
    pub fn add_user_word(&mut self, word: &str) -> bool {
        let norm = normalize_key(word);
        if norm.is_empty() {
            return false;
        }
        self.user_words.insert(norm)
    }

    /// Remove a word from the user supplementary dictionary.
    pub fn remove_user_word(&mut self, word: &str) -> bool {
        self.user_words.remove(&normalize_key(word))
    }

    /// Export user supplementary dictionary words deterministically (`LF`-only).
    pub fn export_user_dic(&self) -> String {
        let mut out = String::new();
        for w in &self.user_words {
            out.push_str(w);
            out.push('\n');
        }
        out
    }

    /// Import user supplementary dictionary words from newline-separated text.
    pub fn import_user_dic(&mut self, text: &str) -> usize {
        let mut added = 0usize;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if self.add_user_word(trimmed) {
                added += 1;
            }
        }
        added
    }

    /// Ignore a word for the remainder of the current session.
    pub fn skip_all_word(&mut self, word: &str) {
        let norm = normalize_key(word);
        if !norm.is_empty() {
            self.skip_all.insert(norm);
        }
    }

    /// Record a session-wide Replace All rule.
    pub fn set_replace_all(&mut self, bad: &str, good: &str) {
        let key = bad.trim().to_ascii_lowercase();
        if !key.is_empty() {
            self.replace_all_map.insert(key, good.to_string());
        }
    }

    /// Lookup a session-wide Replace All mapping, preserving casing.
    pub fn replace_all_for(&self, word: &str) -> Option<String> {
        let mapped = self.replace_all_map.get(&word.to_ascii_lowercase())?;
        Some(match_word_case(word, mapped))
    }

    /// Clear session-only `skip_all` and `replace_all_map` state.
    pub fn reset_session(&mut self) {
        self.skip_all.clear();
        self.replace_all_map.clear();
    }

    /// Load a plain newline wordlist or a Hunspell `.dic` file (stripping count header and `/FLAGS`).
    pub fn load_wordlist_str(&mut self, text: &str) -> usize {
        self.load_hunspell_dic_aff(text, None)
    }

    /// Load a Hunspell `.dic` file with optional `.aff` prefix/suffix expansion rules.
    pub fn load_hunspell_dic_aff(&mut self, dic_text: &str, aff_text: Option<&str>) -> usize {
        let (prefixes, suffixes) = aff_text.map(parse_hunspell_aff).unwrap_or_default();
        let mut added = 0usize;
        let mut first_line = true;

        for raw in dic_text.lines() {
            let line = raw.trim().trim_start_matches('\u{FEFF}');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if first_line {
                first_line = false;
                if line.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
            }
            let entry = line.split_whitespace().next().unwrap_or("");
            if entry.is_empty() {
                continue;
            }
            let (stem_raw, flags) = match entry.split_once('/') {
                Some((s, f)) => (s, f),
                None => (entry, ""),
            };
            let stem = normalize_key(stem_raw);
            if stem.is_empty() || !stem.chars().any(|c| c.is_alphabetic()) {
                continue;
            }
            if self.insert_base_word(stem.clone()) {
                added += 1;
            }
            if !flags.is_empty() {
                for ch in flags.chars() {
                    if let Some(rules) = prefixes.get(&ch) {
                        for r in rules {
                            if let Some(derived) = apply_prefix_rule(&stem, r) {
                                if self.insert_base_word(derived) {
                                    added += 1;
                                }
                            }
                        }
                    }
                    if let Some(rules) = suffixes.get(&ch) {
                        for r in rules {
                            if let Some(derived) = apply_suffix_rule(&stem, r) {
                                if self.insert_base_word(derived) {
                                    added += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        added
    }

    /// Add an external word unless the built-in list already has it.
    fn insert_base_word(&mut self, lower: String) -> bool {
        if self.builtin && lexicon::accepts(&lower) {
            return false;
        }
        self.words.insert(lower)
    }

    /// Load an external dictionary file (`.dic` or plain wordlist), auto-loading sibling `.aff`.
    pub fn load_from_path(&mut self, path: &Path) -> Result<usize, std::io::Error> {
        let dic_bytes = fs::read(path)?;
        let dic_text = decode_dict_bytes(&dic_bytes);
        let aff_text = if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("dic"))
        {
            let aff_path = path.with_extension("aff");
            fs::read(&aff_path).ok().map(|b| decode_dict_bytes(&b))
        } else {
            None
        };
        Ok(self.load_hunspell_dic_aff(&dic_text, aff_text.as_deref()))
    }

    /// Explicitly attempt to load standard OS-installed English dictionaries (NEVER called in CI).
    pub fn try_load_system_dictionaries(&mut self) -> usize {
        let candidates = [
            "/usr/share/hunspell/en_US.dic",
            "/usr/share/myspell/dicts/en_US.dic",
            "/usr/share/dict/american-english",
            "/usr/share/dict/words",
        ];
        for path in candidates {
            let p = Path::new(path);
            if p.is_file() {
                if let Ok(n) = self.load_from_path(p) {
                    if n > 0 {
                        return n;
                    }
                }
            }
        }
        0
    }

    /// The word list for `language`, read when it is first needed. English has none here.
    pub fn foreign_list(&self, language: [u8; 2]) -> Option<Rc<SpellDictionary>> {
        if let Some(known) = self.foreign.borrow().get(&language) {
            return known.clone();
        }
        let names = crate::language::LANGUAGES.iter().find(|l| l.code == language).map_or(&[][..], |l| l.lists);
        let files = names.iter().flat_map(|n| self.list_folders.iter().map(move |f| f.join(format!("{n}.dic"))));
        let found = files.filter(|f| f.is_file()).find_map(|f| {
            let mut list = SpellDictionary::empty();
            list.options = self.options.clone();
            (list.load_from_path(&f).ok()? > 0).then(|| Rc::new(list))
        });
        self.foreign.borrow_mut().insert(language, found.clone());
        found
    }

    /// The word list for the text at a place: this one, another, or none, where nothing is checked.
    fn list_for(&self, writing: crate::language::Writing) -> Option<Option<Rc<SpellDictionary>>> {
        if writing.tools_off {
            return None;
        }
        if crate::language::is_english(writing.language) {
            return Some(None);
        }
        self.foreign_list(writing.language).map(Some)
    }

    #[inline]
    fn contains_exact_lower(&self, lower: &str) -> bool {
        self.words.contains(lower)
            || self.user_words.contains(lower)
            || self.skip_all.contains(lower)
    }

    /// Return `true` if `word` is accepted as spelled correctly under current dictionary + rules.
    pub fn check_word(&self, word: &str) -> bool {
        let trimmed = word.trim_matches(|c: char| !c.is_alphanumeric());
        if trimmed.chars().count() <= 1 {
            return true;
        }
        if self.options.ignore_words_with_numbers && trimmed.chars().any(|c| c.is_ascii_digit()) {
            return true;
        }
        // Ordinals such as 1st, 2nd, 3rd, 4th, 21st.
        if is_ordinal_token(trimmed) {
            return true;
        }
        let has_alpha = trimmed.chars().any(|c| c.is_alphabetic());
        if !has_alpha {
            return true;
        }
        // The word list is ASCII: accented letters match their plain letter.
        let folded = fold_word(trimmed);
        if self.contains_exact_lower(&normalize_key(trimmed)) || self.check_plain(&folded) {
            return true;
        }

        // Possessives and common contractions.
        if is_known_contraction(&folded.to_ascii_lowercase()) {
            return true;
        }
        if let Some(stem) = strip_possessive(&folded) {
            return self.check_compound(stem);
        }
        self.check_compound(&folded)
    }

    /// Check a word without `'s`; hyphenated compounds are accepted if every component is valid.
    fn check_compound(&self, word: &str) -> bool {
        if self.check_plain(word) {
            return true;
        }
        // co-ordinator is as good as coordinator.
        if let Some((first, rest)) = word.split_once('-') {
            if is_combining_prefix(first)
                && !rest.contains('-')
                && self.check_plain(&format!("{first}{}", rest.to_ascii_lowercase()))
            {
                return true;
            }
        }
        let mut parts = word.split('-').filter(|p| !p.is_empty()).peekable();
        word.contains('-')
            && parts.peek().is_some()
            && parts.all(|p| is_combining_prefix(p) || self.check_plain(p))
    }

    /// Check one plain word (accents already folded, original casing).
    fn check_plain(&self, word: &str) -> bool {
        if word.len() <= 1 || word.bytes().all(|b| b.is_ascii_digit()) {
            return true;
        }
        if self.options.ignore_all_caps && (is_all_caps_word(word) || is_acronym_plural(word)) {
            return true;
        }
        let lower = word.to_ascii_lowercase();
        if self.contains_exact_lower(&lower) {
            return true;
        }
        if self.builtin {
            if lexicon::accepts(word) {
                return true;
            }
            // The list has all regular inflections, so only prefixes that combine freely are
            // stripped, and only from long words ("inthe" must not pass as in + the).
            for prefix in ["non", "un", "re", "pre", "anti", "multi", "semi", "super", "inter"] {
                if let Some(rest) = lower.strip_prefix(prefix) {
                    if rest.len() >= 5 && lexicon::accepts(rest) {
                        return true;
                    }
                }
            }
        }
        // Inflections of loaded and user words.
        self.is_morph_valid(&lower)
    }

    fn is_morph_valid(&self, lower: &str) -> bool {
        if self.contains_exact_lower(lower) {
            return true;
        }

        // Strip common productive prefixes and re-check stem/suffixes.
        const PREFIXES: &[&str] = &[
            "un", "re", "pre", "non", "dis", "mis", "in", "im", "il", "ir", "over", "under",
            "sub", "inter", "auto", "anti", "multi", "semi", "super", "trans", "de", "co",
        ];
        if lower.len() >= 5 {
            for pfx in PREFIXES {
                if let Some(rest) = lower.strip_prefix(pfx) {
                    if rest.len() >= 3 && self.check_suffix_forms(rest) {
                        return true;
                    }
                }
            }
        }

        self.check_suffix_forms(lower)
    }

    fn check_suffix_forms(&self, w: &str) -> bool {
        if self.contains_exact_lower(w) {
            return true;
        }
        let len = w.len();

        // Plurals / 3rd person singular.
        if let Some(stem) = w.strip_suffix("ies") {
            if stem.len() >= 2 && self.contains_exact_lower(&format!("{stem}y")) {
                return true;
            }
        }
        if let Some(stem) = w.strip_suffix("es") {
            if stem.len() >= 2 && (self.contains_exact_lower(stem) || self.contains_exact_lower(&format!("{stem}e"))) {
                return true;
            }
        }
        if let Some(stem) = w.strip_suffix('s') {
            if stem.len() >= 2 && !stem.ends_with('s') && self.contains_exact_lower(stem) {
                return true;
            }
        }

        // Past tense / past participle.
        if let Some(stem) = w.strip_suffix("ied") {
            if stem.len() >= 2 && self.contains_exact_lower(&format!("{stem}y")) {
                return true;
            }
        }
        if let Some(stem) = w.strip_suffix("ed") {
            if stem.len() >= 2 {
                if self.contains_exact_lower(stem) || self.contains_exact_lower(&format!("{stem}e")) {
                    return true;
                }
                if let Some(undoubled) = strip_doubled_tail(stem) {
                    if self.contains_exact_lower(undoubled) {
                        return true;
                    }
                }
            }
        }

        // Progressive / gerund.
        if let Some(stem) = w.strip_suffix("ing") {
            if stem.len() >= 2 {
                if self.contains_exact_lower(stem) || self.contains_exact_lower(&format!("{stem}e")) {
                    return true;
                }
                if let Some(undoubled) = strip_doubled_tail(stem) {
                    if self.contains_exact_lower(undoubled) {
                        return true;
                    }
                }
            }
        }

        // Comparative / superlative / agentive.
        if let Some(stem) = w.strip_suffix("ier") {
            if stem.len() >= 2 && self.contains_exact_lower(&format!("{stem}y")) {
                return true;
            }
        }
        if let Some(stem) = w.strip_suffix("iest") {
            if stem.len() >= 2 && self.contains_exact_lower(&format!("{stem}y")) {
                return true;
            }
        }
        if let Some(stem) = w.strip_suffix("er") {
            if stem.len() >= 2 {
                if self.contains_exact_lower(stem) || self.contains_exact_lower(&format!("{stem}e")) {
                    return true;
                }
                if let Some(undoubled) = strip_doubled_tail(stem) {
                    if self.contains_exact_lower(undoubled) {
                        return true;
                    }
                }
            }
        }
        if let Some(stem) = w.strip_suffix("est") {
            if stem.len() >= 2 {
                if self.contains_exact_lower(stem) || self.contains_exact_lower(&format!("{stem}e")) {
                    return true;
                }
                if let Some(undoubled) = strip_doubled_tail(stem) {
                    if self.contains_exact_lower(undoubled) {
                        return true;
                    }
                }
            }
        }

        // Adverbs / nominalizations / adjectives.
        if let Some(stem) = w.strip_suffix("ily") {
            if stem.len() >= 2 && self.contains_exact_lower(&format!("{stem}y")) {
                return true;
            }
        }
        if let Some(stem) = w.strip_suffix("ly") {
            if stem.len() >= 3
                && (self.contains_exact_lower(stem)
                    || self.contains_exact_lower(&format!("{stem}le"))
                    || self.contains_exact_lower(&format!("{stem}e")))
            {
                return true;
            }
        }
        for sfx in ["ness", "ment", "less", "able", "ible", "ize", "ise", "ful", "ous", "ive", "al"] {
            if len > sfx.len() + 2 {
                if let Some(stem) = w.strip_suffix(sfx) {
                    if self.contains_exact_lower(stem)
                        || self.contains_exact_lower(&format!("{stem}e"))
                        || stem
                            .strip_suffix('i')
                            .is_some_and(|y| self.contains_exact_lower(&format!("{y}y")))
                    {
                        return true;
                    }
                }
            }
        }
        for sfx in ["ation", "tion", "ions", "ings", "ment", "ments", "ized", "ised", "izing", "ising", "able", "ably", "ibly", "ity", "ities"] {
            if len > sfx.len() + 2 {
                if let Some(stem) = w.strip_suffix(sfx) {
                    if self.contains_exact_lower(stem)
                        || self.contains_exact_lower(&format!("{stem}e"))
                        || self.contains_exact_lower(&format!("{stem}t"))
                        || self.contains_exact_lower(&format!("{stem}te"))
                    {
                        return true;
                    }
                }
            }
        }

        false
    }

    /// Find every spelling issue in a `Document`, with suggestions.
    pub fn check_document(&self, doc: &Document) -> Vec<SpellIssue> {
        self.check_document_range(doc, 0, usize::MAX, true)
    }

    /// Find the first spelling issue at or after token index `from_tok`.
    pub fn check_document_from(&self, doc: &Document, from_tok: usize) -> Option<SpellIssue> {
        self.check_document_range(doc, from_tok, 1, true)
            .into_iter()
            .next()
    }

    /// Find every issue, but compute suggestions for the first one only (for stepping dialogs).
    pub fn check_document_stepwise(&self, doc: &Document) -> Vec<SpellIssue> {
        let mut issues = self.check_document_range(doc, 0, usize::MAX, false);
        self.fill_suggestions(issues.first_mut());
        issues
    }

    /// The issue covering token `tok`, with suggestions.
    pub fn issue_at_token(&self, doc: &Document, tok: usize) -> Option<SpellIssue> {
        let mut found = self
            .check_document_range(doc, 0, usize::MAX, false)
            .into_iter()
            .find(|iss| (iss.start_tok..=iss.end_tok).contains(&tok));
        self.fill_suggestions(found.as_mut());
        found
    }

    fn fill_suggestions(&self, issue: Option<&mut SpellIssue>) {
        if let Some(iss) = issue {
            if iss.kind == SpellIssueKind::Misspelled {
                iss.suggestions = self.suggest(&iss.word, 8);
            }
        }
    }

    /// Token spans of all issues without computing suggestions (for as-you-go marking).
    pub fn issue_spans(&self, doc: &Document) -> Vec<(usize, usize)> {
        self.check_document_range(doc, 0, usize::MAX, false)
            .into_iter()
            .map(|iss| (iss.start_tok, iss.end_tok))
            .collect()
    }

    /// `issue_spans` for the text shown in a window: tokens `range`, widened to the nearest codes
    /// or line ends that no word and no pair of repeated words can cross.
    pub fn issue_spans_in(
        &self,
        doc: &Document,
        range: std::ops::Range<usize>,
    ) -> Vec<(usize, usize)> {
        use crate::codes::Token;
        let t = doc.tokens();
        let stops = |i: usize| {
            matches!(
                t.get(i),
                None | Some(
                    Token::HardReturn | Token::HardPage | Token::Tab | Token::RawVariable(_)
                )
            )
        };
        let lo = (0..range.start.min(t.len()))
            .rev()
            .find(|&i| stops(i))
            .map_or(0, |i| i + 1);
        let hi = (range.end..t.len()).find(|&i| stops(i)).unwrap_or(t.len());
        self.check_words(
            doc,
            scan_words_in(doc, lo.max(doc.min_cursor())..hi),
            0,
            usize::MAX,
            false,
        )
        .into_iter()
        .map(|iss| (iss.start_tok, iss.end_tok))
        .collect()
    }

    fn check_document_range(
        &self,
        doc: &Document,
        from_tok: usize,
        max_issues: usize,
        with_suggestions: bool,
    ) -> Vec<SpellIssue> {
        self.check_words(
            doc,
            scan_document_words(doc),
            from_tok,
            max_issues,
            with_suggestions,
        )
    }

    fn check_words(
        &self,
        doc: &Document,
        words: Vec<(usize, usize, String)>,
        from_tok: usize,
        max_issues: usize,
        with_suggestions: bool,
    ) -> Vec<SpellIssue> {
        let mut issues = Vec::new();
        let mut prev_word: Option<(usize, String)> = None;
        // Unknown words usually repeat, and a suggestion search walks the whole list.
        let mut suggested: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut read = words.first().map_or(0, |w| w.0);
        let mut writing = doc.writing_at(read);
        let mut list = self.list_for(writing);

        for (start_tok, end_tok, word) in words {
            if issues.len() >= max_issues {
                break;
            }
            let before = writing;
            for tok in doc.tokens().iter_range(read..start_tok) {
                writing.pass(tok);
            }
            read = start_tok;
            if writing != before {
                list = self.list_for(writing);
            }
            if end_tok <= from_tok {
                prev_word = Some((end_tok, word));
                continue;
            }
            let Some(other) = &list else {
                prev_word = None;
                continue;
            };
            if self.options.check_duplicate_words {
                if let Some((prev_end, ref prev)) = prev_word {
                    if prev.eq_ignore_ascii_case(&word)
                        && prev.chars().all(|c| c.is_alphabetic())
                        && is_only_spaces_between(doc, prev_end, start_tok)
                    {
                        issues.push(SpellIssue {
                            start_tok,
                            end_tok,
                            word: word.clone(),
                            kind: SpellIssueKind::DuplicateWord,
                            suggestions: vec![String::new()],
                        });
                        prev_word = Some((end_tok, word));
                        continue;
                    }
                }
            }
            if other.is_none() && self.options.check_irregular_caps && has_irregular_two_caps(&word) {
                let fixed = fix_two_caps(&word);
                let known = self.contains_exact_lower(&normalize_key(&word));
                if !known && self.check_word(&fixed) {
                    issues.push(SpellIssue {
                        start_tok,
                        end_tok,
                        word: word.clone(),
                        kind: SpellIssueKind::IrregularCase,
                        suggestions: vec![fixed],
                    });
                    prev_word = Some((end_tok, word));
                    continue;
                }
            }
            // Words the person has added hold for every language.
            let known = match other {
                Some(other) => other.check_word(&word) || self.contains_exact_lower(&normalize_key(&word)),
                None => self.check_word(&word),
            };
            if !known {
                let suggestions = if with_suggestions {
                    suggested
                        .entry(word.clone())
                        .or_insert_with(|| other.as_deref().unwrap_or(self).suggest(&word, 8))
                        .clone()
                } else {
                    Vec::new()
                };
                issues.push(SpellIssue {
                    start_tok,
                    end_tok,
                    word: word.clone(),
                    kind: SpellIssueKind::Misspelled,
                    suggestions,
                });
            }
            prev_word = Some((end_tok, word));
        }

        issues
    }

    /// Generate up to `max_results` deterministic spelling suggestions, best first.
    ///
    /// Candidates are at most two edits away (one for short words) and are ranked by how likely
    /// the edit is as a typing error, then by how common the word is.
    pub fn suggest(&self, word: &str, max_results: usize) -> Vec<String> {
        if max_results == 0 {
            return Vec::new();
        }
        let trimmed = word.trim_matches(|c: char| !c.is_alphanumeric());
        if trimmed.is_empty() {
            return Vec::new();
        }
        let folded = fold_word(trimmed);
        if let Some(stem) = strip_possessive(&folded) {
            let tail = &folded[stem.len()..];
            if self.check_compound(stem) {
                return Vec::new();
            }
            return self
                .suggest(stem, max_results)
                .into_iter()
                .map(|s| s + tail)
                .collect();
        }
        // Correct only the wrong component of a compound.
        if folded.contains('-') {
            let parts: Vec<&str> = folded.split('-').collect();
            let mut bad = (0..parts.len()).filter(|&i| !self.check_compound(parts[i]));
            if let (Some(i), None) = (bad.next(), bad.next()) {
                let (before, after) = (parts[..i].join("-"), parts[i + 1..].join("-"));
                return self
                    .suggest(parts[i], max_results)
                    .into_iter()
                    .map(|s| {
                        let mut out = before.clone();
                        for piece in [s.as_str(), after.as_str()] {
                            if !out.is_empty() && !piece.is_empty() {
                                out.push('-');
                            }
                            out.push_str(piece);
                        }
                        out
                    })
                    .collect();
            }
        }

        let target = folded.to_lowercase();
        let max_dist = if target.chars().count() <= 3 { 1 } else { 2 };
        let is_name = trimmed.chars().next().is_some_and(char::is_uppercase);
        let mut scored: Vec<(u32, String)> = Vec::new();
        self.for_each_candidate(&target, max_dist, |cand, tier, lower_ok, dist| {
            let mut cost = typing_cost(target.as_bytes(), cand.as_bytes());
            cost += 2 * u32::from(tier);
            if dist == 0 {
                cost = 0; // Only the capital is missing: "london".
            } else if !lower_ok {
                cost += if is_name { 2 } else { 10 };
            }
            let text = if lower_ok {
                cand.to_string()
            } else {
                lexicon::find(cand).map_or_else(|| cand.to_string(), |e| e.preferred_case(cand))
            };
            scored.push((cost, text));
        });
        if let Some((a, b, tier)) = split_joined_words(&target) {
            scored.push((12 + 2 * u32::from(tier), format!("{a} {b}")));
        }
        if let Some(known) = known_typo(&target) {
            scored.push((0, known.to_string()));
        }
        scored.sort();

        let mut out: Vec<String> = Vec::new();
        for (_, cand) in scored {
            if out.len() >= max_results {
                break;
            }
            let cased = match_word_case(trimmed, &cand);
            if !out.contains(&cased) {
                out.push(cased);
            }
        }
        out
    }

    /// Visit `(word, tier, may be lowercase, edit distance)` for all candidates near `target`.
    fn for_each_candidate(
        &self,
        target: &str,
        max_dist: u8,
        mut visit: impl FnMut(&str, u8, bool, u8),
    ) {
        if self.builtin {
            lexicon::for_each_near(target.as_bytes(), max_dist, |w, e, d| {
                visit(w, e.tier, e.has_lowercase_form(), d);
            });
        }
        let chars: Vec<char> = target.chars().collect();
        for (set, tier) in [(&self.words, 3u8), (&self.user_words, 1u8)] {
            for w in set {
                let d = damerau_levenshtein(&chars, w, max_dist.into());
                if (1..=usize::from(max_dist)).contains(&d) {
                    visit(w, tier, true, d as u8);
                }
            }
        }
    }

    /// Corrections that are safe to apply without asking, in document order.
    ///
    /// Everything doubtful is left alone: a word is changed only if it is a well-known typing
    /// error, or if swapping two neighbouring letters or fixing one doubled letter gives a common
    /// word and nothing else in the dictionary is as close. Names, words with digits, accents or codes inside,
    /// abbreviations, parts of paths and addresses, repeated unknown terms, doubled words, words
    /// next to another unknown word (a foreign phrase or a reference) and text that does not look
    /// like English are never changed.
    pub fn auto_corrections(&self, doc: &Document) -> Vec<(SpellIssue, String)> {
        let words = scan_document_words(doc);
        let issues = self.check_document_range(doc, 0, usize::MAX, false);
        let mut occurrences: BTreeMap<&str, usize> = BTreeMap::new();
        for iss in &issues {
            *occurrences.entry(&iss.word).or_default() += 1;
        }
        if words.len() >= 20 && issues.len() * 4 > words.len() {
            return Vec::new();
        }
        let mut fixes: Vec<(SpellIssue, String)> = Vec::new();
        // Start positions of misspelled words that stay as they are.
        let mut unresolved: BTreeSet<usize> = BTreeSet::new();
        for iss in &issues {
            match self.auto_correction(doc, iss, occurrences[iss.word.as_str()]) {
                Some(text) => fixes.push((iss.clone(), text)),
                None if iss.kind == SpellIssueKind::Misspelled => {
                    unresolved.insert(iss.start_tok);
                }
                None => {}
            }
        }
        fixes.retain(|(iss, _)| {
            let i = words.partition_point(|w| w.0 < iss.start_tok);
            let next_to = |n: usize| words.get(n).is_some_and(|w| unresolved.contains(&w.0));
            !next_to(i + 1) && !i.checked_sub(1).is_some_and(next_to)
        });
        fixes
    }

    fn auto_correction(&self, doc: &Document, iss: &SpellIssue, times: usize) -> Option<String> {
        use crate::codes::Token;

        let word = iss.word.as_str();
        let char_at = |i: usize| match doc.tokens().get(i) {
            Some(Token::Char(c)) => Some(*c),
            _ => None,
        };
        // The span must be exactly the letters of the word: no codes that a replacement would drop.
        if !word.bytes().all(|b| b.is_ascii_alphabetic())
            || iss.end_tok - iss.start_tok != word.len()
            || self.skip_all.contains(&word.to_ascii_lowercase())
        {
            return None;
        }
        let before = iss.start_tok.checked_sub(1).and_then(char_at);
        let after = char_at(iss.end_tok);
        let glued = |c: char| matches!(c, '@' | '/' | '\\' | '_' | ':' | '.' | '~' | '=' | '&' | '-');
        if before.is_some_and(glued)
            || after.is_some_and(|c| {
                glued(c) && char_at(iss.end_tok + 1).is_some_and(|n| !n.is_whitespace())
            })
        {
            return None;
        }

        let lower = word.to_ascii_lowercase();
        if iss.kind == SpellIssueKind::IrregularCase {
            let common = lexicon::find(&lower)
                .is_some_and(|e| e.has_lowercase_form() && e.tier <= 3);
            return common.then(|| fix_two_caps(word));
        }
        if iss.kind != SpellIssueKind::Misspelled {
            return None;
        }
        // An unknown capitalized word may be a name, even at the start of a sentence ("Teh").
        if word != lower {
            return None;
        }
        if let Some(known) = known_typo(&lower) {
            // Very short ones could be abbreviations unless letters are merely swapped.
            let sure = lower.len() > 3 || (lower.len() == 3 && same_letters(&lower, known));
            return sure.then(|| known.to_string());
        }
        if lower.len() < 6
            || times > 2
            || split_joined_words(&lower).is_some()
            || (after == Some('.') && lower.len() <= 6)
        {
            return None;
        }
        let mut found: Option<(String, u8, bool)> = None;
        let mut count = 0usize;
        self.for_each_candidate(&lower, 1, |cand, tier, lower_ok, _| {
            count += 1;
            found = Some((cand.to_string(), tier, lower_ok));
        });
        match found {
            Some((cand, tier, true)) if count == 1 && tier <= 2 && is_swap_or_doubling(&lower, &cand) => {
                Some(cand)
            }
            _ => None,
        }
    }
}

/// `true` if `good` is `bad` with two neighbouring letters swapped, or one consonant wrongly
/// doubled or not doubled. Edits that touch the last letter do not count: that is how inflections
/// differ. Other single edits too often turn a rare but correct word into another one
/// (`epoxides` / `epoxies`, `mortalities` / `moralities`), and so do doubled vowels
/// (`vaccinees` / `vaccines`) and swaps in short words (`lettres` / `letters`) or in the ending
/// `-aire` (`luminaires` / `luminaries`). `ie` for `ei` is an error at any length.
fn is_swap_or_doubling(bad: &str, good: &str) -> bool {
    let (a, b) = (bad.as_bytes(), good.as_bytes());
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    if a.len() == b.len() {
        let swapped = a[head..].len() >= 3
            && a[head] == b[head + 1]
            && a[head + 1] == b[head]
            && a[head + 2..] == b[head + 2..];
        let french = bad.ends_with("aire") || bad.ends_with("aires");
        return swapped
            && (matches!(&a[head..head + 2], b"ie" | b"ei") || (a.len() >= 9 && !french));
    }
    // The run of equal letters differs in length by one, so `head` is just past the shorter run.
    let (long, short) = if a.len() > b.len() { (a, b) } else { (b, a) };
    long.len() == short.len() + 1
        && head > 0
        && head < short.len()
        && !is_vowel(long[head])
        && long[head] == long[head - 1]
        && long[head + 1..] == short[head..]
}

/// `true` if the two words are anagrams.
fn same_letters(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.as_bytes().to_vec(), b.as_bytes().to_vec());
    a.sort_unstable();
    b.sort_unstable();
    a == b
}

fn is_vowel(b: u8) -> bool {
    matches!(b, b'a' | b'e' | b'i' | b'o' | b'u' | b'y')
}

/// Well-known typing errors with a fixed correction (shared with QuickCorrect).
fn known_typo(lower: &str) -> Option<&'static str> {
    BUILTIN_QUICK_CORRECT
        .iter()
        .find(|(from, to)| *from == lower && from != to && from.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(|(_, to)| *to)
}

/// `ofthe` -> `of the`: both halves must be very common words. Returns the rarer half's tier.
fn split_joined_words(lower: &str) -> Option<(&str, &str, u8)> {
    let tier_of = |w: &str| match w {
        "a" | "i" => Some(0),
        _ if w.len() < 2 => None,
        _ => lexicon::find(w)
            .filter(|e| e.has_lowercase_form() && e.tier <= 1)
            .map(|e| e.tier),
    };
    if !lower.is_ascii() {
        return None;
    }
    (1..lower.len())
        .filter_map(|i| {
            let (a, b) = lower.split_at(i);
            Some((a, b, tier_of(a)?.max(tier_of(b)?)))
        })
        .min_by_key(|&(a, _, tier)| (tier, std::cmp::Reverse(a.len())))
}

/// Weighted edit cost of typing `bad` when `good` was meant: swapped neighbours, wrong doubling,
/// a missing apostrophe and confused vowels are cheaper than other slips.
fn typing_cost(bad: &[u8], good: &[u8]) -> u32 {
    let (m, n) = (bad.len(), good.len());
    let width = n + 1;
    let mut d = vec![0u32; (m + 1) * width];
    let omit = |j: usize| match good[j] {
        b'\'' => 2,
        c if j > 0 && good[j - 1] == c => 5,
        _ => 10,
    };
    let extra = |i: usize| if i > 0 && bad[i - 1] == bad[i] { 5 } else { 10 };
    for i in 0..=m {
        for j in 0..=n {
            if i == 0 && j == 0 {
                continue;
            }
            let mut v = u32::MAX;
            if j > 0 {
                v = v.min(d[i * width + j - 1] + omit(j - 1));
            }
            if i > 0 {
                v = v.min(d[(i - 1) * width + j] + extra(i - 1));
            }
            if i > 0 && j > 0 {
                let (x, y) = (bad[i - 1], good[j - 1]);
                let sub = match x == y {
                    true => 0,
                    false if is_vowel(x) && is_vowel(y) => 8,
                    false => 12,
                };
                v = v.min(d[(i - 1) * width + j - 1] + sub);
                if i > 1 && j > 1 && x == good[j - 2] && bad[i - 2] == y {
                    v = v.min(d[(i - 2) * width + j - 2] + 6);
                }
            }
            d[i * width + j] = v;
        }
    }
    // The first letter is rarely wrong, the last one not often ("tomatos" is a plural).
    let first = u32::from(bad.first() != good.first()) * 6;
    let last = u32::from(bad.last() != good.last()) * 3;
    d[m * width + n] + first + last
}

/// Scan a `Document`'s token stream into `(start_tok, end_tok, word)` triples.
pub fn scan_document_words(doc: &Document) -> Vec<(usize, usize, String)> {
    scan_words_in(doc, doc.min_cursor()..doc.tokens().len())
}

fn scan_words_in(doc: &Document, range: std::ops::Range<usize>) -> Vec<(usize, usize, String)> {
    use crate::codes::{Token, HYPH_CANCEL, HYPH_HARD, HYPH_SOFT, HYPH_SOFT_RETURN};

    let mut out = Vec::new();
    let tokens = doc.tokens();

    // Current word as (token index, char), so trimmed spans stay exact when codes interleave.
    let mut cur: Vec<(usize, char)> = Vec::new();

    fn is_joiner(c: char) -> bool {
        matches!(c, '\'' | '’' | '-')
    }
    let flush = |out: &mut Vec<(usize, usize, String)>, cur: &mut Vec<(usize, char)>| {
        // Trim leading/trailing apostrophes/hyphens.
        let first = cur.iter().position(|&(_, c)| !is_joiner(c));
        let last = cur.iter().rposition(|&(_, c)| !is_joiner(c));
        if let (Some(l), Some(r)) = (first, last) {
            let word: String = cur[l..=r].iter().map(|&(_, c)| c).collect();
            out.push((cur[l].0, cur[r].0 + 1, word));
        }
        cur.clear();
    };

    for idx in range {
        let Some(tok) = tokens.get(idx) else {
            break;
        };
        let ch = match tok {
            Token::Char(ch) => Some(*ch),
            Token::ExtendedChar { set, char_num } => {
                crate::wp_charsets::wp_extended_char_to_unicode(*set, *char_num)
            }
            // WP's breakable typed hyphen joins compounds like a plain one.
            Token::RawSingleByte(HYPH_HARD) => Some('-'),
            // Paired visual attributes (Bold, Italic, etc.) and invisible hyphenation codes
            // inside a word don't break it.
            Token::AttrOn(_)
            | Token::AttrOff(_)
            | Token::RawSingleByte(HYPH_SOFT | crate::codes::HYPH_SOFT_AT_END | HYPH_SOFT_RETURN | HYPH_CANCEL) => continue,
            _ => None,
        };
        match ch {
            Some(c) if c.is_alphanumeric() || is_joiner(c) => cur.push((idx, c)),
            _ => flush(&mut out, &mut cur),
        }
    }
    flush(&mut out, &mut cur);
    out
}

fn is_only_spaces_between(doc: &Document, start: usize, end: usize) -> bool {
    use crate::codes::Token;
    if start >= end {
        return false;
    }
    let mut saw_space = false;
    for idx in start..end {
        match doc.tokens().get(idx) {
            Some(Token::Char(' ')) | Some(Token::HardSpace) | Some(Token::SoftReturn) => {
                saw_space = true;
            }
            Some(Token::AttrOn(_)) | Some(Token::AttrOff(_)) => {}
            _ => return false,
        }
    }
    saw_space
}

fn is_ordinal_token(word: &str) -> bool {
    let low = word.to_ascii_lowercase();
    for sfx in ["st", "nd", "rd", "th"] {
        if let Some(num) = low.strip_suffix(sfx) {
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

fn is_all_caps_word(word: &str) -> bool {
    let mut saw_upper = false;
    for ch in word.chars() {
        if ch.is_alphabetic() {
            if !ch.is_uppercase() {
                return false;
            }
            saw_upper = true;
        }
    }
    saw_upper
}

fn has_irregular_two_caps(word: &str) -> bool {
    let chars: Vec<char> = word.chars().collect();
    if chars.len() < 3 {
        return false;
    }
    chars[0].is_ascii_uppercase()
        && chars[1].is_ascii_uppercase()
        && chars[2..].iter().all(|c| c.is_ascii_lowercase())
        // Of 25 such words live WP 8.1 leaves these alone; `IDs` and `DJs` become `Ids` and `Djs`.
        && !matches!(word, "CDs" | "PCs" | "TVs" | "RVs")
        && !lexicon::has_exact_case(word)
}

/// `CDs`, `VCRs`, `NGOs`: two or more capitals followed by a single lowercase `s`.
fn is_acronym_plural(word: &str) -> bool {
    word.strip_suffix('s')
        .is_some_and(|stem| stem.chars().count() >= 2 && stem.chars().all(char::is_uppercase))
}

/// Dictionary key: lowercase, with the typographic apostrophe written as `'`.
fn normalize_key(word: &str) -> String {
    word.trim().to_lowercase().replace('’', "'")
}

/// Fold accents and the typographic apostrophe to ASCII, keeping the casing.
fn fold_word(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    for c in word.chars() {
        if c.is_ascii() {
            out.push(c);
            continue;
        }
        let lower: String = c.to_lowercase().collect();
        let plain = strip_common_diacritics(&lower);
        if plain != lower && c.is_uppercase() {
            out.push_str(&plain.to_ascii_uppercase());
        } else if plain != lower {
            out.push_str(&plain);
        } else {
            out.push(if c == '’' { '\'' } else { c });
        }
    }
    out
}

fn is_combining_prefix(part: &str) -> bool {
    COMBINING_PREFIXES.contains(&part.to_ascii_lowercase().as_str())
}

/// `teacher's` -> `teacher`, `teachers'` -> `teachers`.
fn strip_possessive(word: &str) -> Option<&str> {
    word.strip_suffix("'s")
        .or_else(|| word.strip_suffix("'S"))
        .or_else(|| {
            word.strip_suffix('\'')
                .filter(|stem| stem.ends_with(['s', 'S']))
        })
        .filter(|stem| !stem.is_empty())
}

fn fix_two_caps(word: &str) -> String {
    let mut chars = word.chars();
    let mut out = String::with_capacity(word.len());
    if let Some(c0) = chars.next() {
        out.push(c0);
    }
    if let Some(c1) = chars.next() {
        out.push(c1.to_ascii_lowercase());
    }
    for c in chars {
        out.push(c);
    }
    out
}

fn is_known_contraction(lower: &str) -> bool {
    matches!(
        lower,
        "don't"
            | "doesn't"
            | "didn't"
            | "can't"
            | "couldn't"
            | "won't"
            | "wouldn't"
            | "shouldn't"
            | "shan't"
            | "isn't"
            | "aren't"
            | "wasn't"
            | "weren't"
            | "haven't"
            | "hasn't"
            | "hadn't"
            | "mustn't"
            | "needn't"
            | "i'm"
            | "i've"
            | "i'd"
            | "i'll"
            | "you're"
            | "you've"
            | "you'd"
            | "you'll"
            | "we're"
            | "we've"
            | "we'd"
            | "we'll"
            | "they're"
            | "they've"
            | "they'd"
            | "they'll"
            | "he's"
            | "he'd"
            | "he'll"
            | "she's"
            | "she'd"
            | "she'll"
            | "it's"
            | "it'd"
            | "it'll"
            | "that's"
            | "there's"
            | "here's"
            | "what's"
            | "who's"
            | "where's"
            | "let's"
            | "o'clock"
    )
}

fn strip_doubled_tail(stem: &str) -> Option<&str> {
    let bytes = stem.as_bytes();
    if bytes.len() >= 3 {
        let last = bytes[bytes.len() - 1];
        let prev = bytes[bytes.len() - 2];
        if last == prev && last.is_ascii_alphabetic() {
            return Some(&stem[..stem.len() - 1]);
        }
    }
    None
}

fn strip_common_diacritics(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            other => other,
        })
        .collect()
}

fn match_word_case(source: &str, replacement: &str) -> String {
    if replacement.is_empty() {
        return String::new();
    }
    if is_all_caps_word(source) && source.len() > 1 {
        return replacement.to_uppercase();
    }
    if source
        .chars()
        .next()
        .is_some_and(|c| c.is_uppercase())
    {
        let mut chars = replacement.chars();
        let mut out = String::with_capacity(replacement.len());
        if let Some(first) = chars.next() {
            for uc in first.to_uppercase() {
                out.push(uc);
            }
        }
        out.extend(chars);
        return out;
    }
    replacement.to_string()
}

/// Optimal string alignment (Damerau-Levenshtein) distance with early threshold exit.
pub(crate) fn damerau_levenshtein(a: &[char], b_str: &str, max_dist: usize) -> usize {
    let b: Vec<char> = b_str.chars().collect();
    let m = a.len();
    let n = b.len();
    if m.abs_diff(n) > max_dist {
        return max_dist + 1;
    }
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let width = n + 1;
    let mut prev2 = vec![0usize; width];
    let mut prev1: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; width];

    for i in 1..=m {
        curr[0] = i;
        let mut row_min = i;
        let ai = a[i - 1];
        for j in 1..=n {
            let cost = usize::from(ai != b[j - 1]);
            let mut val = (prev1[j] + 1)
                .min(curr[j - 1] + 1)
                .min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && ai == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(prev2[j - 2] + 1);
            }
            curr[j] = val;
            if val < row_min {
                row_min = val;
            }
        }
        if row_min > max_dist {
            return max_dist + 1;
        }
        std::mem::swap(&mut prev2, &mut prev1);
        std::mem::swap(&mut prev1, &mut curr);
    }
    prev1[n]
}

fn decode_dict_bytes(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    // ISO-8859-1 / CP1252 fallback for older Hunspell/myspell dictionaries.
    bytes.iter().map(|&b| b as char).collect()
}

fn parse_hunspell_aff(
    aff_text: &str,
) -> (
    BTreeMap<char, Vec<AffixRule>>,
    BTreeMap<char, Vec<AffixRule>>,
) {
    let mut prefixes: BTreeMap<char, Vec<AffixRule>> = BTreeMap::new();
    let mut suffixes: BTreeMap<char, Vec<AffixRule>> = BTreeMap::new();

    for line in aff_text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 5 {
            continue;
        }
        let is_pfx = match parts[0] {
            "PFX" => true,
            "SFX" => false,
            _ => continue,
        };
        let mut flag_chars = parts[1].chars();
        let Some(flag) = flag_chars.next() else {
            continue;
        };
        if flag_chars.next().is_some() {
            continue;
        }
        // Header row looks like `SFX A Y 4`.
        if parts.len() == 4 || parts[2] == "Y" || parts[2] == "N" {
            continue;
        }
        let strip = if parts[2] == "0" {
            String::new()
        } else {
            parts[2].to_ascii_lowercase()
        };
        let add_raw = parts[3].split('/').next().unwrap_or("");
        let add = if add_raw == "0" {
            String::new()
        } else {
            add_raw.to_ascii_lowercase()
        };
        let condition = parts[4].to_ascii_lowercase();
        let rule = AffixRule {
            strip,
            add,
            condition,
        };
        if is_pfx {
            prefixes.entry(flag).or_default().push(rule);
        } else {
            suffixes.entry(flag).or_default().push(rule);
        }
    }
    (prefixes, suffixes)
}

fn condition_matches(word: &str, pattern: &str, is_prefix: bool) -> bool {
    if pattern == "." {
        return true;
    }
    if pattern.contains('[') || pattern.contains(']') {
        return true; // Conservative simple support for bracket classes.
    }
    if is_prefix {
        word.starts_with(pattern)
    } else {
        word.ends_with(pattern)
    }
}

fn apply_prefix_rule(stem: &str, rule: &AffixRule) -> Option<String> {
    if !condition_matches(stem, &rule.condition, true) {
        return None;
    }
    let rest = if rule.strip.is_empty() {
        stem
    } else {
        stem.strip_prefix(&rule.strip)?
    };
    Some(format!("{}{rest}", rule.add))
}

fn apply_suffix_rule(stem: &str, rule: &AffixRule) -> Option<String> {
    if !condition_matches(stem, &rule.condition, false) {
        return None;
    }
    let rest = if rule.strip.is_empty() {
        stem
    } else {
        stem.strip_suffix(&rule.strip)?
    };
    Some(format!("{rest}{}", rule.add))
}

// ---- QuickCorrect ----

/// Options controlling QuickCorrect automatic substitutions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickCorrectOptions {
    pub enabled: bool,
    pub capitalize_sentence: bool,
    pub correct_two_caps: bool,
    /// Two spaces between words become one.
    pub double_space_to_single: bool,
    pub sentence_spaces: SentenceSpaces,
    pub smart_quotes: bool,
    pub smart_single_quotes: bool,
    /// A mark behind a digit stays straight: 6'.
    pub straight_after_numbers: bool,
    pub double_marks: [char; 2],
    pub single_marks: [char; 2],
    pub quick_ordinals: bool,
    pub quick_symbols: bool,
    pub quick_lines: bool,
    pub quick_bullets: bool,
    /// The Tab key makes indents behind text and at the start of later lines.
    pub quick_indent: bool,
    /// Addresses become hypertext links.
    pub quick_links: bool,
}

impl QuickCorrectOptions {
    /// The choices with a name of their own in the preferences file.
    pub(crate) fn named(&mut self) -> [(&'static str, &mut bool); 8] {
        [
            ("single_quotes", &mut self.smart_single_quotes),
            ("straight_after_numbers", &mut self.straight_after_numbers),
            ("ordinals", &mut self.quick_ordinals),
            ("symbols", &mut self.quick_symbols),
            ("lines", &mut self.quick_lines),
            ("bullets", &mut self.quick_bullets),
            ("indent", &mut self.quick_indent),
            ("links", &mut self.quick_links),
        ]
    }
}

/// What QuickCorrect does with the spaces behind a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SentenceSpaces {
    #[default]
    Any,
    /// One space becomes two.
    Two,
    /// Two spaces become one.
    One,
}

impl Default for QuickCorrectOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            capitalize_sentence: true,
            correct_two_caps: true,
            double_space_to_single: true,
            sentence_spaces: SentenceSpaces::Any,
            smart_quotes: true,
            smart_single_quotes: true,
            straight_after_numbers: true,
            double_marks: ['\u{201C}', '\u{201D}'],
            single_marks: ['\u{2018}', '\u{2019}'],
            quick_ordinals: true,
            quick_symbols: true,
            quick_lines: true,
            quick_bullets: true,
            quick_indent: true,
            quick_links: true,
        }
    }
}

/// Event emitted when QuickCorrect alters text in a `Document`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickCorrectEvent {
    pub original: String,
    pub replacement: String,
    pub start_tok: usize,
}

/// Clean-room QuickCorrect engine matching WP 8.1's typo/symbol/casing rules.
#[derive(Debug, Clone)]
pub struct QuickCorrectEngine {
    entries: BTreeMap<String, String>,
    /// Words that become links when they are typed behind `@`, and where they lead.
    links: BTreeMap<String, String>,
    /// Abbreviations after which a sentence goes on, without their full stop.
    exceptions: BTreeSet<String>,
    pub options: QuickCorrectOptions,
}

impl Default for QuickCorrectEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl QuickCorrectEngine {
    pub fn new() -> Self {
        let mut entries = BTreeMap::new();
        for &(k, v) in BUILTIN_QUICK_CORRECT {
            entries.insert(k.to_ascii_lowercase(), v.to_string());
        }
        Self {
            entries,
            links: LINK_WORDS.iter().map(|(w, to)| (w.to_string(), to.to_string())).collect(),
            exceptions: EXCEPTIONS.split_whitespace().map(str::to_string).collect(),
            options: QuickCorrectOptions::default(),
        }
    }

    pub fn links(&self) -> &BTreeMap<String, String> {
        &self.links
    }

    pub fn set_links(&mut self, links: BTreeMap<String, String>) {
        self.links = links;
    }

    pub fn exceptions(&self) -> &BTreeSet<String> {
        &self.exceptions
    }

    pub fn set_exceptions(&mut self, exceptions: BTreeSet<String>) {
        self.exceptions = exceptions;
    }

    /// Everything the lists hold, under names that tell them apart.
    pub(crate) fn all_lists(&self) -> BTreeMap<String, String> {
        let links = self.links.iter().map(|(w, to)| (format!("{LINK}{w}"), to.clone()));
        let exceptions = self.exceptions.iter().map(|w| (format!("{EXCEPTION}{w}"), "yes".to_string()));
        self.entries.clone().into_iter().chain(links).chain(exceptions).collect()
    }

    /// Put one line of [`Self::all_lists`] in, or take it out.
    pub(crate) fn change_list(&mut self, word: &str, with: Option<&str>) {
        if let Some(link) = word.strip_prefix(LINK) {
            match with {
                Some(to) => _ = self.links.insert(link.to_string(), to.to_string()),
                None => _ = self.links.remove(link),
            }
        } else if let Some(stop) = word.strip_prefix(EXCEPTION) {
            match with {
                Some(_) => _ = self.exceptions.insert(stop.to_string()),
                None => _ = self.exceptions.remove(stop),
            }
        } else {
            match with {
                Some(with) => self.add_entry(word, with),
                None => _ = self.remove_entry(word),
            }
        }
    }

    pub fn entries(&self) -> &BTreeMap<String, String> {
        &self.entries
    }

    pub fn add_entry(&mut self, from: &str, to: &str) {
        let key = from.trim().to_ascii_lowercase();
        if !key.is_empty() {
            self.entries.insert(key, to.to_string());
        }
    }

    pub fn remove_entry(&mut self, from: &str) -> bool {
        self.entries.remove(&from.trim().to_ascii_lowercase()).is_some()
    }

    /// Apply QuickCorrect immediately after a boundary character (`' '`, `'\n'`, `'\t'`, punctuation)
    /// has been inserted at the cursor.
    pub fn apply_on_boundary(
        &self,
        doc: &mut Document,
        trigger_char: char,
    ) -> Option<QuickCorrectEvent> {
        use crate::codes::Token;

        let cursor = doc.cursor();
        let min_c = doc.min_cursor();
        if cursor <= min_c {
            return None;
        }

        // Only expand preceding token on word-boundary triggers.
        if !matches!(
            trigger_char,
            ' ' | '\n' | '\t' | '.' | ',' | ';' | ':' | '!' | '?' | ')'
        ) {
            return None;
        }

        // Locate preceding contiguous non-whitespace word/symbol immediately before trigger.
        let trigger_pos = cursor - 1;
        let mut word_end = trigger_pos;
        if word_end <= min_c {
            return None;
        }
        // Skip trailing punctuation only if trigger is whitespace.
        let mut word_start = word_end;
        while word_start > min_c {
            match doc.tokens().get(word_start - 1) {
                Some(Token::Char(c))
                    if !c.is_whitespace() && !matches!(c, '"' | '\u{201C}' | '\u{201D}') =>
                {
                    word_start -= 1;
                }
                _ => break,
            }
        }
        if word_start == word_end {
            return None;
        }
        let raw_word = doc.plain_text_range(word_start, word_end);
        // Handle punctuation symbols like `(c)` or `...` directly, otherwise strip outer quotes.
        let lower = raw_word.to_ascii_lowercase();

        let entry = self.entries.get(&lower).filter(|_| self.options.enabled);
        let mut replacement = if let Some(rep) = entry {
            if lower.chars().any(|c| c.is_ascii_alphabetic()) {
                match_word_case(&raw_word, rep)
            } else {
                rep.clone()
            }
        } else if self.options.correct_two_caps && has_irregular_two_caps(&raw_word) {
            fix_two_caps(&raw_word)
        } else if self.options.capitalize_sentence
            && is_sentence_start(doc, min_c, word_start, &self.exceptions)
            && raw_word
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_lowercase())
        {
            raw_word.clone()
        } else {
            return None;
        };

        if self.options.capitalize_sentence
            && is_sentence_start(doc, min_c, word_start, &self.exceptions)
            && lower.chars().any(|c| c.is_ascii_alphabetic())
            && replacement
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_lowercase())
        {
            let mut chars = replacement.chars();
            let mut out = String::with_capacity(replacement.len());
            if let Some(first) = chars.next() {
                out.push(first.to_ascii_uppercase());
            }
            out.extend(chars);
            replacement = out;
        }

        if replacement == raw_word {
            return None;
        }

        // Preserve cursor after trigger token.
        let saved_trigger = doc.tokens().get(trigger_pos).cloned();
        let tail_len = if saved_trigger.is_some() { 1 } else { 0 };
        word_end = trigger_pos;
        doc.replace_range_with_text(word_start, word_end, &replacement);
        // Keep cursor immediately after the trigger character.
        let new_cursor = word_start + replacement.chars().count() + tail_len;
        doc.set_cursor(new_cursor.min(doc.tokens().len()));

        Some(QuickCorrectEvent {
            original: raw_word,
            replacement,
            start_tok: word_start,
        })
    }

    /// Run a deterministic batch QuickCorrect pass over an entire document.
    pub fn apply_to_document(&self, doc: &mut Document) -> usize {
        if !self.options.enabled {
            return 0;
        }
        let words = scan_document_words(doc);
        let mut count = 0usize;
        // Apply from end to start so earlier token indices stay valid.
        for (start, end, word) in words.into_iter().rev() {
            let lower = word.to_ascii_lowercase();
            let replacement = if let Some(rep) = self.entries.get(&lower) {
                match_word_case(&word, rep)
            } else if self.options.correct_two_caps && has_irregular_two_caps(&word) {
                fix_two_caps(&word)
            } else {
                continue;
            };
            if replacement != word {
                doc.replace_range_with_text(start, end, &replacement);
                count += 1;
            }
        }
        count
    }
}

/// Words that a full stop shortens, so that the next word gets no capital. Measured: of 474 abbreviations typed into
/// live WP 8.1 it takes these for exceptions. The list can be changed in the dialog, as in WP.
const EXCEPTIONS: &str =
    "a acct approx appt apr apt assoc asst aug ave avg b bu c co cont corp ct cu d dec dept dr e esp est etc ext \
     f feb fri ft g gal gov govt h hr hrs ib ibid inc int is j jan jr jul k l lit ln m mar max mfg mi min misc \
     mon n nat natl neg no nos nov o obj oct orig p pl pos prev psi pt q qt qty r rd rec rel rev s sat sci sep \
     sept spec specif sq sr st subj sun t temp thurs tot tues u univ v var vs w wed x y yd z";

/// Words behind `@` that become links, seen in live WP 8.1.
const LINK_WORDS: [(&str, &str); 2] = [("corel", "http://www.corel.com"), ("yahoo", "http://www.yahoo.com")];

/// How links and exceptions stand among the changed words in the preferences.
const LINK: &str = "link:";
const EXCEPTION: &str = "exception:";

/// `true` if the full stop at `dot` belongs to an abbreviation: a listed one, a single letter
/// (`v.`, `J.`) or letters with stops between them (`e.g.`, `p.m.`, also `...`).
fn is_abbreviation_stop(doc: &Document, min_c: usize, dot: usize, exceptions: &BTreeSet<String>) -> bool {
    use crate::codes::Token;
    let mut letters = String::new();
    let mut i = dot;
    while i > min_c {
        i -= 1;
        match doc.tokens().get(i) {
            // The letters behind the last stop count: `e.g.`, `p.m.`.
            Some(Token::Char('.')) if letters.is_empty() => return true,
            Some(Token::Char('.')) => break,
            Some(Token::Char(c)) if c.is_alphabetic() => letters.insert(0, *c),
            Some(Token::Char(c)) if c.is_ascii_digit() => return false,
            Some(Token::AttrOn(_)) | Some(Token::AttrOff(_)) => {}
            _ => break,
        }
    }
    exceptions.contains(&letters.to_lowercase())
}

pub(crate) fn is_sentence_start(doc: &Document, min_c: usize, word_start: usize, exceptions: &BTreeSet<String>) -> bool {
    use crate::codes::Token;
    let mut i = word_start;
    let mut saw_space = false;
    while i > min_c {
        i -= 1;
        match doc.tokens().get(i).map(Token::typed).as_deref() {
            Some(Token::Char(' ')) | Some(Token::HardSpace) | Some(Token::Tab) => {
                saw_space = true;
            }
            // A paragraph after one without an end mark goes on with its sentence, as in WP 8.1.
            Some(t) if t.is_paragraph_end() => saw_space = true,
            Some(Token::AttrOn(_)) | Some(Token::AttrOff(_)) => {}
            Some(Token::RawVariable(rv)) => saw_space |= rv.group == 0xE0,
            Some(t) if t.is_unseen_mark() => {}
            // Marks that open a quotation or a remark.
            Some(Token::Char('(' | '[' | '"' | '\'' | '\u{201C}' | '\u{2018}')) if !saw_space => {}
            Some(Token::Char('.')) => {
                return saw_space && !is_abbreviation_stop(doc, min_c, i, exceptions);
            }
            Some(Token::Char('!' | '?')) => return saw_space,
            Some(_) => return false,
            None => return false,
        }
    }
    true
}

// ---- Thesaurus ----

/// A single Thesaurus entry grouping synonyms and antonyms by part of speech.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThesaurusEntry {
    pub headword: String,
    pub pos: String,
    pub gloss: String,
    pub synonyms: Vec<String>,
    pub antonyms: Vec<String>,
}

/// Clean-room English Thesaurus with cross-indexed synonym/antonym clusters.
#[derive(Debug, Clone)]
pub struct Thesaurus {
    clusters: Vec<ThesaurusEntry>,
    index: BTreeMap<String, Vec<usize>>,
}

impl Default for Thesaurus {
    fn default() -> Self {
        Self::new()
    }
}

impl Thesaurus {
    pub fn new() -> Self {
        let mut t = Self {
            clusters: Vec::new(),
            index: BTreeMap::new(),
        };
        for &(head, pos, gloss, syns, ants) in BUILTIN_THESAURUS {
            t.insert_cluster(
                head,
                pos,
                gloss,
                syns.split(',').map(str::trim).filter(|s| !s.is_empty()),
                ants.split(',').map(str::trim).filter(|s| !s.is_empty()),
            );
        }
        t
    }

    pub fn cluster_count(&self) -> usize {
        self.clusters.len()
    }

    pub fn indexed_word_count(&self) -> usize {
        self.index.len()
    }

    fn insert_cluster<'a>(
        &mut self,
        headword: &str,
        pos: &str,
        gloss: &str,
        syns: impl Iterator<Item = &'a str>,
        ants: impl Iterator<Item = &'a str>,
    ) {
        let idx = self.clusters.len();
        let hw = headword.trim().to_ascii_lowercase();
        let synonyms: Vec<String> = syns.map(|s| s.to_string()).collect();
        let antonyms: Vec<String> = ants.map(|s| s.to_string()).collect();
        self.index.entry(hw.clone()).or_default().push(idx);
        for s in &synonyms {
            self.index
                .entry(s.to_ascii_lowercase())
                .or_default()
                .push(idx);
        }
        self.clusters.push(ThesaurusEntry {
            headword: hw,
            pos: pos.to_string(),
            gloss: gloss.to_string(),
            synonyms,
            antonyms,
        });
    }

    /// Load custom entries formatted as `headword|pos|gloss|syn1,syn2|ant1,ant2`.
    pub fn load_custom_str(&mut self, text: &str) -> usize {
        let mut loaded = 0usize;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = trimmed.split('|').collect();
            if parts.len() < 4 {
                continue;
            }
            let ants = parts.get(4).copied().unwrap_or("");
            self.insert_cluster(
                parts[0],
                parts[1],
                parts[2],
                parts[3].split(',').map(str::trim).filter(|s| !s.is_empty()),
                ants.split(',').map(str::trim).filter(|s| !s.is_empty()),
            );
            loaded += 1;
        }
        loaded
    }

    /// Look up synonyms/antonyms for `word`, excluding `word` itself from its synonym list.
    pub fn lookup(&self, word: &str) -> Vec<ThesaurusEntry> {
        let key = word.trim().to_ascii_lowercase();
        if key.is_empty() {
            return Vec::new();
        }
        let mut indices = self.index.get(&key).cloned().unwrap_or_default();
        if indices.is_empty() {
            for candidate in morph_candidates(&key) {
                if let Some(found) = self.index.get(&candidate) {
                    indices = found.clone();
                    break;
                }
            }
        }
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for idx in indices {
            if !seen.insert(idx) {
                continue;
            }
            let c = &self.clusters[idx];
            let mut synonyms = Vec::new();
            if c.headword != key {
                synonyms.push(c.headword.clone());
            }
            for s in &c.synonyms {
                if !s.eq_ignore_ascii_case(&key) && !synonyms.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                    synonyms.push(s.clone());
                }
            }
            out.push(ThesaurusEntry {
                headword: c.headword.clone(),
                pos: c.pos.clone(),
                gloss: c.gloss.clone(),
                synonyms,
                antonyms: c.antonyms.clone(),
            });
        }
        out
    }
}

fn morph_candidates(word: &str) -> Vec<String> {
    let mut out = Vec::new();
    for sfx in ["ies", "ied"] {
        if let Some(s) = word.strip_suffix(sfx) {
            if s.len() >= 2 {
                out.push(format!("{s}y"));
            }
        }
    }
    for sfx in ["es", "ed", "ing", "ly", "s"] {
        if let Some(s) = word.strip_suffix(sfx) {
            if s.len() >= 2 {
                out.push(s.to_string());
                out.push(format!("{s}e"));
            }
        }
    }
    out
}

// ---- Clean-Room Built-In Data Tables ----

/// First parts of hyphenated compounds that are not words of their own.
const COMBINING_PREFIXES: &[&str] = &[
    "anti", "bi", "co", "counter", "cross", "de", "ex", "extra", "inter", "intra", "macro", "mega",
    "micro", "mid", "mini", "mis", "multi", "neo", "non", "post", "pre", "pro", "pseudo", "quasi",
    "re", "semi", "socio", "sub", "super", "trans", "tri", "ultra", "un",
];

/// Entries also apply to words in capitals, so none may be an abbreviation (`NW`, `SI`, `yr`).
const BUILTIN_QUICK_CORRECT: &[(&str, &str)] = &[
    ("teh", "the"),
    ("adn", "and"),
    ("hte", "the"),
    ("taht", "that"),
    ("wiht", "with"),
    ("waht", "what"),
    ("becuase", "because"),
    ("beacuse", "because"),
    ("recieve", "receive"),
    ("recieved", "received"),
    ("recieving", "receiving"),
    ("beleive", "believe"),
    ("beleived", "believed"),
    ("acheive", "achieve"),
    ("acheived", "achieved"),
    ("seperate", "separate"),
    ("seperated", "separated"),
    ("definately", "definitely"),
    ("definatly", "definitely"),
    ("occured", "occurred"),
    ("occurence", "occurrence"),
    ("occuring", "occurring"),
    ("untill", "until"),
    ("accomodate", "accommodate"),
    ("accomodation", "accommodation"),
    ("calender", "calendar"),
    ("commitee", "committee"),
    ("existance", "existence"),
    ("goverment", "government"),
    ("independant", "independent"),
    ("mispell", "misspell"),
    ("mispelled", "misspelled"),
    ("neccessary", "necessary"),
    ("necesary", "necessary"),
    ("recomend", "recommend"),
    ("recomended", "recommended"),
    ("refered", "referred"),
    ("sucessful", "successful"),
    ("successfull", "successful"),
    ("tommorrow", "tomorrow"),
    ("tommorow", "tomorrow"),
    ("wierd", "weird"),
    ("freind", "friend"),
    ("foriegn", "foreign"),
    ("grammer", "grammar"),
    ("happend", "happened"),
    ("immediatly", "immediately"),
    ("knowlege", "knowledge"),
    ("libary", "library"),
    ("maintenence", "maintenance"),
    ("noticable", "noticeable"),
    ("oppertunity", "opportunity"),
    ("parralel", "parallel"),
    ("persistant", "persistent"),
    ("posession", "possession"),
    ("prefered", "preferred"),
    ("priviledge", "privilege"),
    ("pronounciation", "pronunciation"),
    ("publicly", "publicly"),
    ("publically", "publicly"),
    ("realy", "really"),
    ("religous", "religious"),
    ("remeber", "remember"),
    ("responsability", "responsibility"),
    ("rythm", "rhythm"),
    ("shedule", "schedule"),
    ("similiar", "similar"),
    ("sincerly", "sincerely"),
    ("speach", "speech"),
    ("strenght", "strength"),
    ("suprise", "surprise"),
    ("thier", "their"),
    ("truely", "truly"),
    ("tyrany", "tyranny"),
    ("usefull", "useful"),
    ("vaccum", "vacuum"),
    ("wellcome", "welcome"),
    ("wich", "which"),
    ("writting", "writing"),
    ("alot", "a lot"),
    ("abotu", "about"),
    ("agian", "again"),
    ("alwyas", "always"),
    ("amke", "make"),
    ("anbd", "and"),
    ("awya", "away"),
    ("bakc", "back"),
    ("brign", "bring"),
    ("buisness", "business"),
    ("comapny", "company"),
    ("coudl", "could"),
    ("diffrent", "different"),
    ("docuemnt", "document"),
    ("donig", "doing"),
    ("eror", "error"),
    ("fiel", "file"),
    ("fiels", "files"),
    ("fomr", "from"),
    ("form", "form"),
    ("frome", "from"),
    ("fucntion", "function"),
    ("goign", "going"),
    ("godo", "good"),
    ("graet", "great"),
    ("haev", "have"),
    ("hvae", "have"),
    ("hwat", "what"),
    ("improtant", "important"),
    ("infromation", "information"),
    ("jsut", "just"),
    ("knwo", "know"),
    ("littel", "little"),
    ("mkae", "make"),
    ("moer", "more"),
    ("nmae", "name"),
    ("nto", "not"),
    ("ocde", "code"),
    ("owrk", "work"),
    ("peopel", "people"),
    ("plesae", "please"),
    ("probelm", "problem"),
    ("progarm", "program"),
    ("saerch", "search"),
    ("shoudl", "should"),
    ("sned", "send"),
    ("somethign", "something"),
    ("soem", "some"),
    ("statemnt", "statement"),
    ("sytem", "system"),
    ("tahn", "than"),
    ("tets", "test"),
    ("thne", "then"),
    ("thsi", "this"),
    ("tihs", "this"),
    ("tme", "time"),
    ("tpye", "type"),
    ("udner", "under"),
    ("usign", "using"),
    ("woudl", "would"),
    ("yuo", "you"),
    ("(c)", "©"),
    ("(r)", "®"),
    ("(tm)", "™"),
    ("--", "–"),
    ("---", "—"),
    ("...", "…"),
    ("1/2", "½"),
    ("1/4", "¼"),
    ("3/4", "¾"),
    ("->", "→"),
    ("<-", "←"),
];

/// Clean-room Thesaurus clusters: `(headword, pos, gloss, synonyms_csv, antonyms_csv)`.
const BUILTIN_THESAURUS: &[(&str, &str, &str, &str, &str)] = &[
    ("ability", "n.", "skill or power to act", "capability,capacity,skill,talent,aptitude,competence", "inability,incapacity,weakness"),
    ("accept", "v.", "receive willingly", "receive,approve,agree,welcome,acknowledge,adopt", "reject,refuse,decline,deny"),
    ("accurate", "adj.", "free from error", "exact,precise,correct,true,faithful,reliable", "inaccurate,wrong,incorrect,false"),
    ("achieve", "v.", "reach a goal", "accomplish,attain,complete,realize,reach,fulfill", "fail,abandon,miss"),
    ("active", "adj.", "engaged in motion", "energetic,lively,busy,dynamic,vigorous,alert", "inactive,passive,idle,lazy"),
    ("add", "v.", "join or increase", "append,include,attach,insert,increase,combine", "remove,subtract,delete,omit"),
    ("advantage", "n.", "favorable condition", "benefit,edge,asset,gain,merit,strength", "disadvantage,drawback,liability"),
    ("agree", "v.", "share an opinion", "concur,consent,approve,accept,harmonize,align", "disagree,oppose,reject,deny"),
    ("allow", "v.", "give permission", "permit,enable,authorize,grant,approve,let", "forbid,prohibit,deny,ban"),
    ("always", "adv.", "at all times", "forever,constantly,continually,perpetually,invariably", "never,rarely,seldom"),
    ("amazing", "adj.", "causing wonder", "remarkable,astonishing,extraordinary,stunning,wonderful,impressive", "ordinary,dull,boring,mundane"),
    ("angry", "adj.", "feeling wrath", "furious,irate,mad,annoyed,upset,indignant", "calm,pleased,happy,content"),
    ("answer", "n.", "spoken or written reply", "reply,response,solution,retort,feedback", "question,inquiry,query"),
    ("appear", "v.", "come into view", "emerge,arrive,surface,materialize,seem,look", "disappear,vanish,depart"),
    ("apply", "v.", "put to use", "use,employ,utilize,implement,enforce,execute", "ignore,neglect,avoid"),
    ("approve", "v.", "officially agree to", "authorize,endorse,accept,ratify,confirm,sanction", "reject,disapprove,veto,deny"),
    ("argue", "v.", "give reasons or dispute", "debate,dispute,contend,reason,assert,quarrel", "agree,concede,harmonize"),
    ("arrange", "v.", "put in order", "organize,order,sort,plan,schedule,align", "disorder,scatter,disrupt"),
    ("ask", "v.", "request information", "inquire,question,request,query,consult,solicit", "answer,reply,respond"),
    ("assist", "v.", "give support", "help,aid,support,serve,guide,back", "hinder,obstruct,oppose,block"),
    ("attempt", "v.", "make an effort", "try,endeavor,strive,seek,undertake,venture", "abandon,quit,surrender"),
    ("avoid", "v.", "keep away from", "evade,shun,dodge,escape,bypass,prevent", "confront,face,seek,pursue"),
    ("bad", "adj.", "of poor quality", "poor,inferior,flawed,awful,weak,harmful", "good,excellent,great,fine"),
    ("balance", "n.", "even distribution", "equilibrium,stability,harmony,symmetry,poise", "imbalance,instability"),
    ("beautiful", "adj.", "pleasing to see", "lovely,attractive,gorgeous,stunning,pretty,elegant", "ugly,plain,unattractive"),
    ("begin", "v.", "start an action", "start,commence,initiate,launch,open,originate", "end,finish,stop,conclude"),
    ("benefit", "n.", "helpful effect", "advantage,gain,profit,merit,reward,value", "harm,loss,drawback,cost"),
    ("best", "adj.", "of highest quality", "finest,top,optimal,foremost,premier,ideal", "worst,poorest,inferior"),
    ("big", "adj.", "of great size", "large,huge,enormous,massive,vast,grand", "small,tiny,little,minor"),
    ("bold", "adj.", "brave or prominent", "brave,daring,confident,fearless,strong,vivid", "timid,shy,weak,faint"),
    ("brief", "adj.", "short in duration", "short,concise,terse,compact,succinct,summary", "long,lengthy,verbose,wordy"),
    ("bright", "adj.", "full of light or wit", "radiant,luminous,vivid,brilliant,clever,sharp", "dim,dark,dull,gloomy"),
    ("build", "v.", "put together", "construct,create,assemble,erect,make,form", "destroy,demolish,dismantle"),
    ("busy", "adj.", "occupied with work", "occupied,active,engaged,crowded,hectic,heavily booked", "idle,free,quiet,inactive"),
    ("calculate", "v.", "find mathematically", "compute,evaluate,estimate,measure,reckon,determine", "guess,approximate"),
    ("calm", "adj.", "free from agitation", "peaceful,serene,tranquil,quiet,composed,steady", "agitated,anxious,chaotic,wild"),
    ("cancel", "v.", "decide not to do", "abort,revoke,annul,call off,void,withdraw", "confirm,approve,continue"),
    ("careful", "adj.", "acting with caution", "cautious,thorough,prudent,meticulous,attentive,exact", "careless,reckless,hasty"),
    ("cause", "n.", "source of an effect", "reason,origin,source,root,motive,basis", "effect,result,outcome"),
    ("center", "n.", "middle point", "middle,core,hub,heart,focus,midpoint", "edge,border,margin,periphery"),
    ("certain", "adj.", "free from doubt", "sure,definite,positive,confident,assured,fixed", "uncertain,unsure,doubtful"),
    ("change", "v.", "make different", "alter,modify,adjust,transform,revise,shift", "keep,preserve,maintain,retain"),
    ("check", "v.", "inspect for accuracy", "verify,inspect,examine,review,audit,test", "ignore,overlook,neglect"),
    ("choose", "v.", "pick from options", "select,pick,decide,opt,elect,prefer", "reject,discard,refuse"),
    ("clean", "adj.", "free from dirt", "neat,tidy,pure,spotless,clear,fresh", "dirty,messy,soiled,impure"),
    ("clear", "adj.", "easy to understand", "lucid,plain,obvious,transparent,distinct,crisp", "unclear,vague,obscure,blurry"),
    ("clever", "adj.", "quick to understand", "smart,intelligent,sharp,bright,ingenious,apt", "dull,slow,foolish"),
    ("close", "v.", "bring to an end", "shut,seal,conclude,end,finish,complete", "open,start,begin,unlock"),
    ("cold", "adj.", "low in temperature", "chilly,cool,icy,frigid,frosty,bleak", "hot,warm,heated,balmy"),
    ("collect", "v.", "bring together", "gather,assemble,compile,accumulate,group,store", "scatter,disperse,distribute"),
    ("combine", "v.", "join into one", "merge,unite,blend,integrate,connect,join", "separate,divide,split"),
    ("common", "adj.", "found frequently", "ordinary,usual,typical,familiar,standard,regular", "rare,uncommon,unique,unusual"),
    ("compare", "v.", "note similarities", "contrast,examine,evaluate,measure,weigh,match", "ignore,separate"),
    ("complete", "adj.", "having all parts", "whole,entire,total,full,finished,thorough", "incomplete,partial,unfinished"),
    ("complex", "adj.", "having many parts", "complicated,intricate,elaborate,involved,layered", "simple,basic,easy,plain"),
    ("concise", "adj.", "expressing much briefly", "brief,terse,succinct,compact,short,crisp", "verbose,wordy,rambling,long"),
    ("confirm", "v.", "establish as true", "verify,validate,affirm,prove,corroborate,certify", "deny,refute,disprove,contradict"),
    ("connect", "v.", "link together", "link,join,attach,unite,couple,associate", "disconnect,detach,separate,break"),
    ("consider", "v.", "think carefully about", "ponder,contemplate,evaluate,review,weigh,study", "ignore,dismiss,disregard"),
    ("constant", "adj.", "unchanging over time", "steady,fixed,continuous,persistent,stable,uniform", "variable,changing,erratic"),
    ("contain", "v.", "hold within", "hold,include,enclose,comprise,house,embrace", "exclude,omit,release"),
    ("continue", "v.", "keep going", "proceed,persist,resume,maintain,sustain,carry on", "stop,halt,cease,quit"),
    ("contract", "n.", "formal agreement", "agreement,covenant,pact,deed,accord,compact", "breach,disagreement"),
    ("control", "v.", "exercise direction", "manage,direct,govern,regulate,command,steer", "follow,yield,relinquish"),
    ("convert", "v.", "change in form", "transform,translate,adapt,turn,change,modify", "preserve,keep,retain"),
    ("copy", "v.", "make an imitation", "duplicate,replicate,clone,reproduce,imitate,echo", "originate,create,invent"),
    ("correct", "adj.", "free from error", "accurate,right,exact,true,proper,valid", "incorrect,wrong,false,erroneous"),
    ("create", "v.", "bring into existence", "make,produce,build,design,invent,generate", "destroy,erase,delete,ruin"),
    ("critical", "adj.", "of vital importance", "crucial,essential,vital,pivotal,decisive,key", "trivial,minor,optional"),
    ("current", "adj.", "belonging to now", "present,modern,contemporary,latest,active,ongoing", "past,former,old,obsolete"),
    ("danger", "n.", "possibility of harm", "risk,hazard,peril,threat,jeopardy,menace", "safety,security,protection"),
    ("dark", "adj.", "lacking light", "dim,shadowy,gloomy,murky,black,dusky", "bright,light,luminous,sunny"),
    ("decide", "v.", "make a choice", "determine,resolve,choose,select,settle,conclude", "hesitate,defer,waver"),
    ("decrease", "v.", "become smaller", "reduce,lower,diminish,decline,drop,lessen", "increase,raise,grow,expand"),
    ("deep", "adj.", "extending far down", "profound,bottomless,intense,thorough,rich", "shallow,superficial,slight"),
    ("defend", "v.", "protect from harm", "protect,guard,shield,safeguard,uphold,justify", "attack,assault,abandon"),
    ("delay", "v.", "put off until later", "postpone,defer,stall,hold,pause,suspend", "expedite,hasten,advance,rush"),
    ("delete", "v.", "remove text or data", "remove,erase,clear,cut,purge,eliminate", "insert,add,keep,restore"),
    ("deliver", "v.", "bring to a destination", "send,convey,transport,provide,supply,dispatch", "withhold,retain,keep"),
    ("demonstrate", "v.", "show clearly", "show,prove,display,illustrate,exhibit,reveal", "hide,conceal,disprove"),
    ("describe", "v.", "give details of", "explain,depict,outline,detail,portray,define", "conceal,obscure,confuse"),
    ("design", "v.", "plan and shape", "plan,craft,sketch,draft,devise,architect", "improvise,destroy"),
    ("destroy", "v.", "ruin completely", "demolish,ruin,wreck,shatter,erase,annihilate", "build,create,repair,restore"),
    ("detail", "n.", "specific fact or item", "item,particular,feature,element,aspect,point", "overview,summary,whole"),
    ("determine", "v.", "ascertain precisely", "decide,find,establish,resolve,verify,settle", "guess,doubt,ignore"),
    ("develop", "v.", "grow or improve", "build,evolve,expand,create,refine,advance", "shrink,halt,decline,regress"),
    ("different", "adj.", "not the same", "distinct,diverse,unlike,varied,separate,unique", "same,identical,similar,alike"),
    ("difficult", "adj.", "hard to do", "hard,challenging,tough,complex,demanding,arduous", "easy,simple,effortless"),
    ("direct", "adj.", "straightforward path", "straight,explicit,plain,immediate,clear,honest", "indirect,roundabout,vague"),
    ("discover", "v.", "find unexpectedly", "find,uncover,detect,reveal,identify,locate", "lose,miss,hide,conceal"),
    ("display", "v.", "show openly", "show,exhibit,present,render,reveal,expose", "hide,conceal,cover,mask"),
    ("divide", "v.", "split into parts", "split,separate,partition,share,segment,allocate", "combine,unite,merge,join"),
    ("document", "n.", "written or printed record", "file,paper,record,report,manuscript,text", "memory,rumor"),
    ("draft", "n.", "preliminary version", "outline,sketch,rough copy,plan,version,proposal", "final,finished"),
    ("early", "adj.", "before expected time", "prompt,initial,premature,timely,first,advance", "late,tardy,delayed,final"),
    ("easy", "adj.", "not difficult", "simple,effortless,plain,basic,smooth,straightforward", "hard,difficult,complex"),
    ("edit", "v.", "revise written text", "revise,modify,refine,correct,polish,amend", "publish,leave,ignore"),
    ("effective", "adj.", "producing intended result", "efficient,successful,potent,useful,capable,strong", "ineffective,useless,weak"),
    ("efficient", "adj.", "minimal waste", "effective,productive,streamlined,fast,economical", "inefficient,wasteful,slow"),
    ("empty", "adj.", "containing nothing", "blank,vacant,bare,void,hollow,clear", "full,filled,packed,crowded"),
    ("enable", "v.", "make possible", "allow,permit,empower,activate,equip,authorize", "disable,prevent,block,forbid"),
    ("end", "n.", "final point", "finish,conclusion,close,limit,termination,finale", "beginning,start,opening"),
    ("enhance", "v.", "improve quality", "improve,boost,elevate,enrich,refine,upgrade", "degrade,worsen,weaken,lower"),
    ("enough", "adj.", "as much as needed", "sufficient,adequate,ample,plenty,satisfactory", "insufficient,scarce,lacking"),
    ("ensure", "v.", "make certain", "guarantee,assure,secure,confirm,certify,protect", "jeopardize,risk,neglect"),
    ("entire", "adj.", "with no part left out", "whole,complete,full,total,intact,comprehensive", "partial,incomplete,broken"),
    ("error", "n.", "something incorrect", "mistake,fault,flaw,bug,defect,blunder", "accuracy,truth,correction"),
    ("essential", "adj.", "absolutely necessary", "vital,crucial,necessary,key,indispensable,core", "optional,minor,trivial"),
    ("estimate", "v.", "roughly calculate", "approximate,assess,gauge,project,appraise,judge", "measure,know,verify"),
    ("evaluate", "v.", "judge value or quality", "assess,appraise,review,analyze,judge,grade", "ignore,neglect,guess"),
    ("exact", "adj.", "strictly accurate", "precise,accurate,correct,literal,specific,strict", "approximate,rough,vague"),
    ("example", "n.", "representative case", "sample,instance,illustration,model,case,specimen", "exception,anomaly"),
    ("excellent", "adj.", "extremely good", "outstanding,superb,exceptional,fine,superior,great", "poor,awful,mediocre,bad"),
    ("exclude", "v.", "leave out", "omit,bar,ban,reject,eliminate,skip", "include,admit,accept,add"),
    ("execute", "v.", "carry out a task", "run,perform,accomplish,implement,complete,enact", "halt,cancel,abandon"),
    ("expand", "v.", "become larger", "enlarge,extend,grow,broaden,widen,increase", "shrink,contract,reduce,narrow"),
    ("explain", "v.", "make clear", "clarify,describe,define,illustrate,interpret,detail", "confuse,obscure,complicate"),
    ("export", "v.", "send outward", "output,save,transmit,ship,publish,emit", "import,input,load"),
    ("extend", "v.", "make longer", "lengthen,stretch,prolong,expand,enlarge,widen", "shorten,shrink,curtail"),
    ("fair", "adj.", "just and impartial", "just,impartial,balanced,objective,reasonable,equitable", "unfair,biased,unjust"),
    ("false", "adj.", "not true", "untrue,incorrect,wrong,fake,bogus,invalid", "true,correct,real,valid"),
    ("familiar", "adj.", "well known", "known,common,accustomed,recognizable,routine", "unfamiliar,strange,foreign"),
    ("famous", "adj.", "widely known", "renowned,celebrated,noted,prominent,distinguished", "unknown,obscure,anonymous"),
    ("fast", "adj.", "moving quickly", "quick,rapid,swift,speedy,brisk,prompt", "slow,sluggish,tardy"),
    ("final", "adj.", "coming at the end", "last,ultimate,concluding,definitive,terminal,closing", "first,initial,opening"),
    ("find", "v.", "discover by search", "locate,discover,detect,spot,uncover,retrieve", "lose,miss,misplace"),
    ("finish", "v.", "bring to completion", "complete,conclude,end,finalize,wrap up,close", "start,begin,commence"),
    ("fix", "v.", "restore to order", "repair,mend,correct,resolve,patch,adjust", "break,damage,ruin"),
    ("flexible", "adj.", "able to bend or adapt", "adaptable,pliable,versatile,elastic,adjustable", "rigid,stiff,inflexible"),
    ("focus", "n.", "center of attention", "emphasis,priority,concentration,target,core,center", "distraction,dispersion"),
    ("follow", "v.", "come after or obey", "pursue,trail,obey,comply,heed,track", "lead,precede,defy,ignore"),
    ("force", "n.", "physical or legal power", "power,strength,might,pressure,energy,impact", "weakness,frailty"),
    ("formal", "adj.", "following convention", "official,ceremonial,proper,structured,conventional", "informal,casual,relaxed"),
    ("free", "adj.", "without cost or restraint", "liberated,open,clear,complimentary,unrestricted", "bound,restricted,costly"),
    ("frequent", "adj.", "happening often", "regular,repeated,common,recurrent,continual", "rare,infrequent,occasional"),
    ("friendly", "adj.", "showing kindness", "warm,cordial,amiable,kind,affable,welcoming", "hostile,cold,unfriendly"),
    ("full", "adj.", "holding maximum amount", "complete,filled,packed,entire,loaded,abundant", "empty,blank,partial"),
    ("funny", "adj.", "causing laughter", "humorous,amusing,comical,witty,entertaining,droll", "serious,solemn,boring"),
    ("future", "n.", "time ahead", "tomorrow,prospect,outlook,destiny,hereafter", "past,history,yesterday"),
    ("gain", "v.", "obtain or win", "acquire,earn,obtain,achieve,win,profit", "lose,forfeit,miss"),
    ("gather", "v.", "collect in one place", "collect,assemble,compile,accumulate,convene,group", "scatter,disperse,separate"),
    ("general", "adj.", "broad and unspecific", "broad,overall,common,universal,standard,typical", "specific,exact,narrow"),
    ("generate", "v.", "produce or create", "produce,create,build,form,yield,originate", "destroy,consume,halt"),
    ("genuine", "adj.", "truly what it claims", "authentic,real,true,original,sincere,legitimate", "fake,false,counterfeit"),
    ("give", "v.", "transfer freely", "grant,provide,offer,present,donate,supply", "take,receive,keep,withhold"),
    ("glad", "adj.", "feeling pleasure", "happy,pleased,delighted,cheerful,grateful,joyful", "sad,unhappy,sorry,upset"),
    ("global", "adj.", "affecting the whole world", "worldwide,universal,international,planetary,overall", "local,regional,narrow"),
    ("good", "adj.", "of high quality", "fine,great,solid,positive,worthy,capable,sound", "bad,poor,weak,inferior"),
    ("great", "adj.", "very large or good", "excellent,grand,remarkable,major,superb,notable", "small,poor,minor,ordinary"),
    ("grow", "v.", "increase in size", "expand,rise,develop,increase,flourish,mature", "shrink,decline,decrease"),
    ("guide", "v.", "show the way", "lead,direct,steer,advise,mentor,navigate", "mislead,misdirect,follow"),
    ("handle", "v.", "manage or deal with", "manage,process,control,address,tackle,operate", "ignore,drop,mishandle"),
    ("happy", "adj.", "feeling joy", "joyful,cheerful,glad,pleased,delighted,content", "sad,unhappy,miserable"),
    ("hard", "adj.", "firm or difficult", "difficult,tough,solid,firm,rigorous,demanding", "easy,soft,simple,gentle"),
    ("harm", "n.", "physical or legal injury", "damage,injury,hurt,loss,impairment,mischief", "benefit,help,aid,protection"),
    ("help", "v.", "make easier", "assist,aid,support,serve,facilitate,back", "hinder,block,hurt,oppose"),
    ("hide", "v.", "keep out of sight", "conceal,cover,mask,obscure,bury,shield", "show,reveal,expose,display"),
    ("high", "adj.", "far above average", "tall,elevated,lofty,steep,upper,peak", "low,short,deep,base"),
    ("hold", "v.", "keep in place", "keep,grasp,retain,contain,maintain,preserve", "drop,release,let go"),
    ("honest", "adj.", "truthful and fair", "truthful,sincere,candid,frank,upright,authentic", "dishonest,false,deceitful"),
    ("hope", "n.", "expectation of good", "optimism,trust,wish,faith,expectation,aspiration", "despair,doubt,fear"),
    ("hot", "adj.", "high temperature", "warm,heated,boiling,scorching,fiery,intense", "cold,cool,icy,chilly"),
    ("huge", "adj.", "extremely large", "enormous,massive,gigantic,vast,colossal,immense", "tiny,small,miniature"),
    ("idea", "n.", "thought or plan", "concept,thought,notion,plan,scheme,vision", "fact,ignorance"),
    ("ignore", "v.", "pay no attention to", "disregard,overlook,neglect,skip,omit,dismiss", "notice,heed,observe,attend"),
    ("illustrate", "v.", "make clear with example", "show,demonstrate,depict,clarify,exemplify,explain", "obscure,confuse,hide"),
    ("important", "adj.", "of great significance", "significant,vital,crucial,major,essential,key", "minor,trivial,unimportant"),
    ("improve", "v.", "make better", "enhance,refine,upgrade,boost,advance,ameliorate", "worsen,degrade,decline"),
    ("include", "v.", "contain as part", "contain,incorporate,embrace,encompass,add,cover", "exclude,omit,remove"),
    ("increase", "v.", "make greater", "raise,grow,boost,expand,elevate,amplify", "decrease,reduce,lower,drop"),
    ("indicate", "v.", "point out or show", "show,signal,mark,denote,reveal,suggest", "hide,conceal,deny"),
    ("inform", "v.", "give knowledge to", "notify,tell,advise,brief,alert,update", "mislead,conceal,withhold"),
    ("initial", "adj.", "happening first", "first,opening,starting,primary,original,early", "final,last,closing"),
    ("insert", "v.", "put inside", "place,add,embed,put,inject,include", "delete,remove,extract"),
    ("inspect", "v.", "examine closely", "examine,check,audit,review,survey,scrutinize", "ignore,overlook,skip"),
    ("instant", "adj.", "happening immediately", "immediate,prompt,sudden,quick,rapid,direct", "delayed,gradual,slow"),
    ("interesting", "adj.", "holding attention", "engaging,fascinating,compelling,intriguing,absorbing", "boring,dull,tedious"),
    ("issue", "n.", "topic or problem", "problem,matter,topic,concern,question,point", "solution,answer"),
    ("join", "v.", "connect or enter", "connect,unite,link,combine,merge,enter", "leave,separate,split,part"),
    ("keep", "v.", "continue to have", "retain,preserve,hold,maintain,save,store", "discard,lose,release,drop"),
    ("kind", "adj.", "considerate and gentle", "gentle,caring,generous,friendly,warm,polite", "cruel,mean,harsh,unkind"),
    ("know", "v.", "be aware of", "understand,comprehend,recognize,grasp,realize", "ignore,doubt,forget"),
    ("large", "adj.", "of considerable size", "big,huge,vast,broad,major,extensive,spacious", "small,tiny,little,compact"),
    ("last", "adj.", "coming after all others", "final,closing,ultimate,latest,previous,prior", "first,initial,next"),
    ("late", "adj.", "after expected time", "tardy,delayed,overdue,belated,slow,recent", "early,prompt,timely"),
    ("lead", "v.", "show the way", "guide,direct,head,command,steer,conduct", "follow,obey,trail"),
    ("learn", "v.", "gain knowledge", "study,master,grasp,discover,acquire,absorb", "forget,ignore,teach"),
    ("legal", "adj.", "permitted by law", "lawful,valid,legitimate,authorized,statutory", "illegal,unlawful,banned"),
    ("less", "adj.", "smaller amount", "fewer,smaller,lower,reduced,minor,slighter", "more,greater,extra"),
    ("level", "adj.", "flat and even", "even,flat,horizontal,balanced,smooth,steady", "uneven,sloped,steep"),
    ("limit", "v.", "set a boundary", "restrict,cap,bound,confine,curb,constrain", "expand,free,unlimited"),
    ("link", "v.", "connect items", "connect,attach,join,tie,couple,associate", "unlink,detach,separate"),
    ("list", "n.", "ordered series of items", "catalog,index,inventory,roster,table,register", "chaos,jumble"),
    ("little", "adj.", "small in size", "small,tiny,minor,slight,compact,petite", "big,large,huge,great"),
    ("local", "adj.", "belonging to an area", "regional,nearby,native,domestic,neighborhood", "global,foreign,distant"),
    ("long", "adj.", "great extent or time", "lengthy,extended,prolonged,tall,lasting,drawn out", "short,brief,concise"),
    ("look", "v.", "direct one's gaze", "view,see,watch,observe,inspect,glance", "ignore,overlook"),
    ("loose", "adj.", "not tightly fixed", "slack,free,relaxed,baggy,unbound,detached", "tight,firm,secure,fixed"),
    ("lose", "v.", "fail to keep", "misplace,forfeit,drop,miss,surrender,suffer", "win,gain,find,keep"),
    ("loud", "adj.", "high in volume", "noisy,booming,deafening,blaring,vocal,strong", "quiet,soft,silent,muted"),
    ("love", "n.", "deep affection", "affection,devotion,fondness,care,adoration,warmth", "hate,dislike,loathing"),
    ("low", "adj.", "below average level", "short,minimal,reduced,modest,base,deep", "high,tall,elevated,peak"),
    ("main", "adj.", "most important", "primary,chief,principal,major,central,key", "minor,secondary,side"),
    ("maintain", "v.", "keep in good state", "preserve,sustain,keep,retain,uphold,support", "neglect,abandon,damage"),
    ("major", "adj.", "important or large", "significant,main,key,principal,large,serious", "minor,small,trivial"),
    ("make", "v.", "bring about", "create,build,produce,craft,form,construct", "break,destroy,undo"),
    ("manage", "v.", "be in charge of", "direct,control,lead,handle,administer,run", "follow,mismanage,neglect"),
    ("mark", "v.", "make a sign on", "label,tag,note,stamp,flag,indicate", "erase,clear,unmark"),
    ("match", "v.", "correspond closely", "equal,align,fit,correspond,pair,mirror", "differ,clash,mismatch"),
    ("measure", "v.", "ascertain size", "gauge,quantify,size,assess,weigh,calculate", "guess,estimate"),
    ("merge", "v.", "combine into one", "combine,unite,blend,fuse,integrate,join", "split,divide,separate"),
    ("method", "n.", "systematic way", "approach,technique,process,procedure,way,mode", "chance,chaos"),
    ("minor", "adj.", "lesser in importance", "small,slight,secondary,trivial,modest,petty", "major,large,critical"),
    ("mistake", "n.", "wrong action or thought", "error,blunder,fault,slip,flaw,oversight", "accuracy,success,truth"),
    ("modern", "adj.", "of recent times", "contemporary,current,new,latest,fresh,updated", "ancient,old,outdated"),
    ("modify", "v.", "make partial changes", "alter,adjust,change,edit,revise,adapt", "preserve,keep,freeze"),
    ("move", "v.", "change position", "shift,relocate,transfer,advance,go,proceed", "stay,stop,halt,remain"),
    ("narrow", "adj.", "small width", "thin,slim,slender,tight,limited,confined", "wide,broad,spacious"),
    ("natural", "adj.", "existing in nature", "organic,innate,normal,genuine,pure,native", "artificial,forced,fake"),
    ("near", "adj.", "short distance away", "close,nearby,adjacent,next,handy,bordering", "far,distant,remote"),
    ("neat", "adj.", "arranged with order", "tidy,clean,orderly,trim,crisp,precise", "messy,sloppy,untidy"),
    ("necessary", "adj.", "required to exist", "essential,needed,required,vital,mandatory,key", "unnecessary,optional"),
    ("need", "v.", "require something", "require,lack,want,demand,call for", "have,possess,spare"),
    ("new", "adj.", "recently made", "fresh,novel,modern,recent,latest,original", "old,ancient,used,stale"),
    ("normal", "adj.", "conforming to standard", "usual,typical,ordinary,standard,regular,common", "abnormal,unusual,odd"),
    ("note", "n.", "brief written record", "memo,remark,comment,entry,record,annotation", "silence,omission"),
    ("notice", "v.", "become aware of", "observe,spot,detect,see,perceive,recognize", "ignore,miss,overlook"),
    ("obvious", "adj.", "easily perceived", "clear,evident,apparent,plain,patent,visible", "obscure,hidden,subtle"),
    ("occur", "v.", "take place", "happen,arise,transpire,appear,befall,emerge", "cease,vanish,halt"),
    ("offer", "v.", "present for acceptance", "propose,provide,give,present,extend,submit", "withdraw,refuse,deny"),
    ("official", "adj.", "authorized by body", "formal,authorized,certified,approved,valid", "unofficial,informal"),
    ("often", "adv.", "many times", "frequently,regularly,repeatedly,commonly", "rarely,seldom,never"),
    ("old", "adj.", "having existed long", "ancient,aged,elderly,antique,former,classic", "new,young,fresh,modern"),
    ("open", "adj.", "not closed or barred", "unlocked,accessible,public,clear,frank,candid", "closed,shut,sealed,secret"),
    ("option", "n.", "thing chosen", "choice,alternative,selection,pick,preference", "requirement,mandate"),
    ("order", "n.", "arrangement or request", "sequence,arrangement,command,sort,rank,directive", "chaos,disorder,mess"),
    ("ordinary", "adj.", "with no special traits", "common,usual,normal,plain,average,routine", "extraordinary,rare,unique"),
    ("organize", "v.", "arrange systematically", "arrange,sort,order,structure,plan,coordinate", "disorganize,scatter"),
    ("original", "adj.", "present from the start", "first,initial,novel,unique,authentic,primary", "copy,duplicate,derivative"),
    ("outline", "n.", "general summary", "summary,plan,sketch,framework,synopsis,draft", "detail,expansion"),
    ("part", "n.", "piece of a whole", "piece,portion,section,segment,share,component", "whole,entirety,total"),
    ("partial", "adj.", "existing only in part", "incomplete,limited,biased,fractional,part", "complete,whole,total,fair"),
    ("peace", "n.", "freedom from disturbance", "calm,harmony,tranquility,serenity,quiet,accord", "war,conflict,chaos,noise"),
    ("perfect", "adj.", "without defect", "flawless,ideal,faultless,exact,complete,pure", "imperfect,flawed,faulty"),
    ("permanent", "adj.", "lasting indefinitely", "lasting,enduring,fixed,constant,eternal,stable", "temporary,brief,fleeting"),
    ("plan", "n.", "detailed proposal", "scheme,strategy,blueprint,design,program,outline", "chance,improvisation"),
    ("plain", "adj.", "simple and clear", "simple,clear,basic,ordinary,unadorned,direct", "fancy,ornate,complex"),
    ("pleasant", "adj.", "giving enjoyment", "agreeable,nice,enjoyable,charming,warm,cordial", "unpleasant,harsh,awful"),
    ("polite", "adj.", "showing good manners", "courteous,respectful,civil,gracious,tactful", "rude,impolite,harsh"),
    ("poor", "adj.", "lacking wealth or quality", "needy,weak,inferior,mediocre,scarce,low", "rich,wealthy,strong,fine"),
    ("popular", "adj.", "liked by many", "well-liked,favored,common,trendy,famous,mainstream", "unpopular,obscure,niche"),
    ("positive", "adj.", "constructive or certain", "optimistic,favorable,good,affirmative,certain", "negative,adverse,doubtful"),
    ("possible", "adj.", "able to be done", "feasible,viable,likely,potential,achievable", "impossible,unlikely"),
    ("power", "n.", "ability to act", "strength,force,authority,energy,control,might", "weakness,impotence"),
    ("practical", "adj.", "suited for actual use", "useful,pragmatic,sensible,functional,realistic", "impractical,theoretical"),
    ("precise", "adj.", "marked by exactness", "exact,accurate,specific,strict,definite,clear", "vague,rough,imprecise"),
    ("prepare", "v.", "make ready", "ready,arrange,equip,plan,organize,draft", "neglect,improvise"),
    ("present", "adj.", "at the current place", "current,existing,available,here,attending", "absent,past,missing"),
    ("prevent", "v.", "keep from happening", "stop,block,avert,avoid,halt,deter,forbid", "allow,cause,enable,permit"),
    ("previous", "adj.", "existing before", "prior,earlier,former,preceding,past,last", "next,following,subsequent"),
    ("price", "n.", "amount paid", "cost,charge,fee,rate,expense,value,tariff", "refund,discount"),
    ("primary", "adj.", "of chief importance", "main,chief,principal,first,core,essential", "secondary,minor,subordinate"),
    ("print", "v.", "reproduce on paper", "publish,issue,output,press,stamp,produce", "erase,suppress"),
    ("private", "adj.", "restricted to certain persons", "personal,confidential,secret,exclusive,quiet", "public,open,shared"),
    ("problem", "n.", "matter needing solution", "issue,difficulty,challenge,trouble,flaw,obstacle", "solution,answer,remedy"),
    ("produce", "v.", "make or yield", "create,make,generate,manufacture,build,yield", "consume,destroy,halt"),
    ("profit", "n.", "financial gain", "gain,return,earnings,surplus,benefit,margin", "loss,deficit,debt"),
    ("progress", "n.", "forward movement", "advance,growth,improvement,gain,development", "regress,decline,setback"),
    ("promise", "v.", "give one's word", "pledge,vow,commit,guarantee,assure,swear", "break,renounce,deny"),
    ("promote", "v.", "advance or support", "advance,boost,support,encourage,elevate,foster", "demote,discourage,block"),
    ("prompt", "adj.", "done without delay", "quick,timely,immediate,swift,punctual,rapid", "late,slow,delayed,tardy"),
    ("proper", "adj.", "suitable or right", "appropriate,correct,right,fitting,valid,apt", "improper,wrong,unfit"),
    ("protect", "v.", "keep safe", "guard,shield,defend,safeguard,secure,preserve", "expose,endanger,attack"),
    ("prove", "v.", "show to be true", "verify,confirm,demonstrate,establish,validate", "disprove,refute,deny"),
    ("provide", "v.", "make available", "supply,give,offer,furnish,deliver,grant", "withhold,deprive,deny"),
    ("public", "adj.", "open to all", "open,communal,shared,civic,visible,general", "private,secret,restricted"),
    ("publish", "v.", "issue publicly", "release,print,distribute,announce,issue,post", "withhold,suppress,hide"),
    ("pull", "v.", "draw toward oneself", "draw,drag,tug,haul,extract,yank", "push,shove,thrust"),
    ("pure", "adj.", "free from taint", "clean,clear,unmixed,genuine,sheer,spotless", "impure,tainted,mixed"),
    ("purpose", "n.", "reason for doing", "goal,aim,intent,objective,reason,function", "accident,aimlessness"),
    ("push", "v.", "exert force forward", "shove,press,drive,thrust,propel,urge", "pull,drag,draw"),
    ("quality", "n.", "standard of merit", "grade,caliber,standard,excellence,value,trait", "inferiority,flaw"),
    ("question", "n.", "sentence asking info", "inquiry,query,issue,doubt,problem,matter", "answer,reply,certainty"),
    ("quick", "adj.", "done in short time", "fast,rapid,swift,speedy,prompt,brisk", "slow,gradual,sluggish"),
    ("quiet", "adj.", "making little noise", "silent,calm,peaceful,soft,muted,still", "loud,noisy,boisterous"),
    ("raise", "v.", "lift upward", "lift,elevate,increase,boost,hoist,advance", "lower,drop,reduce,sink"),
    ("random", "adj.", "without definite aim", "arbitrary,chance,haphazard,casual,accidental", "planned,ordered,fixed"),
    ("rapid", "adj.", "happening quickly", "fast,quick,swift,speedy,brisk,hasty", "slow,gradual,leisurely"),
    ("rare", "adj.", "seldom occurring", "uncommon,scarce,unusual,unique,infrequent", "common,frequent,abundant"),
    ("ready", "adj.", "fully prepared", "prepared,set,available,willing,primed,fit", "unready,unprepared"),
    ("real", "adj.", "actually existing", "true,actual,genuine,authentic,factual,solid", "fake,false,imaginary"),
    ("reason", "n.", "cause or basis", "cause,motive,ground,logic,basis,rationale", "chance,absurdity"),
    ("receive", "v.", "be given something", "get,accept,obtain,collect,acquire,welcome", "give,send,refuse,reject"),
    ("recent", "adj.", "having happened lately", "new,latest,fresh,current,modern,contemporary", "old,ancient,past,dated"),
    ("record", "n.", "preserved account", "file,log,register,archive,document,history", "erasure,oblivion"),
    ("reduce", "v.", "make smaller", "decrease,lower,cut,trim,shrink,diminish", "increase,expand,grow"),
    ("refuse", "v.", "say no to", "reject,decline,deny,rebuff,spurn,veto", "accept,agree,approve"),
    ("regular", "adj.", "recurring evenly", "standard,usual,routine,steady,normal,uniform", "irregular,rare,erratic"),
    ("reject", "v.", "dismiss as inadequate", "refuse,decline,deny,dismiss,discard,spurn", "accept,approve,embrace"),
    ("reliable", "adj.", "consistently good", "dependable,trustworthy,solid,steady,faithful", "unreliable,shaky,fickle"),
    ("remain", "v.", "stay in place", "stay,continue,abide,linger,persist,endure", "leave,depart,go,vanish"),
    ("remove", "v.", "take away", "delete,erase,extract,withdraw,clear,omit", "add,insert,keep,attach"),
    ("repair", "v.", "restore to working order", "fix,mend,restore,patch,rebuild,overhaul", "break,damage,ruin"),
    ("repeat", "v.", "do or say again", "reiterate,echo,replay,duplicate,redo,recur", "stop,vary,omit"),
    ("replace", "v.", "put in place of", "substitute,swap,exchange,supersede,renew", "keep,retain,preserve"),
    ("reply", "v.", "answer back", "respond,answer,return,react,acknowledge", "ask,question,ignore"),
    ("report", "n.", "account of facts", "summary,account,statement,brief,record,paper", "silence,secret"),
    ("request", "v.", "ask politely for", "ask,seek,solicit,petition,order,apply", "grant,refuse,answer"),
    ("require", "v.", "need as essential", "need,demand,mandate,necessitate,call for", "waive,omit,exclude"),
    ("resolve", "v.", "settle a problem", "solve,settle,decide,fix,clear,determine", "complicate,defer,doubt"),
    ("result", "n.", "consequence of action", "outcome,effect,consequence,output,product,end", "cause,origin,source"),
    ("return", "v.", "go or give back", "restore,revert,repay,refund,come back,reply", "leave,keep,depart"),
    ("reveal", "v.", "make visible or known", "show,expose,disclose,uncover,display,unveil", "hide,conceal,mask"),
    ("review", "v.", "examine again", "assess,inspect,examine,check,audit,critique", "ignore,overlook,skip"),
    ("rich", "adj.", "having great wealth", "wealthy,affluent,abundant,lush,vivid,full", "poor,scarce,plain,weak"),
    ("right", "adj.", "correct or just", "correct,accurate,true,just,proper,fair", "wrong,false,unfair,left"),
    ("rough", "adj.", "not smooth or exact", "coarse,uneven,harsh,approximate,crude,raw", "smooth,gentle,exact,fine"),
    ("rule", "n.", "prescribed guide", "regulation,law,policy,guideline,standard,norm", "exception,anarchy"),
    ("safe", "adj.", "protected from danger", "secure,protected,harmless,sound,guarded,sure", "unsafe,dangerous,risky"),
    ("same", "adj.", "not different", "identical,equal,alike,equivalent,uniform,matching", "different,distinct,unlike"),
    ("save", "v.", "keep safe or store", "preserve,keep,store,rescue,spare,conserve", "waste,lose,spend,delete"),
    ("search", "v.", "look carefully for", "seek,scan,hunt,explore,look,query,probe", "ignore,miss,find"),
    ("secret", "adj.", "kept from others", "hidden,private,confidential,covert,classified", "public,open,known"),
    ("secure", "adj.", "free from risk", "safe,protected,stable,firm,locked,guarded", "insecure,unsafe,loose"),
    ("select", "v.", "carefully choose", "choose,pick,elect,opt,single out,prefer", "reject,omit,discard"),
    ("send", "v.", "cause to go", "dispatch,transmit,mail,forward,ship,deliver", "receive,keep,hold"),
    ("separate", "adj.", "set apart", "distinct,independent,detached,apart,divided", "joined,combined,together"),
    ("serious", "adj.", "demanding thought", "grave,earnest,solemn,critical,important,severe", "trivial,playful,minor"),
    ("share", "v.", "divide among others", "distribute,divide,allocate,split,contribute", "hoard,keep,withhold"),
    ("sharp", "adj.", "having keen edge", "keen,acute,crisp,pointed,clever,focused", "blunt,dull,vague,soft"),
    ("short", "adj.", "small in length", "brief,concise,compact,curt,low,compact,little", "long,tall,lengthy"),
    ("show", "v.", "make visible", "display,reveal,present,exhibit,demonstrate", "hide,conceal,cover"),
    ("shrink", "v.", "become smaller", "contract,reduce,diminish,dwindle,lessen", "grow,expand,enlarge"),
    ("silent", "adj.", "making no sound", "quiet,mute,still,hushed,voiceless,calm", "loud,noisy,vocal"),
    ("similar", "adj.", "resembling closely", "alike,comparable,akin,analogous,parallel", "different,unlike,distinct"),
    ("simple", "adj.", "easy to understand", "easy,plain,basic,clear,elementary,straightforward", "complex,hard,intricate"),
    ("slow", "adj.", "moving at low speed", "sluggish,gradual,leisurely,delayed,tardy,plodding", "fast,quick,rapid,swift"),
    ("small", "adj.", "of limited size", "little,tiny,compact,minor,petite,modest", "large,big,huge,major"),
    ("smart", "adj.", "having quick wit", "clever,bright,intelligent,sharp,astute,keen", "slow,dull,foolish"),
    ("smooth", "adj.", "even surface", "even,flat,sleek,glossy,fluent,steady", "rough,bumpy,jagged"),
    ("soft", "adj.", "yielding to touch", "gentle,mild,tender,plush,quiet,smooth", "hard,firm,rough,loud"),
    ("solid", "adj.", "firm and stable", "firm,strong,sturdy,sound,reliable,dense", "hollow,weak,liquid,soft"),
    ("solve", "v.", "find an answer to", "resolve,fix,answer,crack,settle,unravel", "complicate,create,pose"),
    ("sort", "v.", "arrange in order", "order,classify,group,rank,organize,categorize", "scatter,mix,jumble"),
    ("special", "adj.", "distinct from ordinary", "unique,distinct,exceptional,notable,specific", "ordinary,common,normal"),
    ("specific", "adj.", "clearly defined", "exact,particular,precise,explicit,detailed", "general,vague,broad"),
    ("split", "v.", "break into parts", "divide,separate,partition,cleave,share,fork", "merge,join,unite"),
    ("stable", "adj.", "not likely to change", "steady,firm,balanced,secure,constant,solid", "unstable,shaky,erratic"),
    ("start", "v.", "begin an activity", "begin,commence,launch,initiate,open,originate", "stop,end,finish,halt"),
    ("state", "v.", "express clearly", "declare,say,assert,announce,express,specify", "deny,hide,withhold"),
    ("steady", "adj.", "firmly fixed", "stable,constant,even,consistent,reliable,calm", "unsteady,erratic,shaky"),
    ("stop", "v.", "bring to a halt", "halt,cease,end,pause,quit,freeze,terminate", "start,continue,go"),
    ("store", "v.", "keep for future use", "save,keep,hold,archive,stash,preserve", "discard,spend,use"),
    ("strange", "adj.", "unusual or odd", "odd,unusual,peculiar,weird,foreign,curious", "familiar,normal,ordinary"),
    ("strong", "adj.", "having great power", "powerful,sturdy,solid,robust,potent,firm", "weak,fragile,frail"),
    ("study", "v.", "devote time to learn", "examine,analyze,research,learn,review,inspect", "ignore,neglect,skip"),
    ("style", "n.", "manner of expression", "fashion,design,format,manner,mode,tone,taste", "formlessness"),
    ("submit", "v.", "present for review", "send,file,deliver,tender,offer,propose", "withdraw,withhold"),
    ("success", "n.", "favorable outcome", "victory,triumph,achievement,win,accomplishment", "failure,defeat,loss"),
    ("sudden", "adj.", "occurring unexpectedly", "abrupt,unexpected,instant,swift,hasty,sharp", "gradual,slow,planned"),
    ("summary", "n.", "brief statement of main points", "abstract,overview,synopsis,outline,digest,brief", "detail,elaboration"),
    ("support", "v.", "bear weight or assist", "back,assist,aid,uphold,endorse,sustain,help", "oppose,undermine,block"),
    ("sure", "adj.", "free from doubt", "certain,confident,positive,definite,guaranteed", "unsure,doubtful,uncertain"),
    ("swift", "adj.", "moving very fast", "quick,fast,rapid,speedy,prompt,nimble", "slow,sluggish,tardy"),
    ("system", "n.", "organized framework", "framework,structure,network,method,scheme,setup", "chaos,disorder"),
    ("task", "n.", "piece of work", "job,duty,assignment,chore,project,mission", "leisure,rest"),
    ("temporary", "adj.", "lasting limited time", "brief,short-term,interim,provisional,transient", "permanent,lasting,fixed"),
    ("test", "v.", "check performance", "check,verify,examine,probe,trial,evaluate", "assume,ignore"),
    ("thick", "adj.", "large cross-section", "dense,heavy,wide,solid,broad,deep", "thin,slim,sparse"),
    ("thin", "adj.", "small cross-section", "slim,slender,narrow,lean,fine,light", "thick,wide,heavy,dense"),
    ("think", "v.", "use the mind", "ponder,reason,reflect,consider,believe,suppose", "ignore,guess"),
    ("thorough", "adj.", "complete and careful", "complete,exhaustive,detailed,rigorous,careful", "partial,sloppy,brief"),
    ("tiny", "adj.", "very small", "minute,microscopic,small,little,miniature,petite", "huge,enormous,giant"),
    ("total", "adj.", "comprising the whole", "complete,entire,full,whole,gross,overall", "partial,incomplete"),
    ("tough", "adj.", "strong or difficult", "hard,difficult,sturdy,resilient,durable,harsh", "soft,easy,fragile,weak"),
    ("track", "v.", "follow progress of", "follow,monitor,trace,record,log,watch", "ignore,lose"),
    ("transfer", "v.", "move from one place", "move,shift,send,convey,pass,relocate", "keep,hold,retain"),
    ("transparent", "adj.", "allowing light or truth", "clear,open,lucid,honest,visible,plain", "opaque,obscure,secret"),
    ("true", "adj.", "in accord with fact", "accurate,correct,real,genuine,valid,factual", "false,untrue,fake,wrong"),
    ("trust", "n.", "firm belief in reliability", "faith,confidence,reliance,belief,assurance", "distrust,doubt,suspicion"),
    ("try", "v.", "make an attempt", "attempt,endeavor,strive,test,seek,aim", "quit,abandon,avoid"),
    ("typical", "adj.", "showing usual traits", "usual,normal,standard,common,classic,average", "atypical,rare,unusual"),
    ("ugly", "adj.", "unpleasant to see", "unattractive,plain,hideous,unsightly,grotesque", "beautiful,lovely,pretty"),
    ("understand", "v.", "grasp meaning", "comprehend,grasp,know,realize,follow,see", "misunderstand,confuse"),
    ("unique", "adj.", "one of a kind", "distinct,singular,rare,special,original,sole", "common,ordinary,generic"),
    ("unite", "v.", "come together", "join,combine,merge,unify,bind,fuse", "divide,split,separate"),
    ("unknown", "adj.", "not known", "unfamiliar,obscure,anonymous,mystery,hidden", "known,familiar,famous"),
    ("update", "v.", "bring up to date", "refresh,revise,modernize,upgrade,renew,amend", "revert,outdate"),
    ("urgent", "adj.", "requiring immediate action", "pressing,critical,immediate,crucial,vital,top", "minor,optional,delayed"),
    ("useful", "adj.", "able to be used well", "helpful,practical,handy,valuable,effective", "useless,futile,worthless"),
    ("usual", "adj.", "habitually done", "normal,common,typical,ordinary,standard,regular", "unusual,rare,odd"),
    ("vague", "adj.", "not clearly stated", "unclear,fuzzy,ambiguous,obscure,dim,loose", "clear,specific,precise"),
    ("valid", "adj.", "sound and logical", "legitimate,sound,legal,true,effective,proper", "invalid,false,bogus"),
    ("value", "n.", "worth or importance", "worth,merit,usefulness,benefit,price,utility", "worthlessness,loss"),
    ("vast", "adj.", "very great in extent", "huge,immense,enormous,broad,wide,expansive", "tiny,small,narrow"),
    ("verify", "v.", "make sure is true", "confirm,validate,check,prove,certify,audit", "disprove,ignore,doubt"),
    ("victory", "n.", "act of winning", "win,triumph,success,conquest,mastery", "defeat,loss,failure"),
    ("view", "n.", "way of seeing", "sight,outlook,opinion,perspective,scene,look", "blindness,ignorance"),
    ("vital", "adj.", "essential to life", "essential,crucial,critical,key,necessary,live", "trivial,optional,minor"),
    ("vivid", "adj.", "intensely clear", "bright,vibrant,graphic,crisp,intense,lively", "dull,faint,pale,dim"),
    ("warm", "adj.", "moderately hot", "cozy,mild,balmy,cordial,friendly,heated", "cold,cool,chilly,aloof"),
    ("warn", "v.", "give notice of danger", "alert,caution,advise,notify,inform,forewarn", "reassure,encourage"),
    ("waste", "v.", "use carelessly", "squander,misuse,lose,drain,exhaust,spend", "save,conserve,preserve"),
    ("weak", "adj.", "lacking strength", "frail,feeble,fragile,dim,poor,soft,faint", "strong,sturdy,robust"),
    ("wealthy", "adj.", "having abundance", "rich,affluent,prosperous,well-off,loaded", "poor,needy,broke"),
    ("welcome", "v.", "greet gladly", "greet,receive,embrace,invite,accept,host", "reject,shun,snub"),
    ("whole", "adj.", "all of something", "entire,complete,full,total,intact,sound", "partial,broken,half"),
    ("wide", "adj.", "great side-to-side extent", "broad,vast,expansive,spacious,extensive", "narrow,thin,tight"),
    ("wild", "adj.", "untamed or uncontrolled", "untamed,fierce,rowdy,unruly,savage,intense", "tame,calm,gentle,mild"),
    ("win", "v.", "be victorious", "succeed,triumph,prevail,conquer,gain,earn", "lose,fail,forfeit"),
    ("wise", "adj.", "showing sound judgment", "sensible,prudent,sage,smart,astute,shrewd", "foolish,unwise,rash"),
    ("word", "n.", "unit of language", "term,expression,phrase,label,token,remark", "silence"),
    ("work", "n.", "mental or physical effort", "labor,job,task,effort,duty,project,craft", "rest,play,leisure"),
    ("wrong", "adj.", "not right or true", "incorrect,false,mistaken,flawed,unjust,bad", "right,correct,true,just"),
    ("young", "adj.", "early in life", "youthful,junior,fresh,new,immature,modern", "old,aged,elderly,mature"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spell_dictionary_checks_morphology_duplicates_and_suggestions() {
        let dict = SpellDictionary::new();
        assert!(dict.base_word_count() >= 1500);
        assert!(dict.check_word("documents"));
        assert!(dict.check_word("unbelievable") || dict.check_word("rebuilding"));
        assert!(dict.check_word("formatting"));
        assert!(dict.check_word("21st"));
        assert!(dict.check_word("NASA"));
        assert!(dict.check_word("don't"));
        assert!(dict.check_word("clean-room"));
        assert!(!dict.check_word("teh"));
        assert!(!dict.check_word("recieve"));

        let teh_sug = dict.suggest("teh", 5);
        assert!(teh_sug.contains(&"the".to_string()), "got {teh_sug:?}");
        let rec_sug = dict.suggest("recieve", 5);
        assert!(rec_sug.contains(&"receive".to_string()), "got {rec_sug:?}");
        let cap_sug = dict.suggest("Recieve", 5);
        assert!(cap_sug.contains(&"Receive".to_string()), "got {cap_sug:?}");

        let mut doc = Document::new();
        doc.insert_str("The the quick fox recieve a TWo.");
        let issues = dict.check_document(&doc);
        assert!(issues.iter().any(|i| i.kind == SpellIssueKind::DuplicateWord && i.word == "the"));
        assert!(issues.iter().any(|i| i.kind == SpellIssueKind::Misspelled && i.word == "recieve"));
        assert!(issues.iter().any(|i| i.kind == SpellIssueKind::IrregularCase && i.word == "TWo"));
    }

    #[test]
    fn spell_dictionary_accepts_ordinary_english() {
        let dict = SpellDictionary::new();
        // The words from the audit that the old 5,347-word list flagged, and more of their kind.
        let good = "because not than now how made done came along fully except built somebody \
            especially breathe abandoned furnished spacious ounce hamper illuminate acres personnel \
            accomplish contradict children mice went written running happiest studies wives \
            colour realise organisation theatre travelling center traveled \
            isn't doesn't they'll would've o'clock teacher's teachers' James's children's IBM's \
            well-known twenty-one mother-in-law co-operate co-ordinator non-European pre-existing \
            London Monday Thomas NASA PCs VCRs McDonald iii vitro résumé café";
        for w in good.split_whitespace() {
            assert!(dict.check_word(w), "{w} was flagged");
            assert!(dict.check_word(&w.replace('\'', "’")), "{w} with a curly apostrophe");
        }
        let bad = "xqzzt inthe infrom writting occured refered beautifull comming begining runned \
            london monday goverment's well-recieved dont wich";
        for w in bad.split_whitespace() {
            assert!(!dict.check_word(w), "{w} was accepted");
        }
        // Without the built-in list nothing leaks in.
        assert!(!SpellDictionary::empty().check_word("because"));
    }

    #[test]
    fn suggestions_put_the_likely_word_first() {
        let dict = SpellDictionary::new();
        for (bad, good) in [
            ("teh", "the"),
            ("Teh", "The"),
            ("thta", "that"),
            ("recieve", "receive"),
            ("becuse", "because"),
            ("freindly", "friendly"),
            ("dont", "don't"),
            ("ocurred", "occurred"),
            ("tomatos", "tomatoes"),
            ("ofthe", "of the"),
            ("london", "London"),
            ("Wensday", "Wednesday"),
            ("goverment's", "government's"),
            ("well-recieved", "well-received"),
        ] {
            let got = dict.suggest(bad, 5);
            assert_eq!(got.first().map(String::as_str), Some(good), "{bad}: {got:?}");
        }
        assert!(dict.suggest("xqzztkkqp", 5).is_empty());
    }

    fn auto_fixed(text: &str) -> String {
        let mut doc = Document::new();
        doc.insert_str(text);
        for (iss, fixed) in SpellDictionary::new().auto_corrections(&doc).into_iter().rev() {
            doc.replace_range_with_text(iss.start_tok, iss.end_tok, &fixed);
        }
        doc.plain_text()
    }

    #[test]
    fn auto_corrections_fix_only_unambiguous_errors() {
        assert_eq!(
            auto_fixed("Their freinds were begining a corelated study of the enviromnent."),
            "Their friends were beginning a correlated study of the environment."
        );
        assert_eq!(
            auto_fixed("We saw teh goverment recieved adn claculated it. THe occurences were reported."),
            "We saw the government received and calculated it. The occurrences were reported."
        );
        for unchanged in [
            // The audit text: 19 of these correct words used to be rewritten.
            "because not than now how made done came along fully except built somebody especially \
             breathe abandoned furnished spacious ounce hamper illuminate acres personnel \
             accomplish contradict xqzzt",
            // Doubled words can be correct.
            "He had had enough of that that was.",
            // Names, technical terms, abbreviations, codes, addresses.
            "Mr. Teh met Dr. Recieve at Libary House. Teh agreed.",
            "The epoxide and its epoxides raised mortalities.",
            "Read x9teh and C:\\recieve\\file or http://seperate.example.com now.",
            "Its title is La santé dans deux entreprises françaises as printed.",
            // Joined words have two readings.
            "It is inthe box.",
            // Correct words outside the dictionary that are one slip away from a common one.
            "The bargees and the invitees met the enshrinees, hareems and all, by the queest.",
            "Two capillaires and the libraires were satining it with nerols and sholas.",
            // Correct words that the dictionary used to lack.
            "The vaccinees and releasees saw the luminaires, the delegatees and the sheepherding.",
            "He saidst nought of belles lettres in the galant style with reagins and secretaires.",
            // Abbreviations.
            "The nad levels of a yr ago, the si units, the nw wind.",
            // A term used again and again is not a slip.
            "The claculation, a claculation and one more claculation.",
        ] {
            assert_eq!(auto_fixed(unchanged), unchanged);
        }
        // Not English: leave the whole text alone.
        let dutch = "de gemiddelde neerslag voor het gebied zijn een deel van alle metingen die wij \
            hebben verricht en teh nog niet gepubliceerd";
        assert_eq!(auto_fixed(dutch), dutch);
    }

    #[test]
    fn word_scan_handles_wordperfect_apostrophes_and_hyphens() {
        use crate::codes::{Attribute, Token, HYPH_HARD, HYPH_SOFT};
        let mut doc = Document::new();
        doc.insert_str("don");
        doc.insert_tokens(&[Token::ExtendedChar { set: 4, char_num: 28 }]);
        doc.insert_str("t docu");
        doc.insert_tokens(&[Token::RawSingleByte(HYPH_SOFT)]);
        doc.insert_str("ment well");
        doc.insert_tokens(&[Token::RawSingleByte(HYPH_HARD)]);
        doc.insert_str("known '");
        doc.insert_tokens(&[Token::AttrOn(Attribute::Bold)]);
        doc.insert_str("bold");
        let base = doc.min_cursor();
        let words = scan_document_words(&doc);
        let texts: Vec<&str> = words.iter().map(|w| w.2.as_str()).collect();
        assert_eq!(texts, ["don’t", "document", "well-known", "bold"]);
        // The span of `bold` starts after the quote and the code.
        assert_eq!(doc.tokens().get(words[3].0), Some(&Token::Char('b')));
        assert_eq!(words[0].0, base);
        assert!(SpellDictionary::new().check_document(&doc).is_empty());
    }

    #[test]
    fn spell_dictionary_loads_hunspell_dic_and_aff() {
        let mut dict = SpellDictionary::empty();
        let aff = "SFX S Y 1\nSFX S 0 s .\nPFX U Y 1\nPFX U 0 un .\n";
        let dic = "2\ngadget/S\nhappy/U\n";
        assert_eq!(dict.load_hunspell_dic_aff(dic, Some(aff)), 4);
        assert!(dict.check_word("gadget"));
        assert!(dict.check_word("gadgets"));
        assert!(dict.check_word("happy"));
        assert!(dict.check_word("unhappy"));
    }

    /// Type `text` with QuickCorrect on, as the GUI does.
    fn quick_typed(text: &str) -> String {
        let qc = QuickCorrectEngine::new();
        let mut doc = Document::new();
        for c in text.chars() {
            doc.insert_char(c);
            qc.apply_on_boundary(&mut doc, c);
        }
        doc.plain_text()
    }

    #[test]
    fn quick_correct_leaves_abbreviations_alone() {
        for text in [
            // Checked in live WP 8.1, which leaves all of these unchanged.
            "1200 NW 5 Avenue uses SI units and EHR data. A 5 yr old v. the state, vs. the two. ",
            "X nw si ehr nad ot fo yr NAD OT FO YR CNA Nw Si Ehr Nad Ot Fo Yr cna ",
            "X fruit, e.g. apples, i.e. the usual, etc. and so on, 5 p.m. on the corner, U.S. senator ",
            "X Dr. van Berg, no. seven, Inc. and Co. or approx. five, J. smith ",
        ] {
            assert_eq!(quick_typed(text), text);
        }
        // These are no exceptions in WP 8.1's list, and wordexact does as WP does.
        assert_eq!(quick_typed("X Mr. de Gaulle, vol. two, Ltd. entities "), "X Mr. De Gaulle, vol. Two, Ltd. Entities ");
        let mut engine = QuickCorrectEngine::new();
        engine.change_list("exception:mr", Some("yes"));
        engine.change_list("exception:dr", None);
        let mut doc = Document::new();
        for c in "X Mr. de Gaulle, Dr. van Berg ".chars() {
            doc.insert_char(c);
            engine.after_typing(&mut doc, c);
        }
        assert_eq!(doc.plain_text(), "X Mr. de Gaulle, Dr. Van Berg ");
        assert_eq!(quick_typed("x TEH ADN. test. the end! he said? she "), "X THE AND. Test. The end! He said? She ");
        assert_eq!(quick_typed("X so do I. the end of 1999. the "), "X so do I. The end of 1999. The ");

        let mut doc = Document::new();
        let text = "1200 NW 5th Avenue uses SI units; the EHR data for a 5 yr old. NAD noted.";
        doc.insert_str(text);
        assert_eq!(QuickCorrectEngine::new().apply_to_document(&mut doc), 0);
        assert_eq!(doc.plain_text(), text);
    }

    #[test]
    fn quick_correct_and_thesaurus_work() {
        let qc = QuickCorrectEngine::new();
        let mut doc = Document::new();
        doc.insert_str("teh");
        doc.insert_char(' ');
        let ev = qc.apply_on_boundary(&mut doc, ' ');
        assert!(ev.is_some());
        assert_eq!(doc.plain_text(), "The ");

        let mut doc2 = Document::new();
        doc2.insert_str("Use (c)");
        doc2.insert_char(' ');
        qc.apply_on_boundary(&mut doc2, ' ');
        assert_eq!(doc2.plain_text(), "Use © ");

        let mut doc3 = Document::new();
        doc3.insert_str("A TWo");
        doc3.insert_char(' ');
        qc.apply_on_boundary(&mut doc3, ' ');
        assert_eq!(doc3.plain_text(), "A Two ");

        let th = Thesaurus::new();
        let res = th.lookup("quick");
        assert!(!res.is_empty());
        assert!(res[0].synonyms.contains(&"fast".to_string()));
        assert!(res[0].antonyms.contains(&"slow".to_string()));
        assert!(th.indexed_word_count() >= 1000);
    }

    /// Checking only what a window shows finds what checking everything finds there.
    #[test]
    fn a_window_has_the_same_misspellings_as_the_whole_document() {
        use crate::codes::{Attribute, Token};
        let dict = SpellDictionary::new();
        let mut doc = Document::new();
        for i in 0..6 {
            doc.insert_str("The the qick brown ");
            doc.toggle_attribute(Attribute::Bold);
            doc.insert_str("fxo fxo jumps");
            doc.toggle_attribute(Attribute::Bold);
            doc.insert_str(" over it");
            doc.insert_token([Token::HardReturn, Token::Tab, Token::HardPage][i % 3].clone());
            doc.insert_str("it was so. so");
        }
        let all = dict.issue_spans(&doc);
        assert!(all.len() > 12);
        let end = doc.tokens().len();
        for a in 0..end {
            for b in [a + 1, a + 9, a + 40] {
                let b = b.min(end);
                let shown = |s: &&(usize, usize)| s.0 < b && a < s.1;
                let part = dict.issue_spans_in(&doc, a..b);
                let (want, got): (Vec<_>, Vec<_>) =
                    (all.iter().filter(shown).collect(), part.iter().filter(shown).collect());
                assert_eq!(got, want, "tokens {a}..{b}");
            }
        }
    }
}
