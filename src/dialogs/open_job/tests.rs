//! What is read from an archive is covered by the tests of `ArchiveReader`.

use super::*;
use crate::test_support::{TempDir, tool};

fn run(job: &mut OpenJob) {
    while !job.is_finished() {
        job.advance();
    }
}

#[test]
fn archive_is_opened() {
    let dir = TempDir::new();
    dir.file("a", "data");
    tool(&dir.path(), "tar", &["-cf", "x.tar", "a"]);
    let mut job = OpenJob::new(Path::new(&dir.join("x.tar"))).unwrap();
    assert_eq!(job.progress().detail, "0 entries found");
    run(&mut job);
    assert_eq!(job.error, None);
    assert_eq!(job.reader.as_ref().unwrap().list("").len(), 2);
    job.advance(); // a finished job ignores it
    assert!(job.reader.is_some());
}

#[test]
fn failure_is_explained() {
    let dir = TempDir::new();
    let mut job = OpenJob::new(Path::new(&dir.file("bad.zip", "garbage"))).unwrap();
    run(&mut job);
    assert_eq!(job.error.as_deref(), Some("Cannot read bad.zip"));
    assert!(job.reader.is_none());
    assert!(OpenJob::new(Path::new(&dir.file("bad.txt", ""))).is_none());
}

#[test]
fn cancel_opens_nothing() {
    let dir = TempDir::new();
    let mut job = OpenJob::new(Path::new(&dir.file("x.tar", ""))).unwrap();
    job.advance();
    job.cancel();
    assert!(job.is_finished() && job.was_cancelled && job.reader.is_none());
}
