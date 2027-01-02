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

#[test]
fn many_names_are_divided_between_runs() {
    let request = |name: &str| CopyRequest {
        source: name.into(),
        dest: name.into(),
        is_dir: false,
    };
    let sizes = |names: &[&str]| {
        let limit = 2 * (NAME_OVERHEAD + 1);
        let batches = batches(names.iter().map(|name| request(name)).collect(), limit);
        batches.iter().map(Vec::len).collect::<Vec<_>>()
    };
    assert_eq!(sizes(&["a", "b", "c", "d", "e"]), [2, 2, 1]);
    assert_eq!(sizes(&["a", &"long".repeat(100), "b", "c"]), [1, 1, 2]);
    assert!(sizes(&[]).is_empty());
}

#[test]
fn every_batch_is_extracted() {
    let dir = sample();
    let mut j = job(&dir, &["a", "b"]);
    let requests: Vec<_> = j.batches.by_ref().flatten().collect();
    j.batches = batches(requests, 1).into_iter();
    assert_eq!(j.batches.len(), 2);
    while !j.is_finished() {
        j.advance();
    }
    assert_eq!((j.error.clone(), j.done_bytes), (None, 2000));
    assert!(fs_util::entry_exists(dir.join("out-a")) && fs_util::entry_exists(dir.join("out-b")));
}
