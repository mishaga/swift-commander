use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::test_support::TempDir;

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
}

#[test]
fn remove_item_removes_files_and_trees() {
    let dir = TempDir::new();
    let file = dir.file("file", "");
    dir.file("tree/deep/file", "");

    remove_item(&file).unwrap();
    remove_item(&dir.join("tree")).unwrap();

    assert!(!exists(&file) && !exists(&dir.join("tree")));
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

    copy_tree(&dir.join("src"), &dir.join("dst")).unwrap();

    assert_eq!(fs::read_to_string(dir.join("dst/sub/a")).unwrap(), "one");
    assert_eq!(
        fs::read_link(dir.join("dst/link")).unwrap(),
        Path::new("sub/a")
    );
    let mode = fs::metadata(dir.join("dst/b"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o640);
}

#[test]
fn copy_tree_reports_a_missing_source() {
    let dir = TempDir::new();
    assert!(copy_tree(&dir.join("none"), &dir.join("dst")).is_err());
}

#[test]
fn only_regular_files_with_an_execute_bit_are_executable() {
    let dir = TempDir::new();
    let file = dir.file("tool", "");
    assert!(!is_executable_file(&file));
    dir.chmod("tool", 0o755);
    assert!(is_executable_file(&file));
    assert!(!is_executable_file(&dir.path()));
    assert!(!is_executable_file(&dir.join("none")));
}

#[test]
fn message_drops_the_error_number() {
    let denied = io::Error::from_raw_os_error(libc::EACCES);
    assert_eq!(message(&denied), "Permission denied");
    assert_eq!(message(&io::Error::other("plain")), "plain");
}

#[test]
fn unique_temp_dir_differs_between_calls() {
    let first = unique_temp_dir("sc-x-");
    assert!(first.contains("/sc-x-"));
    std::thread::sleep(std::time::Duration::from_millis(1));
    assert_ne!(first, unique_temp_dir("sc-x-"));
}

#[test]
fn to_string_converts_a_path() {
    assert_eq!(to_string(Path::new("/a/b")), "/a/b");
}
