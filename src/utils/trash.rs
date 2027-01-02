//! Moving entries to the Trash of macOS, by the `trash` command that comes with it
//! (since macOS 15, the oldest version we run on). It finds the right Trash on every
//! disk, notes where an entry was, so that Finder can put it back, and may write where
//! we may not: macOS guards `~/.Trash` from programs without Full Disk Access.

use std::ffi::OsStr;
use std::io;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

/// Whether there is a Trash we can use. Elsewhere entries are only ever deleted.
pub const IS_AVAILABLE: bool = cfg!(target_os = "macos");

/// By its full path: other programs of this name are about, and `-s` tells one of them
/// to empty the Trash.
pub const PROGRAM: &str = "/usr/bin/trash";

/// Let `program` begin to move `paths`, which are absolute, as it knows no `--`. It
/// stops at the first one it cannot move, and then complains on its standard error.
pub fn start(program: impl AsRef<OsStr>, paths: &[PathBuf]) -> io::Result<Child> {
    Command::new(program)
        .arg("-s")
        .args(paths)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
}

/// The sentence for the user in what the command has complained. It names the entry
/// and is in the user's language; around it is the dump of an `NSError`:
/// `… Error Domain=NSCocoaErrorDomain Code=513 "“a” couldn’t be moved …" UserInfo={…}`.
pub fn reason(complaint: &str) -> Option<&str> {
    let (_, rest) = complaint.split_once("Error Domain=")?;
    let (_, rest) = rest.split_once(" \"")?;
    let (reason, _) = rest.split_once("\" UserInfo=")?;
    Some(reason)
}

#[cfg(test)]
mod tests;
