//! Which records a merge uses: WP's Select Records dialog and its macro commands `MergeSelect`,
//! `MergeMark` and `MergeCondition`. The rules are those of live WP 8.1 (`docs/re/40-tools-menu.md`).

use crate::merge::{MergeDataSource, MergeRecord};
use serde::{Deserialize, Serialize};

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
    let condition = condition.trim().to_lowercase();
    let value = value.to_lowercase();
    match condition.strip_prefix('!') {
        Some(rest) => !one_of(rest, &value),
        None => one_of(&condition, &value),
    }
}

fn one_of(list: &str, value: &str) -> bool {
    list.split(';').map(str::trim).filter(|c| !c.is_empty()).any(|c| {
        if like(c, value) {
            return true;
        }
        let Some((low, high)) = c.split_once('-').map(|(a, b)| (a.trim(), b.trim())) else { return false };
        if low.is_empty() || high.is_empty() || value.is_empty() {
            return false;
        }
        let number = |t: &str| t.replace(',', "").parse::<f64>().ok().filter(|n| n.is_finite());
        match (number(low), number(high), number(value)) {
            (Some(a), Some(b), Some(v)) => a <= v && v <= b,
            (Some(_), Some(_), None) => false,
            _ => low <= value && value <= high,
        }
    })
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
        let some = RecordSelection { range: Some((3, 7)), fields: ["Name".into(), String::new(), String::new()], conditions: vec![["B*".into(), String::new(), String::new()]], ..Default::default() };
        assert_eq!(some.select(&data), [2]);
        let marked = RecordSelection { marked: Some(vec![2, 4]), ..Default::default() };
        assert_eq!(marked.select(&data), [1, 3]);
    }
}
