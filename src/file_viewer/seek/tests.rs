use super::*;
use crate::file_viewer::tests::DataByteSource;

/// Lines of 80 bytes, several megabytes of them, and `last`.
fn viewer(last: &str) -> FileViewer {
    let content = format!("{}\n", "-".repeat(79)).repeat(50_000) + last;
    let source = DataByteSource(content.into_bytes());
    let mut viewer = FileViewer::new("dir/x".to_string(), Box::new(source), false);
    viewer.prepare(10, 80);
    viewer
}

/// Finish what is being looked for, checking that it is done bit by bit.
fn run(viewer: &mut FileViewer) -> Seek {
    let (mut steps, mut before) = (0, 0.0);
    while !viewer.is_finished() {
        viewer.advance();
        let fraction = viewer.progress().fraction.unwrap();
        assert!((before..=1.0).contains(&fraction));
        before = fraction;
        steps += 1;
    }
    assert!(steps > 10 && before > 0.9, "{steps} steps to {before}");
    viewer.seek.take().unwrap()
}

#[test]
fn whole_file_is_gone_through_in_steps() {
    let mut v = viewer("needle");
    v.seek_end();
    assert_eq!(
        (v.progress().title, v.progress().name),
        ("Reading", "x".into())
    );
    assert!(run(&mut v).is_found);
    assert_eq!(v.top, 50_001 - 10);

    v.scroll_to_top();
    v.start_search();
    v.seek_match("needle");
    assert_eq!(v.progress().title, "Searching");
    assert!(run(&mut v).is_found);
    assert_eq!(v.top, 50_000);
    v.seek_another_match("needle", false);
    assert!(!run(&mut v).is_found);
}

#[test]
fn cancel_changes_nothing() {
    let mut v = viewer("needle");
    v.cancel(); // nothing is looked for
    assert!(v.is_finished() && v.seek.is_none());
    v.seek_end();
    v.advance();
    v.cancel();
    assert!(v.is_finished() && v.seek.take().unwrap().was_cancelled);
    assert_eq!(v.top, 0);

    v.start_search();
    v.seek_match("needle");
    v.advance();
    v.cancel();
    v.advance(); // a finished job ignores it
    assert!(!v.seek.take().unwrap().is_found);
    assert!(v.match_hit.is_none() && v.missing.is_none());
}

#[test]
fn next_match_is_found_after_a_cancelled_search() {
    let mut v = viewer("needle");
    v.start_search();
    v.seek_match("needle");
    v.cancel();
    v.seek_another_match("needle", true);
    assert!(run(&mut v).is_found);
    assert_eq!(v.top, 50_000);
}

#[test]
fn finished_seek_is_not_cancelled() {
    let mut v = viewer("");
    v.seek_match("");
    v.cancel();
    let seek = v.seek.take().unwrap();
    assert!(seek.is_found && !seek.was_cancelled);
}
