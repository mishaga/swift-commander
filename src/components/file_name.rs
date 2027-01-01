//! Validation shared by dialogs that ask for a new file/directory name.

use crate::utils::{fs_util, paths};

/// Returns a human-readable problem with using `name` as a new entry inside
/// `directory`, or `None` if it is acceptable.
pub fn validation_error(name: &str, directory: &str) -> Option<String> {
    syntax_error(name).or_else(|| {
        fs_util::entry_exists(&paths::join(directory, name))
            .then(|| "Target already exists".to_string())
    })
}

/// The same for giving the entry at `source` the name `name` inside `directory`.
/// There it may "already exist" merely as itself: on a case-insensitive
/// filesystem that is what renaming `readme` to `README` looks like.
pub fn rename_error(source: &str, name: &str, directory: &str) -> Option<String> {
    if fs_util::is_same_entry(source, &paths::join(directory, name)) {
        return syntax_error(name);
    }
    validation_error(name, directory)
}

fn syntax_error(name: &str) -> Option<String> {
    if name.is_empty() {
        return Some("Name cannot be empty".to_string());
    }
    if name == "." || name == ".." {
        return Some("Invalid name".to_string());
    }
    if name.contains('/') {
        return Some("Name cannot contain '/'".to_string());
    }
    if name.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7F) {
        return Some("Name has invalid characters".to_string());
    }
    None
}

#[cfg(test)]
mod tests;
