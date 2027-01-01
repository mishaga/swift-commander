//! What the command line asks for.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use crate::utils::{fs_util, paths};

pub const HELP: &str = "\
Usage: sc [DIRECTORY]

A two-panel terminal file manager. The left panel opens in DIRECTORY, or in the
current directory if it is not given. Press F1 inside for the list of keys.

Options:
  -h, --help     Show this help
  -v, --version  Show the version
";

#[derive(PartialEq, Eq, Debug)]
pub enum Request {
    Run { directory: Option<OsString> },
    Help,
    Version,
}

/// Read the arguments that follow the program's name. What comes after `--` is
/// never an option, so a directory may be called `-v`.
pub fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Request, String> {
    let mut directory: Option<OsString> = None;
    let mut options_ended = false;
    for argument in arguments {
        if !options_ended && argument.as_bytes().starts_with(b"-") {
            match argument.to_str() {
                Some("--") => options_ended = true,
                Some("-h" | "--help") => return Ok(Request::Help),
                Some("-v" | "--version") => return Ok(Request::Version),
                _ => return Err(format!("unknown option: {}", argument.display())),
            }
        } else if directory.is_some() {
            return Err(format!("unexpected argument: {}", argument.display()));
        } else {
            directory = Some(argument);
        }
    }
    Ok(Request::Run { directory })
}

/// The absolute path of a `directory` given on the command line, or why it
/// cannot be opened.
pub fn resolve(directory: &OsStr) -> Result<PathBuf, String> {
    let current = std::env::current_dir().unwrap_or_else(|_| "/".into());
    // An absolute directory replaces the current one.
    let path = paths::standardizing(current.join(directory));
    match fs::read_dir(&path) {
        Ok(_) => Ok(path),
        Err(e) => Err(format!("{}: {}", directory.display(), fs_util::message(&e))),
    }
}

#[cfg(test)]
mod tests;
