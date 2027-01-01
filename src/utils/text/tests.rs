use super::*;

#[test]
fn fit_pads_or_cuts_to_the_exact_width() {
    assert_eq!(fit("ab", 4), "ab  ");
    assert_eq!(fit("abcd", 4), "abcd");
    assert_eq!(fit("abcde", 4), "abc~");
    assert_eq!(fit("abc", 1), "~");
    assert_eq!(fit("abc", 0), "");
    assert_eq!(pad("файл", 6), "файл  ");
}

#[test]
fn fit_tail_keeps_the_end() {
    assert_eq!(fit_tail("/a", 4), "/a  ");
    assert_eq!(fit_tail("/long/path", 7), "...path");
    assert_eq!(fit_tail("/long/path", 3), "ath");
    assert_eq!(fit_tail("/a", 0), "");
}

#[test]
fn rjust_pads_on_the_left() {
    assert_eq!(rjust("7", 3), "  7");
    assert_eq!(rjust("1234", 3), "234");
    assert_eq!(rjust("7", 0), "");
}

#[test]
fn width_counts_characters_not_bytes() {
    assert_eq!(width("файл"), 4);
    assert_eq!(spaces(3), "   ");
}

#[test]
fn control_characters_never_get_out() {
    let name = "a\x1b[31m\n\u{9b}b";
    for shown in [fit(name, 20), fit_tail(name, 20), rjust(name, 20)] {
        assert_eq!(shown.trim(), "a?[31m??b");
    }
    assert!(!fit(name, 4).contains('\x1b') && !fit_tail(name, 7).contains('\n'));
}
