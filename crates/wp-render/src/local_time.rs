//! Difference between local time and UTC, for the automatic dates of `wp-core`, which itself uses
//! no operating system calls beyond the standard library.

use wp_core::dates::DateTime;

/// Give `wp-core` the offset of the computer's time zone. Call once at the start of a program.
pub fn use_local_time() {
    if let Some(seconds) = utc_offset() {
        wp_core::dates::set_utc_offset(seconds);
    }
}

fn day_seconds(t: &DateTime) -> i64 {
    i64::from(t.hour) * 3600 + i64::from(t.minute) * 60 + i64::from(t.second)
}

/// Seconds from `utc` to `local`, which are at most a day apart.
fn difference(local: &DateTime, utc: &DateTime) -> i32 {
    let date = |t: &DateTime| (t.year, t.month, t.day);
    let days = match date(local).cmp(&date(utc)) {
        std::cmp::Ordering::Less => -86_400,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 86_400,
    };
    i32::try_from(days + day_seconds(local) - day_seconds(utc)).unwrap_or(0)
}

#[cfg(unix)]
fn utc_offset() -> Option<i32> {
    use std::ffi::{c_int, c_long};

    /// `struct tm`: nine fields common to all systems, then room for their own.
    #[repr(C, align(8))]
    struct Tm {
        fields: [c_int; 9],
        rest: [c_int; 23],
    }
    extern "C" {
        fn localtime_r(time: *const c_long, out: *mut Tm) -> *mut Tm;
        fn gmtime_r(time: *const c_long, out: *mut Tm) -> *mut Tm;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    let now = c_long::try_from(now.as_secs()).ok()?;
    let read = |convert: unsafe extern "C" fn(*const c_long, *mut Tm) -> *mut Tm| {
        let mut tm = Tm { fields: [0; 9], rest: [0; 23] };
        // SAFETY: both pointers are valid for the call, `time_t` is a C long on the systems we
        // build for, and `Tm` is larger than `struct tm` on all of them.
        if unsafe { convert(&now, &mut tm) }.is_null() {
            return None;
        }
        let part = |i: usize| u8::try_from(tm.fields[i]).ok();
        Some(DateTime {
            year: i64::from(tm.fields[5]) + 1900,
            month: part(4)? + 1,
            day: part(3)?,
            hour: part(2)?,
            minute: part(1)?,
            second: part(0)?,
        })
    };
    Some(difference(&read(localtime_r)?, &read(gmtime_r)?))
}

#[cfg(windows)]
fn utc_offset() -> Option<i32> {
    /// Year, month, day of week, day, hour, minute, second and milliseconds.
    type SystemTime = [u16; 8];
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(out: *mut SystemTime);
        fn GetSystemTime(out: *mut SystemTime);
    }
    let read = |get: unsafe extern "system" fn(*mut SystemTime)| {
        let mut t: SystemTime = [0; 8];
        // SAFETY: `t` has the layout of `SYSTEMTIME` and is valid for the call.
        unsafe { get(&mut t) };
        DateTime {
            year: i64::from(t[0]),
            month: t[1] as u8,
            day: t[3] as u8,
            hour: t[4] as u8,
            minute: t[5] as u8,
            second: t[6] as u8,
        }
    };
    let seconds = difference(&read(GetLocalTime), &read(GetSystemTime));
    // The two calls may lie on either side of a second; zones differ by whole minutes.
    Some((seconds + if seconds < 0 { -30 } else { 30 }) / 60 * 60)
}

#[cfg(not(any(unix, windows)))]
fn utc_offset() -> Option<i32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_is_that_of_a_time_zone() {
        let at = |day, hour, minute| DateTime { year: 2026, month: 3, day, hour, minute, second: 5 };
        assert_eq!(difference(&at(1, 1, 30), &at(1, 1, 30)), 0);
        assert_eq!(difference(&at(2, 1, 0), &at(1, 19, 30)), 19_800);
        assert_eq!(difference(&at(1, 20, 0), &at(2, 1, 0)), -18_000);
        if let Some(seconds) = utc_offset() {
            assert!((-14 * 3600..=14 * 3600).contains(&seconds), "{seconds}");
        }
    }
}
