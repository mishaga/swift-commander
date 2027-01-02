//! Compact timestamp formatting for the optional Created / Modified columns, and
//! the way back from the local times archives are listed with.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Visible width of a formatted timestamp (`yyyy-MM-dd HH:mm`), so the columns
/// can be sized without formatting every row twice.
pub const WIDTH: usize = 16;

/// The timestamp for `time`, or `-` when it is unknown (e.g. for a directory an
/// archive only implies).
///
/// A fixed numeric format that does not vary by region, rendered in the local
/// time zone via `localtime_r` — stable to sort by eye and always exactly
/// `WIDTH` columns wide.
pub fn compact(time: Option<SystemTime>) -> String {
    time.and_then(local).map_or("-".to_string(), |tm| {
        format!("{} {:02}:{:02}", date(&tm), tm.tm_hour, tm.tm_min)
    })
}

/// The same without the time of day, for when that is not known.
pub fn day(time: Option<SystemTime>) -> String {
    time.and_then(local).map_or("-".to_string(), |tm| date(&tm))
}

fn date(tm: &libc::tm) -> String {
    let (year, month) = (tm.tm_year + 1900, tm.tm_mon + 1);
    format!("{year:04}-{month:02}-{:02}", tm.tm_mday)
}

/// `time` in the local time zone.
fn local(time: SystemTime) -> Option<libc::tm> {
    let secs = match time.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64), // before 1970
    };
    // Inferred from `localtime_r`'s own parameter type rather than spelled out:
    // the width of `time_t` differs between platforms (and libc deprecates its
    // musl alias), so letting the call decide keeps this correct everywhere.
    let raw = secs as _;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `raw` and `tm` are valid, distinct pointers for the call's duration.
    if unsafe { libc::localtime_r(&raw, &mut tm) }.is_null() {
        return None;
    }
    Some(tm)
}

/// The year of `time` in the local time zone.
pub fn year(time: SystemTime) -> Option<i32> {
    local(time).map(|tm| tm.tm_year + 1900)
}

/// A date and a time of day in the local time zone; `None` if there is no such day.
pub fn from_local(
    (year, month, day): (i32, i32, i32),
    clock: (i32, i32, i32),
) -> Option<SystemTime> {
    let (hour, minute, second) = clock;
    if !(0..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = year - 1900;
    tm.tm_mon = month - 1;
    tm.tm_mday = day;
    tm.tm_hour = hour;
    tm.tm_min = minute;
    tm.tm_sec = second;
    tm.tm_isdst = -1; // the system knows
    // SAFETY: `tm` is valid and ours.
    let seconds = unsafe { libc::mktime(&mut tm) };
    // The 31st of a shorter month has become a day of the next one.
    if tm.tm_mday != day {
        return None;
    }
    from_unix(seconds as _)
}

/// The time `seconds` after the start of 1970, or before it.
pub fn from_unix(seconds: i64) -> Option<SystemTime> {
    let distance = Duration::from_secs(seconds.unsigned_abs());
    if seconds < 0 {
        UNIX_EPOCH.checked_sub(distance)
    } else {
        UNIX_EPOCH.checked_add(distance)
    }
}

#[cfg(test)]
mod tests;
