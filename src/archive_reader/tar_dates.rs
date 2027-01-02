//! Reads the dates the two kinds of tar print in a verbose listing. Both print local
//! time.

use std::time::SystemTime;

use crate::utils::date_format;

const MONTHS: [&[u8]; 12] = [
    b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct", b"Nov", b"Dec",
];

/// `2026-08-12` and `16:31`, as GNU tar has them.
pub fn gnu(date: &[u8], clock: &[u8]) -> Option<SystemTime> {
    let mut parts = date.splitn(3, |&b| b == b'-').map(number);
    let date = (parts.next()??, parts.next()??, parts.next()??);
    date_format::from_local(date, time_of_day(clock)?)
}

/// The three fields libarchive has: `Aug 12 16:31`, or `Aug 12 2019` if that is more
/// than half a year from `now`. Month and day may be the other way round. The second
/// value says whether only the day is known.
pub fn libarchive(fields: &[&[u8]], now: SystemTime) -> Option<(SystemTime, bool)> {
    let &[first, second, last] = fields else {
        return None;
    };
    let (month, day) = match month(first) {
        Some(month) => (month, number(second)?),
        None => (month(second)?, number(first)?),
    };
    let Some(clock) = time_of_day(last) else {
        let midnight = date_format::from_local((number(last)?, month, day), (0, 0, 0))?;
        return Some((midnight, true));
    };
    // The year left out is the one that brings the date closest to now.
    let this_year = date_format::year(now)?;
    let distance = |time: &SystemTime| match now.duration_since(*time) {
        Ok(ago) => ago,
        Err(ahead) => ahead.duration(),
    };
    (this_year - 1..=this_year + 1)
        .filter_map(|year| date_format::from_local((year, month, day), clock))
        .min_by_key(distance)
        .map(|time| (time, false))
}

/// The number of a month by its English name.
fn month(name: &[u8]) -> Option<i32> {
    let index = MONTHS.iter().position(|month| *month == name)?;
    i32::try_from(index + 1).ok()
}

/// `16:31`, with or without seconds.
fn time_of_day(text: &[u8]) -> Option<(i32, i32, i32)> {
    let mut parts = text.splitn(3, |&b| b == b':').map(number);
    let (hour, minute) = (parts.next()??, parts.next()??);
    let second = parts.next().unwrap_or(Some(0))?;
    Some((hour, minute, second))
}

fn number(text: &[u8]) -> Option<i32> {
    std::str::from_utf8(text).ok()?.parse().ok()
}

#[cfg(test)]
mod tests;
