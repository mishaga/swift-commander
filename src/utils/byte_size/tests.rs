use super::*;

#[test]
fn human_picks_the_largest_fitting_unit() {
    assert_eq!(human(0), "0 B");
    assert_eq!(human(1023), "1023 B");
    assert_eq!(human(1024), "1.0 KB");
    assert_eq!(human(1536 * 1024), "1.5 MB");
    assert_eq!(human(3 << 30), "3.0 GB");
}

#[test]
fn human_stays_in_terabytes_past_the_last_unit() {
    assert_eq!(human(2048 << 40), "2048.0 TB");
}

#[test]
fn compact_shows_raw_bytes_below_one_kibibyte() {
    assert_eq!(compact(0), "0");
    assert_eq!(compact(1023), "1023");
}

#[test]
fn compact_drops_the_decimal_from_ten_up() {
    assert_eq!(compact(1536), "1.5K");
    assert_eq!(compact(370 * 1024), "370K");
    assert_eq!(compact(10 << 20), "10M");
    assert_eq!(compact(u64::MAX), "16384P");
}

#[test]
fn unit_is_chosen_after_rounding() {
    assert_eq!(compact((1 << 20) - 1), "1.0M");
    assert_eq!(compact(1023 * 1024), "1023K");
    assert_eq!(compact(10 * 1024 - 1), "10K");
    assert_eq!(compact(99 * 1024 / 10), "9.9K");
    assert_eq!(human((1 << 20) - 1), "1.0 MB");
    assert_eq!(human(1023 * 1024), "1023.0 KB");
}
