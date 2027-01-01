use super::*;

#[test]
fn width_depends_on_the_character() {
    for (ch, width) in [
        ('a', 1),
        ('ж', 1),
        ('│', 1),
        ('\u{306}', 0), // the breve of a decomposed й
        ('\u{1161}', 0),
        ('中', 2),
        ('한', 2),
        ('Ａ', 2),
        ('😀', 2),
        ('\u{FFFD}', 1),
    ] {
        assert_eq!(of(ch), width, "{ch:?}");
    }
}

#[test]
fn ranges_are_sorted() {
    for table in [ZERO, WIDE] {
        assert!(table.iter().all(|(first, last)| first <= last));
        assert!(table.windows(2).all(|pair| pair[0].1 < pair[1].0));
    }
}
