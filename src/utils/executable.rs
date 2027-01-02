//! Looks up and launches console programs (used for the chosen file editor and
//! the command prompt).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::fs_util;

/// Absolute path of `name` if it is found as an executable on `PATH`, else
/// `None`. Already-absolute names are checked in place. Resolved before the TUI
/// is suspended so a missing editor becomes a notice rather than a blank screen.
pub fn find(name: impl AsRef<Path>) -> Option<PathBuf> {
    let name = name.as_ref();
    if name.components().count() > 1 {
        return fs_util::is_executable_file(name).then(|| name.to_path_buf());
    }
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin:/usr/local/bin".into());
    std::env::split_paths(&path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(name))
        .find(|candidate| fs_util::is_executable_file(candidate))
}

/// Run `path` with `arguments`, inheriting this process's standard streams and
/// environment, and block until it exits. When `directory` is given the program
/// runs there. Returns the exit status (-1 if a signal ended it), or `None` if it
/// could not be launched.
///
/// The child deliberately stays in *our* process group, which is the terminal's
/// foreground group, so a full-screen editor can drive the terminal directly
/// instead of being stopped by SIGTTIN / SIGTTOU the instant it touches it.
/// (`std::process::Command` inherits the process group unless asked otherwise,
/// so never add `process_group()` here: the child would be stopped and we would
/// hang in the wait.) The caller is responsible for suspending / restoring the TUI around this.
pub fn run(
    path: impl AsRef<OsStr>,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
) -> Option<i32> {
    let mut command = Command::new(path);
    command.args(arguments);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    // Inherited by default, but stated explicitly: the child owns the terminal
    // for the duration of the call.
    command
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    let status = command.status().ok()?;
    Some(status.code().unwrap_or(-1))
}

/// What a program run by `capture` has left.
pub struct Output {
    /// The exit status, or -1 if a signal ended it.
    pub status: i32,
    pub stdout: Vec<u8>,
    /// For a failure notice.
    pub stderr: String,
}

/// Run `path` with `arguments` non-interactively: standard output and error are
/// captured so the child cannot scribble on the TUI, and the call blocks until
/// it exits. Returns `None` if it could not be launched. Unlike `run`, the
/// TUI stays up — use this for quick commands that need no terminal, like the
/// `touch` / `mkdir` shortcuts of the command prompt.
pub fn capture(path: &str, arguments: &[&str], directory: Option<&Path>) -> Option<Output> {
    let mut command = Command::new(path);
    command.args(arguments);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    let output = command.output().ok()?;
    Some(Output {
        status: output.status.code().unwrap_or(-1),
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

#[cfg(test)]
mod tests;
