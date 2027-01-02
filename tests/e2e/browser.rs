//! Moving around, marking, searching, and what the panels show.

use crate::grid::{BLUE, GREEN, PURPLE, RED, YELLOW};
use crate::keys::*;
use crate::session::Session;
use crate::world::{COLS, ROWS, World};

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
fn marks_are_shown_and_limit_single_entry_commands() {
    let world = World::new(&["a1", "b1", "c1"]);
    let mut sc = world.start();
    sc.press_all(&[DOWN, " ", INSERT]);
    sc.expect_selected("c1");
    for (name, colour) in [("a1", YELLOW), ("b1", YELLOW), ("c1", 0)] {
        assert_eq!(sc.screen.shown.entry_style(name).colour, colour, "{name}");
    }
    for (key, name) in [(F2, "F2"), (F3, "F3"), (F4, "F4"), (&ctrl('l'), "Ctrl+L")] {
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
