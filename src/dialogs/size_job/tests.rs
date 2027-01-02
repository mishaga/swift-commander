use super::*;
use crate::test_support::{TempDir, is_root};

fn count(dir: &TempDir, names: &[&str]) -> SizeJob {
    let mut job = SizeJob::new(names.iter().map(|name| dir.join(name).into()).collect());
    while !job.is_finished() {
        job.advance();
    }
    job
}

fn size(job: &SizeJob, name: &str) -> Option<u64> {
    job.tally.sizes.get(&OsString::from(name)).copied()
}

#[test]
fn files_at_any_depth_are_counted() {
    let dir = TempDir::new();
    dir.file("a/one", [0; 10]);
    dir.file("a/.hidden/deep/two", [0; 200]);
    dir.dir("empty");
    dir.file("file", [0; 3000]);
    let job = count(&dir, &["a", "empty", "file"]);
    assert_eq!((size(&job, "a"), size(&job, "empty")), (Some(210), Some(0)));
    assert_eq!(size(&job, "file"), None); // the panel knows it anyway
    assert_eq!((job.tally.total, job.tally.files), (3210, 3));
    assert_eq!(job.unreadable, 0);
}

#[test]
fn links_add_nothing() {
    let dir = TempDir::new();
    let file = dir.file("a/file", [0; 10]);
    dir.dir("b");
    for link in ["a/again", "b/again"] {
        fs::hard_link(&file, dir.join(link)).unwrap();
    }
    dir.symlink("..", "a/up");
    let job = count(&dir, &["a", "b"]);
    // Each holds the file, but together they hold it once.
    assert_eq!((size(&job, "a"), size(&job, "b")), (Some(10), Some(10)));
    assert_eq!((job.tally.total, job.tally.files), (10, 1));
}

#[test]
fn incomplete_size_is_not_given_for_the_whole() {
    if is_root() {
        return;
    }
    let dir = TempDir::new();
    dir.file("a/file", [0; 10]);
    dir.dir("a/locked");
    dir.file("b/file", [0; 5]);
    dir.chmod("a/locked", 0);
    let job = count(&dir, &["a", "b"]);
    dir.chmod("a/locked", 0o755);
    assert_eq!((size(&job, "a"), size(&job, "b")), (None, Some(5)));
    assert_eq!((job.tally.total, job.unreadable), (15, 1));
}

#[test]
fn cancel_keeps_what_is_complete() {
    let dir = TempDir::new();
    dir.file("a/file", [0; 10]);
    for i in 0..2 * BATCH {
        dir.file(&format!("b/{i}"), "1");
    }
    let mut job = SizeJob::new(vec![dir.join("a").into(), dir.join("b").into()]);
    job.advance();
    assert!(!job.is_finished());
    assert_eq!(job.progress().name, "2 items");
    job.cancel();
    assert!(job.is_finished() && job.was_cancelled);
    assert_eq!((size(&job, "a"), size(&job, "b")), (Some(10), None));
}
