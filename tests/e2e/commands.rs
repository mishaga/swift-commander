//! The command prompt and external editors.

use crate::grid::{GREEN, RED, YELLOW};
use crate::keys::*;
use crate::session::Session;
use crate::world::{COLS, ROWS, World};

const PROMPT: &str = "Press Enter to return to sc";

#[test]
fn prompt_opens_by_typing_and_closes_with_escape() {
    let world = World::new(&[]);
    let mut sc = world.start();
    sc.press("l");
    sc.expect_left("Command: l");
    sc.press(ESC);
    sc.expect_gone("Command:");
    sc.press(&ctrl('c'));
    sc.expect_left("Command:");
    sc.press(ENTER); // nothing to run
    sc.expect_gone("Command:");
}

#[test]
fn prompt_is_edited_with_the_keys_of_a_shell() {
    let world = World::new(&[]);
    let mut sc = world.start();
    sc.type_text("ouch one-two");
    // In both forms a terminal may send Ctrl+A in.
    sc.press_all(&["\x01", "t", CTRL_RIGHT, CTRL_RIGHT, DELETE, "_"]);
    sc.expect_left("Command: touch one_two");
    sc.press_all(&[&ctrl('e'), "3", CTRL_LEFT, "X", &ctrl('a'), DELETE, "t"]);
    sc.expect_left("Command: touch one_Xtwo3");
    sc.press(ENTER);
    sc.expect_status("Created one_Xtwo3", GREEN);
}

#[test]
fn command_gets_the_terminal_and_its_input() {
    let world = World::new(&[]);
    let mut sc = world.start();
    sc.type_text("read x; echo \"got <$x>\"; echo $x > made");
    let from = sc.screen.raw.len();
    sc.send(ENTER);
    sc.wait_for_output(from, "sc$");
    sc.send("hello\n");
    sc.wait_for_output(from, "got <hello>");
    sc.wait_for_output(from, PROMPT);
    sc.press("\n");
    sc.expect_left("made");
    assert_eq!(world.read("left/made"), "hello\n");
}

#[test]
fn touch_and_mkdir_run_in_place() {
    let world = World::new(&["z"]);
    let mut sc = world.start();
    sc.command("touch 'my file'");
    sc.expect_status("Created my file", GREEN);
    sc.expect_selected("my");
    sc.command("mkdir -p deep/er");
    sc.expect_status("Created deep/er", GREEN);
    sc.expect_selected("deep");
    sc.command("mkdir deep");
    sc.expect_status(": File exists", RED);
    world.program("touch", "exit 3"); // fails without a word
    sc.command("touch x");
    sc.expect_status("Command failed (exit 3)", RED);
}

#[test]
fn cd_moves_the_panel() {
    let world = World::new(&["sub/"]);
    let mut sc = world.start();
    for (command, title) in [
        ("cd sub", "/left/sub "),
        ("cd ..", "/left "),
        ("cd", "/home "),
        ("cd ~/../right", "/right "),
    ] {
        sc.command(command);
        sc.expect_left(title);
    }
    sc.command("cd nowhere");
    sc.expect_status("cd: no such directory: ", RED);
}

#[test]
fn cd_understands_the_shell() {
    let world = World::new(&["some dir/", "$odd/"]);
    let mut command = world.command();
    command.env("PLACE", world.dir.join("right"));
    let mut sc = Session::start(command, ROWS, COLS);
    sc.command("cd -");
    sc.expect_status("cd: no previous directory", RED);
    for (command, title) in [
        ("cd $HOME", "/home "),
        ("cd -", "/left "),
        ("cd some*", "/left/some dir "),
        ("cd ..", "/left "),
        ("cd -- some\\ dir", "/left/some dir "),
        ("cd \"$PLACE\"", "/right "),
        ("cd ../left/'$odd'", "/left/$odd "),
        ("cd $SC_NO_SUCH_VARIABLE", "/home "),
    ] {
        sc.command(command);
        sc.expect_left(title);
    }
    sc.press(BACKSPACE); // moving by keys counts as well
    sc.command("cd -");
    sc.expect_left("/home ");
    sc.command("cd no*");
    sc.expect_status("/home/no*", RED);
}

#[test]
fn enter_works_after_a_command_that_broke_the_terminal() {
    let world = World::new(&["a"]);
    let mut sc = world.start();
    sc.type_text("stty raw -echo");
    let from = sc.screen.raw.len();
    sc.send(ENTER);
    sc.wait_for_output(from, PROMPT);
    sc.press("\r");
    sc.expect_left("/left ");
}

#[test]
fn bare_cd_works_without_a_home_variable() {
    let world = World::new(&[]);
    let mut command = world.command();
    command.env_remove("HOME");
    let mut sc = Session::start(command, ROWS, COLS);
    sc.command("cd");
    sc.expect_gone("/left ─┐┌");
    assert!(!sc.screen.shown.half(true).contains("/left "));
}

#[test]
fn commands_cannot_run_in_a_vanished_directory() {
    let world = World::new(&[]);
    let mut sc = world.start();
    std::fs::remove_dir(world.dir.join("left")).unwrap();
    sc.command("touch x");
    sc.expect_status("Could not run command", RED);

    let world = World::new(&[]);
    let mut sc = world.start();
    std::fs::remove_dir(world.dir.join("left")).unwrap();
    sc.type_text("ls");
    let from = sc.screen.raw.len();
    sc.send(ENTER);
    sc.wait_for_output(from, "Could not run command — press Enter");
    sc.press("\n");
    sc.expect_status("Could not run command", RED);
}

#[test]
fn chosen_editor_opens_the_file() {
    let world = World::new(&["text"]);
    world.program("nano", "printf edited > \"$1\"; touch beside");
    let mut sc = world.start();
    sc.select("text");
    sc.press(F4);
    sc.expect("Open in editor:");
    sc.press_all(&[DOWN, TAB]);
    assert!(sc.screen.shown.style_of("nano").underline);
    sc.press_all(&[RIGHT, ENTER]);
    sc.expect_left("beside");
    sc.expect_selected("text");
    assert_eq!(world.read("left/text"), "edited");
    sc.press_all(&[F4, ESC]);
    sc.expect_gone("Open in editor:");
}

#[test]
fn default_editor_opens_without_asking() {
    let world = World::new(&["text"]);
    world.config("[editor]\ndefault_editor = \"emacs\"\n");
    world.program("emacs", "echo \"$1\" > \"$2\"");
    let mut sc = world.start();
    sc.select("text");
    sc.press(F4);
    assert_eq!(world.read("left/text"), "-nw\n");
    sc.expect_gone("Open in editor:");
}

#[test]
fn unavailable_editors_are_reported() {
    for (editor, problem) in [
        ("kak", "kak: editor not found"),
        ("ed", "ed: unknown editor"),
    ] {
        let world = World::new(&["text"]);
        world.config(&format!("[editor]\ndefault_editor = \"{editor}\"\n"));
        // An interpreter that does not exist makes the program unstartable.
        world.dir.file("bin/joe", "#!/no/such/interpreter\n");
        world.dir.chmod("bin/joe", 0o755);
        let mut sc = world.start();
        sc.select("text");
        sc.press(F4);
        sc.expect_status(problem, RED);
        sc.expect("Open in editor:"); // pick another one
        for _ in 0..9 {
            sc.press(DOWN);
        }
        sc.press(ENTER);
        sc.expect_status("kak: editor not found", RED);

        sc.press(F4);
        for _ in 0..8 {
            sc.press(DOWN);
        }
        sc.press(ENTER);
        sc.expect_status("Could not launch joe", RED);
    }
}

#[test]
fn directories_are_not_edited() {
    let world = World::new(&["dir/"]);
    let mut sc = world.start();
    sc.press(F4); // on ".."
    sc.expect_status("Could not open dir in file editor", YELLOW);
    sc.select("dir");
    sc.expect_gone("Could not open");
    sc.press(F4);
    sc.expect_status("Could not open dir in file editor", YELLOW);
}

#[test]
fn interrupting_a_command_leaves_the_app_running() {
    let world = World::new(&[]);
    let mut sc = world.start();
    // `read` is built in: dash loses an interrupt that comes while it is starting
    // a program.
    sc.type_text("echo started; read x; touch finished");
    let from = sc.screen.raw.len();
    sc.send(ENTER);
    sc.wait_for_output(from, "started\r\n");
    sc.send("\x03");
    sc.wait_for_output(from, PROMPT);
    sc.press("\n");
    sc.expect_left("/left ");
    assert!(!world.exists("left/finished"));
}

#[test]
fn command_that_only_starts_with_mkdir_gets_the_terminal() {
    let world = World::new(&[]);
    let mut sc = world.start();
    sc.type_text("mkdir made && read x && touch made/$x");
    let from = sc.screen.raw.len();
    sc.send(ENTER);
    sc.wait_for_output(from, "sc$");
    sc.send("inner\n");
    sc.wait_for_output(from, PROMPT);
    sc.press("\n");
    sc.expect_left("made");
    assert!(world.exists("left/made/inner"));
}

#[test]
fn command_that_only_starts_with_cd_goes_to_the_shell() {
    let world = World::new(&["sub/"]);
    let mut sc = world.start();
    sc.type_text("cd sub && echo x > made");
    let from = sc.screen.raw.len();
    sc.send(ENTER);
    sc.wait_for_output(from, PROMPT);
    sc.press("\n");
    sc.expect_left("/left ");
    assert!(world.exists("left/sub/made"));
}

#[test]
fn cd_into_an_unreadable_directory_is_refused() {
    if unsafe { libc::geteuid() } == 0 {
        return; // nothing is denied
    }
    let world = World::new(&["closed/"]);
    world.dir.chmod("left/closed", 0);
    let mut sc = world.start();
    sc.command("cd closed");
    sc.expect_status("/closed: Permission denied", RED);
    world.dir.chmod("left/closed", 0o700);
}

#[test]
fn pasted_lines_wait_for_enter() {
    let world = World::new(&["a"]);
    let mut sc = world.start();
    sc.press(&pasted("touch one\ntouch two\n"));
    sc.expect_left("Command: touch one↵touch two");
    assert!(!world.exists("left/one"));
    let from = sc.screen.raw.len();
    sc.send(ENTER);
    sc.wait_for_output(from, PROMPT);
    sc.press("\n");
    sc.expect_left("two");
    assert!(world.exists("left/one"));
}

#[test]
fn pasted_text_is_not_taken_for_keys() {
    let world = World::new(&["a"]);
    let mut sc = world.start();
    sc.select("a");
    sc.press(F8);
    sc.press(&pasted("x\n"));
    sc.expect("This cannot be undone.");
    sc.press(ESC);
    assert!(world.exists("left/a"));

    sc.press(F7);
    sc.press(&pasted("new\ndir\n"));
    sc.expect("New directory in:");
    sc.press(ENTER);
    sc.expect_selected("new");
    assert!(world.exists("left/new dir"));
}

#[test]
fn alt_with_a_letter_keeps_what_is_typed() {
    let world = World::new(&[]);
    let mut sc = world.start();
    sc.type_text("echo");
    for key in ["\x1bx", "\x1bя", "\x1b\r"] {
        sc.press(key);
        sc.expect_left("Command: echo");
    }
    sc.press(ESC);
    sc.expect_gone("Command:");
}
