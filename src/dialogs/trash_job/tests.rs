//! With stand-ins for the command: the real one would fill the Trash of whoever runs
//! the tests. The end-to-end tests use it on a disk of their own.

use super::*;
use crate::test_support::TempDir;

fn run(program: &'static str, paths: Vec<PathBuf>) -> TrashJob {
    let mut job = TrashJob::with_program(program, paths);
    while !job.is_finished() {
        if job.advance() == Pace::Waiting {
            std::thread::yield_now();
        }
    }
    job
}

#[test]
fn entries_are_moved_in_batches() {
    // None of them is left afterwards, as none was there.
    let paths = (0..=BATCH).map(|i| format!("/no-such/{i}").into());
    let job = run("/usr/bin/true", paths.collect());
    assert_eq!(job.error, None);
    assert_eq!(job.root_count, BATCH + 1);
    assert_eq!(job.progress().name, format!("{} items", BATCH + 1));
    assert_eq!(job.progress().detail, format!("{} moved", BATCH + 1));
}

#[test]
fn entry_left_in_place_is_a_failure() {
    let dir = TempDir::new();
    let path = PathBuf::from(dir.file("a", ""));
    for (program, problem) in [
        ("/usr/bin/true", "a is in the Trash already"),
        ("/usr/bin/false", "could not move a"),
    ] {
        let job = run(program, vec!["/no-such/b".into(), path.clone()]);
        assert_eq!(job.error.as_deref(), Some(problem));
    }
}

#[test]
fn command_that_fails_or_is_missing_is_reported() {
    for (program, problem) in [
        ("/usr/bin/false", "/usr/bin/false failed"),
        ("/no-such/trash", "trash: No such file or directory"),
    ] {
        let job = run(program, vec!["/no-such/a".into()]);
        assert_eq!(job.error.as_deref(), Some(problem));
    }
}

#[test]
#[cfg(target_os = "macos")] // elsewhere `yes` knows no -s
fn cancel_stops_the_command() {
    let mut job = TrashJob::with_program("/usr/bin/yes", vec!["/no-such/a".into()]);
    job.advance();
    assert_eq!(job.advance(), Pace::Waiting);
    job.cancel();
    assert!(job.is_finished() && job.was_cancelled && job.child.is_none());
}
