//! Path helpers the app's navigation relies on. They work on `Path`s, as a file
//! name need not be UTF-8 and would not survive the trip through a `String`.

use std::ffi::{CStr, CString, OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};

use super::system_accounts;

/// The last path component: `/a/b` → `b`, `/a/b/` → `b`, `/` → `/`.
pub fn last_component(path: impl AsRef<Path>) -> OsString {
    let path = path.as_ref();
    // The components of `//` are those of `/`.
    path.file_name()
        .unwrap_or(path.components().as_path().as_os_str())
        .to_os_string()
}

/// The path with its last component removed: `/a/b` → `/a`, `/a` → `/`,
/// `/` → `/`, `a` → `` (empty, i.e. the current directory).
pub fn deleting_last_component(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    path.parent()
        .unwrap_or(path.components().as_path())
        .to_path_buf()
}

/// The current user's home directory (`$HOME`, falling back to the passwd
/// database, then to `/`).
pub fn home_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) {
        return home.into();
    }
    // SAFETY: the entry is used before any other call could replace it.
    unsafe { home_of(libc::getpwuid(libc::getuid())) }.unwrap_or_else(|| "/".into())
}

/// The home directory in a passwd entry, if there is one.
///
/// # Safety
/// `entry` must be null or a valid entry.
unsafe fn home_of(entry: *const libc::passwd) -> Option<PathBuf> {
    unsafe {
        if entry.is_null() || (*entry).pw_dir.is_null() {
            return None;
        }
        let home = CStr::from_ptr((*entry).pw_dir).to_bytes().to_vec();
        Some(OsString::from_vec(home).into())
    }
}

/// Expand a leading `~` (the current user) or `~name` (another account) into
/// the matching home directory; anything else is returned unchanged.
pub fn expanding_tilde(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    let mut components = path.components();
    let first = components.next().map_or(OsStr::new(""), |c| c.as_os_str());
    let home = match first.as_bytes().strip_prefix(b"~") {
        None => None,
        Some(b"") => Some(home_dir()),
        Some(user) => home_of_user(user),
    };
    let rest = components.as_path();
    match home {
        None => path.to_path_buf(),
        // Joining nothing would leave a trailing slash.
        Some(home) if rest.as_os_str().is_empty() => home,
        Some(home) => home.join(rest),
    }
}

fn home_of_user(user: &[u8]) -> Option<PathBuf> {
    let name = CString::new(user).ok()?;
    system_accounts::uid_for_user(name.to_str().ok()?)?;
    // SAFETY: `name` is a valid C string; the entry is used at once.
    unsafe { home_of(libc::getpwnam(name.as_ptr())) }
}

/// Standardise a path the way the app's navigation expects.
///
/// * `~` and `~user` expand to the matching home directory.
/// * Empty (`//`) and current-directory (`/./`) components collapse away, as
///   does a trailing separator.
/// * In an **absolute** path, `..` is resolved against the real directory
///   structure — symlinked components are followed first, so `dir/link/..`
///   lands where the link actually points. Components that do not exist are
///   still collapsed lexically, so a path can be standardised before it is
///   created. Symlinks are otherwise left alone: a path with no `..` in it is
///   never rewritten through a link.
/// * In a **relative** path `..` is kept verbatim — there is no base directory
///   to resolve it against — and an empty result becomes `.`.
/// * A leading `/private` is dropped when the shortened path leads to the same
///   place, so the panel shows `/tmp/x` rather than `/private/tmp/x` on macOS,
///   where the short forms are symlinks into `/private`.
pub fn standardizing(path: impl AsRef<Path>) -> PathBuf {
    let expanded = expanding_tilde(path);
    let clean: PathBuf = expanded
        .components()
        .filter(|c| *c != Component::CurDir)
        .collect();

    if clean.is_relative() {
        return if clean.as_os_str().is_empty() {
            ".".into()
        } else {
            clean
        };
    }
    let resolved = if clean.components().any(|c| c == Component::ParentDir) {
        resolving_symlinks(&clean)
    } else {
        clean
    };
    strip_private_prefix(resolved)
}

/// Walk an absolute path component by component, following any symlink as it is
/// reached and popping a component for each `..`, so the result names the
/// directory `..` really leads to. Missing components are simply kept (and
/// popped by a later `..`); the follow loop is bounded so a symlink cycle cannot
/// spin forever.
fn resolving_symlinks(path: &Path) -> PathBuf {
    let mut resolved = PathBuf::from("/");
    let mut hops = 0;
    for component in path.components() {
        step(&mut resolved, component);
        // Reading something that is not a link fails.
        while hops < 32
            && let Ok(target) = std::fs::read_link(&resolved)
        {
            hops += 1;
            resolved.pop(); // the link itself; its target replaces it
            for piece in target.components() {
                step(&mut resolved, piece);
            }
        }
    }
    resolved
}

fn step(path: &mut PathBuf, component: Component) {
    match component {
        Component::ParentDir => {
            path.pop();
        }
        Component::CurDir => {}
        // Pushing the root starts over from it.
        other => path.push(other),
    }
}

/// Drop a leading `/private` when the shortened path leads to the same place. On
/// macOS `/tmp`, `/var` and `/etc` are symlinks into `/private`, so this is what
/// keeps the panel title showing the short form the user typed. Elsewhere
/// `/private/x` and `/x` may well be two different directories.
fn strip_private_prefix(path: PathBuf) -> PathBuf {
    let Ok(rest) = path.strip_prefix("/private") else {
        return path;
    };
    let Some(first) = rest.components().next() else {
        return path;
    };
    // Only the first component can be such a link; the rest is the same below it.
    let leads_back = std::fs::canonicalize(Path::new("/").join(first))
        .is_ok_and(|real| real == Path::new("/private").join(first));
    if leads_back {
        Path::new("/").join(rest)
    } else {
        path
    }
}

#[cfg(test)]
mod tests;
