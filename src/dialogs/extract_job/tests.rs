//! What comes out of an archive is covered by the tests of `ArchiveReader`.

use std::ffi::OsStr;
use std::fs;

use super::*;
use crate::file_item::FileItem;
use crate::test_support::{TempDir, open_archive, tool};

fn job(dir: &TempDir, names: &[&str]) -> ExtractJob {
    let reader = open_archive(dir.join("x.tar")).unwrap().unwrap();
    let request = |name: &&str| CopyRequest {
        source: name.into(),
        dest: dir.join(&format!("out-{name}")).into(),
        is_dir: false,
        replaces: None,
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
        let progress = j.progress();
        // None while the temporary directory is removed.
        assert!(progress.fraction.map_or(!progress.can_cancel, |f| f <= 1.0));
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
    assert!(j.was_cancelled && j.extraction.is_none());
    // What was unpacked is removed next, and that cannot be cancelled.
    assert!(!j.is_finished() && !j.progress().can_cancel);
    j.cancel();
    while !j.is_finished() {
        j.advance();
    }
    assert_eq!(FileItem::list(dir.path()).len(), 1 + 3);
    assert!(!fs_util::entry_exists(dir.join("out-a")));
}

#[test]
fn many_names_are_divided_between_runs() {
    let request = |name: &str| CopyRequest {
        source: name.into(),
        dest: name.into(),
        is_dir: false,
        replaces: None,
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

#[test]
fn cancel_removes_what_is_being_carried_and_where_from() {
    let dir = sample();
    dir.file("from/big", vec![0u8; 8 << 20]);
    let mut j = job(&dir, &["a"]);
    j.advance();
    let pair = (dir.join("from").into(), dir.join("to").into());
    j.carrying = Some(CopyJob::new(vec![pair], false));
    while !fs_util::entry_exists(dir.join("to/big")) {
        j.advance();
    }
    j.cancel();
    while !j.is_finished() {
        j.advance();
    }
    assert!(j.error.is_none() && !fs_util::entry_exists(dir.join("to")));
    assert_eq!(FileItem::list(dir.path()).len(), 1 + 4);
}

#[test]
fn nothing_is_cancelled_once_all_is_extracted() {
    let dir = sample();
    let mut j = job(&dir, &["a"]);
    while j.leftovers.is_none() {
        j.advance();
    }
    j.cancel();
    while !j.is_finished() {
        j.advance();
    }
    assert!(!j.was_cancelled && fs_util::entry_exists(dir.join("out-a")));
}
