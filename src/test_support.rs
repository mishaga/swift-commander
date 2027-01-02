//! Helpers for the unit tests.

#[path = "../tests/support/temp_dir.rs"]
mod temp_dir;

pub use temp_dir::TempDir;

use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::archive_reader::{ArchiveReader, OpenFailure, Opened, Opening};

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

/// Open the archive at `path`, all at once. `None` if it is not called like one.
pub fn open_archive(path: impl AsRef<Path>) -> Option<Result<ArchiveReader, OpenFailure>> {
    let mut opening = Opening::new(path.as_ref())?;
    loop {
        if let Opened::Done(result) = opening.advance() {
            return Some(*result);
        }
    }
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

/// Set an extended attribute of the file at `path`, if its filesystem has them.
pub fn set_attribute(path: &str, value: &[u8]) -> bool {
    let path = std::ffi::CString::new(path).unwrap();
    let (value, size) = (value.as_ptr().cast(), value.len());
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::setxattr(path.as_ptr(), c"user.note".as_ptr(), value, size, 0, 0) };
    #[cfg(target_os = "linux")]
    let result = unsafe { libc::setxattr(path.as_ptr(), c"user.note".as_ptr(), value, size, 0) };
    result == 0
}

/// What `set_attribute` has set.
pub fn attribute(path: &str) -> Option<Vec<u8>> {
    let path = std::ffi::CString::new(path).unwrap();
    let mut value = vec![0u8; 100];
    let (buffer, size) = (value.as_mut_ptr().cast(), value.len());
    #[cfg(target_os = "macos")]
    let length =
        unsafe { libc::getxattr(path.as_ptr(), c"user.note".as_ptr(), buffer, size, 0, 0) };
    #[cfg(target_os = "linux")]
    let length = unsafe { libc::getxattr(path.as_ptr(), c"user.note".as_ptr(), buffer, size) };
    value.truncate(usize::try_from(length).ok()?);
    Some(value)
}
