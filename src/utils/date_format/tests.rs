use std::time::Duration;

use super::*;

#[test]
fn unknown_time_is_a_dash() {
    assert_eq!(compact(None), "-");
}

#[test]
fn known_time_fills_the_column_exactly() {
    let text = compact(Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)));
    assert_eq!(text.len(), WIDTH);
    assert!(text.starts_with("2023-11-1"), "{text}"); // the day depends on the zone
}

#[test]
fn time_before_1970_is_formatted_too() {
    let text = compact(Some(UNIX_EPOCH - Duration::from_secs(365 * 86_400)));
    assert_eq!(text.len(), WIDTH);
    assert!(text.starts_with("1969-01-0") || text.starts_with("1968-12-31"));
}

#[test]
fn year_that_does_not_fit_is_a_dash() {
    let time = UNIX_EPOCH + Duration::from_secs(i64::MAX as u64);
    assert_eq!(compact(Some(time)), "-");
}

#[test]
fn local_time_is_read_back() {
    let time = from_local((2026, 8, 12), (16, 31, 5)).unwrap();
    assert_eq!(compact(Some(time)), "2026-08-12 16:31");
    assert_eq!(day(Some(time)), "2026-08-12");
    assert_eq!(year(time), Some(2026));
    assert_eq!(
        compact(from_local((1950, 2, 3), (4, 5, 6))),
        "1950-02-03 04:05"
    );
}

#[test]
fn impossible_local_time_is_refused() {
    for (date, clock) in [
        ((2026, 0, 1), (0, 0, 0)),
        ((2026, 13, 1), (0, 0, 0)),
        ((2026, 2, 30), (0, 0, 0)),
        ((2025, 2, 29), (0, 0, 0)),
        ((2026, 1, 1), (24, 0, 0)),
        ((2026, 1, 1), (0, 60, 0)),
    ] {
        assert_eq!(from_local(date, clock), None, "{date:?} {clock:?}");
    }
}

#[test]
fn unix_time_may_be_negative() {
    assert_eq!(from_unix(5), Some(UNIX_EPOCH + Duration::from_secs(5)));
    assert_eq!(from_unix(-5), Some(UNIX_EPOCH - Duration::from_secs(5)));
}
