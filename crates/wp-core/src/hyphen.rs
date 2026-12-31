//! Clean-room pure-integer English hyphenation rule engine.
//!
//! Zero GUI, float, or external dictionary dependencies. Returns sorted character
//! indices (relative to `word.chars()`) where a hyphen break is permitted.

/// Languages WP 8.1 hyphenates with its English rules. It leaves text in any other one alone
/// (checked with Dutch, German and French).
pub(crate) const ENGLISH: [[u8; 2]; 4] = [*b"US", *b"UK", *b"OZ", *b"CE"];

const MIN_WORD_LEN: usize = 5;
const MIN_PREFIX_LEN: usize = 2;
const MIN_SUFFIX_LEN: usize = 3;

const COMMON_PREFIXES: &[&str] = &[
    "counter", "inter", "super", "trans", "under", "multi", "micro", "hyper", "extra", "anti",
    "auto", "semi", "over", "meta", "mini", "mono", "poly", "post", "para", "dis", "mis", "non",
    "pre", "pro", "sub", "un", "re", "de", "ex", "in", "im", "en", "em",
];

const COMMON_SUFFIXES: &[&str] = &[
    "ation", "ition", "ement", "iness", "able", "ible", "tion", "sion", "ment", "ness", "less",
    "ship", "ward", "wise", "like", "fold", "hood", "ance", "ence", "ized", "ised", "ting", "ning",
    "ring", "ling", "ing", "ous", "ive", "ful", "ize", "ise", "ify", "ity", "ary", "ory", "est",
    "ism", "ist", "dom", "cal", "ly", "ed", "er", "al", "ic",
];

fn is_vowel(b: u8) -> bool {
    matches!(b.to_ascii_lowercase(), b'a' | b'e' | b'i' | b'o' | b'u' | b'y')
}

fn is_digraph(a: u8, b: u8) -> bool {
    let pair = [a.to_ascii_lowercase(), b.to_ascii_lowercase()];
    matches!(
        &pair,
        b"th" | b"sh" | b"ch" | b"ph" | b"wh" | b"ng" | b"ck" | b"qu" | b"gh" | b"wr" | b"kn"
    )
}

/// Return sorted valid character break offsets inside `word` for automatic H-Zone hyphenation.
///
/// Only ASCII alphabetic words of length `>= 5` are hyphenated, keeping at least
/// `2` characters on the left and `3` characters on the right.
pub fn hyphenate_word(word: &str) -> Vec<usize> {
    let bytes = word.as_bytes();
    let len = bytes.len();
    if len < MIN_WORD_LEN || !bytes.iter().all(|b| b.is_ascii_alphabetic()) {
        return Vec::new();
    }
    let lower: Vec<u8> = bytes.iter().map(|b| b.to_ascii_lowercase()).collect();
    let lower_str = std::str::from_utf8(&lower).unwrap_or("");
    let mut points = Vec::new();

    let push_valid = |pts: &mut Vec<usize>, pos: usize| {
        if pos >= MIN_PREFIX_LEN && len.saturating_sub(pos) >= MIN_SUFFIX_LEN && !pts.contains(&pos)
        {
            pts.push(pos);
        }
    };

    // 1. Common morphological prefixes.
    for pref in COMMON_PREFIXES {
        if lower_str.starts_with(pref) && len >= pref.len() + MIN_SUFFIX_LEN {
            push_valid(&mut points, pref.len());
            break;
        }
    }

    // 2. Common morphological suffixes (avoid splitting inside "-tion", "-ment", etc.).
    for suf in COMMON_SUFFIXES {
        if lower_str.ends_with(suf) && len > suf.len() + 1 {
            let pos = len - suf.len();
            // Do not leave a consonant-less prefix before the suffix.
            if lower[..pos].iter().any(|&b| is_vowel(b)) {
                push_valid(&mut points, pos);
                break;
            }
        }
    }

    // 3. Double-consonant splits (e.g., "run-ning", "sup-port", "syl-lable") and
    //    VCCV medial splits that respect indivisible consonant digraphs.
    let mut i = MIN_PREFIX_LEN;
    while i + MIN_SUFFIX_LEN <= len {
        let prev = lower[i - 1];
        let cur = lower[i];
        // V C C V pattern centered between i-1 and i.
        if i >= 2 && i + 1 < len && is_vowel(lower[i - 2]) && !is_vowel(prev) && !is_vowel(cur) && is_vowel(lower[i + 1]) {
            if !is_digraph(prev, cur) {
                // Keep suffixes like "-tion" intact if a break sits inside the last 4 chars.
                let near_suf = points.iter().any(|&p| p.abs_diff(i) <= 1);
                if !near_suf {
                    push_valid(&mut points, i);
                }
            }
        } else if prev == cur && !is_vowel(cur) && i >= 2 && is_vowel(lower[i - 2]) {
            let near_suf = points.iter().any(|&p| p.abs_diff(i) <= 1);
            if !near_suf {
                push_valid(&mut points, i);
            }
        }
        i += 1;
    }

    points.sort_unstable();
    points.dedup();
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyphenate_word_handles_prefixes_suffixes_doubles_and_short_words() {
        assert!(hyphenate_word("").is_empty());
        assert!(hyphenate_word("cat").is_empty());
        assert!(hyphenate_word("word").is_empty());
        assert!(hyphenate_word("123456").is_empty());
        let inter = hyphenate_word("international");
        assert!(inter.contains(&5), "inter-national: {inter:?}");
        let hyphen = hyphenate_word("hyphenation");
        assert!(hyphen.contains(&6) || hyphen.contains(&7), "hyphen-ation: {hyphen:?}");
        let sup = hyphenate_word("support");
        assert!(sup.contains(&3), "sup-port: {sup:?}");
        let run = hyphenate_word("running");
        assert!(run.contains(&3) || run.contains(&4), "run-ning: {run:?}");
        for p in inter.iter().chain(hyphen.iter()).chain(sup.iter()).chain(run.iter()) {
            assert!(*p >= MIN_PREFIX_LEN);
        }
    }
}
