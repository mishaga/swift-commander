//! F5 and F6, within a filesystem and across two.

use std::os::unix::fs::MetadataExt;
use std::process::Command;

use crate::grid::{GREEN, RED, YELLOW};
use crate::keys::*;
use crate::temp_dir::TempDir;
use crate::world::World;

#[test]
fn entry_is_copied_under_a_new_name() {
    let world = World::new(&["dir/"]);
    world.dir.file("left/dir/inner", "data");
    let mut sc = world.start_two_panels();
    sc.press(F5); // ".." is not copyable
    sc.expect_gone("Copy");
    sc.select("dir");
    sc.press(F5);
    sc.expect("Copy directory \"dir\"");
    sc.press_all(&["2", ENTER]);
    sc.expect_status("Copied to dir2", GREEN);
    sc.expect_right("dir2");
    assert_eq!(world.read("right/dir2/inner"), "data");
    sc.press_all(&[F5, TAB, ENTER]); // [ Cancel ]
    sc.expect_gone("Copy directory");
}

#[test]
fn marked_entries_are_copied_together() {
    let world = World::new(&["a", "b", "c"]);
    let mut sc = world.start_two_panels();
    sc.press_all(&[DOWN, " ", " ", F5]);
    sc.expect("Copy 2 items");
    sc.press(ENTER);
    sc.expect_status("Copied 2 items", GREEN);
    sc.expect_right("b");
    assert!(world.exists("right/a") && !world.exists("right/c"));
    assert_eq!(sc.screen.shown.entry_style("a").colour, 0); // no longer marked

    sc.press_all(&["*", F5, ENTER]);
    sc.expect("! \"a\" already exists");
}

#[test]
fn right_panel_copies_to_the_left() {
    let world = World::new(&[]);
    world.dir.file("right/a", "data");
    let mut sc = world.start_two_panels();
    sc.press(TAB);
    sc.press(&ctrl('r'));
    sc.select("a");
    sc.press_all(&[F5, ENTER]);
    sc.expect_status("Copied to a", GREEN);
    sc.expect_left(" a ");
    sc.press_all(&[F6, "2", ENTER]);
    sc.expect_status("Moved to a2", GREEN);
    sc.expect_left(" a2 ");
}

#[test]
fn copy_is_cancelled_by_a_key() {
    let world = World::new(&[]);
    world.dir.file("left/big", vec![1u8; 32 << 20]);
    let mut sc = world.start_two_panels();
    sc.select("big");
    sc.press(F5);
    // The second Enter is already waiting when the first slice has been copied.
    sc.press("\r\r");
    sc.expect_status("Copy cancelled", YELLOW);
    assert!(!world.exists("right/big") && world.exists("left/big"));
}

#[test]
fn failed_copy_and_move_are_reported() {
    let world = World::new(&["a", "b"]);
    let mut sc = world.start_two_panels();
    sc.select("a");
    std::fs::remove_dir(world.dir.join("right")).unwrap();
    sc.press_all(&[F5, ENTER]);
    sc.expect_status("Copy failed: cannot copy a", RED);
    sc.expect_gone("/right "); // what is left of the path is shown instead

    let world = World::new(&["a", "b"]);
    let mut sc = world.start_two_panels();
    sc.select("a");
    std::fs::remove_dir(world.dir.join("right")).unwrap();
    sc.press_all(&[F6, ENTER]);
    sc.expect_status("Move failed: a: No such file or directory", RED);
}

#[test]
fn entries_are_moved() {
    let world = World::new(&["a", "b", "c"]);
    let mut sc = world.start_two_panels();
    sc.press(F6); // ".." is not movable
    sc.expect_gone("Move");
    sc.select("a");
    sc.press(F6);
    sc.expect("Move file \"a\"");
    sc.press_all(&["2", ENTER]);
    sc.expect_status("Moved to a2", GREEN);
    sc.expect_right("a2");
    assert!(!world.exists("left/a"));

    sc.press_all(&["*", F6]);
    sc.expect("Move 2 items");
    sc.press(ENTER);
    sc.expect_status("Moved 2 items", GREEN);
    assert!(world.exists("right/b") && world.exists("right/c"));
}

/// A directory on a filesystem other than the temporary one.
struct OtherFilesystem {
    path: String,
    /// Holds the disk image and its mount point on macOS.
    image: Option<TempDir>,
}

impl OtherFilesystem {
    fn new() -> Option<OtherFilesystem> {
        if cfg!(target_os = "macos") {
            let image = TempDir::new();
            let (file, path) = (image.join("disk.dmg"), image.dir("mount"));
            hdiutil(&["create", "-size", "4m", "-fs", "HFS+", &file]);
            hdiutil(&["attach", "-nobrowse", "-mountpoint", &path, &file]);
            return Some(OtherFilesystem {
                path,
                image: Some(image),
            });
        }
        let device = |path: &str| std::fs::metadata(path).map(|m| m.dev()).ok();
        let shared = device("/dev/shm")?;
        let temp = std::env::temp_dir();
        if device(temp.to_str()?) == Some(shared) {
            return None;
        }
        let path = format!("/dev/shm/sc-test-{}", std::process::id());
        std::fs::create_dir(&path).ok()?;
        Some(OtherFilesystem { path, image: None })
    }
}

impl Drop for OtherFilesystem {
    fn drop(&mut self) {
        if self.image.is_some() {
            hdiutil(&["detach", "-force", &self.path]);
        } else {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

fn hdiutil(args: &[&str]) {
    let output = Command::new("hdiutil").args(args).output().unwrap();
    assert!(output.status.success(), "hdiutil {args:?}: {output:?}");
}

#[test]
fn entries_are_moved_and_extracted_across_filesystems() {
    let Some(other) = OtherFilesystem::new() else {
        eprintln!("skipped: no second filesystem here");
        return;
    };
    let world = World::new(&[]);
    for name in ["a", "b", "c", "dir/inner"] {
        world.dir.file(&format!("left/{name}"), name);
    }
    world.dir.symlink("inner", "left/dir/link");
    world.tool("tar", &["-cf", "x.tar", "dir"]);
    let read = |name: &str| std::fs::read_to_string(format!("{}/{name}", other.path)).unwrap();

    let mut sc = world.start();
    sc.press(TAB);
    sc.command(&format!("cd {}", other.path));
    sc.press(TAB);

    sc.select("a");
    sc.press_all(&[F6, "2", ENTER]);
    sc.expect_status("Moved to a2", GREEN);
    sc.expect_right("a2");
    assert_eq!(read("a2"), "a");
    assert!(!world.exists("left/a"));

    sc.select("b");
    sc.press_all(&[" ", " ", F6, ENTER]);
    sc.expect_status("Moved 2 items", GREEN);
    assert_eq!(read("b") + &read("c"), "bc");

    sc.select("x.tar");
    sc.press_all(&[ENTER, DOWN, F5, ENTER]);
    sc.expect_status("Extracted to dir", GREEN);
    assert_eq!(read("dir/link"), "dir/inner");
}

#[test]
fn broken_link_in_the_way_is_neither_followed_nor_replaced() {
    let world = World::new(&["a"]);
    world.dir.symlink("../home/outside", "right/a");
    let mut sc = world.start_two_panels();
    sc.select("a");
    for key in [F5, F6] {
        sc.press_all(&[key, ENTER]);
        sc.expect("! Target already exists");
        sc.press(ESC);
    }
    assert!(world.exists("left/a") && world.exists("right/a"));
    assert!(!world.exists("home/outside"));
}

#[test]
fn pipes_are_refused() {
    let world = World::new(&[]);
    world.tool("mkfifo", &["pipe"]);
    let mut sc = world.start_two_panels();
    sc.select("pipe");
    sc.press(F3);
    sc.expect_status("Cannot view pipe: not a regular file", RED);
    sc.press_all(&[F5, ENTER]);
    sc.expect_status("Copy failed: pipe is not a regular file", RED);
}

#[test]
fn entries_copied_before_a_cancel_are_shown() {
    let world = World::new(&["a"]);
    world.dir.file("left/big", vec![1u8; 32 << 20]);
    let mut sc = world.start_two_panels();
    sc.press_all(&["*", F5]);
    sc.press("\r\r");
    sc.expect_status("Copy cancelled", YELLOW);
    assert!(world.exists("right/a") && !world.exists("right/big"));
    sc.expect_right(" a ");
}
