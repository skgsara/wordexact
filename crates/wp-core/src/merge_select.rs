//! Which records a merge uses: WP's Select Records dialog and its macro commands `MergeSelect`,
//! `MergeMark` and `MergeCondition`. The rules are those of live WP 8.1 (`docs/re/40-tools-menu.md`).

use crate::merge::{MergeDataSource, MergeRecord};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// Conditions and numbers of records.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordSelection {
    /// First and last record, counted from 1.
    #[serde(default)]
    pub range: Option<(usize, usize)>,
    /// Only these records, counted from 1 (Mark Records).
    #[serde(default)]
    pub marked: Option<Vec<usize>>,
    /// The fields the conditions are about.
    #[serde(default)]
    pub fields: [String; 3],
    /// Up to four rows; a record must meet all conditions of one row. An empty one is always met.
    #[serde(default)]
    pub conditions: Vec<[String; 3]>,
}

impl RecordSelection {
    /// Places of the chosen records in `data`.
    pub fn select(&self, data: &MergeDataSource) -> Vec<usize> {
        let rows: Vec<&[String; 3]> = self.conditions.iter().filter(|r| r.iter().any(|c| !c.trim().is_empty())).collect();
        let met = |record: &MergeRecord| {
            rows.is_empty()
                || rows.iter().any(|row| {
                    row.iter().zip(&self.fields).all(|(c, field)| c.trim().is_empty() || meets(c, &value(data, record, field)))
                })
        };
        let marked: Option<std::collections::BTreeSet<usize>> = self.marked.as_ref().map(|m| m.iter().copied().collect());
        let numbered = |n: usize| {
            self.range.is_none_or(|(lo, hi)| (lo..=hi.max(lo)).contains(&n)) && marked.as_ref().is_none_or(|m| m.contains(&n))
        };
        data.records.iter().enumerate().filter(|(i, r)| numbered(i + 1) && met(r)).map(|(i, _)| i).collect()
    }
}

/// Text of the field `name` (or with that number) in one line.
pub(crate) fn value(data: &MergeDataSource, record: &MergeRecord, name: &str) -> String {
    let text = data.field_index(name).map(|i| record.field_text(i)).unwrap_or_default();
    text.trim().to_string()
}

/// Whether `value` meets a condition: a value, a list `a;b`, a range `a-b`, all but these `!..`,
/// with `*` for any letters and `?` for one. Capitals do not matter.
fn meets(condition: &str, value: &str) -> bool {
    let condition = condition.trim_start().to_lowercase();
    let value = value.to_lowercase();
    match condition.strip_prefix('!') {
        Some(rest) => !one_of(rest, &value),
        None => one_of(&condition, &value),
    }
}

fn one_of(list: &str, value: &str) -> bool {
    list.split(';').map(str::trim_start).filter(|c| !c.is_empty()).any(|c| match c.split_once('-') {
        // A hyphen is always a range, also in a name. An end that is left out is open.
        Some((low, high)) => {
            let (low, high) = (low.trim(), high.trim());
            (low.is_empty() || compare(low, value).is_le()) && (high.is_empty() || compare(value, high).is_le())
        }
        None => like(c, value),
    })
}

/// Two numbers as numbers, all else as text.
fn compare(a: &str, b: &str) -> Ordering {
    match (number(a), number(b)) {
        (Some(x), Some(y)) => x.cmp(&y),
        _ => a.cmp(b),
    }
}

/// The whole number a text begins with. WP stops at the first sign that is no digit: both `1,200`
/// and `1.5` count as 1.
fn number(text: &str) -> Option<i64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    let size = digits[..end].parse::<i64>().or_else(|e| match e.kind() {
        std::num::IntErrorKind::PosOverflow => Ok(i64::MAX),
        _ => Err(e),
    });
    size.ok().map(|n| if digits.len() < text.len() { -n } else { n })
}

/// `*` and `?` as in file names.
fn like(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut i, mut j) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while j < t.len() {
        if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && (p[i] == '?' || p[i] == t[j]) {
            (i, j) = (i + 1, j + 1);
        } else if let Some((at, from)) = star {
            (i, j) = (at + 1, from + 1);
            star = Some((at, from + 1));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::Token;

    /// The records live WP 8.1 took for the same conditions.
    #[test]
    fn conditions_choose_the_records_wp_chooses() {
        let text = |s: &str| s.chars().map(Token::Char).collect::<Vec<_>>();
        let rows = [("Alice", "10"), ("bob", "9"), ("Bob Lee", "100"), ("Carla", "2"), ("", "5"), ("Al", "-3"), ("smith;x", "abc")];
        let data = MergeDataSource {
            field_names: vec!["Name".into(), "Tier".into()],
            records: rows.iter().map(|(a, b)| MergeRecord { fields: vec![text(a), text(b)] }).collect(),
            ..Default::default()
        };
        let pick = |fields: [&str; 2], conditions: &[[&str; 2]]| {
            let selection = RecordSelection {
                fields: [fields[0].into(), fields[1].into(), String::new()],
                conditions: conditions.iter().map(|c| [c[0].into(), c[1].into(), String::new()]).collect(),
                ..Default::default()
            };
            selection.select(&data)
        };
        for (condition, want) in [
            ("Bob", &[1][..]),
            ("alice", &[0]),
            ("B*", &[1, 2]),
            ("?l", &[5]),
            ("Al;Carla", &[3, 5]),
            ("B-C", &[1, 2]),
            ("Alice-Bob", &[0, 1]),
            ("!Bob;Al", &[0, 2, 3, 4, 6]),
            ("!A-Bz", &[3, 4, 6]),
            ("!*", &[]),
            ("smith", &[]),
            ("", &[0, 1, 2, 3, 4, 5, 6]),
        ] {
            assert_eq!(pick(["Name", ""], &[[condition, ""]]), want, "{condition}");
        }
        assert_eq!(pick(["Tier", ""], &[["5-20", ""]]), [0, 1, 4]);
        assert_eq!(pick(["Name", "Tier"], &[["B*", "9"]]), [1]);
        assert_eq!(pick(["Name", "Tier"], &[["Al", ""], ["", "2"]]), [3, 5]);
        // A second set of fields, with all that is odd in them.
        let rows = [
            ("Smith-Jones", "1.5"), ("smith", "10"), ("Smythe", "-2"), ("Jones", "1,200"), ("", "7"), ("Ana Maria", "007"),
            ("ana", "abc"), ("O'Neil", "10.0"), ("Zoe;X", "20"), ("\u{C9}lan", "5-6"),
        ];
        let odd = MergeDataSource { records: rows.iter().map(|(a, b)| MergeRecord { fields: vec![text(a), text(b)] }).collect(), ..data.clone() };
        let pick = |field: &str, condition: &str| {
            let fields = [field.into(), String::new(), String::new()];
            RecordSelection { fields, conditions: vec![[condition.into(), String::new(), String::new()]], ..Default::default() }.select(&odd)
        };
        for (field, condition, want) in [
            ("Name", "Smith-Jones", &[][..]), ("Name", " smith ", &[]), ("Name", " jones", &[3]), ("Name", "Jones; smith", &[1, 3]),
            ("Name", "-Jones", &[3, 4, 5, 6]), ("Tier", "1-10", &[0, 1, 3, 4, 5, 7, 9]), ("Tier", "1.5-7", &[0, 3, 4, 5, 9]),
            ("Tier", "-2", &[0, 2, 3]), ("Tier", "10-", &[1, 6, 7, 8]), ("Tier", "-", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]),
            ("Tier", "2-a", &[1, 4, 5, 7, 8, 9]), ("Tier", "1000-2000", &[]), ("Tier", "!1-10", &[2, 6, 8]), ("Tier", "0-5;20", &[0, 3, 8, 9]),
        ] {
            assert_eq!(pick(field, condition), want, "{field} {condition}");
        }
        let some = RecordSelection { range: Some((3, 7)), fields: ["Name".into(), String::new(), String::new()], conditions: vec![["B*".into(), String::new(), String::new()]], ..Default::default() };
        assert_eq!(some.select(&data), [2]);
        let marked = RecordSelection { marked: Some(vec![2, 4]), ..Default::default() };
        assert_eq!(marked.select(&data), [1, 3]);
    }
}
