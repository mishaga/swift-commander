//! F5 and F6, within a filesystem and across two.

use crate::grid::{GREEN, RED, YELLOW};
use crate::keys::*;
use crate::other_filesystem::OtherFilesystem;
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
    sc.expect("\"a\" already exists");
    sc.press(ENTER); // skips it, the other one too
    sc.expect("\"b\" already exists");
    sc.press(ENTER);
    sc.expect_status("Copied to c", GREEN);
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
    world.dir.forbid_cloning("left/big");
    let mut sc = world.start_two_panels();
    sc.select("big");
    sc.press(F5);
    // Esc is already waiting when the first slice has been copied.
    sc.press(&format!("{ENTER}{ESC}"));
    sc.expect_status("Copy cancelled", YELLOW);
    assert!(!world.exists("right/big") && world.exists("left/big"));
}

#[test]
fn repeated_enter_does_not_cancel_what_it_began() {
    let world = World::new(&[]);
    world.dir.file("left/big", vec![1u8; 32 << 20]);
    world.dir.forbid_cloning("left/big");
    let mut sc = world.start_two_panels();
    sc.select("big");
    sc.press(F5);
    sc.press("\r\r");
    sc.expect_status("Copied to big", GREEN);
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

    world.dir.file("left/b", "newer");
    sc.press(&ctrl('r'));
    sc.select("b");
    sc.press_all(&[F6, ENTER, UP, ENTER]);
    sc.expect_status("Moved to b", GREEN);
    assert_eq!(read("b"), "newer");
    assert!(!world.exists("left/b"));

    sc.enter_archive("x.tar");
    sc.press_all(&[DOWN, F5, ENTER]);
    sc.expect_status("Extracted to dir", GREEN);
    assert_eq!(read("dir/link"), "dir/inner");
}

#[cfg(target_os = "macos")]
#[test]
fn directory_is_not_moved_to_a_disk_mounted_in_it() {
    let world = World::new(&["dir/"]);
    world.dir.file("left/dir/inner", "data");
    let disk = OtherFilesystem::mounted_at(world.dir.dir("left/dir/disk"));
    std::fs::write(format!("{}/other", disk.path), "on the disk").unwrap();
    let mut sc = world.start();
    sc.press(TAB);
    sc.command(&format!("cd {}", disk.path));
    sc.press(TAB);
    sc.select("dir");
    sc.press_all(&[F6, ENTER]);
    sc.expect_status("Move failed: cannot move dir into itself", RED);
    assert_eq!(world.read("left/dir/inner"), "data");
    assert_eq!(world.read("left/dir/disk/other"), "on the disk");
    assert!(!world.exists("left/dir/disk/dir"));
}

#[test]
fn broken_link_in_the_way_is_neither_followed_nor_replaced() {
    let world = World::new(&["a"]);
    world.dir.symlink("../home/outside", "right/a");
    let mut sc = world.start_two_panels();
    sc.select("a");
    for key in [F5, F6] {
        sc.press_all(&[key, ENTER]);
        sc.expect("\"a\" already exists");
        sc.expect("There: symlink");
        sc.press(ESC);
        sc.expect_gone("already exists");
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
    world.dir.forbid_cloning("left/big");
    let mut sc = world.start_two_panels();
    sc.press_all(&["*", F5]);
    sc.press(&format!("{ENTER}{ESC}"));
    sc.expect_status("Copy cancelled", YELLOW);
    assert!(world.exists("right/a") && !world.exists("right/big"));
    sc.expect_right(" a ");
}

#[test]
fn taken_names_are_replaced_renamed_or_skipped() {
    let world = World::new(&[]);
    for name in ["a", "b", "c"] {
        world.dir.file(&format!("left/{name}"), "new");
        world.dir.file(&format!("right/{name}"), "old");
    }
    let mut sc = world.start_two_panels();
    sc.press_all(&["*", F5, ENTER]);
    sc.expect("Skip all 3");
    sc.press_all(&[DOWN, ENTER]); // replaces a
    sc.expect("\"b\" already exists");
    sc.press_all(&[DOWN, DOWN]);
    sc.press(&pasted("x"));
    sc.expect("b (2)x");
    sc.press(ENTER);
    sc.expect("\"c\" already exists");
    assert_eq!(world.read("right/a"), "old"); // nothing is done yet
    sc.press(ENTER);
    sc.expect_status("Copied 2 items", GREEN);
    assert_eq!(world.read("right/a"), "new");
    assert_eq!(
        world.read("right/b") + &world.read("right/b (2)x"),
        "oldnew"
    );
    assert_eq!(world.read("right/c"), "old");

    sc.press_all(&["*", F6, ENTER, DOWN, DOWN, DOWN, ENTER]);
    sc.expect_status("Move: everything was skipped", YELLOW);
    sc.press_all(&[F6, ENTER, DOWN, DOWN, DOWN, DOWN, ENTER]);
    sc.expect_status("Moved 3 items", GREEN);
    assert!(world.is_empty("left"));
    assert_eq!(world.read("right/c"), "new");
}

#[test]
fn directory_is_replaced_by_an_extracted_one() {
    let world = World::new(&[]);
    world.dir.file("left/dir/new", "new");
    world.dir.file("right/dir/old", "old");
    world.tool("tar", &["-cf", "x.tar", "dir"]);
    let mut sc = world.start_two_panels();
    sc.enter_archive("x.tar");
    sc.press_all(&[DOWN, F5, ENTER]);
    sc.expect("Replacing removes all its contents");
    sc.press_all(&[UP, ENTER]);
    sc.expect_status("Extracted to dir", GREEN);
    assert!(world.exists("right/dir/new") && !world.exists("right/dir/old"));
    let entries = std::fs::read_dir(world.dir.join("right")).unwrap();
    assert_eq!(entries.count(), 1);
}

#[test]
fn entry_is_duplicated_in_its_own_directory() {
    let world = World::new(&["a.txt"]);
    let mut sc = world.start();
    sc.select("a.txt");
    sc.press_all(&[F5, ENTER]);
    sc.expect("It cannot replace itself");
    sc.press(ENTER);
    sc.expect_status("Copied to a (2).txt", GREEN);
    assert!(world.exists("left/a.txt") && world.exists("left/a (2).txt"));
}
