//! A running `sc` and the terminal it runs in.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use crate::grid::Grid;
use crate::keys::{ENTER, ESC, F10, ctrl};
use crate::screen::Screen;

const TIMEOUT: Duration = Duration::from_secs(20);

pub struct Session {
    child: Child,
    master: File,
    pub screen: Screen,
}

/// Open a pseudo-terminal, returning its master and slave sides.
pub fn open_pty(rows: usize, cols: usize) -> (File, OwnedFd) {
    let mut size = window(rows, cols);
    let (mut master, mut slave) = (0, 0);
    unsafe {
        let result = libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut size, // `*const` on Linux, `*mut` on macOS
        );
        assert_eq!(result, 0, "openpty: {}", std::io::Error::last_os_error());
        libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC);
        (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
    }
}

fn window(rows: usize, cols: usize) -> libc::winsize {
    libc::winsize {
        ws_row: rows as u16,
        ws_col: cols as u16,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

impl Session {
    /// Start `command` in a terminal of its own and wait for the first frame.
    pub fn start(mut command: Command, rows: usize, cols: usize) -> Session {
        // Make it the controlling terminal, as it is in real life: without one
        // Ctrl+C signals nobody, and /dev/tty is not there to ask a password on.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                libc::ioctl(libc::STDIN_FILENO, libc::TIOCSCTTY as _, 0);
                Ok(())
            });
        }
        Session::start_uncontrolled(command, rows, cols)
    }

    /// Like `start`, but the terminal is not the controlling one, so losing it
    /// sends no SIGHUP: the app has to notice by itself.
    pub fn start_uncontrolled(mut command: Command, rows: usize, cols: usize) -> Session {
        let (master, slave) = open_pty(rows, cols);
        command
            .stdin(slave.try_clone().unwrap())
            .stdout(slave.try_clone().unwrap())
            .stderr(slave);
        let child = command.spawn().unwrap();
        drop(command); // closes our copies of the slave side
        let mut session = Session {
            child,
            master,
            screen: Screen::new(rows, cols),
        };
        session.wait_for_frames(1);
        session.refresh();
        session
    }

    // MARK: - Input

    pub fn send(&mut self, bytes: &str) {
        self.master.write_all(bytes.as_bytes()).unwrap();
    }

    /// Press one key and wait until its effect is completely drawn.
    pub fn press(&mut self, key: &str) {
        let before = self.screen.frames;
        // The only key that has everything repainted along with what it does.
        let repaints = key == ctrl('r');
        if repaints {
            self.screen.changing_until = usize::MAX;
        }
        self.send(key);
        self.wait_for_frames(before + 1);
        self.refresh();
        if repaints {
            self.screen.changing_until = self.screen.frames - 1;
        }
    }

    pub fn press_all(&mut self, keys: &[&str]) {
        for key in keys {
            self.press(key);
        }
    }

    pub fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.press(&ch.to_string());
        }
    }

    /// Type a command into the prompt and run it.
    pub fn command(&mut self, command: &str) {
        self.type_text(command);
        self.press(ENTER);
    }

    /// Put the cursor of the active panel on the entry starting with `name`.
    pub fn select(&mut self, name: &str) {
        self.press(&crate::keys::ctrl('s'));
        self.type_text(name);
        self.press(ESC);
        self.expect_selected(name);
    }

    /// Enter an archive of the left panel. Opening one may take long enough to be a task,
    /// which would take the next keys for its own.
    pub fn enter_archive(&mut self, name: &str) {
        self.select(name);
        self.press(ENTER);
        self.expect_left(&format!("/{name} "));
    }

    pub fn resize(&mut self, rows: usize, cols: usize) {
        self.screen.resize(rows, cols);
        let size = window(rows, cols);
        let fd = self.master.as_raw_fd();
        assert_eq!(unsafe { libc::ioctl(fd, libc::TIOCSWINSZ as _, &size) }, 0);
        self.refresh();
        self.refresh(); // the first frame may still have been of the old size
    }

    /// Close the terminal under the app.
    pub fn hang_up(&mut self) {
        self.master = File::open("/dev/null").unwrap();
    }

    pub fn signal(&self, signal: libc::c_int) {
        unsafe { libc::kill(self.child.id() as libc::pid_t, signal) };
    }

    // MARK: - Waiting

    /// Read what has arrived, waiting briefly for something to. False when
    /// nothing did.
    fn pump(&mut self, wait: Duration) -> bool {
        let mut poll = libc::pollfd {
            fd: self.master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        if unsafe { libc::poll(&mut poll, 1, wait.as_millis() as i32) } <= 0 {
            return false;
        }
        let mut buffer = [0u8; 65536];
        match self.master.read(&mut buffer) {
            Ok(n) if n > 0 => {
                self.screen.feed(&buffer[..n]);
                true
            }
            _ => false, // the app is gone
        }
    }

    fn wait_for_frames(&mut self, count: usize) {
        let deadline = Instant::now() + TIMEOUT;
        while self.screen.frames < count {
            self.pump(Duration::from_millis(50));
            assert!(Instant::now() < deadline, "no frame:\n{}", self.dump());
        }
    }

    /// Have the app draw the same state once more. The start of that frame is
    /// what proves the previous one complete.
    pub fn refresh(&mut self) {
        let before = self.screen.frames;
        let deadline = Instant::now() + TIMEOUT;
        while self.screen.frames == before {
            // Repeated, because a signal landing just before the app blocks in
            // read() is only noticed at the next one.
            self.signal(libc::SIGWINCH);
            let retry = Instant::now() + Duration::from_millis(100);
            while self.screen.frames == before && Instant::now() < retry {
                self.pump(Duration::from_millis(20));
            }
            assert!(Instant::now() < deadline, "no frame:\n{}", self.dump());
        }
    }

    /// Wait until the screen satisfies `condition`.
    pub fn wait_until(&mut self, what: &str, condition: impl Fn(&Grid) -> bool) {
        let deadline = Instant::now() + TIMEOUT;
        while !condition(&self.screen.shown) {
            assert!(Instant::now() < deadline, "no {what}:\n{}", self.dump());
            // Let the app get on with its work first: it serves a resize before
            // anything else, so constant refreshing would stall a copy.
            while self.pump(Duration::from_millis(10)) {}
            self.refresh();
        }
    }

    /// Wait for `text` in the raw output past `from` — for what is written while
    /// the app has handed the terminal over and draws no frames.
    pub fn wait_for_output(&mut self, from: usize, text: &str) {
        let deadline = Instant::now() + TIMEOUT;
        while !String::from_utf8_lossy(&self.screen.raw[from..]).contains(text) {
            self.pump(Duration::from_millis(50));
            assert!(Instant::now() < deadline, "no {text:?}:\n{}", self.dump());
        }
    }

    // MARK: - Expectations

    pub fn expect(&mut self, text: &str) {
        self.wait_until(text, |grid| grid.contains(text));
    }

    pub fn expect_gone(&mut self, text: &str) {
        self.wait_until(&format!("screen without {text}"), |g| !g.contains(text));
    }

    pub fn expect_left(&mut self, text: &str) {
        self.wait_until(text, |grid| grid.half(true).contains(text));
    }

    pub fn expect_right(&mut self, text: &str) {
        self.wait_until(text, |grid| grid.half(false).contains(text));
    }

    /// Expect a message of `colour` in the status bar.
    pub fn expect_status(&mut self, text: &str, colour: u8) {
        self.wait_until(text, |g| {
            g.status().contains(text) && g.status_colour() == colour
        });
    }

    pub fn expect_selected(&mut self, name: &str) {
        self.wait_until(&format!("cursor on {name}"), |g| {
            g.selected()
                .split_whitespace()
                .any(|word| word.starts_with(name))
        });
    }

    fn dump(&self) -> String {
        self.screen.shown.text()
    }

    // MARK: - The end

    pub fn local_flags(&self) -> libc::tcflag_t {
        unsafe {
            let mut state: libc::termios = std::mem::zeroed();
            libc::tcgetattr(self.master.as_raw_fd(), &mut state);
            state.c_lflag
        }
    }

    /// Wait for the app to exit by itself.
    pub fn wait_for_exit(&mut self) -> ExitStatus {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            while self.pump(Duration::from_millis(5)) {}
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "no exit:\n{}", self.dump());
        }
    }
}

impl Drop for Session {
    /// Quit the way a user would, checking that the app still can.
    fn drop(&mut self) {
        if !std::thread::panicking() && self.child.try_wait().unwrap().is_none() {
            for _ in 0..3 {
                self.press(ESC); // whatever is open
            }
            self.send(F10);
            assert!(self.wait_for_exit().success());
        }
        let _ = self.child.kill();
        // An exiting session leader waits for its output to be read, which nobody
        // is going to do; closing the terminal releases it.
        self.hang_up();
        let _ = self.child.wait();
    }
}
