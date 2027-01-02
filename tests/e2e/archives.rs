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
    sc.enter_archive("x.tgz");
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
    sc.press(F3);
    sc.expect_status("cannot create a temporary directory", RED);
    // Extraction does not need that one.
    sc.press_all(&[F5, ENTER]);
    sc.expect_status("Extracted to a.txt", GREEN);

    std::fs::remove_dir_all(world.dir.join("right")).unwrap();
    sc.press_all(&[F5, "2", ENTER]);
    sc.expect_status(
        "Extract failed: cannot write into right: No such file or directory",
        RED,
    );
}

#[test]
fn reason_of_a_failed_extraction_is_told() {
    let world = world_with_archive();
    // More than a pipe holds, which must not hold up the tool.
    world.program(
        "tar",
        r#"case "$1" in
            -xf) head -c 200000 /dev/zero >&2
                echo "tar: a.txt: Cannot write: No space left on device" >&2; exit 2;;
        esac
        PATH=/usr/bin:/bin exec tar "$@""#,
    );
    let mut sc = enter_archive(&world);
    sc.select("a.txt");
    sc.press_all(&[F5, ENTER]);
    sc.expect_status(
        "Extract failed: could not extract a.txt: No space left on device",
        RED,
    );
    assert!(world.is_empty("right"));
}

#[test]
fn archive_inside_an_archive_is_not_entered_silently() {
    let world = world_with_archive();
    world.tool("tar", &["-cf", "outer.tar", "x.tgz"]);
    let mut sc = world.start_two_panels();
    sc.enter_archive("outer.tar");
    sc.select("x.tgz");
    sc.press(ENTER);
    sc.expect_status(
        "Cannot open x.tgz inside an archive, extract it first",
        YELLOW,
    );
}

#[test]
fn changed_archive_is_read_again() {
    let world = world_with_archive();
    let mut sc = world.start_two_panels();
    // The same archive in both panels.
    sc.press(TAB);
    sc.command("cd ../left");
    sc.select("x.tgz");
    sc.press(ENTER);
    sc.expect_right("/x.tgz ");
    sc.press(TAB);
    sc.enter_archive("x.tgz");
    sc.select("sub");
    sc.press(ENTER);
    sc.expect_left("/x.tgz/sub ");

    world.dir.file("left/in/sub/new.txt", "N");
    world.dir.file("left/in/top.txt", "T");
    let pack = |names: &[&str]| {
        world.tool("tar", &[&["-czf", "x.tgz", "-C", "in"], names].concat());
    };
    pack(&["a.txt", "sub", "top.txt"]);
    sc.press(&ctrl('r'));
    sc.expect_left("new.txt");
    sc.expect_right("top.txt");

    pack(&["a.txt"]); // the directory shown is gone
    sc.press(&ctrl('r'));
    sc.expect_left("/x.tgz ");
    sc.expect_left("a.txt");

    world.dir.file("left/x.tgz", "garbage");
    sc.press(&ctrl('r'));
    sc.expect_status("Cannot read x.tgz", YELLOW);
    sc.expect_left("/left ");
    sc.expect_right("/left ");
    sc.expect_selected("x.tgz");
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
    sc.enter_archive("x.tgz");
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
    let world = World::new(&["odd.zip"]);
    world.dir.file("left/empty.zip", "garbage"); // for the other tools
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

#[test]
fn encrypted_member_is_refused_instead_of_asking() {
    let world = World::new(&[]);
    world.dir.file("left/secret", "x");
    world.tool("zip", &["-q", "-P", "pw", "x.zip", "secret"]);
    let mut sc = world.start_two_panels();
    sc.enter_archive("x.zip");
    sc.press_all(&[DOWN, F3]);
    sc.expect_status("secret is password-protected", RED);
    sc.press_all(&[F5, ENTER]);
    sc.expect_status("Extract failed: secret is password-protected", RED);
}

#[test]
fn cyrillic_names_in_a_zip_are_shown_and_extracted() {
    let world = World::new(&[]);
    world.dir.file("left/привет.txt", "x");
    world.tool("zip", &["-q", "x.zip", "привет.txt"]);
    let mut command = world.command();
    command.env("LANG", "C.UTF-8").env("LC_ALL", "C.UTF-8");
    let mut sc = Session::start(command, ROWS, COLS);
    sc.select("x.zip");
    sc.press(ENTER);
    sc.expect_left("привет.txt");
    sc.press_all(&[TAB, DOWN]);
    sc.command("mkdir out");
    sc.command("cd out");
    sc.press_all(&[TAB, DOWN, F5, ENTER]);
    sc.expect_status("Extracted to привет.txt", GREEN);
}

#[test]
fn compressed_file_is_entered_and_extracted() {
    let world = World::new(&[]);
    world.dir.file("left/note.txt", "data");
    world.tool("gzip", &["note.txt"]);
    let mut sc = world.start_two_panels();
    sc.enter_archive("note.txt.gz");
    sc.press_all(&[DOWN]);
    sc.expect_selected("?"); // its size is not known
    sc.press(F3);
    sc.expect("1  data");
    sc.press_all(&[ESC, F5, ENTER]);
    sc.expect_status("Extracted to note.txt", GREEN);
    assert_eq!(world.read("right/note.txt"), "data");
}

#[test]
fn extraction_shows_progress_and_can_be_cancelled() {
    let world = World::new(&["x.gz"]);
    // Gives a little and then takes forever.
    world.program("gzip", "echo data; sleep 1000");
    let mut sc = world.start_two_panels();
    sc.enter_archive("x.gz");
    sc.press_all(&[DOWN, F5, ENTER]);
    sc.expect("Extracting");
    sc.expect("5 B");
    sc.press(ESC);
    sc.expect_status("Extract cancelled", YELLOW);
    assert!(!world.exists("right/x"));
    assert!(world.is_empty("right") && world.is_empty("tmp"));
}

#[test]
fn unpacking_for_the_viewer_can_be_cancelled() {
    let world = World::new(&["x.gz"]);
    world.program("gzip", "echo data; sleep 1000");
    let mut sc = world.start();
    sc.enter_archive("x.gz");
    sc.press_all(&[DOWN, F3]);
    sc.expect("Unpacking");
    sc.expect("5 B");
    assert!(!world.is_empty("tmp"));
    sc.press(ESC);
    sc.expect_status("View cancelled", YELLOW);
    assert!(world.is_empty("tmp"));
}

#[test]
fn viewed_member_leaves_no_temporary_file() {
    let world = world_with_archive();
    let mut sc = enter_archive(&world);
    sc.select("a.txt");
    sc.press(F3);
    sc.expect("1  A");
    sc.expect("x.tgz/a.txt");
    assert!(world.is_empty("tmp"));
}

#[test]
fn permissions_and_dates_of_members_are_shown() {
    let world = World::new(&["old", "program"]);
    world.dir.chmod("left/program", 0o755);
    world.tool("touch", &["-t", "201908121631", "old"]);
    world.tool("ln", &["-s", "old", "soft"]);
    world.tool("zip", &["-qy", "x.zip", "old", "program", "soft"]);
    world.tool("tar", &["-cf", "x.tar", "old", "program", "soft"]);
    let mut sc = world.start();
    sc.press(&ctrl('6'));
    for archive in ["x.zip", "x.tar"] {
        sc.enter_archive(archive);
        sc.expect_left("-rwxr-xr-x");
        sc.expect_left("2019-08-12 ");
        sc.expect_left("@ lrwx");
        sc.press(BACKSPACE);
    }
    sc.enter_archive("x.tar");
    sc.select("soft");
    sc.expect(" → old");
}

#[test]
fn opening_shows_progress_and_can_be_cancelled() {
    let world = World::new(&["x.tar"]);
    let pid = world.dir.join("pid");
    let line = "-rw-r--r-- 1/1 5 2026-08-12 16:31 a";
    world.program(
        "tar",
        &format!("echo $$ > '{pid}'; echo '{line}'; echo '{line}b'; sleep 1000"),
    );
    let mut sc = world.start();
    sc.select("x.tar");
    sc.press(ENTER);
    sc.expect(" Opening ");
    sc.expect("2 entries found");
    sc.press(ESC);
    sc.expect_status("Opening cancelled", YELLOW);
    sc.expect_selected("x.tar");
    let pid: libc::pid_t = world.read("pid").trim().parse().unwrap();
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0);
}

#[test]
fn enter_cancels_after_a_pause() {
    let world = World::new(&["x.gz"]);
    world.program("gzip", "echo data; sleep 1000");
    let mut sc = world.start_two_panels();
    sc.enter_archive("x.gz");
    sc.press_all(&[DOWN, F5]);
    sc.press(&ENTER.repeat(3));
    sc.expect("Extracting");
    sc.press(ENTER);
    sc.expect("[ Cancel ]");
    let pressed = std::time::Instant::now();
    sc.wait_until("pause", |_| pressed.elapsed().as_millis() > 600);
    sc.press(ENTER);
    sc.expect_status("Extract cancelled", YELLOW);
}

/// An archive with files whose names differ only in case, whatever disk the tests run on.
fn world_with_twins() -> World {
    let world = World::new(&["one/d/", "two/d/"]);
    for (name, content) in [
        ("one/README", "big"),
        ("two/readme", "small"),
        ("one/d/A", "big"),
        ("two/d/a", "small"),
    ] {
        world.dir.file(&format!("left/{name}"), content);
    }
    let args = ["-cf", "x.tar", "-C", "one", "README", "d", "-C", "../two"];
    world.tool("tar", &[&args[..], &["readme", "d"]].concat());
    world
}

#[test]
fn names_that_differ_in_case_are_not_lost_silently() {
    let world = world_with_twins();
    world.dir.file("tmp/case", "");
    let ignores_case = world.exists("tmp/CASE");
    let mut sc = world.start_two_panels();
    sc.enter_archive("x.tar");
    sc.press_all(&["*", F5, ENTER]);
    if !ignores_case {
        sc.expect_status("Extracted 3 items", GREEN);
        assert_eq!(world.read("right/README"), "big");
        assert_eq!(world.read("right/readme"), "small");
        return;
    }
    sc.expect_status(
        "README and readme differ only in case, extract them one by one",
        RED,
    );
    assert!(world.is_empty("right"));

    sc.press("*"); // unmark
    sc.select("d");
    sc.press_all(&[F5, ENTER]);
    sc.expect_status(
        "Extracted to d, but A was lost to a, the disk ignores case",
        YELLOW,
    );

    // One by one it works, under another name.
    sc.press_all(&[END, F5, "2", ENTER]);
    sc.expect_status("Extracted to readme2", GREEN);
    assert_eq!(world.read("right/readme2"), "small");
}
