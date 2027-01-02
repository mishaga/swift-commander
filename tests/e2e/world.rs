//! Everything one test run of the app can see: two directories for the panels
//! and a home, configuration, temporary and program directory of its own.

use std::process::Command;

use crate::keys::{ENTER, TAB};
use crate::session::Session;
use crate::temp_dir::TempDir;

pub const ROWS: usize = 40;
pub const COLS: usize = 160;

pub struct World {
    pub dir: TempDir,
}

/// True when the tests run as root, for whom permission bits deny nothing.
pub fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

impl World {
    /// `files` are created, empty, in the left panel's directory; a name ending
    /// in `/` makes a directory.
    pub fn new(files: &[&str]) -> World {
        let dir = TempDir::new();
        for name in ["left", "right", "home", "config", "tmp", "bin"] {
            dir.dir(name);
        }
        for name in files {
            match name.strip_suffix('/') {
                Some(name) => dir.dir(&format!("left/{name}")),
                None => dir.file(&format!("left/{name}"), ""),
            };
        }
        World { dir }
    }

    /// Install a shell script as a program the app finds on its PATH.
    pub fn program(&self, name: &str, script: &str) {
        self.dir
            .file(&format!("bin/{name}"), format!("#!/bin/sh\n{script}\n"));
        self.dir.chmod(&format!("bin/{name}"), 0o755);
    }

    pub fn config(&self, content: &str) {
        self.dir.file("config/swift-commander/config.toml", content);
    }

    pub fn exists(&self, name: &str) -> bool {
        std::fs::symlink_metadata(self.dir.join(name)).is_ok()
    }

    /// Whether there is nothing in the directory `name`.
    pub fn is_empty(&self, name: &str) -> bool {
        let mut entries = std::fs::read_dir(self.dir.join(name)).unwrap();
        entries.next().is_none()
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap()
    }

    /// Run a system tool in the left directory.
    pub fn tool(&self, program: &str, args: &[&str]) {
        let output = Command::new(program)
            .args(args)
            .current_dir(self.dir.join("left"))
            .output()
            .unwrap_or_else(|e| panic!("{program} is needed by the tests: {e}"));
        assert!(output.status.success(), "{program} {args:?}: {output:?}");
    }

    /// The app, ready to start in the left directory with this world around it.
    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sc"));
        command
            .current_dir(self.dir.join("left"))
            .env("HOME", self.dir.join("home"))
            .env("XDG_CONFIG_HOME", self.dir.join("config"))
            .env_remove("VISUAL")
            .env_remove("EDITOR")
            .env("TMPDIR", self.dir.join("tmp"))
            .env("PATH", format!("{}:/usr/bin:/bin", self.dir.join("bin")));
        command
    }

    /// Start the app with the left directory in both panels.
    pub fn start(&self) -> Session {
        Session::start(self.command(), ROWS, COLS)
    }

    /// Start the app with a directory in each panel, the left one active.
    pub fn start_two_panels(&self) -> Session {
        let mut sc = self.start();
        sc.press(TAB);
        sc.type_text("cd ../right");
        sc.press(ENTER);
        sc.expect_right("/right ");
        sc.press(TAB);
        sc
    }
}
