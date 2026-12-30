//! Clean-room proofing engine: Spell Checker, QuickCorrect, and Thesaurus.
//!
//! Zero external crates, zero OS/GUI dependencies, and 100% deterministic output.
//! All built-in wordlists, QuickCorrect entries, and thesaurus clusters are clean-room.

use crate::document::Document;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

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
            ignore_words_with_numbers: true,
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
    words: BTreeSet<String>,
    user_words: BTreeSet<String>,
    skip_all: BTreeSet<String>,
    replace_all_map: BTreeMap<String, String>,
    pub options: SpellCheckOptions,
}

impl Default for SpellDictionary {
    fn default() -> Self {
        Self::new()
    }
}

impl SpellDictionary {
    /// Construct a dictionary preloaded with the built-in clean-room English lexicon.
    pub fn new() -> Self {
        let mut dict = Self::empty();
        for group in BUILTIN_WORD_GROUPS {
            for w in group.split_whitespace() {
                dict.words.insert(w.to_ascii_lowercase());
            }
        }
        dict
    }

    /// Construct an empty dictionary (useful for deterministic unit tests or custom-only dicts).
    pub fn empty() -> Self {
        Self {
            words: BTreeSet::new(),
            user_words: BTreeSet::new(),
            skip_all: BTreeSet::new(),
            replace_all_map: BTreeMap::new(),
            options: SpellCheckOptions::default(),
        }
    }

    /// Total base word count (excluding user words).
    pub fn base_word_count(&self) -> usize {
        self.words.len()
    }

    /// Read-only view of the user supplementary dictionary.
    pub fn user_words(&self) -> &BTreeSet<String> {
        &self.user_words
    }

    /// Add a word to the user supplementary dictionary.
    pub fn add_user_word(&mut self, word: &str) -> bool {
        let norm = word.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return false;
        }
        self.user_words.insert(norm)
    }

    /// Remove a word from the user supplementary dictionary.
    pub fn remove_user_word(&mut self, word: &str) -> bool {
        self.user_words.remove(&word.trim().to_ascii_lowercase())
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
        let norm = word.trim().to_ascii_lowercase();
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
            let stem = stem_raw.to_ascii_lowercase();
            if stem.is_empty() || !stem.chars().any(|c| c.is_alphabetic()) {
                continue;
            }
            if self.words.insert(stem.clone()) {
                added += 1;
            }
            if !flags.is_empty() {
                for ch in flags.chars() {
                    if let Some(rules) = prefixes.get(&ch) {
                        for r in rules {
                            if let Some(derived) = apply_prefix_rule(&stem, r) {
                                if self.words.insert(derived) {
                                    added += 1;
                                }
                            }
                        }
                    }
                    if let Some(rules) = suffixes.get(&ch) {
                        for r in rules {
                            if let Some(derived) = apply_suffix_rule(&stem, r) {
                                if self.words.insert(derived) {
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

    #[inline]
    fn contains_exact_lower(&self, lower: &str) -> bool {
        self.words.contains(lower)
            || self.user_words.contains(lower)
            || self.skip_all.contains(lower)
    }

    /// Return `true` if `word` is accepted as spelled correctly under current dictionary + rules.
    pub fn check_word(&self, word: &str) -> bool {
        let trimmed = word.trim_matches(|c: char| !c.is_alphanumeric());
        if trimmed.is_empty() || trimmed.len() == 1 {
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
        if self.options.ignore_all_caps && is_all_caps_word(trimmed) {
            return true;
        }
        // Ignore pure non-ASCII/extended symbol words when using an ASCII-centric dictionary.
        if trimmed.chars().any(|c| !c.is_ascii() && c.is_alphabetic()) {
            let lower_u = trimmed.to_lowercase();
            if self.contains_exact_lower(&lower_u) {
                return true;
            }
            // Allow common loanwords if diacritics are stripped and base matches.
            let stripped = strip_common_diacritics(&lower_u);
            if self.contains_exact_lower(&stripped) || self.is_morph_valid(&stripped) {
                return true;
            }
            return false;
        }

        let lower = trimmed.to_ascii_lowercase();
        if self.contains_exact_lower(&lower) {
            return true;
        }

        // Possessives and common contractions.
        if let Some(stem) = lower.strip_suffix("'s").or_else(|| lower.strip_suffix("’s")) {
            return !stem.is_empty() && self.check_lower_or_morph(stem);
        }
        if let Some(stem) = lower.strip_suffix('\'').or_else(|| lower.strip_suffix('’')) {
            if stem.ends_with('s') && self.check_lower_or_morph(stem) {
                return true;
            }
        }
        if is_known_contraction(&lower) {
            return true;
        }

        // Hyphenated compounds: accept if every component is valid.
        if lower.contains('-') {
            let parts: Vec<&str> = lower.split('-').filter(|p| !p.is_empty()).collect();
            if parts.len() >= 2 && parts.iter().all(|p| self.check_lower_or_morph(p)) {
                return true;
            }
        }

        self.is_morph_valid(&lower)
    }

    fn check_lower_or_morph(&self, lower: &str) -> bool {
        if lower.len() <= 1 || lower.chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
        self.contains_exact_lower(lower) || self.is_morph_valid(lower)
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

    /// Scan all words inside a `Document` and return `(start_tok, end_tok, word)`.
    pub fn check_document(&self, doc: &Document) -> Vec<SpellIssue> {
        self.check_document_range(doc, 0)
    }

    /// Find the first spelling issue at or after token index `from_tok`.
    pub fn check_document_from(&self, doc: &Document, from_tok: usize) -> Option<SpellIssue> {
        self.check_document_range(doc, from_tok).into_iter().next()
    }

    fn check_document_range(&self, doc: &Document, from_tok: usize) -> Vec<SpellIssue> {
        let words = scan_document_words(doc);
        let mut issues = Vec::new();
        let mut prev_word: Option<(usize, String)> = None;

        for (start_tok, end_tok, word) in words {
            if end_tok <= from_tok {
                prev_word = Some((end_tok, word));
                continue;
            }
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
            if self.options.check_irregular_caps && has_irregular_two_caps(&word) {
                let fixed = fix_two_caps(&word);
                if self.check_word(&fixed) {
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
            if !self.check_word(&word) {
                let suggestions = self.suggest(&word, 8);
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

    /// Generate up to `max_results` deterministic spelling suggestions ranked by Damerau-Levenshtein distance.
    pub fn suggest(&self, word: &str, max_results: usize) -> Vec<String> {
        if max_results == 0 {
            return Vec::new();
        }
        let trimmed = word.trim_matches(|c: char| !c.is_alphanumeric());
        if trimmed.is_empty() {
            return Vec::new();
        }
        let target = trimmed.to_ascii_lowercase();
        let t_chars: Vec<char> = target.chars().collect();
        let t_len = t_chars.len();
        let max_dist = if t_len <= 3 { 1 } else { 2 };

        let mut scored: Vec<(usize, u8, usize, &str)> = Vec::new();
        let t_first = t_chars[0];

        for w in self.words.iter().chain(self.user_words.iter()) {
            let cand = w.as_str();
            if cand == target {
                continue;
            }
            let c_len = cand.chars().count();
            let len_diff = t_len.abs_diff(c_len);
            if len_diff > max_dist {
                continue;
            }
            let dist = damerau_levenshtein(&t_chars, cand, max_dist);
            if dist <= max_dist {
                let first_mismatch = u8::from(cand.chars().next() != Some(t_first));
                scored.push((dist, first_mismatch, len_diff, cand));
            }
        }

        scored.sort();
        scored.dedup_by(|a, b| a.3 == b.3);
        scored
            .into_iter()
            .take(max_results)
            .map(|(_, _, _, cand)| match_word_case(trimmed, cand))
            .collect()
    }
}

/// Scan a `Document`'s token stream into `(start_tok, end_tok, word)` triples.
pub fn scan_document_words(doc: &Document) -> Vec<(usize, usize, String)> {
    use crate::codes::Token;

    let mut out = Vec::new();
    let tokens = doc.tokens();
    let min_c = doc.min_cursor();
    let len = tokens.len();

    let mut cur_word = String::new();
    let mut word_start = 0usize;
    let mut word_end = 0usize;

    let flush = |out: &mut Vec<(usize, usize, String)>,
                 cur: &mut String,
                 start: usize,
                 end: usize| {
        if cur.is_empty() {
            return;
        }
        // Trim leading/trailing apostrophes/hyphens accurately adjusting token spans.
        let mut s = start;
        let mut e = end;
        let chars: Vec<char> = cur.chars().collect();
        let mut l = 0usize;
        let mut r = chars.len();
        while l < r && matches!(chars[l], '\'' | '’' | '-') {
            l += 1;
            s += 1;
        }
        while r > l && matches!(chars[r - 1], '\'' | '’' | '-') {
            r -= 1;
            e = e.saturating_sub(1);
        }
        if l < r {
            let trimmed: String = chars[l..r].iter().collect();
            if trimmed.chars().any(|c| c.is_alphanumeric()) {
                out.push((s, e, trimmed));
            }
        }
        cur.clear();
    };

    for idx in min_c..len {
        let Some(tok) = tokens.get(idx) else {
            break;
        };
        match tok {
            Token::Char(ch) if ch.is_alphanumeric() || matches!(ch, '\'' | '’' | '-') => {
                if cur_word.is_empty() {
                    word_start = idx;
                }
                cur_word.push(*ch);
                word_end = idx + 1;
            }
            Token::ExtendedChar { set, char_num } => {
                if let Some(ch) = crate::wp_charsets::wp_extended_char_to_unicode(*set, *char_num) {
                    if ch.is_alphanumeric() {
                        if cur_word.is_empty() {
                            word_start = idx;
                        }
                        cur_word.push(ch);
                        word_end = idx + 1;
                    } else {
                        flush(&mut out, &mut cur_word, word_start, word_end);
                    }
                } else {
                    flush(&mut out, &mut cur_word, word_start, word_end);
                }
            }
            // Paired visual attributes (Bold, Italic, etc.) inside a word don't break it.
            Token::AttrOn(_) | Token::AttrOff(_) => {}
            _ => {
                flush(&mut out, &mut cur_word, word_start, word_end);
            }
        }
    }
    flush(&mut out, &mut cur_word, word_start, word_end);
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
fn damerau_levenshtein(a: &[char], b_str: &str, max_dist: usize) -> usize {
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
    pub double_space_to_single: bool,
    pub smart_quotes: bool,
    pub quick_ordinals: bool,
}

impl Default for QuickCorrectOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            capitalize_sentence: true,
            correct_two_caps: true,
            double_space_to_single: false,
            smart_quotes: false,
            quick_ordinals: true,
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
            options: QuickCorrectOptions::default(),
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

        if !self.options.enabled {
            return None;
        }
        let cursor = doc.cursor();
        let min_c = doc.min_cursor();
        if cursor <= min_c {
            return None;
        }

        // Optional double-space collapse (`' '` after `' '`).
        if self.options.double_space_to_single && trigger_char == ' ' && cursor >= min_c + 2 {
            if matches!(doc.tokens().get(cursor - 1), Some(Token::Char(' ')))
                && matches!(doc.tokens().get(cursor - 2), Some(Token::Char(' ')))
            {
                doc.delete_backward();
                return Some(QuickCorrectEvent {
                    original: "  ".to_string(),
                    replacement: " ".to_string(),
                    start_tok: cursor - 2,
                });
            }
        }

        // Smart quotes when typing `"` or `'`.
        if self.options.smart_quotes && (trigger_char == '"' || trigger_char == '\'') {
            let prev = if cursor >= min_c + 2 {
                doc.tokens().get(cursor - 2).cloned()
            } else {
                None
            };
            let is_open = matches!(
                prev,
                None | Some(Token::Char(' '))
                    | Some(Token::HardReturn)
                    | Some(Token::Tab)
                    | Some(Token::Char('('))
                    | Some(Token::Char('['))
            );
            let q = match (trigger_char, is_open) {
                ('"', true) => '\u{201C}',
                ('"', false) => '\u{201D}',
                ('\'', true) => '\u{2018}',
                _ => '\u{2019}',
            };
            if matches!(doc.tokens().get(cursor - 1), Some(Token::Char(c)) if *c == trigger_char) {
                doc.delete_backward();
                doc.insert_char(q);
                return Some(QuickCorrectEvent {
                    original: trigger_char.to_string(),
                    replacement: q.to_string(),
                    start_tok: cursor - 1,
                });
            }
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

        let mut replacement = if let Some(rep) = self.entries.get(&lower) {
            if lower.chars().any(|c| c.is_ascii_alphabetic()) {
                match_word_case(&raw_word, rep)
            } else {
                rep.clone()
            }
        } else if self.options.correct_two_caps && has_irregular_two_caps(&raw_word) {
            fix_two_caps(&raw_word)
        } else if self.options.capitalize_sentence
            && is_sentence_start(doc, min_c, word_start)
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
            && is_sentence_start(doc, min_c, word_start)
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

fn is_sentence_start(doc: &Document, min_c: usize, word_start: usize) -> bool {
    use crate::codes::Token;
    let mut i = word_start;
    let mut saw_space = false;
    while i > min_c {
        i -= 1;
        match doc.tokens().get(i) {
            Some(Token::Char(' ')) | Some(Token::HardSpace) | Some(Token::Tab) => {
                saw_space = true;
            }
            Some(Token::HardReturn) | Some(Token::HardPage) => return true,
            Some(Token::AttrOn(_)) | Some(Token::AttrOff(_)) => {}
            Some(Token::Char('.' | '!' | '?')) => return saw_space,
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

const BUILTIN_WORD_GROUPS: &[&str] = &[
    // Function words, pronouns, determiners, prepositions, conjunctions
    "a an the and or but nor for yet so if then else when while where which who whom whose what that this these those is am are was were be been being have has had do does did will would shall should can could may might must ought to of in on at by with from into onto upon over under above below between among through during before after since until till against within without about around across behind beside beyond near off out up down per via vs hello hi hey bye yes no thanks sincerely regards",
    "i me my mine myself you your yours yourself he him his himself she her hers herself it its itself we us our ours ourselves they them their theirs themselves one someone anyone everyone nobody nothing something anything everything each every either neither both all some any many much more most few fewer fewest little less least several other another such same own only just also too very quite rather almost already always never often sometimes usually seldom ever still even",
    // Numbers, time, calendar
    "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty thirty forty fifty sixty seventy eighty ninety hundred thousand million billion first second third fourth fifth sixth seventh eighth ninth tenth once twice",
    "monday tuesday wednesday thursday friday saturday sunday january february march april may june july august september october november december day night morning afternoon evening today tomorrow yesterday week month year decade century hour minute second moment time date schedule deadline calendar agenda annual monthly weekly daily quarterly",
    // Core verbs
    "accept access achieve acquire act add address adjust admit adopt advance advise affect afford agree allow alter announce answer appear apply appoint appreciate approach approve argue arrange arrive ask assert assess assign assist assume assure attach attempt attend avoid award balance bear become begin behave believe belong benefit bind block break bring build buy calculate call cancel capture carry catch cause celebrate center challenge change charge check choose claim clarify clean clear close collect combine come comfort command comment commit communicate compare compete complain complete comply compose compute conceal concentrate conclude confirm connect consider consist construct consult contact contain continue contribute control convert convince copy correct count cover create cross cut",
    "damage deal debate decide declare decline decorate decrease dedicate define delay delegate delete deliver demand demonstrate deny depend describe design desire destroy detail detect determine develop differ direct disagree disappear discover discuss display distribute divide draw dream drive drop earn edit educate effect elect eliminate enable encourage end enforce engage enhance enjoy ensure enter entertain equal escape establish estimate evaluate examine exceed exchange exclude execute exist expand expect explain explore express extend face fail fall favor fear feel fight fill final find finish fit fix flow focus follow forbid force forget forgive form forward found free gain gather generate get give go govern grant grasp greet grow guarantee guard guess guide handle happen harm hear help hesitate hide highlight hold hope hunt hurt identify ignore illustrate imagine impact implement imply import impose improve include incorporate increase indicate influence inform inhibit initiate inject inspect inspire install instruct insure integrate intend interact interpret interrupt introduce invent invest investigate invite involve isolate issue join judge jump keep kick kill know",
    "lack land last laugh launch lay lead learn leave lend let lie lift like limit link listen live load locate lock look lose love lower maintain make manage manufacture map mark match matter mean measure meet melt mention merge might mind minimize miss mix model modify monitor motivate move multiply name navigate need negotiate note notice notify obey object observe obtain occupy occur offer omit open operate oppose optimize order organize origin originate outline overcome owe own pack page paint park participate pass pause pay perform permit persuade pick place plan play please point polish possess post pour practice praise predict prefer prepare present preserve press pretend prevent print prioritize proceed process produce program progress project promise promote prompt proof propose protect prove provide publish pull purchase pursue push put",
    "qualify question quit quote raise reach react read realize receive recognize recommend record recover reduce refer reflect reform refuse regard register regret regulate reinforce reject relate relax release rely remain remember remind remove render renew rent repair repeat replace reply report represent request require rescue research reserve reside resolve respect respond restore restrict result retain retire return reveal review revise ride ring rise risk roll round ruin rule run rush save say scale scan scatter schedule score scratch screen scroll seal search secure see seek seem select sell send sense separate serve set settle shake shape share shift shine shoot show shrink shut sign signal simplify sing sit skip sleep slide slip smile smooth solve sort sound speak specify spend split sponsor spread stand start state stay steal step stick stop store straighten strengthen stretch strike strip strive structure struggle study submit subscribe substitute succeed suffer suggest suit summarize supply support suppose suppress surprise surround survey survive suspect suspend sustain swear switch symbol",
    "take talk target taste teach tear tell tend term test thank think threaten throw tie toggle tolerate touch trace track trade train transfer transform translate transmit transport trap travel treat trim trouble trust try turn type understand undertake undo unify unite unlock update upgrade urge use utilize validate value vary verify view visit volunteer wait wake walk want warn wash waste watch wave wear welcome widen win wipe wish withdraw witness wonder work worry wrap write yield zoom",
    // Core nouns
    "ability absence abuse academy accent access accident account accuracy achievement acid action activity actor actual addition address administration adult advance advantage adventure advice affair age agency agent agreement aid aim air airport alarm album alcohol alert alias alignment alloy alternative amount analysis ancestor angle animal anniversary answer anxiety apartment apology appeal appearance apple application appointment approach approval archive area argument arm army arrangement arrival arrow article artist aspect assembly assessment asset assignment assistance association assumption atmosphere atom attack attempt attention attitude attorney audience author authority auto average award awareness",
    "baby back background badge bag balance ball ban band bank bar bargain barrier base basis basket bath battery battle bay beach beam bean bear beat beauty bed bedroom beer beginning behavior belief bell belt bench bend benefit best bet bias bid bike bill bin bind bird birth bit bite blade blame blanket blast blend blessing blind block blog blood board boat body bomb bond bone bonus book boot border boss bottom boundary bowl box boy bracket brain branch brand breach bread break breakfast breath brick bridge brief brightness brother brush bubble bucket budget buffer bug building bulb bulk bullet bundle burden bureau bus business button buyer",
    "cab cabin cabinet cable cafe cage cake calendar call camera camp campaign campus can canal cancel candidate candle candy canvas cap capability capacity capital captain caption car carbon card care career cargo carpet carriage carrier cart case cash cast castle cat catalog catch category cause caution cave ceiling celebration cell cellar center century cereal ceremony chain chair chairman challenge chamber champion chance change channel chaos chapter character characteristic charge charity charm chart charter chase chat check cheek cheese chef chemical chemistry chest chicken chief child childhood chin chip choice choir chord circle circuit circumstance citation citizen city claim clamp clarity class classic clause clay client cliff climate clinic clip clock clone close cloth cloud club clue cluster coach coal coast coat code coffee coil coin cold collapse collar colleague collection collector college colony color column comb combat combination comfort comic command comment commerce commission commitment committee common communication community company comparison compartment compassion compensation competition competitor complaint complement completion complex complexity compliance component composite compound compromise computer concept concern concert conclusion concrete condition conduct conference confidence conflict confusion congress connection conscience consensus consequence conservation consideration consistency console conspiracy constant constraint construction consultant consumer contact container content context continent contract contradiction contrast contribution control controversy convention conversation conversion cookie copy copyright cord core corn corner corporation correction corridor cost cottage cotton council counsel count counter country county couple courage course court courtesy cousin cover coverage crack craft crash crate cream creation creative creature credit crew crime crisis criterion critic criticism crop cross crowd crown cruise crush crystal cube cue culture cup curb cure curiosity currency current curriculum cursor curve cushion custom customer cycle",
    "dad daily damage damp dance danger dare dark darkness dash data database date daughter dawn day daylight deal dealer debate debt decade decay deceit decimal decision deck declaration decline decoration decrease decree dedication deed default defeat defect defense deficit definition degree delay delegate deletion delight delivery demand democracy demonstration denial density department departure dependent deposit depression depth deputy description desert design designer desire desk desktop detail detection detective developer development device devil diagram dial dialogue diamond diary dictionary difference difficulty digit dignity dilemma dimension dinner dip direction director directory dirt disability disadvantage disagreement disaster disc discipline discount discourse discovery discretion disease dish disk dismissal disorder display dispute distance distinction distribution district ditch dive diversity dividend division dock doctor doctrine document domain donation donor door dose dot doubt draft drag dragon drain drama drawer dream dress drift drill drink drive driver drop drought drum duck dust duty dynamic",
    "eagle ear earth earthquake ease east echo economy edge edition editor education effect efficiency effort egg ego elbow elder election electricity element elephant elevator elite email embassy embrace emergency emotion emphasis empire employee employer employment empty enclosure encounter encouragement end enemy energy enforcement engine engineer engineering enterprise enthusiasm entity entrance entry envelope environment epic episode epoch equality equation equipment equity era error escape essay essence estate estimate ethic evaluation eve evening event evidence evil evolution exact exam example exception excerpt excess exchange excitement excuse execution executive exercise exhibit exhibition exile exit expansion expectation expedition expense experience experiment expert explanation export exposure expression extension extent extra extract extreme eye eyebrow",
    "fabric face facility fact factor factory faculty failure faint fair faith fall fame family fan fancy fantasy fare farm farmer fashion fat fate father fault favor favorite fear feast feather feature fee feed feedback feel feeling fellow female fence festival fever fiber fiction field fig fight figure file film filter final finance finding fine finger finish fire firm first fish fist fit flag flame flank flash flat flavor flaw fleet flesh flight float flood floor flora flour flow flower fluid flush fly foam focus fog fold folder folk follow font food fool foot football footprint force forecast forehead forest fork form format formation formula fort fortune forum forward fossil foundation founder fountain fox fraction frame framework fraud freedom freeze frequency friction friend friendship frog front frontier frost fruit fuel fun function fund fundamental funeral fur furnace furniture fury fuse future",
    "gain galaxy gallery game gap garage garden garlic gas gate gather gauge gear gem gender gene general generation generosity genius genre gentle gesture ghost giant gift girl glance glass globe gloom glory glove glow glue goal goat gold golf good goodbye grace grade gradient grain gram grammar grand grant grape graph grasp grass gratitude grave gravity gray grease great greed green greenhouse greeting grief grid grill grin grip grocery groove ground group grove growth guarantee guard guardian guess guest guidance guide guideline guilt guitar gulf gum gun gut guy gym habit habitat hail hair half hall hallway hammer hand handful handle harbor hard hardware harmony harvest hat hatch hate hazard head headache headline headquarters health heap heart heat heaven hedge heel height heir helicopter hell helmet help herb herd heritage hero hesitation hide hierarchy high highlight highway hill hint hip hire history hit hobby hold hole holiday hollow home homeland homework honey honor hood hook hope horizon horn horror horse hospital host hostage hotel hour house household housing hub hug hull human humor hunger hunt hunter hurry hurt husband hut hybrid hydrogen hymn",
    "ice icon idea ideal identity ideology idiom idiot idol image imagination imitation impact implementation implication import importance impression impulse incentive incident inclination inclusion income increase increment index indicator individual industry infant infection inference inflation influence info information ingredient inhabitant inheritance inhibition initial initiative injection injury ink inlet inn inner innocence innovation input inquiry insect insert inside insight insistence inspection inspector inspiration instance instant instinct institute institution instruction instructor instrument insurance integrity intellect intelligence intent intention interaction interest interface interior internet interpretation interval intervention interview intimacy introduction intuition invasion invention inventory investigation investor invitation involvement iron irony island isolation issue item",
    "jacket jail jam jar jaw jazz jeans jelly jet jewel jewelry job join joint joke journal journalism journey joy judge judgment juice jump junction jungle junior junk jury justice justification keep keeper kernel kettle key keyboard kick kid kidney killer kilogram kind king kingdom kiss kit kitchen kite knee knife knight knot knowledge lab label labor laboratory lace lack ladder lady lake lamb lamp land landing landlord landmark landscape lane language lap laptop large laser last latch late laugh laughter launch laundry law lawn lawsuit lawyer lay layer layout lead leader leadership leaf league leak lean leap learning lease leather leave lecture left leg legacy legend legislation legislature lemon length lens lesson letter level lever liability liberty library license lid lie life lifetime lift light lightning limb lime limit limitation line linear linen liner link lion lip liquid list listener literal literature liver load loan lobby local location lock lodge log logic login logo loop lord loss lot lounge love lover luck luggage lumber lunch lung luxury",
    "machine machinery magazine magic magnet mail mailbox main maintenance major majority maker makeup male mall mammal man management manager mandate manner mansion manual manufacturer manufacturing map maple marble march margin marine mark marker market marketing marriage marrow mask mass master mat match mate material math mathematics matrix matter mattress maximum mayor maze meadow meal meaning measure meat mechanic mechanism medal media median medication medicine medium meeting melody melon member membership memo memo memorial memory menu mercy merge merit mess message metal meter method metric microphone microscope middle midnight might mile military milk mill million mind mine mineral minimum minister ministry minor minority miracle mirror misery mission mistake mix mixture mobile mode model moderation module moisture molecule moment monastery money monitor monk monkey monster month monument mood moon moral morality morning mortgage mosquito moss mother motion motive motor mount mountain mouse mouth move movement movie mud mug multiple multitude murder muscle museum music musician mystery myth",
    "nail name nap napkin narrative nation native nature navigation navy neck need needle negative neglect negotiation neighbor neighborhood nerve nest net network neutral news newsletter newspaper niche nickname night nightmare node noise nomination none noodle noon norm normal north nose notch note notebook notice notion noun novel novelty number numeral nurse nursery nut oak oar oasis oath obedience object objection objective obligation observation observer obstacle occasion occupation ocean odd offense offer office officer official oil okay olive omission onion onset opening opera operation operator opinion opponent opportunity opposition option orange orbit orchard orchestra order ordinary organ organism organization orientation origin ornament orphan other outcome outdoor outline output outrage outside oven overall overflow overhead overlap overload overview owner ownership oxygen",
    "pace pack package packet pad page pain paint painter painting pair palace pale palm pan panel panic pants paper parade paragraph parallel parcel parent park parliament part participant participation particle partner partnership party pass passage passenger passion passport password pasta paste patch path patience patient patrol pattern pause pawn pay payment peace peach peak peanut pear pearl peasant pebble pedal peel peer pen penalty pencil penny people pepper percentage perception perfection performance perfume peril period permission permit persistence person personality perspective persuasion pest pet petal phase phenomenon philosophy phone photo photograph phrase physical physician physics piano pick picnic picture pie piece pier pig pigeon pile pill pillar pillow pilot pin pine pink pioneer pipe pipeline pirate pit pitch pity pixel pizza place placement plague plain plan plane planet plank planner planning plant plate platform play player plaza plea pleasure pledge plot plow plug plum plumber pocket poem poet poetry point pointer poison pole police policy polish politics poll pollution pond pool poor pop population porch pork port portion portrait pose position possession possibility post postcard poster pot potato potential pouch pound powder power practice praise prayer precaution precedent precision prediction preference prefix prejudice preliminary premise premium preparation presence presentation preservation president press pressure prestige prevention preview price pride priest primary prime prince princess principle print printer priority prison prisoner privacy privilege prize probability probe problem procedure process processor producer product production profession professional professor profile profit program progress prohibition project projection promise promotion prompt proof propaganda property prophet proportion proposal prose prospect protection protest protocol proud province provision psychology pub public publication publicity publisher puddle pull pulse pump pumpkin punch punishment pupil puppy purchase purity purple purpose purse pursuit puzzle pyramid",
    "qualification quality quantity quarter queen quest question queue quick quiet quilt quote rabbit race rack radar radiation radical radio radius raft rag rage raid rail railroad rain rainbow raise rally ranch range rank rape rapid rare rash rat rate ratio rationale raw ray reach reaction reader readiness reading reality realm rear reason receipt receiver reception recess recipe recipient recognition recommendation record recorder recovery recreation recruit rectangle recycling red reduction reef reel reference referendum reflection reform refrigerator refuge refund refusal regard regime region register registration regret regular regulation rehearsal reign rejection relation relationship relative relaxation relay release relevance reliability relief religion remainder remedy reminder remote removal render renewal rent repair repayment repetition replacement reply report reporter repository representation representative reproduction republic reputation request requirement rescue research researcher resemblance reservation reserve reservoir residence resident residue resistance resolution resort resource respect respondent response responsibility rest restaurant restoration restriction result retail retention retirement retreat return reunion reveal revelation revenge revenue reversal reverse review revision revival revolution reward rhythm rib ribbon rice riddle ride rider ridge rifle right rim ring riot rip ripple rise risk ritual rival river road roar roast robot rock rocket rod role roll romance roof room root rope rose rot rotation route routine row royal rubber rubbish ruby rude rug ruin rule ruler rumor run runner runway rural rush rust",
    "sack sacrifice saddle safe safety sail sailor salad salary sale salmon salt salute sample sand sandwich satellite satisfaction sauce sausage saving scale scandal scan scar scare scarf scenario scene scenery schedule scheme scholar scholarship school science scientist scissor scoop scope score scorn scout scrap scratch scream screen script scroll scrub sculpture sea seal seam search season seat secret secretary section sector security seed seek segment selection self seller seminar senate senator sensation sense sensitivity sentence sentiment separation sequence series sermon servant service session set setting settlement setup seven shade shadow shaft shake shame shape share shareholder shark sharp shave shed sheep sheet shelf shell shelter shepherd shield shift shine ship shirt shock shoe shop shore short shortage shortcut shot shoulder shout shovel show shower shrink shrub shuffle shut shutter sibling sick side sidewalk siege sigh sight sign signal signature significance silence silhouette silk silver similarity simplicity sin singer sink sir sister site situation size skeleton sketch ski skill skin skirt skull sky slab slack slam slap slate slave sled sleep sleeve slice slide slight slime slip slit slope slot slum smell smile smoke smooth snack snail snake snap snare snapshot sneak sniff snow soap soccer society sock socket soda sofa soil soldier sole solid solution solvent son song sort soul sound soup source south space span spark sparrow spatial speaker spear species specification specimen spectacle speech speed spell spelling sphere spice spider spike spill spin spine spiral spirit spit splash splendid split spoil spoke sponge sponsor spoon sport spot spouse spray spread spring spy square squash squeeze squirrel stab stability stack stadium staff stage stain stair stake stalk stall stamp stance stand standard staple star starch stare start startup state statement station statistic statue status stay steak steam steel steep steer stem step stereo stick sticker stiff stimulus sting stir stitch stock stomach stone stool stop storage store storm story stove strain strand stranger strap straw strawberry stream street strength stress stretch stride strike string strip stripe stroke structure struggle stub studio study stuff stump style subject submarine submission subscription subset substance substitute suburb success successor sugar suggestion suit suite sum summary summer summit sun sunflower sunlight sunrise sunset supervision supervisor supplement supply support surface surgeon surgery surplus surprise surrender survey survival survivor suspect suspicion swallow swamp swan swap swarm sweat sweater sweep sweet swell swift swim swing switch sword symbol symmetry sympathy symptom syndrome synergy syntax synthesis syrup system",
    "tab table tablet tackle tag tail tailor take tale talent talk tank tap tape target task taste tax taxi tea teacher team tear tech technique technology teen telephone telescope television temple tempo temptation tenant tendency tennis tent tenure term terminal termination terrain territory terror test testimony text textbook texture thank theater theft theme theory therapy thesis thief thigh thing thinker thirst thorn thought thread threat threshold throat throne thumb thunder ticket tide tie tiger tile timber time timer tin tip tire tissue title toast toe token tolerance toll tomato tomb tomorrow ton tone tongue tool tooth top topic torch tornado torture toss total touch tour tournament towel tower town toxic toy trace track tract tractor trade trademark tradition traffic tragedy trail train trainer training trait transaction transcript transfer transformation transit transition translation transmission transport trap trash travel tray treasure treat treatment treaty tree trek trend trial triangle tribe tribute trick trigger trim trio trip triumph troop trophy trouble truck trumpet trunk trust truth tub tube tuck tuft tug tulip tumble tune tunnel turbine turkey turn turtle tutor twig twilight twin twist type typical typo",
    "umbrella uncle underwear unemployed union unique unit universe university update upgrade upload upper urban urge usage user utility vacation vacuum valley valuation value valve van vanity vapor variable variation variety vault vegetable vehicle veil vein velocity velvet vendor venture verb verdict verge verse version vessel vest veteran veto vice victim victory video view viewer village villain vine vinegar vineyard vintage violation violin virgin virtue virus visa vision visit visitor vitamin vocabulary voice void volcano volume volunteer vote voter voucher vowel voyage wage wagon waist wait waiter wake walk wall wallet walnut wand wander want war ward warehouse warmth warning warp warrant warrior wash wasp waste watch water waterfall wave wax way wealth weapon wear weather web website wedding wedge weed week weekend weight welcome welfare well west whale wharf wheat wheel wheelchair whip whisper whistle whole width wife wilderness wildlife will willow win wind window wine wing winner winter wire wisdom wish wit witch witness wolf woman wonder wood wool word work worker workflow workload workout workplace workshop world worm worry worship worth wound wrap wrath wreath wreck wrench wrist writer writing wrong yard yarn yawn year yeast yellow yield yogurt youth zeal zebra zero zone zoo",
    // Core adjectives & adverbs
    "able absent absolute abstract absurd academic acceptable accessible accurate active actual additional adequate administrative admirable adorable advanced adverse aesthetic affordable afraid aggressive agile agreeable ahead alive allergic alone aloud alternative amazing ambitious ancient angry annual anonymous anxious apparent appropriate approximate arbitrary arctic artificial artistic ashamed asleep assertive athletic atomic attractive authentic automatic available average awake aware awesome awful",
    "bad bald bare basic beautiful beige best better big bitter bizarre black blank bleak blind blond bloody blue blunt blurred bold bony boring both bottom bound brave brief bright brilliant broad broken bronze brown brutal bubbly bulky busy calm candid capable careful careless casual cautious central certain charming cheap cheerful chemical chief chilly chronic circular civic civil classic clean clear clever climate clinical close cloudy clumsy coarse coastal cognitive coherent cold collective colonial colorful colossal comfortable commercial common compact comparable compassionate compatible compelling competent competitive complex complicated comprehensive compulsory conceptual concrete confident confidential conflicting confused conscious consecutive conservative considerable consistent constant constitutional constructive consumer contemporary content continuous contrary convenient conventional cool cooperative coordinate corporate correct corresponding corrupt cosmic costly cozy crazy creative credible criminal crisp critical crooked crowded crucial cruel cultural curious current curved cute",
    "daily damp dangerous daring dark dead deadly deaf dear decent decimal decisive decorative deep defensive deficient definite delicate delicious delightful democratic dense dental dependent depressing desperate detailed determined devastating diagonal different difficult digital diligent dim diplomatic direct dirty disabled disappointed disastrous discrete discriminating dishonest dismal distinct distinguished diverse divine dizzy domestic dominant double doubtful downtown dramatic drastic dreadful dried dry dual dull dumb durable dusty eager early earnest earthy easy eccentric economic edible editorial educational effective efficient elaborate elastic elderly electric electronic elegant elementary eligible elite embarrassed emotional empty encouraging endless energetic enormous enough entire environmental equal equivalent erect erratic essential eternal ethical ethnic European even eventual everyday evil exact exaggerated excellent exceptional excessive excited exciting exclusive exotic expected expensive experienced experimental explicit explosive exponential external extra extraordinary extreme",
    "fabulous faint fair faithful fake false familiar famous fancy fantastic far fast fat fatal favorable favorite fearful fearless federal feeble female fierce fiery filthy final financial fine firm first fiscal fit fixed flat flexible floral fluent fluffy fluid focused foggy fond foolish foreign formal former formidable fortunate forward foul fragile fragrant frank frantic free frequent fresh friendly frightened front frozen frugal full fun functional fundamental funny furious furry fuzzy",
    "general generous gentle genuine geographic geometric giant gifted glad glamorous global gloomy glorious glossy glowing golden good gorgeous graceful gracious gradual grand grateful grave gray great greedy green gross growing guilty gutsy hairy handsome handy happy hard hardy harmful harmless harsh hasty hateful hazardous hazy healthy hearty heavy helpful helpless heroic hesitant hidden hideous high hilarious historic hollow holy honest honorable hopeful horrible hostile hot huge humble humid humorous hungry hurried hurt hydraulic hygienic",
    "ideal identical ideological idle illegal illegible illogical imaginative immediate immense imminent immune impartial impatient imperial implicit important impossible impressive improper improved impulsive inaccurate inadequate inappropriate incapable incomplete inconvenient incorrect incredible independent indirect indispensable individual indoor industrial inefficient inexpensive inferior infinite informal informative ingenious inherent initial innocent innovative insane insecure inside insightful insistent inspiring instant intact integral intellectual intelligent intense intensive interactive interesting interim internal international intimate intricate invalid invaluable inverse invisible involved ironic irregular irrelevant irresponsible irritated isolated itchy",
    "jealous jolly joyful joyous judicial juicy junior just keen key kind knowing knowledgeable labeled lacks lame large lasting late later Latin leading leaky lean learned legal legendary legitimate lengthy lenient lesser lethal level liberal licensed lifeless light likely limited limp linear linguistic liquid literal literary little live lively local logical lonely long loose loud lovely loving low lower loyal lucky luminous lush luxury",
    "mad magical magnetic magnificent main majestic major male malicious mandatory manual marine maritime marked married marvelous masculine massive mature maximum mean meaningful mechanical medical medieval medium mellow melodic melted memorable mental merciful mere merry messy metallic micro mid middle mighty mild military milky minimal minimum minor minute miraculous miserable misleading missing mistaken mixed mobile mock moderate modern modest moist molecular momentary monetary monthly moody moral mortal mossy motherly mounted muddy multicultural multiple municipal musical mutual mysterious mystic",
    "naive naked narrow nasty national native natural naval near nearby neat necessary negative negligent neighboring nervous net neutral new next nice noble noisy nominal non nonstop normal northern notable noted noteworthy noticeable novel nuclear null numb numeric numerous nutritious obedient objective obscure obsolete obvious occasional odd offensive official okay old olympic ongoing online open operational opposing opposite optimal optimistic oral orange orbital ordinary organic original ornamental orthodox other outdoor outer outgoing outline outstanding oval overall overdue overhead overnight overseas overwhelming",
    "pacific painful painless pale parallel paranoid parental partial particular passionate passive past patient patriotic peaceful peculiar pedestrian peerless pending perfect periodic permanent permissible perpendicular persistent personal persuasive pessimistic petty phenomenal philosophical physical picturesque pink pious plain plastic plausible playful pleasant pleased plentiful plump plural poetic poignant pointed polar polite political poor popular portable positive possible postal potent potential powerful practical pragmatic precious precise predictable predominant preferable pregnant preliminary premature premier premium present presidential pressing prestigious pretty previous priceless primary prime primitive principal prior private privileged probable procedural productive professional profitable profound progressive prominent promising prompt prone proper proportional proposed prospective prosperous proud proven prudent public punctual pure purple purposeful puzzling",
    "qualified qualitative quantitative quarterly queer quick quiet quirky rabid racial radiant radical rainy random rapid rare rash rational raw reactive ready real realistic reasonable reassuring rebellious recent receptive reciprocal reckless recognizable recommended rectangular recycled red redundant refined reflective regional regular regulatory reinforced rejected related relative relaxed relevant reliable relieved religious reluctant remaining remarkable remedial remote renewed renowned rental repetitive replacement representative republican reputable required residential residual resilient resistant resolute resonant respected respective responsible responsive restful restless restricted retail retired reverse revised revolutionary rich ridiculous right righteous rigid rigorous ripe risky rival robust rocky romantic roomy rosy rotten rough round royal rubber rude rugged ruined rural rusty",
    "sacred sad safe salty sane sanitary sarcastic satisfied satisfying savage savvy scared scary scattered scenic skeptical scholarly scientific scorched scrap scratchy scared screaming seamless seasonal second secondary secret secular secure seductive selective self selfish semantic senior sensational sensible sensitive sensual separate sequential serene serious severe shabby shaded shady shallow shameless sharp shattered sheer shiny shocking short shortsighted shy sick sideways sightly silent silly silver similar simple simultaneous sincere single singular sinister sizable skeptical skilled skillful skinny slack slanted sleek sleepy slender slick slight slim slippery sloppy slow small smart smash smelly smiling smoky smooth smug sneaky snowy snug sober social soft solar sole solemn solid solitary solo soluble solvent somber some sophisticated sore sorry sound sour southern spare sparkling sparse spatial special specific spectacular speedy spicy spinal splendid split spoken spooky sporty spotless spotted square squeaky stable stacked stainless stale standard stark startling static statistical steady stealthy steep stellar stern sticky stiff still stingy stinging stormy stout straight strange strategic stray strict striking stringent striped strong structural stubborn stuck stunning stupid sturdy stylish subjective sublime submerged submissive subordinate subsequent subtle suburban successful successive succinct sudden sufficient sugary suitable sulky sunny super superb superficial superior supportive supposed supreme sure surface surgical surplus surprising surrounding suspicious sustainable sweaty sweet swell swift swollen symbolic symmetrical sympathetic symptom synchronous synthetic systematic",
    "taboo tacit tactical tailored tall tame tan tangled tangy tangible tart tasty tattooed taut taxable technical tedious teen telling temporal temporary tempting tender tense tentative terminal terrible terrific territorial terse thankful thermal thick thin thirsty thorough thoughtful thoughtless threatening thrifty thrilling thriving tidy tight timely timid tiny tired tireless tiresome titanic toasted tobacco tolerable tolerant tonal top topical topical torn torrid tortuous total touchy tough towering toxic traditional tragic trained tranquil transactional transcendental transfer transient transitional transparent trapped traumatic treacherous treasured tremendous trendy tribal tricky trifling trim trivial tropical troubled troublesome true trusting trustworthy truthful trying tubular turbulent turning twin twisted typical ugly ultimate unable unanimous unbiased unbound uncertain unchanged unclear uncomfortable uncommon unconditional unconscious unconstitutional unconventional unconvincing uncoordinated uncovered undecided undeniable under underground underlying understanding understated understood undesirable undeveloped undisturbed undone undoubtedly uneasy unemployed unethical uneven unexpected unfair unfaithful unfamiliar unfavorable unfinished unfit unforgettable unfortunate unfriendly ungrateful unhappy unhealthy unhelpful unholy uniform unilateral unimportant uninhabited uninspired union unique united universal unjust unkind unknown unlawful unlikely unlimited unlined unlucky unmanageable unmarried unmatched unmistakable unnatural unnecessary unneeded unnoticed unoccupied unofficial unpack unorthodox unpaid unpleasant unpredictable unproductive unqualified unquestionable unreachable unreadable unrealistic unreasonable unrelated unreliable unresolved unrest unrestrained unrestricted unruly unsafe unsatisfactory unsatisfied unscathed unscrupulous unselfish unsettled unshakable unsightly unsigned unskilled unsmiling unsolved unsorted sound unspecified unstable unsteady unstoppable unsuccessful unsure unsuspecting unsustainable untouched untrained untreated untrusted unused unusual unwanted unwelcome unwilling unworthy up upcoming updated uphill upper upright upset upstairs upstream urban urgent usable used useful useless usual utter vacant vaccinated vague vain valid valuable vanished variable varied varying vast vegetarian vehement veiled velvety vendor venerable vengeful venomous ventral venturesome verbal verbose verdant verified versatile vertical very veteran vexed viable vibrant vicious victorious video vigilant vigorous vile villa vintage violent violet virtual virtuous virulent visible visionary visual vital vivid vocal volatile volcanic voluntary voluptuous voracious vulnerable",
    "wacky wacky wading waif waiting wakeful waking walkable walking wallowing wandering waning wanting wanton warlike warm warming warmth warped warring warranted wary washable washed wasting watchful waterlogged waterproof watertight watery waving wavy waxen waxy wayward weak weakened weakening wealthy wearable wearing weary weathered wedged weekly weeping weightless weighty weird welcome welcoming well westbound western wet whacky wheezing whimsical whining whipping whirring whistling white wholesale wholesome wicked wide widespread wifely wild willful willing wily wimpy winding windowless windy winged winning winsome winter wintry wiry wise wishful wistful withdrawn withering witty wobbly woeful wolfish womanly wonderful wondrous wooden wooly woolly woozy wordless wordy workable workday working workmanlike worldly worn worried worrisome worrying worse worsening worshipful worst worth worthless worthwhile worthy would wounded wounding woven wrathful wretched wriggling wrinkly wrinkled wristy written wrong wrongful wrought wry yearly yearning yelling yellow yielding young younger youngest youthful yucky yummy zany zealous zesty zigzag zippy zonal zoned",
    // Document, legal, technical, computing, WP-specific terms
    "abstract acronym addin adobe afm alias align alignment alpha anchor annex annotation ansi antonym appendix arabic archive arial ascii aspect asterisk attach attachment auto autocomplete autocorrect autofill autogenerate backup barcode baseline baud bezier bibliography binary bitmap blockquote bold bookmark boolean border bottom box brace bracket bullet button byte cache caption caret carousel carriage cascade case cell centipt charset chart checkbox checklist checksum chrome cipher citation clause clipart clipboard code codec collate colon column comma comment compiler component compress concat config configure console constant container contrast convert converter cookie coordinate copy copyright courier create crop crossref css csv cups cursor cyan",
    "dash debug decimal decode decrypt default delimiter demote descendant descender desktop dialog dictionary diff digit directory disable discard disk display ditto doc document docx dot dotted dpi draft draw dropdown duplex edit editor element ellipsis email embed embedded encode encrypt encryption endnote engine enroll enter entity enumerate enum envelope eps equation error escape ethernet euro exact excel exclude execute exit expand export extension extract facsimile fallback faq favicon feedback field fieldset filename filesystem filter firefox fixme footnote footer format formatter formula forward frame freetype full fullscreen function",
    "gallery generate generic geometry ghostscript glyph goto grammar graphic graphics grayscale grid gridline group gui gutter header heading helvetica hex hexadecimal highlight history html http https hyphen hyphenate hyphenation icon idempotent identifier iframe indent index info inherit inline input insert install instance integer interface internet interp interpreter invalid italic italics itemize jpeg jpg json justify justification kerning keyboard keystroke keyword label landscape laser layout leader leading ledger legal letter lexer libc libreoffice license ligature linux line listbox llvm loader locale logger login logout loop lowercase lpr lpstat lto macro macos magenta mail mailmerge margin markdown marker markup matrix max maximum menu merge metadata metric microsoft middleware min minimum minor minus modal mode model module mono monochrome motif mouse multibyte multiline multipage multiple mutex",
    "namespace navbar newline next node noise nominal nonbreaking nonce normal normalize notary notepad notification nullable number numeric offset ole ole2 opacity opaque open openoffice operand operator option orange ordinal orient orientation orphan outline output overflow overlay override overview overwrite owner packet pad padding page pagenum pagination palette pane pango paragraph param parameter parent parity parse parser partial password paste path payload pdf percent perfectscript periodic permission pixel pixmap placeholder plaintext plugin png pointer polygon polyline poppler popup port portrait postnet postscript pragma precision prefix preload preset preview primary print printer printf priority private probe proc process profile progress project promote prompt proofing proportional protocol proxy prune punctuation query quickcorrect quickmark quickmenu quickstyle quicktip quote",
    "radio radix range raster ratio raw readme recalc receipt record recorder recursive redline redo reduce refactor ref reference regex region register render renderer reorder repaint replace replay repo repository reset resize resolve resource response restore resume return reveal revision rgb ribbon right roman rotate round roundtrip row rtf ruler runtime rust save scalar scale scan scanner scatter schema scroll scrollbar search section seek segment select selection selector semicolon separator serif server session setting sha256 shade shading shadow shape shell shortcut sidebar signature simplex single skew slash slice slider slot smallcaps smart smtp snapshot snippet socket soft software sort source space spacer spacing span spell spellcheck spelling spool spooler spreadsheet sql square squiggle stack staging standalone start startup static status statusbar stdout stderr stem stemmer sticky strikeout strikethrough string stroke struct style stylesheet subdoc subdocument submenu subscript subtitle subtract suffix summary superscript suppress svg swap swatch symbol symmetric synonym syntax tab table tabbed tabset tag target task template terminal text textbox tfm theme thesaurus thumbnail tick tiff tilde timeout timestamp title toggle token tokenizer toolbar tooltip trace track trailing transform translate trim true truncate tuple two typo typography underline undo unicode unit unlock unmerge unpack untitled unzip uppercase uri url utf8 utility validate validator value vector vendor verbatim version vertical viewport visual vpu wait watermark wcm web white whitespace widget width wikipedia win32 winansi windows word wordcount wordexact wordperfect workspace wpd wpg wpu wrap wrapper x11 xml xobject xor xwp xvfb zlib zoom",
    // Proper nouns & common test fixture words
    "alice bob carol dave eve frank grace henry isaac jack kate liam maria noah olivia paul quinn rachel samuel tina victor wendy xavier yvonne zach smith jones brown johnson williams miller davis garcia rodriguez wilson martinez anderson taylor thomas hernandez moore martin lee perez thompson white harris sanchez clark ramirez lewis robinson walker young allen king wright scott torres nguyen hill flores green adams nelson baker hall rivera campbell mitchell carter roberts usa uk canada france germany spain italy japan china brazil mexico india orem utah provo california texas florida york boston chicago seattle denver austin atlanta phoenix portland miami corel novell unix linux macos windows adobe microsoft",
];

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
    ("cna", "can"),
    ("comapny", "company"),
    ("coudl", "could"),
    ("diffrent", "different"),
    ("docuemnt", "document"),
    ("docus", "documents"),
    ("donig", "doing"),
    ("ehr", "her"),
    ("eror", "error"),
    ("fiel", "file"),
    ("fiels", "files"),
    ("fo", "of"),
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
    ("nad", "and"),
    ("nmae", "name"),
    ("nto", "not"),
    ("nw", "now"),
    ("ocde", "code"),
    ("ot", "to"),
    ("owrk", "work"),
    ("peopel", "people"),
    ("plesae", "please"),
    ("probelm", "problem"),
    ("progarm", "program"),
    ("saerch", "search"),
    ("shoudl", "should"),
    ("si", "is"),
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
    ("yr", "your"),
    ("(c)", "©"),
    ("(r)", "®"),
    ("(tm)", "™"),
    ("--", "—"),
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
}
