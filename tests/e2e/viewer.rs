//! F3: the file viewer.

use crate::grid::{RED, YELLOW};
use crate::keys::*;
use crate::session::Session;
use crate::temp_dir::TempDir;
use crate::world::World;

fn view(world: &World, name: &str) -> Session {
    let mut sc = world.start();
    sc.select(name);
    sc.press(F3);
    sc.expect(" View ");
    sc
}

fn numbered(count: usize) -> String {
    (1..=count).map(|i| format!("line-{i}\n")).collect()
}

#[test]
fn file_is_scrolled() {
    let world = World::new(&[]);
    world.dir.file("left/text", numbered(100));
    let mut sc = view(&world, "text");
    for (key, position) in [
        (DOWN, " line 2-39/"),
        (UP, " line 1-38/"),
        (PAGE_DOWN, " line 39-76/"),
        (PAGE_UP, " line 1-38/"),
        (END, " line 64-101/101  100%"),
        (HOME, " line 1-38/101 "),
        (F12, " line 1-38/101 "),
    ] {
        sc.press(key);
        sc.expect(position);
    }
    sc.press(F10);
    sc.expect_gone(" View ");
}

#[test]
fn long_lines_scroll_sideways_or_wrap() {
    let world = World::new(&[]);
    let line = format!("start{}end", "-".repeat(160));
    world.dir.file("left/text", &line);
    let mut sc = view(&world, "text");
    sc.expect_gone("end");
    sc.press(RIGHT);
    sc.expect("col 2");
    sc.press(LEFT);
    sc.expect_gone("col 2");
    sc.press("w");
    sc.expect("W Unwrap");
    sc.expect("end");
    sc.press("W");
    sc.expect("W Wrap");
}

#[test]
fn unfinished_scan_is_marked() {
    let world = World::new(&[]);
    world.dir.file("left/text", "x\n".repeat(400_000));
    let mut sc = view(&world, "text");
    sc.expect("+  0%");
    sc.press(END);
    sc.expect("/400001  100%");
}

#[test]
fn huge_line_is_read_in_pieces() {
    let world = World::new(&[]);
    world.dir.file("left/text", "x".repeat(4_000_000) + "end");
    let mut sc = view(&world, "text");
    sc.expect(" line 1-1/1+ ");
    sc.press(END);
    sc.expect(" line 1-1/1  100%");
    sc.press("w");
    sc.press(END);
    sc.expect("xend");
}

#[test]
fn search_highlights_the_match() {
    let world = World::new(&[]);
    world.dir.file("left/text", numbered(200));
    let mut sc = view(&world, "text");
    sc.press(F7);
    sc.expect("Find:");
    sc.type_text("LINE-150");
    sc.press(ENTER);
    sc.expect(" line 150-");
    assert!(sc.screen.shown.style_of("line-150").reverse);

    // The last query is offered again; with no other match it says so.
    sc.press(F7);
    sc.expect("LINE-150");
    sc.press(ENTER);
    sc.expect_status("Not found: LINE-150", YELLOW);

    sc.press(F7);
    for _ in 0..3 {
        sc.press(BACKSPACE);
    }
    sc.type_text("77");
    sc.press_all(&[TAB, ENTER]); // [ Prev ]
    sc.expect(" line 77-");

    sc.press_all(&[F7, TAB, TAB]);
    assert!(sc.screen.shown.style_of("[ Next ]").reverse);
    sc.press(TAB);
    assert!(sc.screen.shown.style_of("[ Close ]").reverse);
    sc.press(ENTER);
    sc.expect_gone("Find:");
}

#[test]
fn viewer_has_its_own_help() {
    let world = World::new(&["text"]);
    let mut sc = view(&world, "text");
    sc.press(F1);
    sc.expect("File viewer help");
    sc.press(UP);
    sc.expect("File viewer help");
    sc.press(F1);
    sc.expect_gone("File viewer help");
}

#[test]
fn only_readable_files_open() {
    let world = World::new(&["dir/", "locked"]);
    world.dir.symlink("dir", "left/link");
    let mut sc = world.start();
    sc.press(F3); // on ".."
    sc.expect_status("Cannot view ..: it is a directory", YELLOW);
    for name in ["dir", "link"] {
        sc.select(name);
        sc.press(F3);
        sc.expect_status(&format!("Cannot view {name}: it is a directory"), YELLOW);
    }
    if !is_root() {
        world.dir.chmod("left/locked", 0);
        sc.select("locked");
        sc.press(F3);
        sc.expect_status("Cannot view locked: Permission denied", RED);
    }
    assert!(!sc.screen.shown.contains(" View "));
}

fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

#[test]
fn file_inside_an_archive_is_viewed() {
    let world = World::new(&[]);
    let input = TempDir::new();
    input.file("note.txt", "from the archive");
    input.dir("dir");
    world.tool(
        "tar",
        &["-cf", "x.tar", "-C", &input.path(), "dir", "note.txt"],
    );
    let mut sc = world.start();
    sc.select("x.tar");
    sc.press_all(&[ENTER, DOWN, F3]);
    sc.expect_status("Cannot view dir: it is a directory", YELLOW);
    sc.press_all(&[DOWN, F3]);
    sc.expect("/x.tar/note.txt");
    sc.expect("from the archive");
}
