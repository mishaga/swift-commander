//! What comes out of an archive is covered by the tests of `ArchiveReader`.

use std::ffi::OsStr;
use std::fs;

use super::*;
use crate::test_support::{TempDir, tool};

fn job(dir: &TempDir, names: &[&str]) -> ExtractJob {
    let reader = ArchiveReader::open(dir.join("x.tar")).ok().unwrap();
    let request = |name: &&str| CopyRequest {
        source: name.into(),
        dest: dir.join(&format!("out-{name}")).into(),
        is_dir: false,
    };
    ExtractJob::new(Rc::new(reader), names.iter().map(request).collect())
}

fn sample() -> TempDir {
    let dir = TempDir::new();
    dir.file("a", vec![b'a'; 1000]);
    dir.file("b", vec![b'b'; 1000]);
    tool(&dir.path(), "tar", &["-cf", "x.tar", "a", "b"]);
    dir
}

#[test]
fn progress_counts_the_bytes_of_all_entries() {
    let dir = sample();
    let mut j = job(&dir, &["a", "b"]);
    assert_eq!(j.dest_name, OsStr::new("out-a"));
    assert_eq!(j.progress().fraction, Some(0.0));
    while !j.is_finished() {
        j.advance();
        assert!(j.progress().fraction.unwrap() <= 1.0);
    }
    assert_eq!(j.error, None);
    assert_eq!((j.done_bytes, j.total_bytes), (2000, Some(2000)));
    assert_eq!(fs::read(dir.join("out-b")).unwrap(), vec![b'b'; 1000]);
}

#[test]
fn cancel_leaves_nothing_of_the_unfinished_entry() {
    let dir = sample();
    let mut j = job(&dir, &["a"]);
    j.advance(); // starts the tool
    assert!(j.extraction.is_some());
    j.cancel();
    assert!(j.is_finished() && j.was_cancelled && j.extraction.is_none());
    assert!(!fs_util::entry_exists(dir.join("out-a")));
}
