use std::fs;

use super::*;
use crate::test_support::{TempDir, attribute, is_root, set_attribute};

fn open(path: &str) -> File {
    File::open(path).unwrap()
}

#[test]
fn attributes_mode_and_times_are_copied() {
    let dir = TempDir::new();
    for (from, to) in [
        (dir.file("a", ""), dir.file("b", "")),
        (dir.dir("dir"), dir.dir("other")),
    ] {
        if !set_attribute(&from, b"kept") {
            eprintln!("skipped: no extended attributes here");
            return;
        }
        fs::set_permissions(&from, Permissions::from_mode(0o500)).unwrap();
        let meta = fs::metadata(&from).unwrap();
        for is_move in [false, true] {
            fs::set_permissions(&to, Permissions::from_mode(0o700)).unwrap();
            copy(&open(&from), &open(&to), &meta, is_move);
            assert_eq!(attribute(&to).as_deref(), Some(&b"kept"[..]));
            let copied = fs::metadata(&to).unwrap();
            assert_eq!(copied.mode(), meta.mode());
            assert_eq!(copied.modified().unwrap(), meta.modified().unwrap());
        }
        fs::set_permissions(&from, Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&to, Permissions::from_mode(0o700)).unwrap();
    }
}

#[cfg(target_os = "macos")]
#[test]
fn access_control_lists_are_copied() {
    use crate::test_support::tool;
    let dir = TempDir::new();
    let (from, to) = (dir.file("a", ""), dir.file("b", ""));
    tool(
        &dir.path(),
        "chmod",
        &["+a", "everyone deny delete,writeattr", "a"],
    );
    copy(
        &open(&from),
        &open(&to),
        &fs::metadata(&from).unwrap(),
        false,
    );
    let listed = std::process::Command::new("ls")
        .args(["-le", &to])
        .output()
        .unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert!(
        listed.contains("everyone deny delete,writeattr"),
        "{listed}"
    );
    tool(&dir.path(), "chmod", &["-N", "a", "b"]);
}

#[test]
fn only_a_move_keeps_the_owner() {
    if !is_root() {
        return; // may not give files away
    }
    let dir = TempDir::new();
    let (from, to) = (dir.file("a", ""), dir.file("b", ""));
    std::os::unix::fs::chown(&from, Some(1), Some(1)).unwrap();
    fs::set_permissions(&from, Permissions::from_mode(0o4755)).unwrap();
    let meta = fs::metadata(&from).unwrap();
    for (is_move, owner) in [(false, 0), (true, 1)] {
        copy(&open(&from), &open(&to), &meta, is_move);
        let copied = fs::metadata(&to).unwrap();
        assert_eq!((copied.uid(), copied.mode() & 0o7777), (owner, 0o4755));
    }
}
