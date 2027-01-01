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
