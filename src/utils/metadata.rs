//! Gives a finished copy what its original has besides the content: mode,
//! timestamps, extended attributes, access control lists and, for a move, the owner.
//!
//! All of it is best effort. FAT and some network filesystems support little of
//! this, only root may give files away, and a copy without it is still a good copy.

use std::ffi::CString;
use std::fs::{File, FileTimes, Metadata, Permissions};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

/// Mode bits that lend the rights of the owner or the group to whoever runs the file.
const SET_ID: u32 = 0o6000;

/// Make `copy` like `original`, whose metadata was `meta` when it was looked at. A
/// moved entry (`is_move`) also keeps its owner; a copy belongs to who made it.
pub fn copy(original: &File, copy: &File, meta: &Metadata, is_move: bool) {
    let mut mode = meta.mode() & 0o7777;
    // The owner goes first: changing it takes away set-id bits and capabilities.
    if is_move {
        give_to_owner(copy, meta);
    }
    // In other hands they would lend the rights of somebody else: of whoever copies, most
    // of all. On a directory they lend nothing, its new entries merely get its group.
    if !meta.is_dir() && !has_same_owner(copy, meta) {
        mode &= !SET_ID;
    }
    copy_attributes(original, copy, is_move);
    copy_times(copy, meta);
    let _ = copy.set_permissions(Permissions::from_mode(mode));
    #[cfg(target_os = "macos")]
    copy_hidden_flag(copy, meta);
    copy_acl(original, copy);
}

fn copy_times(copy: &File, meta: &Metadata) {
    let (Ok(accessed), Ok(modified)) = (meta.accessed(), meta.modified()) else {
        return;
    };
    let times = FileTimes::new()
        .set_accessed(accessed)
        .set_modified(modified);
    // Linux has no way to set the time of creation.
    #[cfg(target_os = "macos")]
    if let Ok(created) = meta.created() {
        use std::os::macos::fs::FileTimesExt;
        if copy.set_times(times.set_created(created)).is_ok() {
            return;
        }
    }
    let _ = copy.set_times(times);
}

/// What Finder does not show. The other flags are not copied: a locked copy could neither
/// be put in the place of what it replaces nor be removed after a cancel.
#[cfg(target_os = "macos")]
fn copy_hidden_flag(copy: &File, meta: &Metadata) {
    use std::os::macos::fs::MetadataExt as _;
    if meta.st_flags() & libc::UF_HIDDEN != 0
        && let Ok(now) = copy.metadata()
    {
        // SAFETY: the descriptor is open.
        unsafe { libc::fchflags(copy.as_raw_fd(), now.st_flags() | libc::UF_HIDDEN) };
    }
}

/// Give the copy the owner and the group of its original, as far as that is permitted.
fn give_to_owner(copy: &File, meta: &Metadata) {
    const SAME: libc::uid_t = libc::uid_t::MAX;
    let fd = copy.as_raw_fd();
    // SAFETY: the descriptor is open.
    unsafe {
        if libc::fchown(fd, meta.uid(), meta.gid()) != 0 {
            // Who may not give a file away may still have it in another group.
            libc::fchown(fd, SAME, meta.gid());
        }
    }
}

/// Whether the copy has the owner and the group of its original.
fn has_same_owner(copy: &File, meta: &Metadata) -> bool {
    copy.metadata()
        .is_ok_and(|copy| (copy.uid(), copy.gid()) == (meta.uid(), meta.gid()))
}

/// The same for the symlink at `link`, which cannot be opened: its times and, for a move,
/// its owner.
pub fn copy_to_link(link: &Path, meta: &Metadata, is_move: bool) {
    let Ok(path) = CString::new(link.as_os_str().as_bytes()) else {
        return;
    };
    let time = |tv_sec, tv_nsec| libc::timespec { tv_sec, tv_nsec };
    let times = [
        time(meta.atime(), meta.atime_nsec()),
        time(meta.mtime(), meta.mtime_nsec()),
    ];
    // SAFETY: `path` is a valid C string and `times` has the two values asked for.
    unsafe {
        if is_move {
            libc::lchown(path.as_ptr(), meta.uid(), meta.gid());
        }
        libc::utimensat(
            libc::AT_FDCWD,
            path.as_ptr(),
            times.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        );
    }
}

/// Finder tags and resource forks are attributes too.
#[cfg(target_os = "macos")]
fn copy_attributes(original: &File, copy: &File, _is_move: bool) {
    copy_file_part(original, copy, libc::COPYFILE_XATTR);
}

/// Done last, as a list may forbid to change anything else.
#[cfg(target_os = "macos")]
fn copy_acl(original: &File, copy: &File) {
    copy_file_part(original, copy, libc::COPYFILE_ACL);
}

#[cfg(target_os = "macos")]
fn copy_file_part(original: &File, copy: &File, part: libc::copyfile_flags_t) {
    // SAFETY: both descriptors are open, and no state is passed.
    unsafe {
        libc::fcopyfile(
            original.as_raw_fd(),
            copy.as_raw_fd(),
            std::ptr::null_mut(),
            part,
        )
    };
}

/// Access control lists are among the attributes here.
#[cfg(target_os = "linux")]
fn copy_attributes(original: &File, copy: &File, is_move: bool) {
    let (from, to) = (original.as_raw_fd(), copy.as_raw_fd());
    // SAFETY: the descriptor is open, `list` is writable for `size` bytes.
    let names = sized(|list, size| unsafe { libc::flistxattr(from, list.cast(), size) });
    for name in names.unwrap_or_default().split_inclusive(|&b| b == 0) {
        let Ok(name) = std::ffi::CStr::from_bytes_with_nul(name) else {
            continue;
        };
        // The SELinux label of a new file depends on where it is.
        if name == c"security.selinux" && !is_move {
            continue;
        }
        // SAFETY: as above, and `name` is a valid C string.
        let value = sized(|value, size| unsafe {
            libc::fgetxattr(from, name.as_ptr(), value.cast(), size)
        });
        if let Some(value) = value {
            // SAFETY: `value` is readable for its length.
            unsafe { libc::fsetxattr(to, name.as_ptr(), value.as_ptr().cast(), value.len(), 0) };
        }
    }
}

#[cfg(target_os = "linux")]
fn copy_acl(_original: &File, _copy: &File) {}

/// What `call` writes into a buffer. Given no room it tells how much it needs.
#[cfg(target_os = "linux")]
fn sized(call: impl Fn(*mut u8, usize) -> isize) -> Option<Vec<u8>> {
    let size = usize::try_from(call(std::ptr::null_mut(), 0)).ok()?;
    if size == 0 {
        return Some(Vec::new());
    }
    let mut buffer = vec![0; size];
    let size = usize::try_from(call(buffer.as_mut_ptr(), size)).ok()?;
    buffer.truncate(size);
    Some(buffer)
}

#[cfg(test)]
mod tests;
