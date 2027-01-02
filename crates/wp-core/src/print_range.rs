//! Print > Multiple Pages: pages, secondary pages, chapters and volumes by the numbers they carry, as live
//! WP 8.1 chooses them (docs/re/34-wp-dialogs.md).

use crate::codes::{PartNumbers, Token};
use crate::document::Document;
use crate::layout::DocumentLayout;
use serde::{Deserialize, Serialize};

/// What is typed into WP's Multiple Pages dialog. An empty field does not choose.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrintRange {
    pub pages: String,
    pub secondary_pages: String,
    pub chapters: String,
    pub volumes: String,
}

type Ranges = Vec<(Option<u32>, Option<u32>)>;

/// `1,3-5 8-`: numbers and ranges between commas or spaces. `None` for `all` and an empty field.
fn ranges(text: &str) -> Result<Option<Ranges>, String> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("all") {
        return Ok(None);
    }
    let wrong = || format!("Invalid page range: {text}");
    let number = |s: &str| if s.is_empty() { Ok(None) } else { s.parse::<u32>().map(Some).map_err(|_| wrong()) };
    let parts = text.split([',', ' ']).filter(|s| !s.is_empty());
    let all: Result<Ranges, String> = parts
        .map(|part| match part.split_once('-') {
            None => number(part).map(|n| (n, n)),
            Some(("", "")) => Err(wrong()),
            Some((a, b)) => Ok((number(a)?, number(b)?)),
        })
        .collect();
    all.map(Some)
}

/// Places of `numbers` that the ranges choose. WP goes through the pages once: a number is looked for
/// behind the last page that was chosen, so `3,1` prints no page 1 in front of page 3.
fn in_order(numbers: &[u32], ranges: &Ranges) -> Vec<usize> {
    let (mut from, mut out) = (0, Vec::new());
    for &(first, last) in ranges {
        let start = match first {
            None => from,
            Some(n) => match (from..numbers.len()).find(|&i| numbers[i] == n) {
                Some(i) => i,
                // A range may begin between two numbers.
                None if last != first => match (from..numbers.len()).find(|&i| numbers[i] > n) {
                    Some(i) => i,
                    None => continue,
                },
                None => continue,
            },
        };
        let end = match last {
            None => numbers.len(),
            Some(n) => (start..numbers.len()).find(|&i| numbers[i] >= n).map_or(numbers.len(), |i| i + usize::from(numbers[i] == n)),
        };
        out.extend(start..end);
        from = end.max(from);
    }
    out
}

fn within(n: u32, ranges: &Option<Ranges>) -> bool {
    ranges.as_ref().is_none_or(|r| r.iter().any(|&(a, b)| a.is_none_or(|a| a <= n) && b.is_none_or(|b| n <= b)))
}

/// Secondary page, chapter and volume number of every page of `layout`.
pub fn numbers_of_pages(doc: &Document, layout: &DocumentLayout) -> Vec<[u32; 3]> {
    let start = |p: usize| layout.pages.get(p).map(|p| p.lines.first().map_or(0, |l| l.start_token));
    let mut now = PartNumbers::default();
    let mut out = Vec::with_capacity(layout.pages.len());
    let mut page = 0;
    for (i, tok) in doc.tokens().iter().enumerate() {
        while start(page + 1).is_some_and(|s| s <= i) {
            // A page without text.
            if out.len() == page {
                out.push(now.values());
            }
            now.add_pages(1);
            page += 1;
        }
        if let Token::RawVariable(v) = tok {
            now.apply(v);
        }
        // Codes in front of the text of a page count for it.
        if out.len() == page && tok.to_plain_text().is_some() {
            out.push(now.values());
        }
    }
    while out.len() < layout.pages.len() {
        out.push(now.values());
        now.add_pages(1);
    }
    out
}

impl PrintRange {
    /// The pages to print, counted from 1.
    pub fn choose(&self, doc: &Document, layout: &DocumentLayout) -> Result<Vec<usize>, String> {
        let [pages, second, chapters, volumes] =
            [ranges(&self.pages)?, ranges(&self.secondary_pages)?, ranges(&self.chapters)?, ranges(&self.volumes)?];
        let parts = numbers_of_pages(doc, layout);
        let mut left: Vec<usize> = (0..layout.pages.len()).filter(|&i| within(parts[i][1], &chapters) && within(parts[i][2], &volumes)).collect();
        for (by, chosen) in [(0, &pages), (1, &second)] {
            let Some(chosen) = chosen else { continue };
            let numbers: Vec<u32> = left.iter().map(|&i| if by == 0 { layout.pages[i].displayed_page_number } else { parts[i][0] }).collect();
            left = in_order(&numbers, chosen).into_iter().map(|k| left[k]).collect();
        }
        if left.is_empty() {
            return Err("There are no pages with these numbers.".into());
        }
        Ok(left.into_iter().map(|i| i + 1).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_found_as_wp_finds_them() {
        // Live WP 8.1: six pages, the third one starts chapter 2 with page 1.
        let pages = [1, 2, 1, 2, 3, 4];
        let chosen = |s: &str| in_order(&pages, &ranges(s).unwrap().unwrap());
        assert_eq!(chosen("1-2"), [0, 1]);
        assert_eq!(chosen("3,1"), [4]);
        assert_eq!(chosen("2-"), [1, 2, 3, 4, 5]);
        assert_eq!(chosen("1 3"), [0, 4]);
        assert_eq!(chosen("9"), [] as [usize; 0]);
        assert_eq!(ranges("all"), Ok(None));
        assert!(ranges("a").is_err());
        assert!(ranges("-").is_err());
    }
}
