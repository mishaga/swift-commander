use super::lines::{CHUNK_SIZE, MAX_LINE, MAX_OVERRUN};
use super::*;
use crate::dialogs::job::Job;
use crate::test_support::TempDir;

/// Serves bytes from memory.
pub struct DataByteSource(pub Vec<u8>);

impl ByteSource for DataByteSource {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }

    fn read(&mut self, offset: u64, count: usize) -> io::Result<Vec<u8>> {
        let rest = self.0.get(offset as usize..).unwrap_or_default();
        Ok(rest[..count.min(rest.len())].to_vec())
    }
}

/// Wide enough for the one-digit gutter, its separator and ten columns of text.
const COLS: usize = 13;
const VIEWPORT: usize = 3;

fn viewer(content: &str, wrap: bool) -> FileViewer {
    let source = DataByteSource(content.as_bytes().to_vec());
    let mut viewer = FileViewer::new("x".to_string(), Box::new(source), wrap);
    viewer.prepare(VIEWPORT, COLS);
    viewer
}

impl FileViewer {
    fn finish(&mut self, viewport: usize, cols: usize) -> bool {
        self.screen = (viewport, cols);
        while !self.is_finished() {
            self.advance();
        }
        self.seek.take().unwrap().is_found
    }

    fn scroll_to_end(&mut self, viewport: usize, cols: usize) {
        self.seek_end();
        self.finish(viewport, cols);
    }

    fn find(&mut self, query: &str, viewport: usize, cols: usize) -> bool {
        self.seek_match(query);
        self.finish(viewport, cols)
    }

    fn find_another(&mut self, query: &str, forward: bool, viewport: usize, cols: usize) -> bool {
        self.seek_another_match(query, forward);
        self.finish(viewport, cols)
    }
}

/// The line and the place in it of the current hit.
fn hit(viewer: &FileViewer) -> Option<(usize, usize)> {
    viewer.match_hit.map(|hit| (hit.line, hit.start))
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
    assert_eq!(source.read(0, 3).unwrap(), b"hel");
    assert_eq!(source.read(3, 3).unwrap(), b"lo");
    assert!(source.read(5, 3).unwrap().is_empty());
}

#[test]
fn file_source_survives_unreadable_files() {
    let dir = TempDir::new();
    assert!(FileByteSource::new(dir.join("none")).is_err());
    // A directory opens, but reading it is an error.
    assert!(FileByteSource::new(dir.path()).unwrap().read(0, 3).is_err());
}

#[test]
fn failed_read_is_not_taken_for_the_end() {
    struct Failing(DataByteSource);
    impl ByteSource for Failing {
        fn size(&self) -> u64 {
            100
        }
        fn read(&mut self, offset: u64, count: usize) -> io::Result<Vec<u8>> {
            match self.0.read(offset, count)? {
                data if data.is_empty() => Err(io::Error::from_raw_os_error(libc::EIO)),
                data => Ok(data),
            }
        }
    }
    let source = Failing(DataByteSource(b"one\ntwo".to_vec()));
    let mut v = FileViewer::new(String::new(), Box::new(source), false);
    assert_eq!(shown(&mut v), ["one", "two"]);
    assert_eq!(v.take_problem().as_deref(), Some("Input/output error"));
    assert!(!v.position(VIEWPORT, COLS).complete);
    shown(&mut v); // it is reported once
    assert_eq!(v.take_problem(), None);
}

#[test]
fn control_characters_are_made_printable() {
    let mut v = viewer("a\tb\r\nx\x1b\x7fy\n", false);
    assert_eq!(shown(&mut v), ["a    b", "x..y", ""]);
}

#[test]
fn bytes_that_are_not_utf8_are_shown_as_latin1() {
    let source = DataByteSource(vec![0xE9, b'!', 0x9B]);
    let mut v = FileViewer::new(String::new(), Box::new(source), false);
    assert_eq!(shown(&mut v), ["é!."]);
}

#[test]
fn damaged_byte_does_not_spoil_its_line() {
    // A stray byte, and a character that lacks its last byte.
    let source = DataByteSource(b"\xD0\xB6\xFF\xD0\xB6 \xE4\xB8!".to_vec());
    let mut v = FileViewer::new(String::new(), Box::new(source), false);
    assert_eq!(shown(&mut v), ["жÿж ä¸!"]);
}

#[test]
fn file_without_line_breaks_is_not_read_whole() {
    let mut v = viewer(&"x".repeat(CHUNK_SIZE * 4), false);
    assert!(v.lines.count() <= CHUNK_SIZE / MAX_LINE);
    let p = v.position(VIEWPORT, COLS);
    assert_eq!((p.first, p.last, p.loaded, p.complete), (1, 1, 1, false));

    v.scroll_to_end(VIEWPORT, COLS);
    let p = v.position(VIEWPORT, COLS);
    assert_eq!((p.first, p.last, p.loaded, p.percent), (1, 1, 1, 100));
}

#[test]
fn pieces_of_a_cut_line_share_its_number() {
    let mut v = viewer(&format!("{}yz\nnext", "x".repeat(MAX_LINE)), false);
    assert_eq!(shown(&mut v)[1..], ["yz", "next"]);
    let rows = v.rows(VIEWPORT, COLS);
    let numbers: Vec<_> = rows.iter().map(|r| r.number).collect();
    assert_eq!(numbers, [Some(1), None, Some(2)]);
    let starts = [0, 1, 2].map(|i| v.lines.get(i).unwrap().start);
    assert_eq!(starts, [0, MAX_LINE as u64, MAX_LINE as u64 + 3]);
}

#[test]
fn line_is_cut_between_characters_and_before_no_line_break() {
    let filler = "x".repeat(MAX_LINE - 1);
    let mut v = viewer(&format!("{filler}жz"), false);
    assert!(shown(&mut v)[0].ends_with("xж"));
    assert_eq!(shown(&mut v)[1], "z");
    for end in ["\n", "\r\n"] {
        let mut v = viewer(&format!("{filler}x{end}next"), false);
        assert_eq!(shown(&mut v)[1..], ["next"]);
    }
    // Only the line break swallows a `\r`.
    let mut v = viewer(&format!("{filler}x\rz"), false);
    assert!(shown(&mut v)[0].ends_with("x."));
    // Nothing but the insides of characters is cut all the same.
    let source = DataByteSource(vec![0xBF; MAX_LINE * 2]);
    let mut v = FileViewer::new(String::new(), Box::new(source), false);
    assert_eq!(shown(&mut v)[0].chars().count(), MAX_LINE + MAX_OVERRUN);
}

#[test]
fn search_finds_text_across_a_cut() {
    let filler = "x".repeat(MAX_LINE - 2);
    for wrap in [false, true] {
        let mut v = viewer(&format!("{filler}abABab\nab\n\n\n"), wrap);
        assert!(v.find("aba", VIEWPORT, COLS));
        assert_eq!(hit(&v), Some((0, MAX_LINE - 2)));
        // The other match shares a letter with this one.
        assert!(v.find_another("aba", true, VIEWPORT, COLS));
        assert_eq!(hit(&v), Some((1, 0)));
        assert!(!v.find_another("aba", true, VIEWPORT, COLS));
        assert!(v.find_another("aba", false, VIEWPORT, COLS));
        assert_eq!(hit(&v), Some((0, MAX_LINE - 2)));
        assert_eq!(v.hit_in(0), Some((MAX_LINE - 2, MAX_LINE + 1)));
        assert_eq!(v.hit_in(1), Some((0, 1)));
        assert_eq!(v.hit_in(2), None);

        assert!(v.find_another("xabab", false, VIEWPORT, COLS));
        assert_eq!(hit(&v), Some((0, MAX_LINE - 3)));
    }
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
fn search_goes_both_ways_up_to_the_ends_ignoring_case() {
    let mut v = viewer("Foo\nbar\nfoo\nbar\nFOO\n\n\n", false);
    assert!(v.find("foo", VIEWPORT, COLS));
    assert_eq!(v.top, 0); // the first line counts too
    for (forward, found, top) in [
        (false, false, 0),
        (true, true, 2),
        (true, true, 4),
        (true, false, 4),
        (true, false, 4),
        (false, true, 2),
        (true, true, 4),
        (false, true, 2),
        (false, true, 0),
        (false, false, 0),
    ] {
        assert_eq!(v.find_another("foo", forward, VIEWPORT, COLS), found);
        assert_eq!(v.top, top);
    }
}

#[test]
fn search_follows_what_is_typed() {
    let mut v = viewer("ab\na\nabc\nx\nab\nabcd\n\n\n", false);
    v.move_down(COLS);
    v.start_search();
    for (query, place) in [
        ("a", (1, 0)),
        ("ab", (2, 0)),
        ("abcd", (5, 0)),
        ("ab", (2, 0)), // back to the first one from where the search began
        ("x", (3, 0)),
    ] {
        assert!(v.find(query, VIEWPORT, COLS), "{query}");
        assert_eq!(hit(&v), Some(place), "{query}");
    }
    // A miss moves nothing, and is not looked for again.
    assert!(!v.find("xy", VIEWPORT, COLS));
    assert!(!v.find("xyz", VIEWPORT, COLS));
    assert!(!v.find_another("xyz", true, VIEWPORT, COLS));
    assert_eq!((v.top, v.missing.as_deref()), (3, Some("xy")));
    assert!(v.find("x", VIEWPORT, COLS));
    // After an arrow the search goes on from the hit it led to.
    assert!(v.find("ab", VIEWPORT, COLS));
    assert!(v.find_another("ab", true, VIEWPORT, COLS));
    assert!(v.find("a", VIEWPORT, COLS));
    assert_eq!(hit(&v), Some((4, 0)));

    assert!(v.find("", VIEWPORT, COLS));
    assert_eq!(hit(&v), None);
}

#[test]
fn text_above_is_found_only_by_going_back() {
    let mut v = viewer("ab\nabc\n1\n2\n3\n4", false);
    v.page_down(2, COLS);
    v.start_search();
    assert!(!v.find("ab", VIEWPORT, COLS));
    assert!(!v.find_another("ab", true, VIEWPORT, COLS));
    assert_eq!((v.top, hit(&v)), (2, None));
    assert!(v.find_another("ab", false, VIEWPORT, COLS));
    assert_eq!(hit(&v), Some((1, 0)));
    // What was missing below the old place may be here.
    assert!(v.find("abc", VIEWPORT, COLS));
    assert_eq!(hit(&v), Some((1, 0)));
    assert!(!v.find_another("abc", false, VIEWPORT, COLS));
}

#[test]
fn hopeless_searches_find_nothing() {
    let mut v = viewer("a\na", false);
    assert!(!v.find_another("", true, VIEWPORT, COLS));
    assert!(!v.find("b", VIEWPORT, COLS));
    assert!(!v.find_another("b", false, VIEWPORT, COLS));
}

#[test]
fn hit_is_scrolled_into_view_sideways() {
    let mut v = viewer("a\n0123456789 0123456789 hit\nb\nc\nd", false);
    assert!(v.find("HIT", VIEWPORT, COLS));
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
    assert!(v.find("needle", VIEWPORT, COLS));
    v.prepare(VIEWPORT, COLS);
    let rows = v.rows(VIEWPORT, COLS);
    assert_eq!(rows[2].hit, Some((0, 6)));
    assert_eq!(rows[0].hit, None);
}

#[test]
fn search_goes_on_where_the_screen_cannot_follow() {
    let mut v = viewer("1\n2\n3\nx x\nx", false);
    assert!(v.find("x", VIEWPORT, COLS));
    for (forward, place) in [
        (true, (3, 2)),
        (true, (4, 0)),
        (false, (3, 2)),
        (false, (3, 0)),
    ] {
        assert!(v.find_another("x", forward, VIEWPORT, COLS));
        v.prepare(VIEWPORT, COLS);
        assert_eq!(v.top, 2); // the last screenful
        assert_eq!(hit(&v), Some(place));
    }
}

#[test]
fn wide_characters_wrap_whole() {
    let mut v = viewer("中文字符中文字符\n", true);
    assert_eq!(shown(&mut v), ["中文字符中", "文字符", ""]);
    let mut v = viewer("a中文字符中文字符\n", true);
    assert_eq!(shown(&mut v), ["a中文字符", "中文字符", ""]);
    assert!(v.find("文字符\n".trim(), VIEWPORT, COLS));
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
    assert!(v.find("hit", VIEWPORT, COLS));
    let row = &v.rows(VIEWPORT, COLS)[0];
    let (start, length) = row.hit.unwrap();
    assert!(text::width(&row.text) <= 10);
    let hit: String = row.text.chars().skip(start).take(length).collect();
    assert_eq!(hit, "hit");
}

#[test]
fn letters_made_of_two_characters_are_found() {
    let found = |v: &FileViewer| v.match_hit.map(|hit| (hit.line, hit.start, hit.length));
    let mut v = viewer("и\nчаи\u{306}ник\nчайник", false);
    v.start_search();
    assert!(v.find("Ай", VIEWPORT, COLS));
    assert_eq!(found(&v), Some((1, 1, 3))); // the mark is highlighted too
    assert!(v.find_another("аи\u{306}", true, VIEWPORT, COLS));
    assert_eq!(found(&v), Some((2, 1, 2)));

    // The letter is not one that starts with the other, whatever it is typed with.
    v.scroll_to_top();
    v.start_search();
    assert!(v.find("и", VIEWPORT, COLS));
    assert_eq!(found(&v), Some((0, 0, 1)));
    assert!(v.find("и\u{306}", VIEWPORT, COLS));
    assert_eq!(found(&v), Some((1, 2, 2)));

    // The mark is on the other side of a cut.
    let filler = "x".repeat(MAX_LINE - 2);
    let mut v = viewer(&format!("{filler}и\u{306}и"), false);
    v.start_search();
    assert!(v.find("й", VIEWPORT, COLS));
    assert_eq!(found(&v), Some((0, MAX_LINE - 2, 2)));
    assert!(v.find_another("и", true, VIEWPORT, COLS));
    assert_eq!(found(&v), Some((1, 1, 1)));
}
