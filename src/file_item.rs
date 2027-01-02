//! One entry shown in a panel: a file, directory or symbolic link.

#[cfg(not(target_os = "macos"))]
use std::ffi::CString;
use std::ffi::OsString;
use std::fs;
#[cfg(not(target_os = "macos"))]
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::archive_reader::ArchiveReader;
use crate::utils::{fs_util, paths, system_accounts};

#[derive(Clone)]
pub struct FileItem {
    /// As the filesystem has it, which need not be UTF-8; see `display_name`.
    pub name: OsString,
    pub is_dir: bool,
    pub is_symlink: bool,
    /// For a pipe, a socket or a device, its letter in `permissions`.
    pub special: Option<char>,
    pub perm: u32,
    /// `None` if it is not known: for a directory until it is counted (F3), and for a
    /// compressed file until it is unpacked.
    pub size: Option<u64>,
    pub owner: String,
    pub group: String,
    /// Creation and last-modification timestamps, `None` when unavailable: an archive
    /// does not tell the former, and not always the latter.
    pub created: Option<SystemTime>,
    pub modified: Option<SystemTime>,
    /// True if `modified` is right only to the day, which is all libarchive prints
    /// for an old file.
    pub modified_day_only: bool,
    /// For a symlink, the path it points to (as stored in the link); else `None`.
    pub link_target: Option<PathBuf>,
    /// True for a symlink whose target does not exist (a broken link).
    pub link_broken: bool,
    /// True for a symlink to a directory, which Enter opens like one.
    pub link_to_dir: bool,
}

impl FileItem {
    /// An entry of an archive: a readable file, until more is known about it.
    pub fn in_archive(name: impl Into<OsString>) -> FileItem {
        FileItem {
            name: name.into(),
            is_dir: false,
            is_symlink: false,
            special: None,
            perm: 0o644,
            size: None,
            owner: String::new(),
            group: String::new(),
            created: None,
            modified: None,
            modified_day_only: false,
            link_target: None,
            link_broken: false,
            link_to_dir: false,
        }
    }

    /// The name as text, for showing and searching.
    pub fn display_name(&self) -> String {
        fs_util::to_string(&self.name)
    }

    /// Single-character indicator distinguishing the kinds of entry: `/` directory,
    /// `@` symbolic link, `|` pipe, `=` socket, `-` character and `+` block device,
    /// ` ` (blank) regular file.
    pub fn indicator(&self) -> &'static str {
        if self.is_symlink {
            return "@";
        }
        if self.is_dir {
            return "/";
        }
        match self.special {
            Some('p') => "|",
            Some('s') => "=",
            Some('c') => "-",
            Some('b') => "+",
            _ => " ",
        }
    }

    /// A directory, or a symlink to one.
    pub fn leads_to_dir(&self) -> bool {
        self.is_dir || self.link_to_dir
    }

    fn is_regular(&self) -> bool {
        !self.is_dir && !self.is_symlink && self.special.is_none()
    }

    /// A regular file with any execute bit set.
    pub fn is_executable(&self) -> bool {
        self.is_regular() && (self.perm & 0o111) != 0
    }

    /// A file whose name says it is an archive Enter can open.
    pub fn is_archive(&self) -> bool {
        self.is_regular() && ArchiveReader::is_archive_name(&self.name)
    }

    /// Unix-style 10-character permission string, e.g. `drwxr-xr-x`. As in `ls`, set-uid,
    /// set-gid and sticky take the place of an execute bit, as a capital letter if that
    /// is not set.
    pub fn permissions(&self) -> String {
        let type_char = if self.is_symlink {
            'l'
        } else if self.is_dir {
            'd'
        } else {
            self.special.unwrap_or('-')
        };
        const FLAGS: [u32; 9] = [
            0o400, 0o200, 0o100, 0o040, 0o020, 0o010, 0o004, 0o002, 0o001,
        ];
        const LETTERS: [char; 9] = ['r', 'w', 'x', 'r', 'w', 'x', 'r', 'w', 'x'];
        // Each belongs to the last letter of a group of three.
        const EXTRA: [(u32, char, char); 3] =
            [(0o4000, 's', 'S'), (0o2000, 's', 'S'), (0o1000, 't', 'T')];
        let mut s = String::with_capacity(10);
        s.push(type_char);
        for i in 0..9 {
            let is_set = self.perm & FLAGS[i] != 0;
            let (flag, with_execute, alone) = EXTRA[i / 3];
            s.push(match (i % 3 == 2 && self.perm & flag != 0, is_set) {
                (true, true) => with_execute,
                (true, false) => alone,
                (false, true) => LETTERS[i],
                (false, false) => '-',
            });
        }
        s
    }

    // MARK: - Listing

    /// List the contents of `directory` in no particular order, with a `..` entry
    /// (unless at root) and without the current `.` directory.
    pub fn list(directory: impl AsRef<Path>) -> Vec<FileItem> {
        let directory = directory.as_ref();
        let mut entries: Vec<FileItem> = Vec::new();
        // The way up is offered from anywhere but root.
        if directory != Path::new("/") {
            let mut parent = paths::deleting_last_component(directory);
            if parent.as_os_str().is_empty() {
                parent.push("/");
            }
            entries.push(FileItem::make("..".into(), &parent));
        }
        if let Ok(read_dir) = fs::read_dir(directory) {
            entries.extend(
                read_dir
                    .flatten()
                    .map(|entry| FileItem::make(entry.file_name(), &entry.path())),
            );
        }
        entries
    }

    fn make(name: OsString, full_path: &Path) -> FileItem {
        // symlink_metadata does not follow symlinks, so links are detectable.
        let meta = fs::symlink_metadata(full_path).ok();
        let is_link = meta
            .as_ref()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let perm = meta.as_ref().map(|m| m.mode() & 0o7777).unwrap_or(0);
        // The length of a directory itself says nothing about what is in it.
        let size = (!is_dir).then(|| meta.as_ref().map_or(0, |m| m.len()));
        let owner = meta
            .as_ref()
            .map(|m| {
                let uid = m.uid();
                system_accounts::user_for_uid(uid).unwrap_or_else(|| uid.to_string())
            })
            .unwrap_or_else(|| "?".to_string());
        let group = meta
            .as_ref()
            .map(|m| {
                let gid = m.gid();
                system_accounts::group_for_gid(gid).unwrap_or_else(|| gid.to_string())
            })
            .unwrap_or_else(|| "?".to_string());
        let created = meta.as_ref().and_then(|m| created_time(full_path, m));
        let modified = meta.as_ref().and_then(|m| m.modified().ok());
        let link_target = if is_link {
            fs::read_link(full_path).ok()
        } else {
            None
        };
        // `metadata` follows symlinks, so it fails for a broken link.
        let target = is_link.then(|| fs::metadata(full_path).ok());
        let link_broken = matches!(target, Some(None));
        let link_to_dir = target.flatten().is_some_and(|m| m.is_dir());

        FileItem {
            name,
            is_dir,
            is_symlink: is_link,
            special: meta.as_ref().and_then(|m| special_letter(m.mode())),
            perm,
            size,
            owner,
            group,
            created,
            modified,
            modified_day_only: false,
            link_target,
            link_broken,
            link_to_dir,
        }
    }
}

/// The letter `ls` has for what is neither a file, a directory nor a link.
pub fn special_letter(mode: u32) -> Option<char> {
    match mode & 0o170000 {
        0o010000 => Some('p'),
        0o020000 => Some('c'),
        0o060000 => Some('b'),
        0o140000 => Some('s'),
        _ => None,
    }
}

/// Timestamp for the Created column.
///
/// Both systems record a real birth time, but on Linux an old kernel or some
/// filesystems do not tell it. The column then shows the inode *change* time
/// (ctime) instead, which is a deliberate stand-in: it also moves on changes such
/// as `chmod`, so it can be later than the file's real creation.
#[cfg(target_os = "macos")]
fn created_time(_path: &Path, meta: &fs::Metadata) -> Option<SystemTime> {
    meta.created().ok()
}

#[cfg(not(target_os = "macos"))]
fn created_time(path: &Path, meta: &fs::Metadata) -> Option<SystemTime> {
    birth_time(path).or_else(|| system_time(meta.ctime(), meta.ctime_nsec()))
}

/// When the entry itself (not what a link leads to) was created, if that is known.
///
/// Not `Metadata::created`: the standard library calls `statx` only with glibc, so
/// in our releases, which are built with musl, it always fails.
#[cfg(not(target_os = "macos"))]
fn birth_time(path: &Path) -> Option<SystemTime> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `path` is a valid C string and `meta` is ours to fill.
    let meta = unsafe {
        let mut meta: libc::statx = std::mem::zeroed();
        let result = libc::statx(
            libc::AT_FDCWD,
            path.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW | libc::AT_NO_AUTOMOUNT,
            libc::STATX_BTIME,
            &mut meta,
        );
        if result != 0 {
            return None;
        }
        meta
    };
    if meta.stx_mask & libc::STATX_BTIME == 0 {
        return None;
    }
    system_time(meta.stx_btime.tv_sec, meta.stx_btime.tv_nsec.into())
}

/// Build a `SystemTime` from a raw `(seconds, nanoseconds)` pair, handling
/// timestamps from before 1970.
#[cfg(not(target_os = "macos"))]
fn system_time(secs: i64, nsecs: i64) -> Option<SystemTime> {
    use std::time::{Duration, UNIX_EPOCH};
    let nanos = nsecs.clamp(0, 999_999_999) as u32;
    if secs >= 0 {
        UNIX_EPOCH.checked_add(Duration::new(secs as u64, nanos))
    } else {
        UNIX_EPOCH
            .checked_sub(Duration::new(secs.unsigned_abs(), 0))?
            .checked_add(Duration::new(0, nanos))
    }
}

#[cfg(test)]
mod tests;
