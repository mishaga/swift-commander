//! Helpers for the unit tests.

#[path = "../tests/support/temp_dir.rs"]
mod temp_dir;

pub use temp_dir::TempDir;

use std::process::Command;

/// True when the tests run as root, for whom permission bits deny nothing.
pub fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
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
