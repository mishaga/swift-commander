use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::test_support::TempDir;

fn job(dir: &TempDir, pairs: &[(&str, &str)], is_move: bool) -> CopyJob {
    let pairs: Vec<_> = pairs
        .iter()
        .map(|(src, dst)| (dir.join(src), dir.join(dst)))
        .collect();
    CopyJob::new(&pairs, is_move)
}

fn run(job: &mut CopyJob) {
    while !job.is_finished {
        job.pump(CHUNK_SIZE);
    }
}

#[test]
fn copies_a_tree_with_modes_and_links() {
    let dir = TempDir::new();
    dir.file("src/sub/a", "hello");
    dir.file("src/b", "!");
    dir.symlink("nowhere", "src/link");
    dir.chmod("src/b", 0o440); // read-only, so it can only be stamped afterwards

    let mut j = job(&dir, &[("src", "dst")], false);
    assert_eq!((j.total_bytes, j.root_count()), (6, 1));
    assert_eq!(j.dest_name(), "dst");
    run(&mut j);

    assert_eq!((j.error.as_deref(), j.copied_bytes), (None, 6));
    assert_eq!(fs::read_to_string(dir.join("dst/sub/a")).unwrap(), "hello");
    assert_eq!(
        fs::read_link(dir.join("dst/link")).unwrap().to_str(),
        Some("nowhere")
    );
    let mode = fs::metadata(dir.join("dst/b"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o440);
    assert!(fs_util::exists(&dir.join("src")));
}

#[test]
fn work_is_done_in_slices_with_progress() {
    let dir = TempDir::new();
    dir.file("a", vec![7u8; 1000]);
    let mut j = job(&dir, &[("a", "b")], false);
    assert_eq!(j.fraction(), 0.0);
    j.pump(250);
    assert_eq!((j.copied_bytes, j.fraction()), (250, 0.25));
    assert!(!j.is_finished);
    run(&mut j);
    assert_eq!(j.fraction(), 1.0);
    j.pump(1); // a finished job ignores further pumping
    assert_eq!(fs::read(dir.join("b")).unwrap(), vec![7u8; 1000]);
}

#[test]
fn job_without_bytes_is_complete_only_when_finished() {
    let dir = TempDir::new();
    dir.dir("empty");
    let mut j = job(&dir, &[("empty", "copy")], false);
    assert_eq!(j.fraction(), 0.0);
    run(&mut j);
    assert_eq!(j.fraction(), 1.0);
    assert!(fs_util::is_directory(&dir.join("copy")));
}

#[test]
fn move_removes_the_sources_at_the_end() {
    let dir = TempDir::new();
    dir.file("a", "1");
    dir.file("b", "2");
    let mut j = job(&dir, &[("a", "to-a"), ("b", "to-b")], true);
    run(&mut j);
    assert_eq!(j.error, None);
    assert!(!fs_util::exists(&dir.join("a")) && !fs_util::exists(&dir.join("b")));
    assert_eq!(fs::read_to_string(dir.join("to-b")).unwrap(), "2");
}

#[test]
fn source_that_cannot_be_removed_is_reported() {
    let dir = TempDir::new();
    dir.file("a", "1");
    let mut j = job(&dir, &[("a", "b")], true);
    fs::remove_file(dir.join("a")).unwrap();
    j.op_index = j.ops.len(); // as if the copying itself had been done
    run(&mut j);
    assert_eq!(
        j.error.as_deref(),
        Some("copied, but source not removed: No such file or directory")
    );
}

#[test]
fn cancel_removes_only_the_unfinished_destination() {
    let dir = TempDir::new();
    dir.file("a", "done");
    dir.file("b", vec![0u8; 1000]);
    let mut j = job(
        &dir,
        &[("a", "to-a"), ("gone", "to-gone"), ("b", "to-b")],
        false,
    );
    while j.copied_bytes < 100 {
        j.pump(50);
    }
    assert_eq!(j.current_name, "to-b");
    j.cancel();
    assert!(j.was_cancelled && j.is_finished);
    assert!(fs_util::exists(&dir.join("to-a")));
    assert!(!fs_util::exists(&dir.join("to-b")));
}

#[test]
fn vanished_source_fails_the_job() {
    let dir = TempDir::new();
    dir.file("a", "1");
    let mut j = job(&dir, &[("a", "b")], false);
    fs::remove_file(dir.join("a")).unwrap();
    run(&mut j);
    assert_eq!(j.error.as_deref(), Some("cannot copy b"));
    assert!(!fs_util::exists(&dir.join("b")));
}

#[test]
fn directory_that_cannot_be_created_fails_the_job() {
    let dir = TempDir::new();
    dir.dir("src");
    dir.file("file", "");
    let mut j = job(&dir, &[("src", "file/dst")], false);
    run(&mut j);
    assert_eq!(j.error.as_deref(), Some("cannot create dst"));
}

#[test]
fn stream_errors_fail_the_job() {
    let dir = TempDir::new();
    let file = dir.file("a", "1");

    let mut j = job(&dir, &[("a", "b")], false);
    j.input = Some(File::open(dir.path()).unwrap()); // a directory opens but cannot be read
    run(&mut j);
    assert_eq!(j.error.as_deref(), Some("read failed"));

    let mut j = job(&dir, &[("a", "b")], false);
    j.input = Some(File::open(&file).unwrap());
    j.output = Some(File::open(&file).unwrap()); // opened for reading only
    run(&mut j);
    assert_eq!(j.error.as_deref(), Some("write failed"));
}

#[test]
fn empty_job_has_no_name_and_finishes_at_once() {
    let mut j = CopyJob::new(&[], false);
    assert_eq!((j.current_name.as_str(), j.dest_name().as_str()), ("", ""));
    run(&mut j);
    assert_eq!(j.error, None);
    j.cancel(); // nothing was written, so nothing is removed
}
