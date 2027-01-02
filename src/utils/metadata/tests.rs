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
    for (is_move, owner, mode) in [(false, 0, 0o755), (true, 1, 0o4755)] {
        copy(&open(&from), &open(&to), &meta, is_move);
        let copied = fs::metadata(&to).unwrap();
        assert_eq!((copied.uid(), copied.mode() & 0o7777), (owner, mode));
    }
}

#[test]
fn set_id_bits_are_copied_only_within_the_same_hands() {
    let dir = TempDir::new();
    let (from, to) = (dir.file("a", ""), dir.file("b", ""));
    let mode_of_copy = || {
        fs::set_permissions(&from, Permissions::from_mode(0o6755)).unwrap();
        copy(
            &open(&from),
            &open(&to),
            &fs::metadata(&from).unwrap(),
            false,
        );
        fs::metadata(&to).unwrap().mode() & 0o7777
    };
    // Who is not in the group of the directory may be unable to set these bits at all.
    let own_group = unsafe { libc::getegid() };
    for file in [&from, &to] {
        std::os::unix::fs::chown(file, None, Some(own_group)).unwrap();
    }
    assert_eq!(mode_of_copy(), 0o6755);

    let mut groups = vec![0; 1024];
    let count = unsafe { libc::getgroups(1024, groups.as_mut_ptr()) };
    groups.truncate(usize::try_from(count).unwrap());
    let moved = groups.into_iter().filter(|group| *group != own_group);
    let mut moved = moved.map(|group| std::os::unix::fs::chown(&from, None, Some(group)));
    if !moved.any(|result| result.is_ok()) {
        eprintln!("skipped: the user has no other group");
        return;
    }
    assert_eq!(mode_of_copy(), 0o755);
}

#[test]
fn link_gets_the_times_of_its_original() {
    let dir = TempDir::new();
    dir.symlink("nowhere", "from");
    dir.symlink("nowhere", "to");
    let meta = |name: &str| fs::symlink_metadata(dir.join(name)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    dir.symlink("nowhere", "late");
    assert_ne!(
        meta("late").modified().unwrap(),
        meta("from").modified().unwrap()
    );
    copy_to_link(Path::new(&dir.join("late")), &meta("from"), false);
    assert_eq!(
        meta("late").modified().unwrap(),
        meta("from").modified().unwrap()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn creation_time_and_hidden_flag_are_copied() {
    use crate::test_support::tool;
    use std::os::macos::fs::MetadataExt as _;
    let dir = TempDir::new();
    let from = dir.file("a", "");
    tool(&dir.path(), "chflags", &["hidden,uchg", "a"]);
    std::thread::sleep(std::time::Duration::from_millis(20));
    let to = dir.file("b", "");
    let meta = fs::metadata(&from).unwrap();
    assert_ne!(
        fs::metadata(&to).unwrap().created().unwrap(),
        meta.created().unwrap()
    );
    copy(&open(&from), &open(&to), &meta, false);
    tool(&dir.path(), "chflags", &["nouchg", "a"]);
    let copied = fs::metadata(&to).unwrap();
    assert_eq!(copied.created().unwrap(), meta.created().unwrap());
    assert_eq!(copied.st_flags() & 0xFFFF, libc::UF_HIDDEN); // and not locked
}
