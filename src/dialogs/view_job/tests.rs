//! What is read from an archive is covered by the tests of `ArchiveReader`.

use super::*;
use crate::file_viewer::ByteSource;
use crate::test_support::{TempDir, open_archive, tool};

fn reader(dir: &TempDir) -> ArchiveReader {
    dir.file("a", "data");
    dir.symlink("/etc/passwd", "link");
    tool(&dir.path(), "tar", &["-cf", "x.tar", "a", "link"]);
    open_archive(dir.join("x.tar")).unwrap().unwrap()
}

fn run(job: &mut ViewJob) {
    while !job.is_finished() {
        job.advance();
    }
}

#[test]
fn content_outlives_the_temporary_file() {
    let dir = TempDir::new();
    let mut job = ViewJob::new(&reader(&dir), Path::new("a"));
    assert_eq!(job.progress().fraction, Some(0.0));
    run(&mut job);
    assert!(job.extraction.is_none() && job.error.is_none());
    let mut source = job.source.unwrap();
    assert_eq!(
        (source.size(), source.read(0, 10).unwrap()),
        (4, b"data".to_vec())
    );
}

#[test]
fn link_does_not_lead_out_of_the_archive() {
    let dir = TempDir::new();
    let mut job = ViewJob::new(&reader(&dir), Path::new("link"));
    run(&mut job);
    assert_eq!(job.source.unwrap().size(), 0);
}

#[test]
fn cancel_gives_nothing_to_view() {
    let dir = TempDir::new();
    let mut job = ViewJob::new(&reader(&dir), Path::new("a"));
    job.cancel();
    assert!(job.is_finished() && job.was_cancelled);
    assert!(job.source.is_none() && job.extraction.is_none());
}
