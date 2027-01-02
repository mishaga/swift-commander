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
fn file_cut_short_meanwhile_is_reported() {
    let world = World::new(&[]);
    world.dir.file("left/text", "x\n".repeat(400_000));
    let mut sc = view(&world, "text");
    world.dir.file("left/text", "x\n"); // most of what has been scanned is gone
    sc.press(END);
    sc.expect_status("Cannot read on: the file has become shorter", RED);
    sc.press(HOME);
    sc.expect(" line 1-38/");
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
fn search_follows_typing_and_arrows() {
    let world = World::new(&[]);
    world.dir.file("left/text", numbered(200));
    let mut sc = view(&world, "text");
    sc.press(F7);
    sc.expect("Search:");
    sc.expect(" line 1-37/"); // the bar takes a row above the status bar
    sc.expect("F10 Quit");
    sc.type_text("LINE-15");
    sc.expect(" line 15-");
    assert!(sc.screen.shown.style_of("line-15").reverse);
    for (key, position) in [
        (DOWN, " line 150-"),
        (DOWN, " line 151-"),
        (UP, " line 150-"),
        (UP, " line 15-"),
        ("7", " line 157-"),
        (LEFT, " line 157-"),
        (RIGHT, " line 157-"),
    ] {
        sc.press(key);
        sc.expect(position);
        sc.expect("Search:");
    }

    // The search stops at the ends of the file.
    sc.press(DOWN);
    sc.expect_status("No more matches below", YELLOW);
    sc.press(UP);
    sc.expect_status("No more matches above", YELLOW);
    sc.expect("Search:");
    assert_eq!(sc.screen.shown.style_of("Search:").colour, 0);

    sc.press("x");
    assert_eq!(sc.screen.shown.style_of("Search:").colour, RED);
    sc.expect(" line 157-");
    sc.press(BACKSPACE);
    assert_eq!(sc.screen.shown.style_of("Search:").colour, 0);

    // The match stays when the bar is closed.
    sc.press(ENTER);
    sc.expect_gone("Search:");
    sc.expect(" line 157-");
    assert!(sc.screen.shown.style_of("line-157").reverse);
}

#[test]
fn search_bar_gives_way_to_scrolling() {
    let world = World::new(&[]);
    world.dir.file("left/text", numbered(200));
    let mut sc = view(&world, "text");
    sc.press(&ctrl('s'));
    sc.expect("Search:");
    sc.press(DOWN); // nothing to look for yet
    sc.expect_gone("Search:");
    sc.expect(" line 2-39/");
    sc.press_all(&[F7, "5", PAGE_DOWN]);
    sc.expect_gone("Search:");
    sc.expect(" line 42-79/");
    sc.press_all(&[F7, ESC]);
    sc.expect_gone("Search:");
    sc.expect(" View "); // Esc closes the bar only

    sc.resize(6, 30);
    sc.press_all(&[F7, "\x1b[200~line-7\n\x1b[201~"]);
    sc.expect("Search: line-7");
    sc.expect(" 70  line-70");
}

#[test]
fn slash_opens_the_search_and_can_be_looked_for() {
    let world = World::new(&[]);
    world.dir.file("left/text", "one\ntwo/three\n");
    let mut sc = view(&world, "text");
    sc.press("/");
    sc.expect("Search:");
    sc.type_text("/th");
    sc.expect("Search: /th");
    assert!(sc.screen.shown.style_of("/three").reverse);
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
    sc.enter_archive("x.tar");
    sc.press_all(&[DOWN, F3]);
    sc.expect_status("Cannot view dir: it is a directory", YELLOW);
    sc.press_all(&[DOWN, F3]);
    sc.expect("/x.tar/note.txt");
    sc.expect("from the archive");
}

/// A file in which it takes a while to get anywhere. It is sparse, so it takes no room,
/// and has lines only at its start: those without an end are slow to draw.
fn endless(world: &World) {
    let path = world.dir.file("left/endless", "x\n".repeat(100));
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_len(1 << 36).unwrap();
}

#[test]
fn going_to_the_end_shows_progress_and_can_be_cancelled() {
    let world = World::new(&[]);
    endless(&world);
    let mut sc = view(&world, "endless");
    sc.press(END);
    sc.expect(" Reading ");
    sc.press(END); // asks for the same
    sc.expect(" of 64.0 GB");
    sc.press(ESC);
    sc.expect_status("Reading cancelled", YELLOW);
    sc.expect(" View ");
    // Another key does not wait.
    sc.press(END);
    sc.expect(" Reading ");
    sc.press("w");
    sc.expect("W Unwrap");
    sc.expect_gone(" Reading ");
}

#[test]
fn search_goes_on_while_typing_and_can_be_cancelled() {
    let world = World::new(&[]);
    endless(&world);
    let mut sc = view(&world, "endless");
    sc.press(F7);
    sc.press("a");
    sc.expect(" Searching ");
    sc.press("b");
    sc.expect("Search: ab");
    sc.expect(" Searching ");
    sc.press(ESC);
    sc.expect_status("Search cancelled", YELLOW);
    sc.expect("Search: ab");
    sc.press(DOWN); // tries again
    sc.expect(" Searching ");
    sc.press("\x1b[200~cd\x1b[201~");
    sc.expect("Search: abcd");
    sc.press(ENTER);
    sc.expect_status("Search cancelled", YELLOW);
    sc.signal(libc::SIGTERM);
    assert_eq!(sc.wait_for_exit().code(), Some(128 + libc::SIGTERM));
}
