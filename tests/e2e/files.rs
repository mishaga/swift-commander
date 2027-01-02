//! Creating, deleting, linking and editing the attributes of entries.

use std::os::unix::fs::{MetadataExt, PermissionsExt};

use crate::grid::{GREEN, RED};
use crate::keys::*;
use crate::world::World;

fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

fn mode(world: &World, name: &str) -> u32 {
    let meta = std::fs::metadata(world.dir.join(name)).unwrap();
    meta.permissions().mode() & 0o777
}

#[test]
fn directory_is_created() {
    let world = World::new(&["taken/"]);
    let mut sc = world.start();
    sc.press(F7);
    sc.expect("New directory in:");
    sc.type_text("taken");
    sc.press(ENTER);
    sc.expect("! Target already exists");
    sc.press_all(&["2", TAB, TAB, ENTER]);
    sc.expect_status("Created taken2", GREEN);
    sc.expect_selected("taken2");
    assert!(world.exists("left/taken2"));
    sc.press_all(&[F7, TAB, ENTER]); // [ Cancel ]
    sc.expect_gone("New directory in:");
    sc.press_all(&[F7, SHIFT_TAB]);
    assert!(sc.screen.shown.style_of("[ Create ]").reverse);
    sc.press_all(&[SHIFT_TAB, ENTER]); // [ Cancel ]
    sc.expect_gone("New directory in:");
}

#[test]
fn creating_in_a_vanished_directory_fails() {
    let world = World::new(&[]);
    let mut sc = world.start();
    std::fs::remove_dir(world.dir.join("left")).unwrap();
    sc.press_all(&[F7, "d", ENTER]);
    sc.expect_status("Create failed: No such file or directory", RED);
    sc.expect_gone("/left ");
    sc.expect("right"); // it is in the nearest directory still there

    let world = World::new(&[]);
    let mut sc = world.start();
    std::fs::remove_dir(world.dir.join("left")).unwrap();
    sc.press(&ctrl('t'));
    sc.press_all(&["f", ENTER]);
    sc.expect_status("Create failed: No such file or directory", RED);
}

#[test]
fn file_is_created_with_the_chosen_mode() {
    let world = World::new(&[]);
    let mut sc = world.start();
    sc.press(&ctrl('t'));
    sc.expect("New File");
    sc.type_text("made");
    sc.press(TAB);
    sc.press(ENTER);
    sc.expect("Select user");
    sc.press_all(&[ESC, TAB, TAB]); // to the permissions
    sc.press_all(&[RIGHT, RIGHT, " "]);
    sc.expect("0744");
    sc.press_all(&[TAB, TAB, ENTER]);
    sc.expect_status("Created made", GREEN);
    sc.expect_selected("made");
    assert_eq!(mode(&world, "left/made"), 0o744);

    sc.press(&ctrl('t'));
    sc.press_all(&[TAB, TAB, TAB, TAB]);
    sc.press(ENTER); // [ Cancel ]
    sc.expect_gone("New File");
}

#[test]
fn entries_are_deleted_after_confirmation() {
    let world = World::new(&["a", "b", "c", "dir/inner", "dir2/", "e"]);
    let mut sc = world.start();
    sc.press(F8); // ".." is not deletable
    sc.expect_gone("Delete");
    sc.select("a");
    sc.press(F8);
    sc.expect("Delete file:");
    sc.press_all(&[TAB, ENTER]); // [ Cancel ]
    sc.expect_gone("Delete file:");
    assert!(world.exists("left/a"));

    sc.press_all(&[F8, ENTER]);
    sc.expect_status("Deleted a", GREEN);
    sc.select("dir");
    sc.press(F8);
    sc.expect("This removes it and all its contents.");
    sc.press(ENTER);
    sc.expect_status("Deleted dir", GREEN);

    sc.select("b");
    sc.press_all(&[" ", " ", F8]);
    sc.expect("Delete 2 items");
    sc.expect("This cannot be undone.");
    sc.press_all(&[ESC, "*", "*", HOME, DOWN, " ", F8]);
    sc.expect("This removes them and all their contents.");
    sc.press(ENTER);
    sc.expect_status("Deleted 3 items", GREEN);
    assert!(!world.exists("left/b") && !world.exists("left/dir2"));
    assert!(world.exists("left/e"));
}

#[test]
fn failed_deletion_is_reported() {
    let world = World::new(&["a"]);
    let mut sc = world.start();
    sc.select("a");
    sc.press(F8);
    std::fs::remove_file(world.dir.join("left/a")).unwrap();
    sc.press(ENTER);
    sc.expect_status("Delete failed: a: No such file or directory", RED);
}

#[test]
fn links_are_created_in_the_other_panel() {
    let world = World::new(&["a", "dir/"]);
    let link = ctrl('l');
    let mut sc = world.start_two_panels();
    sc.press(&link); // ".." cannot be linked to
    sc.expect_gone("Link to");

    sc.select("a");
    sc.press(&link);
    sc.expect("Link to \"a\"");
    sc.press(ENTER);
    sc.expect_status("Linked a", GREEN);
    let target = std::fs::read_link(world.dir.join("right/a")).unwrap();
    assert!(target.is_absolute() && target.ends_with("left/a"));

    sc.press_all(&[&link, "2", TAB, RIGHT]);
    assert!(sc.screen.shown.style_of("[x] Hard link").reverse);
    sc.press_all(&[TAB, RIGHT, ENTER]);
    sc.expect_status("Linked a2", GREEN);
    let inode = |name: &str| std::fs::metadata(world.dir.join(name)).unwrap().ino();
    assert_eq!(inode("left/a"), inode("right/a2"));

    sc.press(&link);
    sc.press(ENTER);
    sc.expect("! Target already exists");
    sc.press(ESC);
    sc.expect_gone("Link to");

    sc.select("dir");
    sc.press_all(&[&link, TAB, " ", ENTER]);
    sc.expect("! Cannot hard-link a directory");
}

#[test]
fn failed_link_is_reported() {
    let world = World::new(&["a"]);
    let mut sc = world.start_two_panels();
    std::fs::remove_dir(world.dir.join("right")).unwrap();
    sc.select("a");
    sc.press_all(&[&ctrl('l'), ENTER]);
    sc.expect_status("Link failed: No such file or directory", RED);
}

#[test]
fn info_dialog_renames_and_changes_the_mode() {
    let world = World::new(&["a"]);
    world.dir.chmod("left/a", 0o644);
    let mut sc = world.start();
    sc.press(F2); // ".." has no info
    sc.expect_gone(" info");
    sc.select("a");
    sc.press(F2);
    sc.expect("0 bytes (0 B)");
    sc.press_all(&["2", TAB, TAB, " "]);
    sc.expect("Select group");
    sc.press_all(&[ESC, TAB, RIGHT, " ", TAB, TAB, ENTER]);
    sc.expect_status("Updated a2", GREEN);
    sc.expect_selected("a2");
    assert!(!world.exists("left/a"));
    assert_eq!(mode(&world, "left/a2"), 0o444);

    sc.press_all(&[F2, ESC]);
    sc.expect_gone("File info");
}

#[test]
fn info_dialog_is_titled_by_the_kind_of_the_entry() {
    let world = World::new(&["dir/", "file"]);
    world.dir.symlink("file", "left/to-file");
    world.dir.symlink("dir", "left/to-dir");
    world.dir.symlink("nowhere", "left/to-nothing");
    let mut sc = world.start();
    for (name, title) in [
        ("dir", "Directory info"),
        ("file", "File info"),
        ("to-file", "Link info"),
        ("to-dir", "Link info"),
        ("to-nothing", "Link info"),
    ] {
        sc.select(name);
        sc.press(F2);
        sc.expect(title);
        sc.press(ESC);
        sc.expect_gone(title);
    }
}

#[test]
fn failed_update_is_reported() {
    let world = World::new(&["a", "b"]);
    let mut sc = world.start();
    let change_mode = [TAB, TAB, TAB, " ", TAB, TAB, ENTER];
    for (name, keys) in [("a", &["2", ENTER][..]), ("b", &change_mode)] {
        sc.select(name);
        sc.press(F2);
        std::fs::remove_file(world.dir.join(&format!("left/{name}"))).unwrap();
        sc.press_all(keys);
        sc.expect_status("Update failed: No such file or directory", RED);
    }
}

#[test]
fn owner_change_needs_privileges() {
    if is_root() {
        return; // nothing is denied
    }
    let world = World::new(&["a"]);
    let mut sc = world.start();
    sc.select("a");
    // Picks the first listed user, which is never the one running the tests.
    sc.press_all(&[F2, TAB, " ", HOME, ENTER]);
    sc.press_all(&[TAB, TAB, TAB, TAB, ENTER]);
    sc.expect_status("Owner/group not changed: Operation not permitted", RED);

    sc.press(&ctrl('t'));
    sc.press_all(&["f", TAB, " ", HOME, ENTER]);
    sc.press_all(&[TAB, TAB, TAB, TAB, ENTER]);
    sc.expect_status("Owner/group not changed: Operation not permitted", RED);
    assert!(world.exists("left/f")); // created all the same
}

#[test]
fn renaming_a_link_leaves_its_target_alone() {
    let world = World::new(&["secret"]);
    world.dir.chmod("left/secret", 0o600);
    world.dir.symlink("secret", "left/link");
    let mut sc = world.start();
    sc.select("link");
    sc.press_all(&[F2, "2", ENTER]);
    sc.expect_status("Updated link2", GREEN);
    assert_eq!(mode(&world, "left/secret"), 0o600);
}

#[test]
fn letter_case_is_changed_by_renaming_and_moving() {
    let world = World::new(&["readme"]);
    let mut sc = world.start(); // one directory in both panels
    sc.select("readme");
    for (key, name, status) in [
        (F2, "README", "Updated README"),
        (F6, "Readme", "Moved to Readme"),
    ] {
        sc.press(key);
        for _ in 0..6 {
            sc.press(BACKSPACE);
        }
        sc.type_text(name);
        sc.press(ENTER);
        sc.expect_status(status, GREEN);
        let listed = std::fs::read_dir(world.dir.join("left")).unwrap();
        let names: Vec<_> = listed.map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, [name]);
    }
}

/// macOS filesystems do not allow such names.
#[cfg(target_os = "linux")]
#[test]
fn name_that_is_not_utf8_is_copied_renamed_and_deleted() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    let world = World::new(&[]);
    let (left, right) = (world.dir.join("left"), world.dir.join("right"));
    let name = |bytes: &[u8]| OsStr::from_bytes(bytes).to_os_string();
    let source = Path::new(&left).join(name(b"x\xef\xf0"));
    std::fs::write(&source, "data").unwrap();
    let mut sc = world.start_two_panels();
    sc.press(DOWN);
    sc.press_all(&[F5, ENTER]);
    sc.expect_status("Copied to x", GREEN);
    let copy = Path::new(&right).join(name(b"x\xef\xf0"));
    assert_eq!(std::fs::read_to_string(copy).unwrap(), "data");
    sc.press(F3);
    sc.expect("1  data");
    sc.press_all(&[ESC, F2, "2"]);
    sc.press_all(&[TAB; 5]);
    sc.press(ENTER);
    sc.expect_status("Updated x", GREEN);
    let renamed = Path::new(&left).join(name(b"x\xef\xf02"));
    assert!(renamed.exists() && !source.exists());
    sc.press_all(&[F8, ENTER]);
    sc.expect_status("Deleted x", GREEN);
    assert!(!renamed.exists());
}

#[test]
fn set_id_bits_survive_a_change_of_the_owner() {
    if !is_root() {
        return; // may not give files away
    }
    let world = World::new(&["a", "b"]);
    for name in ["left/a", "left/b"] {
        world.dir.chmod(name, 0o4755);
    }
    let mut sc = world.start();
    let change_owner = [F2, TAB, " ", HOME, ENTER];
    // Once with the mode left alone, and once with the last bit taken away.
    for (name, keys, mode) in [
        ("a", &[TAB, TAB, TAB, TAB, ENTER][..], 0o4755),
        ("b", &[TAB, TAB, " ", TAB, TAB, ENTER], 0o4355),
    ] {
        sc.select(name);
        sc.press_all(&change_owner);
        sc.press_all(keys);
        sc.expect_status("Updated", GREEN);
        let meta = std::fs::metadata(world.dir.join(&format!("left/{name}"))).unwrap();
        assert_ne!(meta.uid(), 0);
        assert_eq!(meta.mode() & 0o7777, mode, "{name}");
    }
}

#[test]
fn nothing_is_deleted_blindly() {
    let world = World::new(&["a"]);
    let mut sc = world.start();
    sc.select("a");
    sc.resize(5, 100);
    sc.press_all(&[F8, ENTER]);
    sc.resize(crate::world::ROWS, crate::world::COLS);
    sc.expect_selected("a");
    assert!(world.exists("left/a"));
}
