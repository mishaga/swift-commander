//! Moving around, marking, searching, and what the panels show.

use crate::grid::{BLUE, GREEN, PURPLE, RED, YELLOW};
use crate::keys::*;
#[cfg(target_os = "macos")]
use crate::other_filesystem::OtherFilesystem;
use crate::session::Session;
use crate::world::{COLS, ROWS, World, is_root};

#[test]
fn cursor_moves_and_pages() {
    let names: Vec<String> = (10..80).map(|i| format!("f{i}")).collect();
    let world = World::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let mut sc = world.start();
    for (key, name) in [
        (DOWN, "f10"),
        (DOWN, "f11"),
        (UP, "f10"),
        (PAGE_DOWN, "f46"), // 36 rows fit
        (PAGE_DOWN, "f79"),
        (PAGE_UP, "f43"),
        (END, "f79"),
        (HOME, ".."),
    ] {
        sc.press(key);
        sc.expect_selected(name);
    }
}

#[test]
fn tab_switches_the_active_panel() {
    let world = World::new(&["a", "b"]);
    let mut sc = world.start();
    sc.press(DOWN);
    sc.press(TAB);
    sc.expect_selected("..");
    sc.press_all(&[DOWN, DOWN]);
    sc.expect_selected("b");
    assert!(sc.screen.shown.half(true).entry_style("a").underline);
    sc.press(TAB);
    sc.expect_selected("a");
}

#[test]
fn directories_are_entered_and_left() {
    let world = World::new(&["sub/inner", "z"]);
    let mut sc = world.start();
    sc.select("sub");
    sc.press(ENTER);
    sc.expect_left("/left/sub ");
    sc.expect_left("inner");
    sc.press(BACKSPACE);
    sc.expect_selected("sub");
}

#[test]
fn entries_are_coloured_by_kind() {
    let world = World::new(&["archive.zip", "plain", "run", "target"]);
    world.dir.chmod("left/run", 0o755);
    world.dir.symlink("target", "left/good");
    world.dir.symlink("nowhere", "left/broken");
    let mut sc = world.start();
    for (name, colour) in [
        ("archive.zip", PURPLE),
        ("broken", RED),
        ("good", BLUE),
        ("plain", 0),
        ("run", GREEN),
    ] {
        assert_eq!(sc.screen.shown.entry_style(name).colour, colour, "{name}");
    }
    sc.select("good");
    assert!(sc.screen.shown.status().contains("→ target"));
}

#[test]
fn columns_are_toggled() {
    let world = World::new(&["a"]);
    world.dir.file("left/big", vec![0u8; 4096]);
    let mut sc = world.start();
    for (digit, column, shown) in [
        ('1', "Permission", true),
        ('2', "Owner", true),
        ('3', "Group", true),
        ('4', "Size", true),
        ('5', "Created", false),
        ('6', "Modified", false),
    ] {
        for expected in [!shown, shown] {
            sc.press(&ctrl(digit));
            assert_eq!(sc.screen.shown.contains(column), expected, "{column}");
        }
    }
    sc.expect("4.0K");
    sc.press(&ctrl('h'));
    sc.expect("4096");
}

#[test]
fn long_names_are_readable_on_a_narrow_screen() {
    let name = "a-name-that-is-longer-than-the-column-it-is-in.txt";
    let longer = format!("b{}c", "-very".repeat(13));
    let world = World::new(&[name, &longer]);
    world.dir.symlink(name, "left/link");
    let mut sc = Session::start(world.command(), 24, 80);
    sc.expect("Permission");
    assert!(!sc.screen.shown.contains("Group"));
    sc.press(DOWN);
    sc.expect_left("a-name-that-is-long");
    let status = sc.screen.shown.status();
    assert!(status.contains(name) && status.contains("F10 Quit"));
    sc.press(DOWN);
    let status = sc.screen.shown.status(); // the keys give way
    assert!(status.contains(&longer) && !status.contains("F10 Quit"));
    sc.press(DOWN);
    assert!(sc.screen.shown.status().starts_with(" → a-name"));

    sc.press_all(&[&ctrl('3'), &ctrl('3')]); // off and on again
    sc.expect_status("No room for the column Group", YELLOW);
}

#[test]
fn only_changed_rows_are_sent() {
    let world = World::new(&["a", "b"]);
    let mut sc = world.start();
    let from = sc.screen.raw.len();
    let before = sc.screen.frames;
    sc.send(DOWN);
    sc.expect_selected("a");
    assert!(sc.screen.frames > before);
    let raw = String::from_utf8_lossy(&sc.screen.raw[from..]).into_owned();
    // From its start up to the whole frame the test has asked for.
    let (_, frame) = raw.split_once("\x1b[0m\x1b[1;1H").unwrap();
    let (frame, _) = frame.split_once("\x1b[?25l").unwrap();
    assert!(
        frame.contains("\x1b[4;1H") && frame.len() < 1500,
        "{frame:?}"
    );
}

#[test]
fn output_of_others_is_cleared_by_a_refresh() {
    let world = World::new(&["a"]);
    let mut sc = world.start();
    for open in [None, Some(F7), Some(F1)] {
        if let Some(key) = open {
            sc.press(key);
        }
        sc.screen.scribble("WALL");
        sc.screen.changing_until = usize::MAX;
        assert!(sc.screen.shown.contains("WALL"));
        sc.send(&ctrl('r'));
        sc.expect_gone("WALL");
        sc.press(ESC);
        sc.screen.changing_until = sc.screen.frames;
    }
}

#[test]
fn selection_and_free_space_are_summed_up() {
    let world = World::new(&["dir/"]);
    world.dir.file("left/dir/file", [0; 1024]);
    world.dir.file("left/a", [0; 1024]);
    world.dir.file("left/b", [0; 2048]);
    world.dir.symlink("a", "left/link");
    world.tool("tar", &["-cf", "x.tar", "a"]);
    let mut sc = world.start();
    for left in [true, false] {
        assert!(sc.screen.shown.half(left).contains("B free ─┘"));
    }
    sc.press_all(&[DOWN, " "]);
    sc.expect_left("─ 1 selected ─");
    sc.press_all(&[" ", " ", " "]);
    sc.expect_left("─ 4 selected: 3.0 KB + 1 dir ─");
    sc.press(F3);
    sc.expect_status("4 items: 4.0 KB in 3 files", GREEN);
    sc.expect_left("─ 4 selected: 4.0 KB ─");
    sc.expect_right("B free ─┘");
    assert!(!sc.screen.shown.half(false).contains("selected"));
    // Nothing can be written into an archive.
    sc.enter_archive("x.tar");
    assert!(!sc.screen.shown.half(true).contains("free"));
    assert!(!sc.screen.shown.half(true).contains("selected"));
}

#[test]
fn directories_are_counted() {
    let world = World::new(&["empty/", "small/", "zero"]);
    world.dir.file("left/small/file", [0; 1234]);
    world.dir.file("left/big/deep/file", [0; 45678]);
    world.dir.file("left/file", [0; 1000]);
    let mut sc = world.start();
    let row = |sc: &Session, name: &str| {
        let shown = sc.screen.shown.half(true).text();
        let mut rows = shown.lines().map(str::to_string);
        rows.find(|row| row.contains(name)).unwrap()
    };
    sc.press(&ctrl('h'));
    assert!(row(&sc, " small").contains(" - "));

    sc.select("small");
    sc.press(F3);
    sc.expect_status("small: 1.2 KB in 1 file", GREEN);
    assert!(row(&sc, " small").contains(" 1234 "));
    assert!(row(&sc, " big").contains(" - "));

    sc.press_all(&["*", F3]);
    sc.expect_status("5 items: 46.8 KB in 4 files", GREEN);
    assert!(row(&sc, " big").contains(" 45678 "));
    assert!(row(&sc, " empty").contains(" 0 "));
    sc.press("*");

    // By size, the largest first; deleting one does not take the other sizes away.
    sc.press_all(&[&ctrl('o'), DOWN, DOWN, DOWN, DOWN, ENTER]);
    sc.press_all(&[HOME, DOWN]);
    sc.expect_selected("big");
    sc.press_all(&[F8, ENTER]);
    sc.expect_status("Deleted big", GREEN);
    sc.expect_selected("small");
    assert!(row(&sc, " small").contains(" 1234 "));

    world.dir.file("left/small/more", "1");
    sc.press(&ctrl('r'));
    assert!(row(&sc, " small").contains(" - "));
}

#[test]
fn incomplete_size_is_told_but_not_shown_in_the_panel() {
    if is_root() {
        return;
    }
    let world = World::new(&["dir/locked/"]);
    world.dir.file("left/dir/file", "123");
    world.dir.chmod("left/dir/locked", 0);
    let mut sc = world.start();
    sc.press_all(&[DOWN, F3]);
    sc.expect_status(
        "dir: at least 3 B in 1 file, 1 entry cannot be read",
        YELLOW,
    );
    world.dir.chmod("left/dir/locked", 0o755);
    sc.press(F3);
    sc.expect_status("dir: 3 B in 1 file", GREEN);
}

#[cfg(target_os = "macos")]
#[test]
fn disk_mounted_in_a_directory_is_not_counted() {
    let world = World::new(&[]);
    world.dir.file("left/dir/file", "123");
    let disk = OtherFilesystem::mounted_at(world.dir.dir("left/dir/disk"));
    std::fs::write(format!("{}/other", disk.path), "on the disk").unwrap();
    let mut sc = world.start();
    sc.press_all(&[DOWN, F3]);
    sc.expect_status("dir: 3 B in 1 file", GREEN);
}

#[test]
fn directories_of_an_archive_are_counted() {
    let world = World::new(&[]);
    world.dir.file("left/sub/deep/file", "12345");
    world.tool("tar", &["-cf", "x.tar", "sub"]);
    let mut sc = world.start();
    sc.enter_archive("x.tar");
    sc.press_all(&[DOWN, F3]);
    sc.expect_status("sub: 5 B in 1 file", GREEN);
}

#[test]
fn marks_are_shown_and_limit_single_entry_commands() {
    let world = World::new(&["a1", "b1", "c1"]);
    let mut sc = world.start();
    sc.press_all(&[DOWN, " ", INSERT]);
    sc.expect_selected("c1");
    for (name, colour) in [("a1", YELLOW), ("b1", YELLOW), ("c1", 0)] {
        assert_eq!(sc.screen.shown.entry_style(name).colour, colour, "{name}");
    }
    for (key, name) in [(F2, "F2"), (F4, "F4"), (&ctrl('l'), "Ctrl+L")] {
        sc.press(key);
        let message = format!("{name} works on one entry only, 2 are selected");
        sc.expect_status(&message, YELLOW);
    }
    sc.press("*");
    assert_eq!(sc.screen.shown.entry_style("a1").colour, 0);
    assert_eq!(sc.screen.shown.entry_style("c1").colour, YELLOW);
    sc.press_all(&[SHIFT_UP, SHIFT_DOWN]);
    assert_eq!(sc.screen.shown.entry_style("b1").colour, YELLOW);
    assert_eq!(sc.screen.shown.entry_style("c1").colour, 0);
}

#[test]
fn entries_are_marked_by_mask() {
    let world = World::new(&["a.jpg", "b.PNG", "c.txt", "sub.jpg/inner", "мои\u{306}.doc"]);
    let mut sc = world.start();
    let colours = |sc: &Session, names: [&str; 4]| {
        names.map(|name| sc.screen.shown.entry_style(name).colour == YELLOW)
    };
    let names = ["a.jpg", "b.PNG", "c.txt", "sub.jpg"];

    sc.press("\x07"); // as terminals without the newer protocols send Ctrl+G
    sc.expect("Select by Mask");
    sc.press(ENTER);
    sc.expect("Enter a mask");
    sc.press(&pasted("*.jpg;*.png"));
    sc.press(ENTER);
    sc.expect_status("Selected 2 entries", GREEN);
    assert_eq!(colours(&sc, names), [true, true, false, false]);

    // The mask is still there; this time for directories too.
    sc.press_all(&[&ctrl('g'), TAB, " ", ENTER]);
    sc.expect_status("Selected 1 entry", GREEN);
    assert_eq!(colours(&sc, names), [true, true, false, true]);
    sc.press_all(&[&ctrl('g'), ENTER]);
    sc.expect_status("What matches *.jpg;*.png is already selected", YELLOW);

    sc.press_all(&[&ctrl('g'), SHIFT_TAB, ENTER]);
    sc.expect_status("Deselected 3 entries", GREEN);
    assert_eq!(colours(&sc, names), [false; 4]);

    sc.press_all(&[&ctrl('g'), TAB, " ", SHIFT_TAB]);
    sc.press_all(&[BACKSPACE; 11]);
    sc.type_text("sub*");
    sc.press(ENTER);
    sc.expect_status("No file matches sub*", YELLOW);

    sc.press(&ctrl('g'));
    sc.press_all(&[BACKSPACE; 4]);
    sc.type_text("*й.doc");
    sc.press(ENTER);
    sc.expect_status("Selected 1 entry", GREEN);
    sc.press_all(&[&ctrl('g'), ESC]);
    sc.expect_gone("Select by Mask");
}

#[test]
fn entries_of_an_archive_are_marked_by_mask() {
    let world = World::new(&["a.txt", "b.jpg", "c.txt"]);
    world.tool("tar", &["-cf", "x.tar", "a.txt", "b.jpg", "c.txt"]);
    let mut sc = world.start_two_panels();
    sc.enter_archive("x.tar");
    sc.press(&ctrl('g'));
    sc.type_text("*.txt");
    sc.press_all(&[ENTER, F5, ENTER]);
    sc.expect_status("Extracted 2 items", GREEN);
    assert!(world.exists("right/a.txt") && world.exists("right/c.txt"));
    assert!(!world.exists("right/b.jpg"));
}

#[test]
fn shortcuts_work_in_a_russian_layout() {
    let world = World::new(&["alpha", "beta"]);
    let mut sc = world.start();
    // Without flag 4 (of 1 + 4) kitty does not tell the key's place in the US layout.
    sc.wait_for_output(0, "\x1b[>5u");
    sc.press("\x1b[1099::115;5u"); // Ctrl+ы, on the key of S
    sc.expect_left("Search:");
    sc.type_text("be");
    sc.expect_selected("beta");
}

#[test]
fn incremental_search_jumps_to_a_prefix() {
    let world = World::new(&["alpha", "beta", "bravo"]);
    let mut sc = world.start();
    sc.press(&ctrl('s'));
    sc.expect_left("Search:");
    sc.type_text("br");
    sc.expect_selected("bravo");
    sc.press("x");
    assert_eq!(sc.screen.shown.style_of("Search:").colour, RED);
    sc.press(F12); // not an editing key
    sc.press_all(&[BACKSPACE, BACKSPACE, BACKSPACE]);
    assert_eq!(sc.screen.shown.style_of("Search:").colour, 0);
    sc.press(ESC);
    sc.expect_gone("Search:");

    // Moving through the list ends the search and acts at once. The arrows do so
    // only while there is nothing to look for.
    sc.press(&ctrl('s'));
    sc.press_all(&["a", PAGE_DOWN]);
    sc.expect_gone("Search:");
    sc.expect_selected("bravo");
    sc.press(&ctrl('s'));
    sc.press(UP);
    sc.expect_gone("Search:");
    sc.expect_selected("beta");

    sc.press(TAB);
    sc.press(&ctrl('s'));
    sc.expect_right("Search:");
}

#[test]
fn search_finds_letters_made_of_two_characters() {
    let world = World::new(&["b", "чаи\u{306}ник", "е\u{308}ж"]);
    let mut sc = world.start();
    for (query, found) in [
        ("чайн", "чаи\u{306}"),
        ("Ё", "е\u{308}"),
        ("айн", "чаи\u{306}"),
    ] {
        sc.press("/");
        sc.type_text(query);
        sc.press(ESC);
        let plain = found.replace(['\u{306}', '\u{308}'], ""); // all the emulator keeps
        sc.expect_selected(&plain);
    }
}

#[test]
fn slash_opens_the_search_but_is_text_in_a_prompt() {
    let world = World::new(&["alpha", "beta"]);
    let mut sc = world.start();
    sc.press("/");
    sc.expect_left("Search:");
    sc.expect_gone("Command:");
    sc.type_text("be");
    sc.expect_selected("beta");
    sc.press("/");
    sc.expect_left("Search: be/");
    sc.press(ESC);

    sc.press_all(&[&ctrl('c'), "/"]);
    sc.expect_left("Command: /");
    sc.press(ESC);
    sc.press("\x1b[200~/bin/ls\x1b[201~");
    sc.expect_left("Command: /bin/ls");
}

#[test]
fn arrows_go_to_the_other_matches() {
    let world = World::new(&["alpha", "my-note", "note", "other-note"]);
    let mut sc = world.start();
    sc.press(&ctrl('s'));
    sc.type_text("note");
    sc.expect_selected("note");
    for (key, expected) in [
        (DOWN, "other-note"),
        (DOWN, "my-note"),
        (UP, "other-note"),
        (UP, "note"),
    ] {
        sc.press(key);
        sc.expect_selected(expected);
    }
    sc.expect_left("Search:");
}

#[test]
fn refresh_picks_up_outside_changes() {
    let world = World::new(&["a"]);
    let mut sc = world.start();
    world.dir.file("left/newcomer", "");
    sc.press(&ctrl('r'));
    sc.expect_left("newcomer");
    sc.expect_right("newcomer");
}

#[test]
fn help_opens_and_closes() {
    let world = World::new(&[]);
    let mut sc = world.start();
    sc.press(F1);
    sc.expect("Switch panel");
    sc.press(DOWN);
    sc.expect("Switch panel");
    sc.press(ENTER);
    sc.expect_gone("Switch panel");
}

#[test]
fn unbound_keys_do_nothing() {
    let world = World::new(&["a"]);
    let mut sc = world.start();
    let before = sc.screen.shown.text();
    sc.press_all(&[F12, LEFT, RIGHT, "\x1b[99~"]);
    assert_eq!(sc.screen.shown.text(), before);
}

#[test]
fn escape_sequences_in_names_are_not_obeyed() {
    let world = World::new(&["a\x1b[2Jb\nc"]);
    let mut sc = world.start();
    sc.expect_left("a?[2Jb?c");
    sc.press_all(&[DOWN, F2]);
    sc.expect("File info");
    assert!(!sc.screen.raw.windows(4).any(|w| w == b"\x1b[2J"));
}

#[test]
fn cursor_follows_its_entry_when_the_list_changes() {
    let world = World::new(&["b", "c"]);
    let mut sc = world.start();
    sc.select("b");
    world.dir.file("left/a", "");
    sc.press(&ctrl('r'));
    sc.expect_left(" a ");
    sc.expect_selected("b");
}

#[test]
fn list_fills_the_panel_when_the_window_grows() {
    let names: Vec<String> = (10..80).map(|i| format!("f{i}")).collect();
    let world = World::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let mut sc = world.start();
    sc.resize(20, COLS);
    sc.press(END);
    sc.expect_selected("f79");
    assert!(!sc.screen.shown.half(true).contains("f63"));
    sc.resize(ROWS, COLS);
    sc.expect_left("f44"); // 36 rows fit
    sc.expect_selected("f79");
}

#[test]
fn help_scrolls_when_it_does_not_fit() {
    let world = World::new(&[]);
    let mut sc = Session::start(world.command(), 24, 80);
    sc.press(F1);
    sc.expect("[ OK ]");
    sc.expect("1-20 of ");
    sc.press(PAGE_DOWN);
    sc.expect("[ OK ]");
    assert!(!sc.screen.shown.contains("1-20 of "));
    sc.press_all(&[HOME, END, ENTER]);
    sc.expect_gone("[ OK ]");
}

/// `Screen` checks that nothing is printed past the edge.
#[test]
fn dialogs_fit_a_narrow_terminal() {
    let world = World::new(&["a"]);
    for (rows, cols) in [(24, 36), (6, 30)] {
        let mut sc = Session::start(world.command(), rows, cols);
        sc.press(DOWN);
        for key in [
            F1,
            F2,
            F4,
            F5,
            F6,
            F7,
            F8,
            F9,
            &ctrl('t'),
            &ctrl('l'),
            &ctrl('o'),
        ] {
            sc.press(key);
            sc.expect("└");
            sc.press(TAB);
            sc.press(ESC);
        }
        sc.press_all(&[F3, F7]);
        sc.expect("Search:");
        sc.press(ESC);
    }
}

#[test]
fn order_is_chosen_for_one_panel() {
    let world = World::new(&["small"]);
    world.dir.file("left/tiny", "1");
    world.dir.file("left/vast", vec![b'x'; 4000]);
    let mut sc = world.start();
    sc.select("small");
    sc.press(&ctrl('o'));
    sc.expect("Size, largest first");
    sc.press_all(&[DOWN, DOWN, DOWN, DOWN, ENTER]);
    sc.expect_selected("small"); // the cursor stays on its entry
    sc.press(UP);
    sc.expect_selected("tiny");
    sc.press(TAB);
    sc.press_all(&[DOWN, DOWN]);
    sc.expect_selected("tiny"); // the other panel is still in order of names

    sc.press_all(&[&ctrl('o'), ESC]);
    sc.expect_gone("Sort by");
}

#[test]
fn wide_and_combining_characters_keep_the_columns() {
    let world = World::new(&["中文字符.txt", "и\u{306}о\u{308}.txt", "😀", "plain"]);
    let mut sc = Session::start(world.command(), 24, 40);
    for digit in '1'..='4' {
        sc.press(&ctrl(digit));
    }
    sc.expect("中文字符.txt");
    for (row, cells) in sc.screen.shown.cells[1..22].iter().enumerate() {
        for col in [0, 19, 20, 39] {
            assert_eq!(cells[col].ch, '│', "{row}:{col}");
        }
    }
    sc.select("中文");
    sc.press(F2);
    sc.expect("中文字符.txt");
}
