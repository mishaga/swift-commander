use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::test_support::{TempDir, is_root};
use crate::utils::fs_util;

fn removal(dir: &TempDir, names: &[&str]) -> Removal {
    Removal::new(names.iter().map(|name| dir.join(name).into()))
}

fn run(removal: &mut Removal) -> io::Result<()> {
    while removal.step()? {}
    Ok(())
}

#[test]
fn trees_and_files_are_removed_entry_by_entry() {
    let dir = TempDir::new();
    dir.file("tree/deep/er/file", "");
    dir.file("tree/file", "");
    dir.file("single", "");
    dir.file("kept", "");
    let mut r = removal(&dir, &["tree", "single"]);
    assert!(r.step().unwrap());
    assert!(fs_util::entry_exists(dir.join("tree/deep/er/file")));
    run(&mut r).unwrap();
    assert_eq!(r.removed, 6);
    assert!(!fs_util::entry_exists(dir.join("tree")) && !fs_util::entry_exists(dir.join("single")));
    assert!(fs_util::entry_exists(dir.join("kept")));
}

#[test]
fn links_are_removed_but_not_followed() {
    let dir = TempDir::new();
    dir.file("outside/file", "");
    dir.dir("tree");
    dir.symlink("../outside", "tree/link");
    dir.symlink("outside", "link");
    run(&mut removal(&dir, &["tree", "link"])).unwrap();
    assert!(!fs_util::entry_exists(dir.join("link")));
    assert!(fs_util::entry_exists(dir.join("outside/file")));
}

#[test]
fn failure_leaves_that_root_and_goes_on_with_the_next() {
    let dir = TempDir::new();
    dir.file("a", "");
    let mut r = removal(&dir, &["none", "a"]);
    let error = run(&mut r).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert_eq!(r.failed, Path::new(&dir.join("none")));
    run(&mut r).unwrap();
    assert!(!fs_util::entry_exists(dir.join("a")));
}

#[test]
fn unreadable_directory_goes_only_if_it_is_empty() {
    if is_root() {
        return; // nothing is denied
    }
    let dir = TempDir::new();
    dir.dir("empty");
    dir.file("tree/full/a", "");
    dir.chmod("empty", 0);
    dir.chmod("tree/full", 0);
    run(&mut removal(&dir, &["empty"])).unwrap();
    let mut r = removal(&dir, &["tree"]);
    let error = run(&mut r).unwrap_err();
    assert_eq!(r.failed, Path::new("full")); // not the whole tree
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    dir.chmod("tree/full", 0o700);
    assert!(fs::metadata(dir.join("tree/full/a")).is_ok());
}

#[test]
fn write_protected_leftovers_are_removed() {
    let dir = TempDir::new();
    let kept = dir.file("outside/file", "");
    dir.chmod("outside", 0o555);
    dir.file("tree/locked/closed/file", "");
    dir.symlink("../../outside", "tree/locked/link");
    dir.chmod("tree/locked/closed", 0);
    dir.chmod("tree/locked", 0o555);
    let mut r = Removal::of_leftovers(dir.join("tree").into());
    while r.clean() {}
    assert!(!fs_util::entry_exists(dir.join("tree")));
    assert!(fs_util::entry_exists(&kept)); // neither removed nor unlocked
    let mode = fs::metadata(dir.join("outside"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o555);
    dir.chmod("outside", 0o755);
}

/// Make `count` directories called `d` in one another and go back. The path of the last one may
/// be too long for the system.
fn nest(dir: &TempDir, count: usize) {
    let mut parent = File::open(dir.path()).unwrap();
    for _ in 0..count {
        // SAFETY: a valid C string and an open descriptor.
        check(unsafe { libc::mkdirat(parent.as_raw_fd(), c"d".as_ptr(), 0o755) }).unwrap();
        parent = open_directory(parent.as_raw_fd(), c"d").unwrap();
    }
}

#[test]
fn few_directories_of_a_deep_tree_are_open() {
    let dir = TempDir::new();
    nest(&dir, 700);
    let mut r = removal(&dir, &["d"]);
    while r.step().unwrap() {
        let open = r.levels.iter().filter(|level| level.directory.is_some());
        assert!(open.count() <= OPEN_LEVELS);
    }
    assert_eq!(r.removed, 700);
    assert!(!fs_util::entry_exists(dir.join("d")));
}

#[test]
fn moved_directory_does_not_lead_to_another_place() {
    let dir = TempDir::new();
    nest(&dir, OPEN_LEVELS + 2);
    dir.file("other/kept", "");
    let mut r = removal(&dir, &["d"]);
    while r.levels.len() < OPEN_LEVELS + 2 {
        r.step().unwrap();
    }
    // The topmost ones are closed by now, and the way up from the third leads elsewhere.
    fs::rename(dir.join("d/d/d"), dir.join("other/d")).unwrap();
    let error = run(&mut r).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(fs_util::entry_exists(dir.join("other/kept")));
}
