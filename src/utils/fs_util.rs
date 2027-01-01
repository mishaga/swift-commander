//! Filesystem operations the app performs on whole entries (create, rename,
//! remove), with the symlink-aware semantics the UI expects.

use std::ffi::CString;
use std::fs::{self, DirBuilder, File, Permissions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::paths;

/// True if there is an entry at `path`, be it only a broken link. Writing
/// "over" one of those would create its target somewhere else entirely.
pub fn entry_exists(path: impl AsRef<Path>) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// True if `path` is a regular file, following symlinks. Anything else must not
/// be opened for reading: a pipe blocks until somebody writes to it.
pub fn is_regular_file(path: impl AsRef<Path>) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file())
}

/// True if `old` and `new`, in one directory, are a single entry spelt with
/// different letter case. That is how a case-insensitive filesystem answers for
/// `README` when it has `readme`. Two hard links that differ only in case also
/// share an inode, but then the directory really lists the new name.
pub fn is_same_entry(old: impl AsRef<Path>, new: impl AsRef<Path>) -> bool {
    let (old, new) = (old.as_ref(), new.as_ref());
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    if old == new || lower(old) != lower(new) {
        return false;
    }
    let inode = |p: &Path| fs::symlink_metadata(p).map(|m| (m.dev(), m.ino())).ok();
    if inode(old).is_none() || inode(old) != inode(new) {
        return false;
    }
    let listed = new.parent().and_then(|dir| fs::read_dir(dir).ok());
    listed.is_some_and(|mut entries| {
        !entries.any(|e| e.is_ok_and(|e| Some(e.file_name().as_os_str()) == new.file_name()))
    })
}

/// True if `path` exists and is a directory, following symlinks (a link
/// pointing at a directory counts).
pub fn is_directory(path: impl AsRef<Path>) -> bool {
    fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
}

/// Set the permission bits of `path` — of a symlink itself, not of its target.
/// Links have bits of their own on macOS only; Linux refuses to change them.
pub fn set_mode(path: impl AsRef<Path>, mode: u32) -> io::Result<()> {
    let path = path.as_ref();
    if !fs::symlink_metadata(path)?.is_symlink() {
        return fs::set_permissions(path, Permissions::from_mode(mode));
    }
    let c_path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `c_path` is a valid C string for the duration of the call.
    let result = unsafe {
        libc::fchmodat(
            libc::AT_FDCWD,
            c_path.as_ptr(),
            mode as libc::mode_t,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Remove a file, a symlink, or a directory and everything under it. Symlinks
/// are removed as links — never followed into their target.
pub fn remove_item(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Remove a directory of our own with everything in it, be it write-protected: an
/// archive may contain such directories, and nothing can be removed from them.
pub fn discard(directory: &Path) {
    if remove_item(directory).is_err() {
        unlock_tree(directory);
        let _ = remove_item(directory);
    }
}

/// Give us every right to a directory and to those inside it.
fn unlock_tree(directory: &Path) {
    let Ok(meta) = fs::symlink_metadata(directory) else {
        return;
    };
    if !meta.is_dir() {
        return; // a link is not followed
    }
    let _ = set_mode(directory, meta.permissions().mode() | 0o700);
    for child in children(directory).unwrap_or_default() {
        unlock_tree(&child);
    }
}

/// `rename_new` for a directory that may be write-protected. Such a one cannot be
/// moved elsewhere on some systems (macOS), as its `..` would change.
pub fn rename_new_unlocked(src: &Path, dst: &Path) -> io::Result<()> {
    let result = rename_new(src, dst);
    let denied = |e: &io::Error| e.kind() == io::ErrorKind::PermissionDenied;
    if !result.as_ref().is_err_and(denied) {
        return result;
    }
    let meta = fs::symlink_metadata(src)?;
    let mode = meta.permissions().mode() & 0o7777;
    if !meta.is_dir() || mode & 0o200 != 0 {
        return result; // that is not the reason
    }
    set_mode(src, mode | 0o700)?;
    let result = rename_new(src, dst);
    set_mode(if result.is_ok() { dst } else { src }, mode)?;
    result
}

/// Rename `src` to `dst`, but never over an entry that is already there: the check
/// of a dialog is no guarantee, as the name may have been taken since. Changing
/// only the letter case is fine where the filesystem ignores it.
pub fn rename_new(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> io::Result<()> {
    let (src, dst) = (src.as_ref(), dst.as_ref());
    let Err(error) = rename_exclusively(src, dst) else {
        return Ok(());
    };
    match error.raw_os_error() {
        Some(libc::EEXIST) if is_same_entry(src, dst) => fs::rename(src, dst),
        // Some filesystems (network ones, mostly) cannot rename like this. EINVAL
        // may also mean something else, which the plain rename then reports.
        Some(libc::EINVAL | libc::ENOSYS | libc::ENOTSUP) => {
            if entry_exists(dst) && !is_same_entry(src, dst) {
                return Err(io::Error::from_raw_os_error(libc::EEXIST));
            }
            fs::rename(src, dst)
        }
        _ => Err(error),
    }
}

/// Rename in one step that fails if `dst` exists.
fn rename_exclusively(src: &Path, dst: &Path) -> io::Result<()> {
    let src = CString::new(src.as_os_str().as_bytes())?;
    let dst = CString::new(dst.as_os_str().as_bytes())?;
    // SAFETY: both are valid C strings for the duration of the call.
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(src.as_ptr(), dst.as_ptr(), libc::RENAME_EXCL) };
    // Not through the C library: older ones have no function for it.
    // SAFETY: as above.
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            src.as_ptr(),
            libc::AT_FDCWD,
            dst.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Paths of the entries of `directory`, sorted. They stay `PathBuf`s: a name that
/// is not UTF-8 would not survive the trip through a `String`, and its file
/// would be left out of the copy. Fails if any entry cannot be read.
pub fn children(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(directory)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<io::Result<Vec<PathBuf>>>()?;
    paths.sort();
    Ok(paths)
}

/// Create a directory only its owner can enter. It must not exist yet. A copy in
/// progress starts out like this; `metadata::copy` gives it its real mode once it is
/// filled.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
}

/// Write what the system still holds back of `file` to its disk. That is when a
/// network filesystem admits that it could not store the data. Directories cannot
/// be synchronised everywhere, which is not an error.
pub fn flush(file: &File) -> io::Result<()> {
    loop {
        // Not `sync_all`: on macOS that also empties the cache of the disk, far too
        // slow to do for every file.
        // SAFETY: the descriptor is open.
        if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::EINTR) => {}
            Some(libc::EINVAL | libc::ENOTSUP) => return Ok(()),
            _ => return Err(error),
        }
    }
}

/// `Read::read` that is not put off by a signal: resizing the window interrupts a
/// read that waits, as one from a pipe or a network filesystem does.
pub fn read(source: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    loop {
        match source.read(buffer) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            result => return result,
        }
    }
}

/// Whether the current process may read the file at `path`, and if not, why.
pub fn check_readable(path: &Path) -> io::Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `path` is a valid C string for the duration of the call.
    if unsafe { libc::access(path.as_ptr(), libc::R_OK) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// True if `path` is a regular file (or a link to one) with an execute bit the
/// current process can use — the test used when resolving an editor on `PATH`.
pub fn is_executable_file(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    if !is_regular_file(path) {
        return false;
    }
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    unsafe { libc::access(c.as_ptr(), libc::X_OK) == 0 }
}

/// A short, human-readable form of an I/O error for the status bar: the system
/// message without Rust's trailing ` (os error N)`.
pub fn message(error: &io::Error) -> String {
    let text = error.to_string();
    match text.find(" (os error ") {
        Some(i) => text[..i].to_string(),
        None => text,
    }
}

/// The entry a problem is about, and the problem: `name: Permission denied`.
pub fn explain(path: impl AsRef<Path>, error: &io::Error) -> String {
    let name = to_string(paths::last_component(path));
    format!("{name}: {}", message(error))
}

/// Create a scratch directory of our own, for archive extraction to unpack into.
///
/// `/tmp` is shared on Linux, hence two precautions: nobody else may look inside,
/// and a directory that is already there is never used, whoever made it — the
/// next name is tried instead.
pub fn create_temp_dir(prefix: &str) -> io::Result<PathBuf> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let base = std::env::temp_dir();
    fs::create_dir_all(&base)?;
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!("{prefix}{}-{id}", std::process::id()));
        match create_private_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

/// A path or a file name as text, to be shown: bytes that are not UTF-8 are
/// replaced, so the result may name nothing that exists.
pub fn to_string(path: impl AsRef<Path>) -> String {
    path.as_ref().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests;
