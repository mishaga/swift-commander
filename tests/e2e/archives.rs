//! Browsing archives, extracting from them, and what they refuse.

use crate::grid::{GREEN, RED, YELLOW};
use crate::keys::*;
use crate::session::Session;
use crate::world::{COLS, ROWS, World};

fn world_with_archive() -> World {
    let world = World::new(&["in/sub/"]);
    world.dir.file("left/in/a.txt", "A");
    world.dir.file("left/in/b.txt", "B");
    world.dir.file("left/in/sub/c.txt", "C");
    world.tool(
        "tar",
        &["-czf", "x.tgz", "-C", "in", "a.txt", "b.txt", "sub"],
    );
    world
}

fn enter_archive(world: &World) -> Session {
    let mut sc = world.start_two_panels();
    sc.select("x.tgz");
    sc.press(ENTER);
    sc.expect_left("/x.tgz ");
    sc
}

#[test]
fn entries_are_extracted_to_the_other_panel() {
    let world = world_with_archive();
    let mut sc = enter_archive(&world);
    sc.select("a.txt");
    sc.press(F5);
    sc.expect("Extract file \"a.txt\"");
    sc.press_all(&["2", ENTER]);
    sc.expect_status("Extracted to a.txt2", GREEN);
    sc.expect_right("a.txt2");
    assert_eq!(world.read("right/a.txt2"), "A");

    sc.press_all(&["*", F5]);
    sc.expect("Extract 3 items");
    sc.press(ENTER);
    sc.expect_status("Extracted 3 items", GREEN);
    assert_eq!(world.read("right/sub/c.txt"), "C");
}

#[test]
fn failed_extraction_is_reported() {
    let world = world_with_archive();
    let mut sc = enter_archive(&world);
    sc.select("a.txt");
    std::fs::remove_dir(world.dir.join("tmp")).unwrap();
    world.dir.file("tmp", ""); // no temporary directory can be made in a file
    sc.press_all(&[F5, ENTER]);
    sc.expect_status("Extract failed: cannot create a temporary directory", RED);
}

#[test]
fn nothing_is_changed_inside_an_archive() {
    let world = world_with_archive();
    let mut sc = enter_archive(&world);
    sc.select("a.txt");
    for (key, message) in [
        (F2, "Cannot edit inside an archive"),
        (F4, "Cannot edit inside an archive"),
        (F6, "Cannot move from an archive"),
        (F7, "Cannot create inside an archive"),
        (F8, "Cannot delete inside an archive"),
        (&ctrl('t'), "Cannot create inside an archive"),
        (&ctrl('l'), "Cannot link to a file inside an archive"),
    ] {
        sc.press(key);
        sc.expect_status(message, YELLOW);
    }
    sc.press(TAB);
    for (key, message) in [
        (F5, "Cannot copy into an archive"),
        (F6, "Cannot move into an archive"),
        (&ctrl('l'), "Cannot create a link inside an archive"),
    ] {
        sc.press(key);
        sc.expect_status(message, YELLOW);
    }
}

#[test]
fn leaving_an_archive_returns_to_its_file() {
    let world = world_with_archive();
    let mut sc = enter_archive(&world);
    sc.press(ENTER);
    sc.expect_selected("x.tgz");
    sc.press(ENTER);
    sc.command("cd in");
    sc.expect_left("/left/in ");
}

#[test]
fn missing_tool_is_named() {
    let world = World::new(&["a.zip", "b.tar", "c.rar", "d.txt"]);
    let mut command = world.command();
    command.env("PATH", world.dir.join("bin"));
    let mut sc = Session::start(command, ROWS, COLS);
    for (name, tool) in [("a.zip", "unzip"), ("b.tar", "tar"), ("c.rar", "bsdtar")] {
        sc.select(name);
        sc.press(ENTER);
        sc.expect_status(
            &format!("Cannot open {name}: {tool} is not installed"),
            YELLOW,
        );
    }
}

#[test]
fn tools_are_found_without_a_path_variable() {
    let world = world_with_archive();
    let mut command = world.command();
    command.env_remove("PATH");
    let mut sc = Session::start(command, ROWS, COLS);
    sc.select("x.tgz");
    sc.press(ENTER);
    sc.expect_left("a.txt");
}

#[test]
fn unusual_unzip_listings_are_tolerated() {
    let world = World::new(&["empty.zip", "odd.zip"]);
    world.program(
        "unzip",
        "case \"$2\" in *empty.zip) echo nothing; exit 0;; esac
cat <<'END'
  Length      Date    Time    Name
---------  ---------- -----   ----
        5  2026-08-12 16:31   good.txt
short
        0  2026-08-12 16:31     \n      bad  2026-08-12 16:31   unsized
---------                     -------
        5                     2 files
END",
    );
    let mut sc = world.start();
    sc.select("empty.zip");
    sc.press(ENTER);
    sc.expect_status("Cannot read empty.zip", YELLOW);
    sc.select("odd.zip");
    sc.press(ENTER);
    sc.expect_left("good.txt");
    sc.expect_left("unsized");
    sc.expect_gone("files");
}
