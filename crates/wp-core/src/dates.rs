//! Automatic dates: WP 8.1's date codes (`0xD4 0x20`/`0x21`) and date formats (`0xD4 0x22`).
//!
//! A date code keeps the text WP showed last; WP replaces it when it opens the document.
//! See `docs/re/24-native-merge.md`.

use crate::codes::{RawVariableFunction, Token};
use crate::token_buffer::TokenBuffer;
use std::sync::atomic::{AtomicI32, Ordering};

pub(crate) const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];
pub(crate) const DAYS: [&str; 7] =
    ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// `Month day, year(4)`: the format of a document without a date format code.
pub const DEFAULT_DATE_FORMAT: [u16; 6] = [0xFA08, 0x20, 0xFA04, 0x2C, 0x20, 0xFA10];
/// Date codes hold a line of text; anything longer is not a date.
const MAX_DATE_TOKENS: usize = 256;

static UTC_OFFSET: AtomicI32 = AtomicI32::new(0);

/// Tell this crate, which knows no operating system, how far local time is ahead of UTC.
pub fn set_utc_offset(seconds: i32) {
    UTC_OFFSET.store(seconds.clamp(-86_400, 86_400), Ordering::Relaxed);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTime {
    pub year: i64,
    /// 1 to 12.
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl DateTime {
    /// The local date and time.
    pub fn now() -> Self {
        let utc = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        Self::from_unix(utc + i64::from(UTC_OFFSET.load(Ordering::Relaxed)))
    }

    fn from_unix(seconds: i64) -> Self {
        let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        Self {
            year: yoe + era * 400 + i64::from(month <= 2),
            month: month as u8,
            day: (doy - (153 * mp + 2) / 5 + 1) as u8,
            hour: (rest / 3600) as u8,
            minute: (rest / 60 % 60) as u8,
            second: (rest % 60) as u8,
        }
    }

    /// Parse `2026-12-30`, with an optional `T14:05:09`.
    pub fn parse(text: &str) -> Option<Self> {
        let (date, time) = text.split_once(['T', ' ']).unwrap_or((text, "0:0:0"));
        let mut date = date.splitn(3, '-').map(|p| p.parse::<u16>().ok());
        let mut time = time.splitn(3, ':').map(|p| p.parse::<u8>().ok());
        let year = i64::from(date.next()??);
        let month = date.next()??;
        let day = date.next()??;
        let valid = (1..=12).contains(&month) && (1..=31).contains(&day);
        let mut part = |max: u8| time.next().unwrap_or(Some(0)).filter(|v| *v <= max);
        valid.then_some(Self {
            year,
            month: month as u8,
            day: day as u8,
            hour: part(23)?,
            minute: part(59)?,
            second: part(59)?,
        })
    }

    /// The day this number means in a table's formula: 1 is January 1, 1900.
    pub(crate) fn from_day_number(n: i64) -> Self {
        // Days since March 1 of the year 0, by eras of 400 years.
        let z = n + 693_900;
        let era = z.div_euclid(146_097);
        let day_of_era = z.rem_euclid(146_097);
        let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let m = (5 * day_of_year + 2) / 153;
        let month = if m < 10 { m + 3 } else { m - 9 };
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        Self { year, month: month as u8, day: (day_of_year - (153 * m + 2) / 5 + 1) as u8, hour: 0, minute: 0, second: 0 }
    }

    /// The number of this day in a table's formula.
    pub(crate) fn day_number(&self) -> i64 {
        let (month, year) = (i64::from(self.month), self.year);
        let (m, y) = if month > 2 { (month - 3, year) } else { (month + 9, year - 1) };
        (153 * m + 2) / 5 + i64::from(self.day) + 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) - 693_901
    }

    /// The part of the day that has passed.
    pub(crate) fn day_part(&self) -> f64 {
        f64::from(u32::from(self.hour) * 3600 + u32::from(self.minute) * 60 + u32::from(self.second)) / 86_400.0
    }

    /// Sunday is 0.
    fn weekday(&self) -> usize {
        let (month, year) = (i64::from(self.month), self.year);
        let (m, y) = if month > 2 { (month - 3, year) } else { (month + 9, year - 1) };
        let day_of_era = (153 * m + 2) / 5 + i64::from(self.day);
        (day_of_era + 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + 2)
            .rem_euclid(7) as usize
    }

    pub(crate) fn weekday_name(&self) -> &'static str {
        DAYS[self.weekday()]
    }

    /// Write the date in a WP date format: characters and `0xFA..` items.
    pub fn format(&self, items: &[u16]) -> String {
        let mut out = String::new();
        let number = |n: i64, pad: u16| match pad {
            0 => n.to_string(),
            1 => format!("{n:02}"),
            2 => format!("{n:2}"),
            _ => roman(n),
        };
        let name = |name: &str, style: u16| {
            let name = if style & 1 == 1 { &name[..3] } else { name };
            if style & 2 == 2 { name.to_uppercase() } else { name.to_string() }
        };
        for &item in items {
            if item >> 8 != 0xFA {
                out.extend(char::from_u32(u32::from(item)).filter(|c| !c.is_control()));
                continue;
            }
            let (day, month) = (i64::from(self.day), i64::from(self.month));
            let hour = i64::from(self.hour);
            let am = self.hour < 12;
            let code = item & 0xFF;
            out.push_str(&match code {
                0x00..=0x03 => name(DAYS[self.weekday()], code),
                0x04..=0x07 => number(day, code - 0x04),
                0x08..=0x0B => name(MONTHS[usize::from(self.month.clamp(1, 12)) - 1], code - 0x08),
                0x0C..=0x0F => number(month, code - 0x0C),
                0x10 => self.year.to_string(),
                0x11 => roman(self.year),
                0x12..=0x15 => number(self.year.rem_euclid(100), code - 0x12),
                0x17..=0x19 => number((hour + 11) % 12 + 1, code - 0x17),
                0x1A..=0x1C => number(hour, code - 0x1A),
                0x1D..=0x1F => number(hour % 12, code - 0x1D),
                0x20..=0x22 => number(i64::from(self.minute), code - 0x20),
                0x23..=0x25 => number(i64::from(self.second), code - 0x23),
                0x26 => if am { "am" } else { "pm" }.to_string(),
                0x27 => if am { "AM" } else { "PM" }.to_string(),
                0x28 => if am { "a" } else { "p" }.to_string(),
                0x29 => if am { "A" } else { "P" }.to_string(),
                _ => String::new(),
            });
        }
        out
    }
}

/// Today as WP's `DATE` merge command and date text write it.
pub fn today_long() -> String {
    DateTime::now().format(&DEFAULT_DATE_FORMAT)
}

fn roman(mut n: i64) -> String {
    const PARTS: [(i64, &str); 13] = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"),
        (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut out = String::new();
    n = n.clamp(0, 9999);
    for (value, letters) in PARTS {
        while n >= value {
            out.push_str(letters);
            n -= value;
        }
    }
    out
}

/// Names of the date items in the notation of [`date_format_from_text`].
const ITEMS: [(&str, u16); 38] = [
    ("Weekday", 0x00), ("Wkd", 0x01), ("WEEKDAY", 0x02), ("WKD", 0x03), ("Day(#)", 0x04),
    ("Day(0#)", 0x05), ("Day( #)", 0x06), ("Day(R)", 0x07), ("Month", 0x08), ("Mth", 0x09),
    ("MONTH", 0x0A), ("MTH", 0x0B), ("Month(#)", 0x0C), ("Month(0#)", 0x0D), ("Month( #)", 0x0E),
    ("Month(R)", 0x0F), ("Year(4#)", 0x10), ("Year(R)", 0x11), ("Year(2#)", 0x13),
    ("Hour(12)", 0x17), ("Hour(012)", 0x18), ("Hour( 12)", 0x19), ("Hour(24)", 0x1A),
    ("Hour(024)", 0x1B), ("Hour( 24)", 0x1C), ("Minute(#)", 0x20), ("Minute(0#)", 0x21),
    ("Minute( #)", 0x22), ("Second(#)", 0x23), ("Second(0#)", 0x24), ("Second( #)", 0x25),
    ("am", 0x26), ("AM", 0x27), ("a", 0x28), ("A", 0x29), ("Hour(0-11)", 0x1D),
    ("Hour(00-11)", 0x1E), ("Year(#)", 0x12),
];

/// Read a format such as `[Month] [Day(#)], [Year(4#)]`.
pub fn date_format_from_text(text: &str) -> Vec<u16> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some((name, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some((_, code)) = ITEMS.iter().find(|(n, _)| *n == name) {
                out.push(0xFA00 | code);
                rest = after;
                continue;
            }
        }
        out.extend(c.encode_utf16(&mut [0; 2]).iter());
        rest = &rest[c.len_utf8()..];
    }
    out.truncate(64);
    out
}

/// Write a format in the notation of [`date_format_from_text`].
pub fn date_format_to_text(items: &[u16]) -> String {
    let mut out = String::new();
    for &item in items {
        if item >> 8 == 0xFA {
            if let Some((name, _)) = ITEMS.iter().find(|(_, c)| *c == item & 0xFF) {
                out.push_str(&format!("[{name}]"));
            }
        } else {
            out.extend(char::from_u32(u32::from(item)));
        }
    }
    out
}

/// Index of the code that ends the date starting at `start`, or `None` if there is no date.
pub fn date_code_end(tokens: &TokenBuffer, start: usize) -> Option<usize> {
    if !is_code(tokens.get(start)?, 0x20) {
        return None;
    }
    (start + 1..tokens.len().min(start + MAX_DATE_TOKENS))
        .take_while(|i| !tokens[*i].is_line_break())
        .find(|i| is_code(&tokens[*i], 0x21))
}

fn is_code(tok: &Token, subgroup: u8) -> bool {
    matches!(tok, Token::RawVariable(rv) if rv.group == 0xD4 && rv.subgroup == subgroup)
}

/// Codes of a date that is brought up to date, showing `text` until then.
pub fn date_code_tokens(text: &str) -> Vec<Token> {
    let code = |subgroup, body: &[u8]| {
        Token::RawVariable(RawVariableFunction::new(0xD4, subgroup, body.to_vec()))
    };
    let mut out = vec![code(0x20, &[0x83, 0x01, 0, 0, 0, 0, 0xDD, 0x0A])];
    out.extend(text.chars().map(Token::Char));
    out.push(code(0x21, &[0x03, 0, 0]));
    out
}

/// Code that sets the format of the dates after it. `previous` is the format in force there.
pub fn date_format_code(items: &[u16], previous: Option<&[u16]>) -> RawVariableFunction {
    let stored = |items: &[u16]| {
        let mut out = b"US".to_vec();
        out.extend(items.iter().flat_map(|i| i.to_le_bytes()));
        out.extend_from_slice(&[0, 0]);
        out
    };
    let nd = stored(items);
    let mut body = vec![0x00];
    body.extend_from_slice(&(nd.len() as u16).to_le_bytes());
    body.extend_from_slice(&nd);
    match previous {
        Some(items) => body.extend_from_slice(&stored(items)),
        None => body.extend_from_slice(&[0; 4]),
    }
    RawVariableFunction::new(0xD4, 0x22, body)
}

/// The format in a date format code.
pub fn date_format(rv: &RawVariableFunction) -> Option<Vec<u16>> {
    if rv.group != 0xD4 || rv.subgroup != 0x22 {
        return None;
    }
    let (nd, _) = rv.non_deletable_and_deletable()?;
    let items = nd.get(2..)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
    Some(items.take_while(|i| *i != 0).collect())
}

/// Date text in `tokens` that differs from `now`: the range of the old text and the new text.
pub fn outdated_dates<'a>(
    tokens: impl Iterator<Item = &'a Token>,
    now: &DateTime,
) -> Vec<(std::ops::Range<usize>, String)> {
    let mut format = DEFAULT_DATE_FORMAT.to_vec();
    let mut open: Option<(usize, Option<String>)> = None;
    let mut out = Vec::new();
    for (i, tok) in tokens.enumerate() {
        if is_code(tok, 0x20) {
            open = Some((i + 1, Some(String::new())));
        } else if is_code(tok, 0x21) {
            if let Some((start, text)) = open.take() {
                let new = now.format(&format);
                if !new.is_empty() && text.as_ref() != Some(&new) {
                    out.push((start..i, new));
                }
            }
        } else if let Some((start, text)) = &mut open {
            // The end code belongs to the same line; anything else is a broken pair.
            if tok.is_line_break() || i - *start > MAX_DATE_TOKENS {
                open = None;
            } else {
                match (tok.to_plain_text(), text.as_mut()) {
                    (Some(c), Some(t)) => t.push(c),
                    _ => *text = None,
                }
            }
        }
        if let Token::RawVariable(rv) = tok {
            format = date_format(rv).unwrap_or(format);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_dates_like_wp() {
        let at = DateTime::parse("2026-12-30T14:05:09").unwrap();
        assert_eq!(DateTime::from_unix(1_798_639_509), at);
        assert_eq!(at.format(&DEFAULT_DATE_FORMAT), "December 30, 2026");
        let f = |text: &str| at.format(&date_format_from_text(text));
        assert_eq!(f("[Weekday] [Wkd] [WKD] [MTH] [Month(0#)]/[Year(2#)]"), "Wednesday Wed WED DEC 12/26");
        assert_eq!(f("[Hour(12)]:[Minute(0#)]:[Second( #)] [am] [Hour(024)] [A]"), "2:05: 9 pm 14 P");
        assert_eq!(f("[Day(R)] [Month(R)] [Year(R)]"), "XXX XII MMXXVI");
        let items = date_format_from_text("[Day(#)] [Mth] [Year(4#)]");
        assert_eq!(date_format_to_text(&items), "[Day(#)] [Mth] [Year(4#)]");
        assert_eq!(date_format(&date_format_code(&items, None)), Some(items));
        assert_eq!(DateTime::parse("2026-13-01"), None);
    }
}
