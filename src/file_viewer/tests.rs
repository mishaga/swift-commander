use super::*;
use crate::test_support::TempDir;

/// Wide enough for the one-digit gutter, its separator and ten columns of text.
const COLS: usize = 13;
const VIEWPORT: usize = 3;

fn viewer(content: &str, wrap: bool) -> FileViewer {
    let source = DataByteSource::new(content.as_bytes().to_vec());
    let mut viewer = FileViewer::new("x".to_string(), Box::new(source), wrap);
    viewer.prepare(VIEWPORT, COLS);
    viewer
}

fn shown(viewer: &mut FileViewer) -> Vec<String> {
    viewer.prepare(VIEWPORT, COLS);
    let rows = viewer.rows(VIEWPORT, COLS);
    rows.into_iter().map(|row| row.text).collect()
}

#[test]
fn file_source_reads_in_chunks() {
    let dir = TempDir::new();
    let mut source = FileByteSource::new(dir.file("a", "hello")).unwrap();
    assert_eq!(source.size(), 5);
    assert_eq!(source.read(3), b"hel");
    assert_eq!(source.read(3), b"lo");
    assert!(source.read(3).is_empty());
}

#[test]
fn file_source_survives_unreadable_files() {
    let dir = TempDir::new();
    assert!(FileByteSource::new(dir.join("none")).is_err());
    // A directory opens, but reading it is an error.
    assert!(FileByteSource::new(dir.path()).unwrap().read(3).is_empty());
}

#[test]
fn control_characters_are_made_printable() {
    let mut v = viewer("a\tb\r\nx\x1b\x7fy\n", false);
    assert_eq!(shown(&mut v), ["a    b", "x..y", ""]);
}

#[test]
fn bytes_that_are_not_utf8_are_shown_as_latin1() {
    let source = DataByteSource::new(vec![0xE9, b'!', 0x9B]);
    let mut v = FileViewer::new(String::new(), Box::new(source), false);
    assert_eq!(shown(&mut v), ["é!."]);
}

#[test]
fn only_the_needed_part_is_scanned() {
    let content = "line\n".repeat(CHUNK_SIZE / 2); // several chunks
    let mut v = viewer(&content, false);
    let p = v.position(VIEWPORT, COLS);
    assert!(!p.complete && p.percent == 0);
    assert_eq!((p.first, p.last), (1, 3));

    v.scroll_to_end(VIEWPORT, COLS);
    let p = v.position(VIEWPORT, COLS);
    assert!(p.complete && p.percent == 100);
    assert_eq!(p.last, p.loaded);
}

#[test]
fn empty_source_is_fully_read() {
    let mut v = viewer("", false);
    assert_eq!(shown(&mut v), [""]);
    let p = v.position(VIEWPORT, COLS);
    assert_eq!((p.first, p.last, p.percent), (1, 1, 100));
}

#[test]
fn scrolling_stops_at_both_ends() {
    let mut v = viewer("1\n2\n3\n4\n5", false);
    v.move_up(COLS);
    assert_eq!(shown(&mut v), ["1", "2", "3"]);
    v.move_down(COLS);
    assert_eq!(shown(&mut v), ["2", "3", "4"]);
    v.page_down(VIEWPORT, COLS);
    assert_eq!(shown(&mut v), ["3", "4", "5"]);
    v.page_up(1, COLS);
    assert_eq!(shown(&mut v), ["2", "3", "4"]);
    v.scroll_to_end(VIEWPORT, COLS);
    assert_eq!(shown(&mut v), ["3", "4", "5"]);
    v.scroll_to_top();
    assert_eq!(shown(&mut v), ["1", "2", "3"]);
}

#[test]
fn wrapped_line_takes_several_rows() {
    let mut v = viewer("0123456789abcde\n\nlast", true);
    let rows = v.rows(VIEWPORT, COLS);
    let numbers: Vec<_> = rows.iter().map(|r| r.number).collect();
    assert_eq!(numbers, [Some(1), None, Some(2)]);
    assert_eq!(shown(&mut v), ["0123456789", "abcde", ""]);

    v.move_down(COLS);
    assert_eq!(shown(&mut v), ["abcde", "", "last"]);
    v.move_up(COLS);
    v.move_up(COLS);
    assert_eq!(shown(&mut v)[0], "0123456789");
}

#[test]
fn moving_up_enters_the_last_row_of_a_wrapped_line() {
    let mut v = viewer("0123456789abcde\n1\n2\n3", true);
    v.page_down(2, COLS);
    assert_eq!(shown(&mut v), ["1", "2", "3"]);
    v.move_up(COLS);
    assert_eq!(shown(&mut v), ["abcde", "1", "2"]);
}

#[test]
fn line_longer_than_the_screen_scrolls_through() {
    let mut v = viewer(&"0123456789".repeat(5), true);
    v.page_down(10, COLS);
    assert_eq!(shown(&mut v).len(), VIEWPORT);
    assert_eq!((v.top, v.top_row), (0, 2));
}

#[test]
fn toggling_wrap_resets_the_offsets() {
    let mut v = viewer("0123456789abcde", false);
    v.scroll_right(VIEWPORT, COLS);
    assert_eq!(v.left, 1);
    v.toggle_wrap();
    assert!(v.wrap && v.left == 0);
    v.scroll_right(VIEWPORT, COLS); // nothing is hidden, so nothing to scroll to
    v.scroll_left();
    assert_eq!(v.left, 0);
}

#[test]
fn sideways_scrolling_stops_at_the_longest_line() {
    let mut v = viewer("0123456789ab\nxy", false);
    v.scroll_left();
    assert_eq!(v.left, 0);
    for _ in 0..5 {
        v.scroll_right(VIEWPORT, COLS);
    }
    assert_eq!(v.left, 2);
    assert_eq!(shown(&mut v), ["23456789ab", ""]);
    v.scroll_left();
    assert_eq!(v.left, 1);
}

#[test]
fn search_goes_both_ways_ignoring_case() {
    let mut v = viewer("Foo\nbar\nfoo\nbar\nFOO\n\n\n", false);
    assert!(v.find_forward("foo", VIEWPORT, COLS));
    assert_eq!(v.top, 0); // the first line counts too
    assert!(v.find_forward("foo", VIEWPORT, COLS));
    assert_eq!(v.top, 2);
    assert!(v.find_forward("foo", VIEWPORT, COLS));
    assert_eq!(v.top, 4);
    assert!(!v.find_forward("foo", VIEWPORT, COLS));
    assert_eq!(v.top, 4); // a miss moves nothing
    assert!(v.find_backward("BAR", VIEWPORT, COLS));
    assert_eq!(v.top, 3);
    assert!(!v.find_backward("nothing", VIEWPORT, COLS));
}

#[test]
fn hopeless_searches_find_nothing() {
    let mut v = viewer("a\na", false);
    assert!(!v.find_forward("", VIEWPORT, COLS));
    assert!(!v.find_backward("", VIEWPORT, COLS));
    assert!(!v.find_backward("a", VIEWPORT, COLS)); // nothing above the top
}

#[test]
fn hit_is_scrolled_into_view_sideways() {
    let mut v = viewer("a\n0123456789 0123456789 hit\nb\nc\nd", false);
    assert!(v.find_forward("HIT", VIEWPORT, COLS));
    v.prepare(VIEWPORT, COLS);
    let row = &v.rows(VIEWPORT, COLS)[0];
    let (start, length) = row.hit.unwrap();
    let hit: String = row.text.chars().skip(start).take(length).collect();
    assert_eq!(hit, "hit");
    assert!(start + length <= 10);
}

#[test]
fn hit_is_scrolled_into_view_down_a_wrapped_line() {
    let line = format!("{}needle", "0123456789".repeat(4));
    let mut v = viewer(&format!("a\n{line}\nb\nc\nd"), true);
    assert!(v.find_forward("needle", VIEWPORT, COLS));
    v.prepare(VIEWPORT, COLS);
    let rows = v.rows(VIEWPORT, COLS);
    assert_eq!(rows[2].hit, Some((0, 6)));
    assert_eq!(rows[0].hit, None);
}

#[test]
fn search_goes_on_where_the_screen_cannot_follow() {
    let mut v = viewer("1\n2\n3\nx x\nx", false);
    let mut hits = Vec::new();
    while v.find_forward("x", VIEWPORT, COLS) {
        v.prepare(VIEWPORT, COLS);
        assert_eq!(v.top, 2); // the last screenful
        let hit = v.match_hit.unwrap();
        hits.push((hit.line, hit.start));
    }
    assert_eq!(hits, [(3, 0), (3, 2), (4, 0)]);
    while v.find_backward("x", VIEWPORT, COLS) {
        v.prepare(VIEWPORT, COLS);
        let hit = v.match_hit.unwrap();
        hits.push((hit.line, hit.start));
    }
    assert_eq!(hits[3..], [(3, 2), (3, 0)]);

    // Once the hit is off the screen, the search starts from what is shown.
    v.scroll_to_top();
    v.find_forward("3", VIEWPORT, COLS);
    v.find_forward("x", VIEWPORT, COLS);
    assert_eq!(v.match_hit.map(|h| (h.line, h.start)), Some((3, 0)));
}

#[test]
fn wide_characters_wrap_whole() {
    let mut v = viewer("中文字符中文字符\n", true);
    assert_eq!(shown(&mut v), ["中文字符中", "文字符", ""]);
    let mut v = viewer("a中文字符中文字符\n", true);
    assert_eq!(shown(&mut v), ["a中文字符", "中文字符", ""]);
    assert!(v.find_forward("文字符\n".trim(), VIEWPORT, COLS));
    assert_eq!(v.rows(VIEWPORT, COLS)[0].hit, Some((2, 3)));
}

#[test]
fn combining_marks_take_no_room() {
    let line = "и\u{306}".repeat(10);
    let mut v = viewer(&format!("{line}\n"), true);
    assert_eq!(shown(&mut v), [line.as_str(), ""]);
}

#[test]
fn sideways_scrolling_counts_columns() {
    let mut v = viewer("中文0123456789\n0123456789abcd", false);
    v.scroll_right(VIEWPORT, COLS);
    assert_eq!(shown(&mut v), [" 文0123456789", "123456789abcd"]);
    v.scroll_right(VIEWPORT, COLS);
    assert_eq!(shown(&mut v), ["文0123456789", "23456789abcd"]);
    for _ in 0..5 {
        v.scroll_right(VIEWPORT, COLS);
    }
    assert_eq!(v.left, 4);
}

#[test]
fn hit_behind_wide_characters_is_scrolled_into_view() {
    let mut v = viewer(&format!("{}hit", "中".repeat(9)), false);
    assert!(v.find_forward("hit", VIEWPORT, COLS));
    let row = &v.rows(VIEWPORT, COLS)[0];
    let (start, length) = row.hit.unwrap();
    assert!(text::width(&row.text) <= 10);
    let hit: String = row.text.chars().skip(start).take(length).collect();
    assert_eq!(hit, "hit");
}
