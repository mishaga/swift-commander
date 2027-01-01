use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::test_support::{TempDir, tool};

#[test]
fn exists_and_is_directory_follow_symlinks() {
    let dir = TempDir::new();
    let file = dir.file("file", "");
    dir.dir("sub");
    let to_dir = dir.symlink("sub", "to-dir");
    let broken = dir.symlink("nowhere", "broken");

    assert!(exists(&file) && !is_directory(&file));
    assert!(exists(&to_dir) && is_directory(&to_dir));
    assert!(!exists(&broken) && !is_directory(&broken));
    assert!(entry_exists(&broken) && !entry_exists(dir.join("none")));
    assert!(is_regular_file(&file) && !is_regular_file(&to_dir));
}

#[test]
fn remove_item_removes_files_and_trees() {
    let dir = TempDir::new();
    let file = dir.file("file", "");
    dir.file("tree/deep/file", "");

    remove_item(&file).unwrap();
    remove_item(dir.join("tree")).unwrap();

    assert!(!exists(&file) && !exists(dir.join("tree")));
    assert!(remove_item(&file).is_err());
}

#[test]
fn remove_item_does_not_follow_a_symlink() {
    let dir = TempDir::new();
    let kept = dir.file("tree/file", "");
    let link = dir.symlink("tree", "link");

    remove_item(&link).unwrap();

    assert!(fs::symlink_metadata(&link).is_err());
    assert!(exists(&kept));
}

#[test]
fn move_item_renames_within_a_filesystem() {
    let dir = TempDir::new();
    let src = dir.file("a", "text");
    let dst = dir.join("b");

    move_item(&src, &dst).unwrap();

    assert!(!exists(&src));
    assert_eq!(fs::read_to_string(&dst).unwrap(), "text");
    assert!(move_item(&src, &dst).is_err());
}

#[test]
fn copy_tree_keeps_structure_modes_and_links() {
    let dir = TempDir::new();
    dir.file("src/b", "two");
    dir.file("src/sub/a", "one");
    dir.symlink("sub/a", "src/link");
    dir.chmod("src/b", 0o640);
    dir.chmod("src/sub", 0o700);

    copy_tree(dir.join("src"), dir.join("dst")).unwrap();

    assert_eq!(fs::read_to_string(dir.join("dst/sub/a")).unwrap(), "one");
    assert_eq!(
        fs::read_link(dir.join("dst/link")).unwrap(),
        Path::new("sub/a")
    );
    for (name, mode) in [("b", 0o640), ("sub", 0o700)] {
        let original = fs::metadata(dir.join(&format!("src/{name}"))).unwrap();
        let copy = fs::metadata(dir.join(&format!("dst/{name}"))).unwrap();
        assert_eq!(copy.permissions().mode() & 0o777, mode);
        assert_eq!(copy.modified().unwrap(), original.modified().unwrap());
    }
}

#[test]
fn copy_tree_reports_a_missing_source() {
    let dir = TempDir::new();
    assert!(copy_tree(dir.join("none"), dir.join("dst")).is_err());
}

#[test]
fn copy_tree_refuses_a_pipe() {
    let dir = TempDir::new();
    tool(&dir.path(), "mkfifo", &["pipe"]);
    assert!(copy_tree(dir.join("pipe"), dir.join("dst")).is_err());
}

#[test]
fn same_entry_is_one_listed_under_another_case() {
    let dir = TempDir::new();
    let old = dir.file("readme", "");
    let new = dir.join("README");
    // Which of the two it is depends on the filesystem.
    assert_eq!(is_same_entry(&old, &new), entry_exists(&new));
    assert!(!is_same_entry(&old, &old));
    fs::hard_link(&old, dir.join("other")).unwrap();
    assert!(!is_same_entry(&old, dir.join("other")));
    if !entry_exists(&new) {
        fs::hard_link(&old, &new).unwrap();
        assert!(!is_same_entry(&old, &new)); // two entries, one inode
    }
}

#[test]
fn mode_of_a_link_is_not_the_mode_of_its_target() {
    let dir = TempDir::new();
    let file = dir.file("file", "");
    dir.chmod("file", 0o600);
    let link = dir.symlink("file", "link");
    let result = set_mode(&link, 0o711);
    assert_eq!(result.is_ok(), cfg!(target_os = "macos"));
    let mode = |path: &str| fs::symlink_metadata(path).unwrap().mode() & 0o777;
    assert_eq!(mode(&file), 0o600);
    set_mode(&file, 0o640).unwrap();
    assert_eq!(mode(&file), 0o640);
    assert!(set_mode(dir.join("none"), 0o600).is_err());
}

#[test]
fn only_regular_files_with_an_execute_bit_are_executable() {
    let dir = TempDir::new();
    let file = dir.file("tool", "");
    assert!(!is_executable_file(&file));
    dir.chmod("tool", 0o755);
    assert!(is_executable_file(&file));
    assert!(!is_executable_file(dir.path()));
    assert!(!is_executable_file(dir.join("none")));
}

#[test]
fn message_drops_the_error_number() {
    let denied = io::Error::from_raw_os_error(libc::EACCES);
    assert_eq!(message(&denied), "Permission denied");
    assert_eq!(message(&io::Error::other("plain")), "plain");
}

#[test]
fn temp_dirs_are_private_and_never_shared() {
    let create = || create_temp_dir("sc-x-").unwrap();
    let first = create();
    // Whoever made a directory under one of the next names, it is passed over.
    let (stem, id) = first.to_str().unwrap().rsplit_once('-').unwrap();
    let id: usize = id.parse().unwrap();
    let taken = PathBuf::from(format!("{stem}-{}", id + 1));
    fs::create_dir_all(&taken).unwrap();

    let threads: Vec<_> = (0..8).map(|_| std::thread::spawn(create)).collect();
    let mut made: Vec<PathBuf> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    made.push(first);
    for path in &made {
        assert_ne!(*path, taken);
        let mode = fs::metadata(path).unwrap().mode();
        assert_eq!(mode & 0o777, 0o700, "{path:?}");
        fs::remove_dir(path).unwrap(); // fails if two of them are the same
    }
    fs::remove_dir(taken).unwrap();
}

#[test]
fn to_string_converts_a_path() {
    assert_eq!(to_string("/a/b"), "/a/b");
    let broken = std::ffi::OsStr::from_bytes(b"\xef.txt");
    assert_eq!(to_string(broken), "\u{FFFD}.txt");
}
