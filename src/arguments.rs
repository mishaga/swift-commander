//! What the command line asks for.

use std::ffi::OsString;
use std::fs;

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
    Run { directory: Option<String> },
    Help,
    Version,
}

/// Read the arguments that follow the program's name. What comes after `--` is
/// never an option, so a directory may be called `-v`.
pub fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Request, String> {
    let mut directory: Option<String> = None;
    let mut options_ended = false;
    for argument in arguments {
        let argument = argument
            .into_string()
            .map_err(|raw| format!("not valid UTF-8: {}", raw.to_string_lossy()))?;
        if !options_ended && argument.starts_with('-') {
            match argument.as_str() {
                "--" => options_ended = true,
                "-h" | "--help" => return Ok(Request::Help),
                "-v" | "--version" => return Ok(Request::Version),
                _ => return Err(format!("unknown option: {argument}")),
            }
        } else if directory.is_some() {
            return Err(format!("unexpected argument: {argument}"));
        } else {
            directory = Some(argument);
        }
    }
    Ok(Request::Run { directory })
}

/// The absolute path of a `directory` given on the command line, or why it
/// cannot be opened.
pub fn resolve(directory: &str) -> Result<String, String> {
    let current = std::env::current_dir()
        .map(|path| fs_util::to_string(&path))
        .unwrap_or_else(|_| "/".to_string());
    let absolute = if directory.starts_with('/') {
        directory.to_string()
    } else {
        paths::join(&current, directory)
    };
    let path = paths::standardizing(&absolute);
    match fs::read_dir(&path) {
        Ok(_) => Ok(path),
        Err(e) => Err(format!("{directory}: {}", fs_util::message(&e))),
    }
}

#[cfg(test)]
mod tests;
