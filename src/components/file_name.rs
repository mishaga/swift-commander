//! Validation shared by dialogs that ask for a new file/directory name.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use crate::utils::fs_util;

/// Returns a human-readable problem with using `name` as a new entry inside
/// `directory`, or `None` if it is acceptable.
pub fn validation_error(name: impl AsRef<OsStr>, directory: impl AsRef<Path>) -> Option<String> {
    let name = name.as_ref();
    syntax_error(name).or_else(|| {
        fs_util::entry_exists(directory.as_ref().join(name))
            .then(|| "Target already exists".to_string())
    })
}

/// The same for giving the entry at `source` the name `name` inside `directory`.
/// There it may "already exist" merely as itself: on a case-insensitive
/// filesystem that is what renaming `readme` to `README` looks like.
pub fn rename_error(
    source: impl AsRef<Path>,
    name: impl AsRef<OsStr>,
    directory: impl AsRef<Path>,
) -> Option<String> {
    let (name, directory) = (name.as_ref(), directory.as_ref());
    if fs_util::is_same_entry(source, directory.join(name)) {
        return syntax_error(name);
    }
    validation_error(name, directory)
}

/// The same regardless of what there is already.
pub fn syntax_error(name: &OsStr) -> Option<String> {
    if name.is_empty() {
        return Some("Name cannot be empty".to_string());
    }
    if name == "." || name == ".." {
        return Some("Invalid name".to_string());
    }
    if name.as_bytes().contains(&b'/') {
        return Some("Name cannot contain '/'".to_string());
    }
    if name.as_bytes().iter().any(u8::is_ascii_control) {
        return Some("Name has invalid characters".to_string());
    }
    None
}

#[cfg(test)]
mod tests;
