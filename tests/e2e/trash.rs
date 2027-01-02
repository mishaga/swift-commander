//! F8 with the Trash, which only macOS has. The real `trash` is at work, but on a disk
//! image: entries go to the Trash of their own disk, not to that of the user.

use std::path::Path;

use crate::grid::{GREEN, RED};
use crate::keys::*;
use crate::other_filesystem::OtherFilesystem;
use crate::session::Session;
use crate::world::{COLS, ROWS, World};

const USE_TRASH: &str = "[deletion]\nuse_trash = true\n";

/// Start the app in the directory `path`.
fn start_in(world: &World, path: &Path) -> Session {
    let mut command = world.command();
    command.current_dir(path);
    Session::start(command, ROWS, COLS)
}

#[test]
fn entries_go_to_the_trash_and_shift_deletes_them() {
    let disk = OtherFilesystem::new().unwrap();
    let root = Path::new(&disk.path);
    let uid = unsafe { libc::getuid() };
    let trash = root.join(format!(".Trashes/{uid}"));
    for name in ["a", "b", "c", "-v"] {
        std::fs::write(root.join(name), name).unwrap();
    }
    std::fs::create_dir(root.join("dir")).unwrap();
    std::fs::write(root.join("dir/inner"), "data").unwrap();
    let world = World::new(&[]);
    world.config(USE_TRASH);
    let mut sc = start_in(&world, root);

    sc.select("a");
    sc.press(F8);
    sc.expect("Move file to the Trash:");
    sc.expect("Finder can put back what is in the Trash.");
    sc.press_all(&[LEFT, ENTER]); // [ Cancel ]
    sc.expect_gone("Move file to the Trash:");
    assert!(root.join("a").exists());
    sc.press_all(&[F8, ENTER]);
    sc.expect_status("Moved a to the Trash", GREEN);
    assert!(!root.join("a").exists());
    assert_eq!(std::fs::read(trash.join("a")).unwrap(), b"a");

    sc.select("-v");
    sc.press(" ");
    sc.select("dir");
    sc.press_all(&[" ", F8]);
    sc.expect("Move 2 items to the Trash");
    sc.press(ENTER);
    sc.expect_status("Moved 2 items to the Trash", GREEN);
    assert!(trash.join("-v").exists() && trash.join("dir/inner").exists());

    sc.select("b");
    sc.press(SHIFT_F8);
    sc.expect("Delete file:");
    sc.expect("This cannot be undone.");
    sc.press(ENTER);
    sc.expect_status("Deleted b", GREEN);
    assert!(!root.join("b").exists() && !trash.join("b").exists());

    // What cannot go to the Trash stays, rather than being deleted.
    sc.select("c");
    sc.press(F8);
    std::fs::remove_file(root.join("c")).unwrap();
    sc.press(ENTER);
    sc.expect_status("Move to the Trash failed: ", RED);
    drop(sc);

    let mut sc = start_in(&world, &trash);
    sc.select("a");
    sc.press_all(&[F8, ENTER]);
    sc.expect_status("Move to the Trash failed: a is in the Trash already", RED);
    assert!(trash.join("a").exists());
}

#[test]
fn entry_that_cannot_be_moved_stays() {
    let world = World::new(&["a"]);
    world.config(USE_TRASH);
    world.dir.chmod("left", 0o555);
    let mut sc = world.start();
    sc.select("a");
    sc.press_all(&[F8, ENTER]);
    sc.expect_status("Move to the Trash failed: ", RED);
    world.dir.chmod("left", 0o755);
    assert!(world.exists("left/a"));
}

#[test]
fn trash_is_turned_on_in_the_settings() {
    let world = World::new(&["a"]);
    let mut sc = world.start();
    sc.select("a");
    sc.press(F8);
    sc.expect("Delete file:");
    sc.press_all(&[ESC, F9, UP]);
    sc.press_all(&[SHIFT_TAB, SHIFT_TAB, SHIFT_TAB]);
    sc.expect("[ ] F8 moves to the Trash");
    sc.press(" ");
    sc.expect("[x] F8 moves to the Trash");
    sc.press_all(&[DOWN, ENTER]);
    sc.expect_status("Settings saved", GREEN);
    sc.press(F8);
    sc.expect("Move file to the Trash:");
}
