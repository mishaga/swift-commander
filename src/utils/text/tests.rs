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
fn width_counts_columns() {
    assert_eq!(width("файл"), 4);
    assert_eq!(width("и\u{306}е\u{308}"), 2);
    assert_eq!(width("中文😀"), 6);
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

#[test]
fn wide_characters_are_never_cut_in_half() {
    assert_eq!(fit("中文字", 6), "中文字");
    assert_eq!(fit("中文字", 5), "中文~");
    assert_eq!(fit("中文字", 4), "中~ ");
    assert_eq!(fit_tail("/中文字", 6), "...字 ");
    assert_eq!(rjust("中文", 3), " 文");
}

#[test]
fn combining_marks_stay_with_their_letter() {
    let name = "и\u{306}и\u{306}и\u{306}";
    assert_eq!(fit(name, 4), format!("{name} "));
    assert_eq!(fit(name, 2), "и\u{306}~");
    assert_eq!(fit_tail(&name.repeat(2), 4), "...и\u{306}");
    assert_eq!(rjust(name, 1), "и\u{306}");
}

#[test]
fn characters_that_only_change_others_are_dropped() {
    assert_eq!(fit("👨\u{200D}👩", 5), "👨👩 ");
    assert_eq!(fit("❤\u{FE0F}", 2), "❤ ");
    assert_eq!(fit("👍\u{1F3FD}", 3), "👍 ");
    assert_eq!(fit("exe\u{202E}txt", 6), "exetxt");
}
