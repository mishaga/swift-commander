//! Filesystem operations the app performs on whole entries (create, copy,
//! move, remove), with the symlink-aware semantics the UI expects.

use std::ffi::CString;
use std::fs::{self, DirBuilder, File, FileTimes, Metadata, Permissions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// True if `path` exists, following symlinks — so a broken link reads as
/// missing. To find out whether a name is free, use `entry_exists`.
pub fn exists(path: impl AsRef<Path>) -> bool {
    fs::metadata(path).is_ok()
}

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

/// Move `src` to `dst`. A same-filesystem move is an instant rename; a
/// cross-filesystem one falls back to a recursive copy followed by removing the
/// source, so moves out of `/tmp` (a separate volume on some systems) work. If
/// the copy fails, what there is of it is removed again.
pub fn move_item(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> io::Result<()> {
    let (src, dst) = (src.as_ref(), dst.as_ref());
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            if entry_exists(dst) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            if let Err(e) = copy_tree(src, dst) {
                let _ = remove_item(dst);
                return Err(e);
            }
            remove_item(src)
        }
        Err(e) => Err(e),
    }
}

/// Recursively copy a file, symlink or directory tree from `src` to `dst`.
/// Used only as the cross-filesystem half of `move_item`; the interactive F5
/// copy has its own cancellable, progress-reporting implementation in
/// `CopyJob`.
pub fn copy_tree(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> io::Result<()> {
    let (src, dst) = (src.as_ref(), dst.as_ref());
    let meta = fs::symlink_metadata(src)?;
    if meta.is_symlink() {
        return std::os::unix::fs::symlink(fs::read_link(src)?, dst);
    }
    if meta.is_dir() {
        create_private_dir(dst)?;
        for child in children(src)? {
            copy_tree(&child, dst.join(child.file_name().unwrap_or_default()))?;
        }
        stamp(&File::open(dst)?, &meta);
        return Ok(());
    }
    if !meta.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    fs::copy(src, dst)?;
    // The copy already has its mode, which may not let us open it again.
    if let Ok(copy) = File::open(dst) {
        stamp(&copy, &meta);
    }
    Ok(())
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
/// progress starts out like this; `stamp` gives it its real mode once it is
/// filled.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
}

/// Give a finished copy the timestamps and the mode of its original. Best
/// effort: FAT and some network filesystems support neither, and a copy on them
/// is still a good copy.
pub fn stamp(copy: &File, original: &Metadata) {
    if let (Ok(accessed), Ok(modified)) = (original.accessed(), original.modified()) {
        let times = FileTimes::new()
            .set_accessed(accessed)
            .set_modified(modified);
        let _ = copy.set_times(times);
    }
    let _ = copy.set_permissions(Permissions::from_mode(original.mode() & 0o7777));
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
