//! Helpers for the unit tests.

#[path = "../tests/support/temp_dir.rs"]
mod temp_dir;

pub use temp_dir::TempDir;

use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// True when the tests run as root, for whom permission bits deny nothing.
pub fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

/// Hold this in tests of the user and group databases, also when a dialog's
/// chooser lists them. The C functions behind them keep the position in the list
/// and the last result in one place per process: fine for the single-threaded
/// app, but tests run in parallel and would get each other's entries.
pub fn lock_accounts() -> MutexGuard<'static, ()> {
    static LISTING: Mutex<()> = Mutex::new(());
    // A test that failed while holding it has broken nothing for the others.
    LISTING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `text` without its ANSI escape sequences, i.e. what lands on the screen.
pub fn visible(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\x1b' {
            out.push(ch);
            continue;
        }
        assert_eq!(chars.next(), Some('['), "only CSI sequences are expected");
        chars.by_ref().find(|c| c.is_ascii_alphabetic());
    }
    out
}

/// Run a system tool in `directory`, failing the test if it fails.
pub fn tool(directory: &str, program: &str, args: &[&str]) {
    let output = Command::new(program)
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap_or_else(|e| panic!("{program} is needed by the tests: {e}"));
    assert!(output.status.success(), "{program} {args:?}: {output:?}");
}
