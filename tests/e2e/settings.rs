//! F9 and the settings file.

use crate::grid::{GREEN, YELLOW};
use crate::keys::*;
use crate::session::Session;
use crate::world::{COLS, ROWS, World};

const FILE: &str = "config/swift-commander/config.toml";

#[test]
fn saved_settings_apply_now_and_next_time() {
    let world = World::new(&[".hidden"]);
    world.dir.file("left/big", vec![b'x'; 4096]);
    world.dir.file("left/a", "");
    let mut sc = world.start();
    sc.expect_left(".hidden");
    sc.press(F9);
    sc.expect("Default editor: Not set");
    sc.press(ENTER);
    sc.expect("Size, smallest first");
    sc.press_all(&[DOWN, DOWN, DOWN, DOWN, ENTER]);
    sc.expect("Sort entries by: Size, largest first");
    sc.press_all(&[DOWN, ENTER, DOWN, DOWN]);
    sc.expect("neovim (nvim)");
    sc.press(ENTER);
    sc.expect("Default editor: nano");
    sc.press_all(&[DOWN, " ", DOWN, " ", DOWN, " "]); // the last is a column
    sc.press_all(&[DOWN; 6]);
    sc.press_all(&[" ", DOWN, DOWN, ENTER]); // the Trash is between them on macOS
    sc.expect_status("Settings saved", GREEN);
    sc.expect_gone(".hidden");
    sc.expect("4096");
    sc.expect_gone("Permission");
    sc.expect("big");
    drop(sc);

    let text = world.read(FILE);
    assert!(text.contains("default_editor = \"nano\""), "{text}");
    let mut sc = world.start();
    sc.expect("4096");
    assert!(!sc.screen.shown.contains(".hidden"));
    assert!(!sc.screen.shown.contains("Permission"));
    sc.press(DOWN);
    sc.expect_selected("4096"); // the largest first
    sc.select("big");
    sc.press(F3);
    sc.expect("W Unwrap");
}

#[test]
fn cancel_discards_the_edits() {
    let world = World::new(&[".hidden"]);
    let mut sc = world.start();
    sc.press_all(&[F9, DOWN, DOWN, " ", UP, UP]);
    sc.press_all(&[SHIFT_TAB, SHIFT_TAB]);
    sc.press(ENTER); // [ Cancel ]
    sc.expect_gone("Default editor");
    sc.expect(".hidden");
    assert!(!world.exists(FILE));
}

#[test]
fn failed_save_keeps_the_dialog_open() {
    let world = World::new(&[]);
    let mut sc = world.start();
    world.dir.dir(FILE); // a directory where the file should go
    sc.press(F9);
    sc.press(SHIFT_TAB);
    sc.press(ENTER);
    sc.expect("! Save failed: Is a directory");
    sc.press(ESC);

    let world = World::new(&[]);
    let mut sc = world.start();
    world.dir.file("config/swift-commander", ""); // a file where the directory should go
    sc.press(F9);
    sc.press(SHIFT_TAB);
    sc.press(ENTER);
    sc.expect("! Save failed: ");
}

#[test]
fn unusable_file_is_ignored_with_a_warning() {
    let world = World::new(&[".hidden"]);
    world.config("[panels]\nshow_hidden = \"maybe\"\n");
    let mut sc = world.start();
    sc.expect_status("config.toml ignored: line 2: ", YELLOW);
    sc.expect(".hidden");

    let world = World::new(&[]);
    world.dir.dir(FILE);
    let mut sc = world.start();
    sc.expect_status("config.toml ignored: Is a directory", YELLOW);
}

#[test]
fn home_is_used_without_a_valid_config_variable() {
    let world = World::new(&[".hidden"]);
    world.dir.file(
        "home/.config/swift-commander/config.toml",
        "[panels]\nshow_hidden = false\n",
    );
    for value in ["", "relative"] {
        let mut command = world.command();
        command.env("XDG_CONFIG_HOME", value);
        let sc = Session::start(command, ROWS, COLS);
        assert!(!sc.screen.shown.contains(".hidden"), "{value:?}");
    }
}
