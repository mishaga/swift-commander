//! Starting, stopping, resizing, and losing the terminal.

use std::fs::File;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};

use crate::keys::*;
use crate::session::{Session, open_pty};
use crate::world::{COLS, ROWS, World};

#[test]
fn version_is_printed_without_a_terminal() {
    for flag in ["--version", "-v"] {
        let output = Command::new(env!("CARGO_BIN_EXE_sc"))
            .arg(flag)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stdout.starts_with(b"sc "));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn title_has_no_private_prefix_at_the_start() {
    let world = World::new(&[]);
    let real = std::fs::canonicalize(world.dir.join("left")).unwrap();
    assert!(real.starts_with("/private"));
    let mut command = world.command();
    command.current_dir(&real);
    let mut sc = Session::start(command, ROWS, 2 * COLS); // or the path would be cut
    sc.expect_left("/left ");
    assert!(!sc.screen.shown.text().contains("/private"));
}

#[test]
fn terminal_is_taken_over_and_given_back() {
    let world = World::new(&[]);
    let mut sc = world.start();
    let raw = String::from_utf8_lossy(&sc.screen.raw).into_owned();
    assert!(raw.starts_with("\x1b[?1049h\x1b[?25l"));
    assert_eq!(sc.local_flags() & (libc::ICANON | libc::ECHO), 0);

    sc.send(F10);
    assert!(sc.wait_for_exit().success());
    let raw = String::from_utf8_lossy(&sc.screen.raw).into_owned();
    assert!(raw.ends_with("\x1b[?2004l\x1b[<u\x1b[>4;0m\x1b[?25h\x1b[?1049l"));
}

fn local_flags(terminal: &impl AsRawFd) -> libc::tcflag_t {
    unsafe {
        let mut state: libc::termios = std::mem::zeroed();
        libc::tcgetattr(terminal.as_raw_fd(), &mut state);
        state.c_lflag
    }
}

/// Read away what the app draws, or it would wait for room to draw more.
fn drain(master: &File) {
    let mut master = master.try_clone().unwrap();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 65536];
        while master.read(&mut buffer).is_ok_and(|n| n > 0) {}
    });
}

#[test]
fn cooked_mode_is_restored_on_exit() {
    let world = World::new(&[]);
    let (master, slave) = open_pty(ROWS, COLS);
    drain(&master);
    let flags = || local_flags(&slave);
    let before = flags();
    let status = world
        .command()
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .spawn()
        .map(|mut child| {
            // Wait for raw mode, so the key is not flushed away with it.
            while flags() == before {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            std::io::Write::write_all(&mut &master, F10.as_bytes()).unwrap();
            child.wait().unwrap()
        })
        .unwrap();
    assert!(status.success());
    assert_eq!(flags(), before);
}

/// Signals that end the app.
const STOP_SIGNALS: [libc::c_int; 4] = [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM];

#[test]
fn stop_signals_restore_the_screen() {
    let world = World::new(&[]);
    for signal in STOP_SIGNALS {
        let mut sc = world.start();
        sc.signal(signal);
        assert_eq!(sc.wait_for_exit().code(), Some(128 + signal));
        let raw = String::from_utf8_lossy(&sc.screen.raw).into_owned();
        assert!(raw.ends_with("\x1b[?2004l\x1b[<u\x1b[>4;0m\x1b[?25h\x1b[?1049l"));
    }
}

/// Whether the process a test program has written the number of into `pid` is gone.
fn is_gone(world: &World, pid: &str) -> bool {
    let pid: libc::pid_t = world.read(pid).trim().parse().unwrap();
    unsafe { libc::kill(pid, 0) != 0 }
}

#[test]
fn stop_signals_clean_up_after_a_task() {
    for signal in STOP_SIGNALS {
        for (keys, title) in [(&[F5, ENTER][..], "Extracting"), (&[F3], "Unpacking")] {
            let world = World::new(&["x.gz"]);
            let pid = world.dir.join("pid");
            world.program("gzip", &format!("echo $$ > '{pid}'; echo data; sleep 1000"));
            let mut sc = world.start_two_panels();
            sc.enter_archive("x.gz");
            sc.press_all(&[DOWN]);
            sc.press_all(keys);
            sc.expect(title);
            sc.expect("5 B");
            sc.signal(signal);
            assert_eq!(sc.wait_for_exit().code(), Some(128 + signal));
            assert!(world.is_empty("right") && world.is_empty("tmp"));
            assert!(is_gone(&world, "pid"));
        }
    }
}

#[test]
fn closed_window_ends_a_task() {
    let world = World::new(&["x.gz"]);
    world.program("gzip", "echo data; sleep 1000");
    let mut sc = world.start_two_panels();
    sc.enter_archive("x.gz");
    sc.press_all(&[DOWN, F5, ENTER]);
    sc.expect("5 B");
    sc.hang_up();
    assert_eq!(sc.wait_for_exit().code(), Some(128 + libc::SIGHUP));
    assert!(world.is_empty("right"));
}

/// The app waits for the program then and could not get to it.
#[test]
fn stop_signal_is_obeyed_while_a_command_runs() {
    let world = World::new(&[]);
    let mut sc = world.start();
    let from = sc.screen.raw.len();
    sc.type_text("echo started; sleep 2");
    sc.send(ENTER);
    sc.wait_for_output(from, "started\r\n");
    sc.signal(libc::SIGTERM);
    assert_eq!(sc.wait_for_exit().code(), Some(128 + libc::SIGTERM));
}

#[test]
fn stop_signal_is_obeyed_after_a_command() {
    let world = World::new(&[]);
    let mut sc = world.start();
    let from = sc.screen.raw.len();
    sc.type_text("true");
    sc.send(ENTER);
    sc.wait_for_output(from, "Press Enter");
    sc.press(ENTER);
    sc.signal(libc::SIGINT);
    assert_eq!(sc.wait_for_exit().code(), Some(128 + libc::SIGINT));
}

/// Creating a directory is not something the app can interrupt.
#[test]
fn stop_signal_is_obeyed_while_the_app_is_stuck() {
    let world = World::new(&[]);
    world.program("mkdir", "sleep 10");
    let mut sc = world.start();
    sc.type_text("mkdir x");
    sc.send(ENTER);
    std::thread::sleep(std::time::Duration::from_millis(200));
    sc.signal(libc::SIGTERM);
    let started = std::time::Instant::now();
    assert_eq!(sc.wait_for_exit().code(), Some(128 + libc::SIGTERM));
    assert!(started.elapsed().as_secs() < 8);
}

#[test]
fn sigterm_restores_cooked_mode() {
    let world = World::new(&[]);
    let (master, slave) = open_pty(ROWS, COLS);
    drain(&master);
    let before = local_flags(&slave);
    let mut child = world
        .command()
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .spawn()
        .unwrap();
    while local_flags(&slave) == before {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
    assert_eq!(child.wait().unwrap().code(), Some(128 + libc::SIGTERM));
    // The kernel sets PENDIN by itself on the way back to cooked mode.
    assert_eq!(local_flags(&slave) & !libc::PENDIN, before);
    drop(master);
}

/// On Linux reading a terminal that is gone is an error, not the end of a file.
#[test]
fn lost_terminal_ends_the_app() {
    let world = World::new(&["a"]);
    let search = ctrl('s');
    for key in ["", F3, F1, F2, F5, F7, F8, F9, "x", &search] {
        let mut sc = Session::start_uncontrolled(world.command(), ROWS, COLS);
        sc.press(DOWN);
        if !key.is_empty() {
            sc.press(key);
        }
        sc.hang_up();
        assert!(sc.wait_for_exit().success(), "{key:?}");
    }
}

#[test]
fn input_and_output_must_be_a_terminal() {
    let world = World::new(&[]);
    let (_master, slave) = open_pty(ROWS, COLS);
    let terminal = || Stdio::from(slave.try_clone().unwrap());
    for (stdin, stdout) in [(Stdio::null(), terminal()), (terminal(), Stdio::null())] {
        let mut command = world.command();
        let output = command.stdin(stdin).stdout(stdout).stderr(Stdio::piped());
        let output = output.spawn().unwrap().wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let message = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(
            message,
            "sc: standard input and output must be a terminal\n"
        );
    }
}

#[test]
fn directory_is_opened_in_the_left_panel() {
    let world = World::new(&["sub/inner"]);
    let absolute = world.dir.join("right");
    for (argument, title) in [
        ("sub", "/left/sub "),
        ("../right/", "/right "),
        (&absolute, "/right "),
    ] {
        let mut command = world.command();
        command.arg(argument);
        let mut sc = Session::start(command, ROWS, COLS);
        sc.expect_left(title);
        sc.expect_right("/left ");
        sc.expect_selected("..");
    }
}

#[test]
fn bad_arguments_are_explained() {
    let world = World::new(&["file"]);
    for (arguments, code, problem) in [
        (&["--bogus"][..], 2, "sc: unknown option: --bogus\n"),
        (&["a", "b"], 2, "sc: unexpected argument: b\n"),
        (&["none"], 1, "sc: none: No such file or directory\n"),
        (&["file"], 1, "sc: file: Not a directory\n"),
    ] {
        let output = world.command().args(arguments).output().unwrap();
        assert_eq!(output.status.code(), Some(code), "{arguments:?}");
        let message = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(message.starts_with(problem), "{message}");
    }
    let output = world.command().arg("--help").output().unwrap();
    assert!(output.status.success());
    assert!(output.stdout.starts_with(b"Usage: sc [DIRECTORY]"));
}

#[test]
fn resize_repaints_at_the_new_size() {
    let world = World::new(&["file"]);
    let mut sc = world.start();
    sc.resize(20, 100);
    sc.wait_until("20 rows", |g| {
        g.rows == 20 && g.status().contains("F10 Quit")
    });
    sc.expect("file");
    sc.resize(5, 100);
    sc.expect("Terminal too small");
    sc.resize(20, 29);
    sc.expect("Terminal too small");
    sc.resize(20, 30);
    sc.expect("F10 Quit");
    sc.resize(ROWS, COLS);
    sc.expect("file");
}

#[test]
fn resize_during_a_blocked_write_loses_nothing() {
    let world = World::new(&["file"]);
    let mut sc = world.start();
    let before = sc.screen.frames;
    // Nobody reads these frames, so the app ends up blocked writing them.
    let presses = 40;
    sc.send(&DOWN.repeat(presses));
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        sc.signal(libc::SIGWINCH);
    }
    while sc.screen.frames < before + presses {
        sc.refresh(); // the emulator checks that every frame is whole
    }
    sc.expect_selected("file");
}

#[test]
fn app_starts_at_the_root_when_its_directory_is_gone() {
    let world = World::new(&[]);
    let gone = world.dir.dir("gone");
    let mut command = Command::new("/bin/sh");
    for (key, value) in world.command().get_envs() {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    command
        .current_dir(&gone)
        .args(["-c", "rmdir \"$1\"; exec \"$2\"", "sh", &gone])
        .arg(env!("CARGO_BIN_EXE_sc"));
    let mut sc = Session::start(command, ROWS, COLS);
    sc.expect_left("┌─ /  ");
    sc.expect_right("┌─ /  ");
}

#[test]
fn panels_work_at_the_root() {
    let world = World::new(&[]);
    let mut sc = world.start();
    sc.command("cd /");
    sc.expect_left("┌─ /  ");
    sc.press(BACKSPACE);
    sc.expect_left("┌─ /  ");
}
