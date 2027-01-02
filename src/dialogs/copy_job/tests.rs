use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::file_item::FileItem;
use crate::test_support::{TempDir, attribute, is_root, set_attribute, tool};

fn job(dir: &TempDir, pairs: &[(&str, &str)], is_move: bool) -> CopyJob {
    let pairs: Vec<_> = pairs
        .iter()
        .map(|(src, dst)| (dir.join(src).into(), dir.join(dst).into()))
        .collect();
    CopyJob::new(pairs, is_move)
}

/// Let the job look at its sources, without anything being written.
fn scan(job: &mut CopyJob) {
    while matches!(job.stage, Stage::Scanning(_)) {
        job.pump(1);
    }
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
    // Read-only, so they can only be stamped afterwards.
    dir.chmod("src/b", 0o440);
    dir.chmod("src/sub", 0o500);
    let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    for name in ["src/b", "src/sub"] {
        let times = fs::FileTimes::new().set_modified(old);
        let file = File::open(dir.join(name)).unwrap();
        file.set_times(times).unwrap();
    }

    let mut j = job(&dir, &[("src", "dst")], false);
    scan(&mut j);
    assert_eq!((j.total_bytes, j.root_count()), (6, 1));
    assert_eq!(j.dest_name(), "dst");
    run(&mut j);

    assert_eq!((j.error.as_deref(), j.copied_bytes), (None, 6));
    assert_eq!(fs::read_to_string(dir.join("dst/sub/a")).unwrap(), "hello");
    assert_eq!(
        fs::read_link(dir.join("dst/link")).unwrap().to_str(),
        Some("nowhere")
    );
    for (name, mode) in [("dst/b", 0o440), ("dst/sub", 0o500)] {
        let meta = fs::metadata(dir.join(name)).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, mode, "{name}");
        assert_eq!(meta.modified().unwrap(), old, "{name}");
    }
    for name in ["src/sub", "dst/sub"] {
        dir.chmod(name, 0o700); // so that they can be removed
    }
    assert!(fs_util::entry_exists(dir.join("src")));
}

#[test]
fn work_is_done_in_slices_with_progress() {
    let dir = TempDir::new();
    dir.file("a", vec![7u8; 1000]);
    let mut j = job(&dir, &[("a", "b")], false);
    scan(&mut j);
    assert_eq!(j.fraction(), 0.0);
    j.pump(1); // opens the file, which costs more than that
    let (input, output) = (File::open(dir.join("a")), File::create(dir.join("b")));
    // Not as a clone, which has no slices.
    j.copying = Some(FileCopy::streaming(input.unwrap(), output.unwrap()));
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
    assert!(fs_util::is_directory(dir.join("copy")));
}

#[test]
fn move_removes_the_sources_at_the_end() {
    let dir = TempDir::new();
    dir.file("a", "1");
    dir.file("b", "2");
    let mut j = job(&dir, &[("a", "to-a"), ("b", "to-b")], true);
    run(&mut j);
    assert_eq!(j.error, None);
    assert!(!fs_util::entry_exists(dir.join("a")) && !fs_util::entry_exists(dir.join("b")));
    assert_eq!(fs::read_to_string(dir.join("to-b")).unwrap(), "2");
}

#[test]
fn source_that_cannot_be_removed_is_reported() {
    let dir = TempDir::new();
    dir.file("a", "1");
    let mut j = job(&dir, &[("a", "b")], true);
    scan(&mut j);
    fs::remove_file(dir.join("a")).unwrap();
    j.op_index = j.ops.len(); // as if the copying itself had been done
    run(&mut j);
    assert_eq!(
        j.error.as_deref(),
        Some("copied, but source not removed: a: No such file or directory")
    );
}

#[test]
fn cancel_removes_only_the_unfinished_destination() {
    let dir = TempDir::new();
    dir.file("a", "done");
    dir.file("b", vec![0u8; 1000]);
    dir.forbid_cloning("b");
    let mut j = job(&dir, &[("a", "to-a"), ("b", "to-b")], false);
    while j.copied_bytes < 100 {
        j.pump(50);
    }
    assert_eq!(j.current_name, "to-b");
    j.cancel();
    assert!(j.was_cancelled && !j.is_finished);
    assert!(!j.progress().can_cancel);
    run(&mut j);
    assert!(fs_util::entry_exists(dir.join("to-a")));
    assert!(!fs_util::entry_exists(dir.join("to-b")));
}

#[test]
fn vanished_source_fails_the_job() {
    let dir = TempDir::new();
    dir.file("a", "1");
    let mut j = job(&dir, &[("a", "b")], false);
    scan(&mut j);
    fs::remove_file(dir.join("a")).unwrap();
    run(&mut j);
    assert_eq!(
        j.error.as_deref(),
        Some("cannot copy b: No such file or directory")
    );
    assert!(!fs_util::entry_exists(dir.join("b")));
}

#[test]
fn directory_that_cannot_be_created_fails_the_job() {
    let dir = TempDir::new();
    dir.dir("src");
    dir.file("file", "");
    let mut j = job(&dir, &[("src", "file/dst")], false);
    run(&mut j);
    assert_eq!(
        j.error.as_deref(),
        Some("cannot create dst: Not a directory")
    );
}

#[test]
fn stream_errors_fail_the_job() {
    let dir = TempDir::new();
    let file = dir.file("a", "1");

    let mut j = job(&dir, &[("a", "b")], false);
    scan(&mut j);
    let directory = File::open(dir.path()).unwrap(); // opens but cannot be read
    let output = File::create(dir.join("b")).unwrap();
    j.copying = Some(FileCopy::streaming(directory, output));
    j.current_name = "b".to_string();
    run(&mut j);
    assert_eq!(j.error.as_deref(), Some("cannot read b: Is a directory"));

    let mut j = job(&dir, &[("a", "b")], false);
    scan(&mut j);
    let open = || File::open(&file).unwrap(); // for reading only
    j.copying = Some(FileCopy::streaming(open(), open()));
    j.current_name = "b".to_string();
    run(&mut j);
    assert_eq!(
        j.error.as_deref(),
        Some("cannot write b: Bad file descriptor")
    );
}

#[test]
fn empty_job_has_no_name_and_finishes_at_once() {
    let mut j = CopyJob::new(Vec::new(), false);
    assert_eq!(
        (j.current_name.as_str(), j.dest_name()),
        ("", OsString::new())
    );
    run(&mut j);
    assert_eq!(j.error, None);
    j.cancel(); // nothing was written, so nothing is removed
}

#[test]
fn unreadable_entry_fails_the_job_before_it_writes() {
    let dir = TempDir::new();
    dir.file("src/a", "1");
    tool(&dir.join("src"), "mkfifo", &["pipe"]);
    dir.file("locked/closed/a", "1");
    dir.chmod("locked/closed", 0);
    dir.file("secret", "1");
    dir.chmod("secret", 0);

    let mut cases = vec![
        ("gone", "cannot read gone: No such file or directory"),
        ("src", "pipe is not a regular file"),
    ];
    if !is_root() {
        cases.push(("locked", "cannot read closed: Permission denied"));
        cases.push(("secret", "cannot read secret: Permission denied"));
    }
    for (source, problem) in cases {
        let mut j = job(&dir, &[("src/a", "first"), (source, "dst")], true);
        run(&mut j);
        assert_eq!(j.error.as_deref(), Some(problem));
        assert!(fs_util::entry_exists(dir.join("src/a")), "nothing is moved");
        assert!(
            !fs_util::entry_exists(dir.join("first")) && !fs_util::entry_exists(dir.join("dst"))
        );
    }
    dir.chmod("locked/closed", 0o700);
}

#[test]
fn taken_destination_is_neither_overwritten_nor_removed() {
    let dir = TempDir::new();
    dir.file("file", "new");
    dir.dir("tree");
    dir.symlink("nowhere", "link");
    dir.symlink("outside", "dangling");
    dir.file("taken", "old");
    for source in ["file", "tree", "link"] {
        for dest in ["taken", "dangling"] {
            let mut j = job(&dir, &[(source, dest)], false);
            run(&mut j);
            let problem = j.error.unwrap();
            assert!(problem.ends_with(&format!("{dest}: File exists")));
        }
    }
    assert_eq!(fs::read_to_string(dir.join("taken")).unwrap(), "old");
    assert!(fs_util::entry_exists(dir.join("dangling")));
    assert!(!fs_util::entry_exists(dir.join("outside")));
}

/// macOS filesystems do not allow such names.
#[cfg(target_os = "linux")]
#[test]
fn names_that_are_not_utf8_are_copied() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let dir = TempDir::new();
    let name = Path::new(OsStr::from_bytes(b"\xef\xf0.txt"));
    let source = dir.dir("src");
    fs::write(Path::new(&source).join(name), "data").unwrap();
    let mut j = job(&dir, &[("src", "dst")], true);
    run(&mut j);
    assert_eq!(j.error, None);
    let copy = Path::new(&dir.join("dst")).join(name);
    assert_eq!(fs::read_to_string(copy).unwrap(), "data");
}

#[test]
fn empty_files_do_not_all_fit_into_one_slice() {
    let dir = TempDir::new();
    for i in 0..50 {
        dir.file(&format!("src/{i}"), "");
    }
    let mut j = job(&dir, &[("src", "dst")], false);
    j.pump(OPERATION_COST * 10);
    assert!(matches!(j.stage, Stage::Scanning(_)));
    assert!(j.progress().detail.starts_with("Scanning: "));
    scan(&mut j);
    j.pump(OPERATION_COST * 10);
    assert_eq!(FileItem::list(dir.join("dst")).len(), 1 + 9);
    run(&mut j);
    assert_eq!(FileItem::list(dir.join("dst")).len(), 1 + 50);
}

#[test]
fn cancel_while_scanning_writes_nothing() {
    let dir = TempDir::new();
    dir.file("src/a", "1");
    let mut j = job(&dir, &[("src", "dst")], true);
    j.pump(1);
    j.cancel();
    assert!(j.is_finished && j.was_cancelled);
    assert!(fs_util::entry_exists(dir.join("src/a")) && !fs_util::entry_exists(dir.join("dst")));
}

#[test]
fn cancel_while_removing_the_source_keeps_the_copy() {
    let dir = TempDir::new();
    dir.file("src/a", "1");
    let mut j = job(&dir, &[("src", "dst")], true);
    while !matches!(j.stage, Stage::Removing(_)) {
        j.pump(1);
    }
    j.cancel();
    assert_eq!(
        j.error.as_deref(),
        Some("copied, but source not removed: cancelled")
    );
    assert!(fs_util::entry_exists(dir.join("src/a")) && fs_util::entry_exists(dir.join("dst/a")));
}

#[test]
fn extended_attributes_are_kept() {
    let dir = TempDir::new();
    for path in [dir.file("src/a", "1"), dir.join("src")] {
        if !set_attribute(&path, b"kept") {
            return; // none on this filesystem
        }
    }
    for (is_move, copy) in [(false, "copy"), (true, "moved")] {
        let mut j = job(&dir, &[("src", copy)], is_move);
        run(&mut j);
        assert_eq!(j.error, None);
        for path in [dir.join(copy), dir.join(&format!("{copy}/a"))] {
            assert_eq!(attribute(&path).as_deref(), Some(&b"kept"[..]), "{path}");
        }
    }
}

#[test]
fn partial_tree_is_removed_in_steps() {
    let dir = TempDir::new();
    for i in 0..500 {
        dir.file(&format!("src/a/{i}"), "");
    }
    dir.file("src/b", vec![0u8; 1000]);
    dir.forbid_cloning("src/b");
    let mut j = job(&dir, &[("src", "dst")], true);
    while j.copied_bytes == 0 {
        j.pump(100);
    }
    dir.chmod("dst/a", 0o500); // as if it had been given its mode already
    j.cancel();
    j.advance();
    assert!(!j.is_finished && fs_util::entry_exists(dir.join("dst")));
    assert!(j.progress().detail.starts_with("Cleaning up: "));
    j.cancel(); // once is enough
    run(&mut j);
    assert_eq!(j.error, None);
    assert!(!fs_util::entry_exists(dir.join("dst")));
    assert!(fs_util::entry_exists(dir.join("src/a/499")));
}

/// Names in `dir` of one file: how many there are, and whether they are really one.
fn are_linked(dir: &TempDir, names: &[&str]) -> bool {
    let metas = names.iter().map(|n| fs::metadata(dir.join(n)).unwrap());
    let ids: Vec<_> = metas.map(|m| (m.ino(), m.nlink())).collect();
    ids.iter().all(|id| *id == (ids[0].0, names.len() as u64))
}

#[test]
fn hard_links_stay_linked_among_the_copies() {
    for is_move in [false, true] {
        let dir = TempDir::new();
        dir.file("one", "data");
        dir.dir("tree/sub");
        for name in ["tree/two", "tree/sub/three", "outside"] {
            fs::hard_link(dir.join("one"), dir.join(name)).unwrap();
        }
        let pairs = [("one", "to-one"), ("tree", "to-tree")];
        let mut j = job(&dir, &pairs, is_move);
        scan(&mut j);
        assert_eq!(j.total_bytes, 4);
        run(&mut j);
        assert_eq!((j.error.as_deref(), j.copied_bytes), (None, 4));
        let copies = ["to-one", "to-tree/two", "to-tree/sub/three"];
        assert!(are_linked(&dir, &copies));
        assert_eq!(fs::read(dir.join("to-tree/two")).unwrap(), b"data");
        assert_eq!(fs_util::entry_exists(dir.join("tree")), !is_move);
        assert_eq!(fs::read(dir.join("outside")).unwrap(), b"data");
    }
}

#[test]
fn hard_link_that_cannot_be_made_becomes_a_copy() {
    let dir = TempDir::new();
    dir.file("src/a", "data");
    fs::hard_link(dir.join("src/a"), dir.join("src/b")).unwrap();
    let mut j = job(&dir, &[("src", "dst")], true);
    scan(&mut j);
    for op in &mut j.ops {
        if let Op::HardLink { original, .. } = op {
            *original = dir.join("gone").into();
        }
    }
    run(&mut j);
    assert_eq!((j.error.as_deref(), j.copied_bytes), (None, 8));
    assert_eq!(j.fraction(), 1.0);
    assert_eq!(fs::read(dir.join("dst/b")).unwrap(), b"data");
    assert!(!fs_util::entry_exists(dir.join("src")));
}

#[test]
fn hard_links_survive_that_their_copies_replace_something() {
    let dir = TempDir::new();
    dir.file("file", "new");
    dir.dir("tree");
    for name in ["tree/a", "last"] {
        fs::hard_link(dir.join("file"), dir.join(name)).unwrap();
    }
    let other = dir.file("tree/x", "other");
    fs::hard_link(other, dir.join("x")).unwrap();
    let sources = ["file", "tree", "last", "x"];
    for name in sources {
        dir.file(&format!("to/{name}"), "old");
    }
    let requests = sources.map(|name| {
        let dest = PathBuf::from(dir.join(&format!("to/{name}")));
        CopyRequest {
            source: dir.join(name).into(),
            replaces: Some(EntryId::of(&fs::symlink_metadata(&dest).unwrap())),
            dest,
            is_dir: false,
        }
    });
    let mut j = CopyJob::of_requests(requests.into(), false);
    run(&mut j);
    assert_eq!(j.error, None);
    assert_eq!(names(&dir), ["file", "last", "tree", "x"]);
    assert!(are_linked(&dir, &["to/file", "to/tree/a", "to/last"]));
    assert!(are_linked(&dir, &["to/tree/x", "to/x"]));
    assert_eq!(fs::read(dir.join("to/last")).unwrap(), b"new");
}

/// A locked original gives a copy that is not locked, and can be removed.
#[cfg(target_os = "macos")]
#[test]
fn copy_of_a_locked_file_is_not_locked() {
    use std::os::macos::fs::MetadataExt as _;
    let dir = TempDir::new();
    dir.file("a", "1");
    tool(&dir.path(), "chflags", &["uchg,hidden", "a"]);
    let mut j = job(&dir, &[("a", "b")], false);
    run(&mut j);
    tool(&dir.path(), "chflags", &["nouchg", "a"]);
    assert_eq!(j.error, None);
    let flags = fs::metadata(dir.join("b")).unwrap().st_flags();
    assert_eq!(
        flags & (libc::UF_IMMUTABLE | libc::UF_HIDDEN),
        libc::UF_HIDDEN
    );
}

/// A job that puts `source` in the place of what is at `dest`.
fn replacing(dir: &TempDir, source: &str, dest: &str, is_move: bool) -> CopyJob {
    let dest = PathBuf::from(dir.join(dest));
    let request = CopyRequest {
        source: dir.join(source).into(),
        replaces: Some(EntryId::of(&fs::symlink_metadata(&dest).unwrap())),
        dest,
        is_dir: false,
    };
    CopyJob::of_requests(vec![request], is_move)
}

/// Names in the directory `to`, hidden ones too.
fn names(dir: &TempDir) -> Vec<String> {
    let children = fs_util::children(Path::new(&dir.join("to"))).unwrap();
    children.iter().map(|path| name_of(path)).collect()
}

#[test]
fn entry_of_any_kind_is_replaced() {
    for renames in [false, true] {
        for source in ["file", "tree", "link"] {
            for victim in ["file", "tree", "link"] {
                let dir = TempDir::new();
                dir.file("file", "new");
                dir.file("tree/new", "new");
                dir.symlink("new", "link");
                dir.file("outside", "kept");
                match victim {
                    "file" => dir.file("to/x", "old"),
                    "tree" => dir.file("to/x/old/deep", "old"),
                    _ => {
                        dir.dir("to");
                        dir.symlink("../outside", "to/x")
                    }
                };
                if victim == "tree" {
                    dir.chmod("to/x/old", 0o500);
                }
                let mut j = replacing(&dir, source, "to/x", renames);
                j.renames = renames;
                run(&mut j);
                assert_eq!(j.error, None, "{source} over {victim}");
                assert_eq!(names(&dir), ["x"], "{source} over {victim}");
                let meta = fs::symlink_metadata(dir.join("to/x")).unwrap();
                match source {
                    "file" => assert_eq!(fs::read(dir.join("to/x")).unwrap(), b"new"),
                    "tree" => assert_eq!(FileItem::list(dir.join("to/x")).len(), 1 + 1),
                    _ => assert!(meta.is_symlink()),
                }
                assert_eq!(fs::read(dir.join("outside")).unwrap(), b"kept");
                assert_eq!(fs_util::entry_exists(dir.join(source)), !renames);
            }
        }
    }
}

#[test]
fn replaced_entry_survives_a_cancel_and_a_failure() {
    let dir = TempDir::new();
    dir.file("big", vec![0u8; 1000]);
    dir.forbid_cloning("big");
    dir.file("to/x/old", "old");
    let mut j = replacing(&dir, "big", "to/x", false);
    while j.copied_bytes == 0 {
        j.pump(100);
    }
    assert_eq!(names(&dir).len(), 2);
    j.cancel();
    run(&mut j);
    assert_eq!(names(&dir), ["x"]);
    assert!(fs_util::entry_exists(dir.join("to/x/old")));

    let mut j = replacing(&dir, "big", "to/x", false);
    scan(&mut j);
    fs::remove_file(dir.join("big")).unwrap();
    run(&mut j);
    assert!(j.error.is_some());
    assert_eq!(names(&dir), ["x"]);
    assert!(fs_util::entry_exists(dir.join("to/x/old")));
}

#[test]
fn only_the_entry_that_was_asked_about_is_replaced() {
    for renames in [false, true] {
        let dir = TempDir::new();
        dir.file("new", "new");
        dir.file("to/x", "old");
        dir.file("to/y", "newer");
        let mut j = replacing(&dir, "new", "to/x", renames);
        j.renames = renames;
        fs::rename(dir.join("to/y"), dir.join("to/x")).unwrap();
        run(&mut j);
        let problem = j.error.unwrap();
        assert!(problem.ends_with("the existing one has changed meanwhile"));
        assert_eq!(names(&dir), ["x"]);
        assert_eq!(fs::read(dir.join("to/x")).unwrap(), b"newer");
        assert!(fs_util::entry_exists(dir.join("new")));
    }
}

#[test]
fn cancel_while_removing_the_replaced_leaves_no_trace_of_it() {
    let dir = TempDir::new();
    for i in 0..200 {
        dir.file(&format!("to/x/{i}"), "");
    }
    dir.file("new", "new");
    let mut j = replacing(&dir, "new", "to/x", true).renaming_first();
    j.pump(OPERATION_COST * 3);
    assert!(j.discarding.is_some());
    assert!(j.progress().detail.starts_with("Removing the replaced: "));
    j.cancel();
    run(&mut j);
    assert_eq!(names(&dir), ["x"]);
    assert_eq!(fs::read(dir.join("to/x")).unwrap(), b"new");
}

#[test]
fn cancel_does_not_undo_what_was_renamed() {
    let dir = TempDir::new();
    for name in ["a", "b", "c"] {
        dir.file(name, name);
    }
    let pairs = [("a", "to-a"), ("b", "to-b"), ("c", "to-c")];
    let mut j = job(&dir, &pairs, true).renaming_first();
    j.pump(1);
    j.pump(1);
    j.cancel();
    run(&mut j);
    assert!(fs_util::entry_exists(dir.join("to-a")) && fs_util::entry_exists(dir.join("to-b")));
    assert!(fs_util::entry_exists(dir.join("c")) && !fs_util::entry_exists(dir.join("to-c")));
}

#[test]
fn directory_can_replace_one_inside_itself() {
    let dir = TempDir::new();
    dir.file("x/to/x/old", "old");
    let mut j = replacing(&dir, "x", "x/to/x", false);
    run(&mut j);
    assert_eq!(j.error, None);
    assert!(fs_util::entry_exists(dir.join("x/to/x/to/x/old")));
    assert_eq!(FileItem::list(dir.join("x/to")).len(), 1 + 1);
    // A move of that kind is impossible, and then nothing changes.
    let mut j = replacing(&dir, "x", "x/to/x", true).renaming_first();
    run(&mut j);
    assert!(j.error.is_some());
    assert!(fs_util::entry_exists(dir.join("x/to/x/to/x/old")));
    assert_eq!(FileItem::list(dir.join("x/to")).len(), 1 + 1);
}

#[test]
fn what_changes_during_a_move_stays() {
    let dir = TempDir::new();
    for name in ["same", "grown", "sub/same", "other/same"] {
        dir.file(&format!("src/{name}"), "1");
    }
    let mut j = job(&dir, &[("src", "dst")], true);
    while !matches!(j.stage, Stage::Removing(_)) {
        j.pump(1);
    }
    dir.file("src/grown", "12");
    dir.file("src/sub/new", "");
    dir.file("src/new dir/file", "");
    run(&mut j);
    let error = j.error.unwrap();
    assert!(error.starts_with("copied, but source not removed: "));
    assert!(error.ends_with(" (and 2 more) is new or has changed meanwhile"));
    let exists = |name: &str| fs_util::entry_exists(dir.join(name));
    for name in ["grown", "sub/new", "new dir/file"] {
        assert!(exists(&format!("src/{name}")), "{name}");
    }
    for name in ["same", "sub/same", "other"] {
        assert!(!exists(&format!("src/{name}")), "{name}");
        assert!(exists(&format!("dst/{name}")), "{name}");
    }
}

#[test]
fn directory_is_not_moved_into_itself() {
    let dir = TempDir::new();
    dir.file("a", "");
    dir.file("src/sub/file", "");
    dir.symlink("src/sub", "link");
    for place in ["src", "src/sub", "link"] {
        // Neither by renaming nor by copying, and what comes first stays as well.
        for renames in [false, true] {
            let (a, src) = (format!("{place}/a"), format!("{place}/src"));
            let mut j = job(&dir, &[("a", &a), ("src", &src)], true);
            j.renames = renames;
            run(&mut j);
            assert_eq!(j.error.as_deref(), Some("cannot move src into itself"));
            assert!(fs_util::entry_exists(dir.join("a")));
            assert!(!fs_util::entry_exists(dir.join(&src)));
        }
    }
    // A link to the place is not the place.
    let mut j = job(&dir, &[("link", "link/link")], true).renaming_first();
    run(&mut j);
    assert_eq!(j.error, None);
    assert!(fs_util::entry_exists(dir.join("src/sub/link")));
}
