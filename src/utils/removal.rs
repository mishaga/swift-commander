//! Removes files and directory trees one entry at a time, so that a long removal
//! can show progress and be stopped.
//!
//! Inside a tree everything is addressed relative to an open directory and
//! symlinks are not followed: whoever replaces a directory by a link while it is
//! being removed must not get us to empty the place the link leads to.
//!
//! What a move has copied is removed more carefully: only entries that are still what was
//! copied go, and whatever has appeared or changed since then stays (`Stamp`).

use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, CString, OsStr};
use std::fs::{File, Metadata, Permissions};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Entries `clean` removes at a time.
const BATCH: usize = 64;
/// How many directories are kept open at most, of a tree of any depth: the system limits how
/// many a program may have. Not less than two, see `reopen_parent`.
const OPEN_LEVELS: usize = 32;

/// What tells whether an entry is still the one that was looked at. Not its inode number:
/// FAT and some network filesystems make those up as they go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stamp {
    kind: libc::mode_t,
    /// Size and modification time; nothing for a directory, whose entries have stamps of
    /// their own.
    content: Option<(i64, i64, i64)>,
}

impl Stamp {
    pub fn of(meta: &Metadata) -> Stamp {
        let content = (meta.size() as i64, meta.mtime(), meta.mtime_nsec());
        Stamp::new(meta.mode() as libc::mode_t, content)
    }

    fn of_stat(meta: &libc::stat) -> Stamp {
        Stamp::new(
            meta.st_mode,
            (meta.st_size, meta.st_mtime, meta.st_mtime_nsec),
        )
    }

    fn new(mode: libc::mode_t, content: (i64, i64, i64)) -> Stamp {
        let kind = mode & libc::S_IFMT;
        Stamp {
            kind,
            content: (kind != libc::S_IFDIR).then_some(content),
        }
    }

    fn is_directory(self) -> bool {
        self.kind == libc::S_IFDIR
    }
}

/// A directory being emptied.
struct Level {
    /// `None` while it is closed because it is too far above the one being emptied.
    directory: Option<File>,
    /// Its device and inode number, to know it again.
    id: (u64, u64),
    /// Its name in the level above, or its whole path if it is a root.
    name: CString,
    /// What is left in it. Listed in advance: reading on while entries disappear
    /// may skip some.
    entries: Vec<CString>,
    /// Whether something in it is left alone, so that it has to stay too.
    is_kept: bool,
}

pub struct Removal {
    roots: VecDeque<PathBuf>,
    levels: Vec<Level>,
    /// Path of the directory being emptied.
    place: PathBuf,
    /// If set, only entries found here go, and only if they have not changed.
    known: Option<HashMap<PathBuf, Stamp>>,
    /// Whether directories are made writable first.
    unlocks: bool,
    /// Entries removed so far, at any depth.
    pub removed: usize,
    /// Entries left alone because they are not `known`, and the first of them. What is in
    /// an unknown directory is not counted.
    pub kept: usize,
    pub first_kept: PathBuf,
    /// The entry the last failure was about: a path for a root, or just a name.
    pub failed: PathBuf,
}

impl Removal {
    pub fn new(roots: impl IntoIterator<Item = PathBuf>) -> Removal {
        Removal {
            roots: roots.into_iter().collect(),
            levels: Vec::new(),
            place: PathBuf::new(),
            known: None,
            unlocks: false,
            removed: 0,
            kept: 0,
            first_kept: PathBuf::new(),
            failed: PathBuf::new(),
        }
    }

    /// For the originals of copies. `known` has every entry that was copied, by its path
    /// as it follows from that of its root.
    pub fn of_copied(
        roots: impl IntoIterator<Item = PathBuf>,
        known: HashMap<PathBuf, Stamp>,
    ) -> Removal {
        Removal {
            known: Some(known),
            ..Removal::new(roots)
        }
    }

    /// For what an operation of our own has left unfinished. Write-protected directories
    /// are no obstacle there: an archive may contain some, or the original of a copy.
    pub fn of_leftovers(path: PathBuf) -> Removal {
        Removal {
            unlocks: true,
            ..Removal::new([path])
        }
    }

    /// Go on for a moment, passing over what cannot be removed. False once there is
    /// nothing left to do.
    pub fn clean(&mut self) -> bool {
        (0..BATCH).all(|_| !matches!(self.step(), Ok(false)))
    }

    /// Remove one entry, or look into one directory. False once there is nothing
    /// left. After a failure the rest of that root stays, and the next call goes
    /// on to the next one.
    pub fn step(&mut self) -> io::Result<bool> {
        let result = self.advance();
        if result.is_err() {
            self.levels.clear();
        }
        result
    }

    fn advance(&mut self) -> io::Result<bool> {
        if let Some(level) = self.levels.last_mut() {
            if let Some(name) = level.entries.pop() {
                let result = self.remove(&name);
                self.note_failure(&name, result)?;
            } else if let Some(Level { name, is_kept, .. }) = self.levels.pop() {
                self.place.pop();
                let result = self.reopen_parent();
                self.note_failure(&name, result)?;
                if is_kept {
                    self.keep_parent();
                    return Ok(true);
                }
                let result = self.unlink(&name, libc::AT_REMOVEDIR);
                self.note_failure(&name, result)?;
            }
            return Ok(true);
        }
        let Some(root) = self.roots.pop_front() else {
            return Ok(false);
        };
        self.place = PathBuf::new();
        let name = CString::new(root.into_os_string().into_vec())?;
        let result = self.remove(&name);
        self.note_failure(&name, result)?;
        Ok(true)
    }

    fn note_failure(&mut self, name: &CStr, result: io::Result<()>) -> io::Result<()> {
        if result.is_err() {
            self.failed = Path::new(OsStr::from_bytes(name.to_bytes())).to_path_buf();
        }
        result
    }

    fn remove(&mut self, name: &CStr) -> io::Result<()> {
        let stamp = stamp_of(self.parent(), name)?;
        let path = self.place.join(OsStr::from_bytes(name.to_bytes()));
        if let Some(known) = &self.known
            && known.get(&path) != Some(&stamp)
        {
            if self.kept == 0 {
                self.first_kept = path;
            }
            self.kept += 1;
            self.keep_parent();
            return Ok(());
        }
        if !stamp.is_directory() {
            return self.unlink(name, 0);
        }
        let mut opened = open_directory(self.parent(), name);
        let denied = |e: &io::Error| e.kind() == io::ErrorKind::PermissionDenied;
        if self.unlocks && opened.as_ref().is_err_and(denied) {
            unlock(self.parent(), name)?;
            opened = open_directory(self.parent(), name);
        }
        match opened {
            Ok(directory) => {
                if self.unlocks {
                    directory.set_permissions(Permissions::from_mode(0o700))?;
                }
                let meta = directory.metadata()?;
                let entries = names_in(&directory)?;
                if let Some(far) = self.levels.len().checked_sub(OPEN_LEVELS) {
                    self.levels[far].directory = None;
                }
                self.levels.push(Level {
                    directory: Some(directory),
                    id: (meta.dev(), meta.ino()),
                    name: name.to_owned(),
                    entries,
                    is_kept: false,
                });
                self.place = path;
                Ok(())
            }
            // An empty directory can go even if we may not look inside.
            Err(e) => self.unlink(name, libc::AT_REMOVEDIR).map_err(|_| e),
        }
    }

    /// Open the directory above the one being emptied again if it was closed. That is done one
    /// level ahead, while the way up is known to be open: an entry of the lower one has just been
    /// looked into. Whoever has moved that one meanwhile must not get us to empty another place.
    fn reopen_parent(&mut self) -> io::Result<()> {
        let [.., parent, level] = &mut self.levels[..] else {
            return Ok(());
        };
        if let (None, Some(directory)) = (&parent.directory, &level.directory) {
            let opened = open_directory(directory.as_raw_fd(), c"..")?;
            let meta = opened.metadata()?;
            if (meta.dev(), meta.ino()) != parent.id {
                return Err(io::Error::from_raw_os_error(libc::ENOENT));
            }
            parent.directory = Some(opened);
        }
        Ok(())
    }

    /// The directory being emptied will not become empty.
    fn keep_parent(&mut self) {
        if let Some(level) = self.levels.last_mut() {
            level.is_kept = true;
        }
    }

    fn unlink(&mut self, name: &CStr, flags: libc::c_int) -> io::Result<()> {
        // SAFETY: `name` is a valid C string, the descriptor is open.
        check(unsafe { libc::unlinkat(self.parent(), name.as_ptr(), flags) })?;
        self.removed += 1;
        Ok(())
    }

    /// Descriptor of the directory names are relative to now.
    fn parent(&self) -> libc::c_int {
        let level = self.levels.last();
        let directory = level.and_then(|level| level.directory.as_ref());
        directory.map_or(libc::AT_FDCWD, |directory| directory.as_raw_fd())
    }
}

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

/// The stamp of the entry itself; that of a link has nothing to do with its target.
fn stamp_of(parent: libc::c_int, name: &CStr) -> io::Result<Stamp> {
    // SAFETY: `name` is a valid C string and `meta` is ours to fill.
    unsafe {
        let mut meta: libc::stat = std::mem::zeroed();
        check(libc::fstatat(
            parent,
            name.as_ptr(),
            &mut meta,
            libc::AT_SYMLINK_NOFOLLOW,
        ))?;
        Ok(Stamp::of_stat(&meta))
    }
}

fn open_directory(parent: libc::c_int, name: &CStr) -> io::Result<File> {
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `name` is a valid C string; the new descriptor is owned by nobody
    // else.
    unsafe { check(libc::openat(parent, name.as_ptr(), flags)).map(|fd| File::from_raw_fd(fd)) }
}

/// Give us every right to a directory that cannot even be opened.
fn unlock(parent: libc::c_int, name: &CStr) -> io::Result<()> {
    // SAFETY: `name` is a valid C string.
    check(unsafe { libc::fchmodat(parent, name.as_ptr(), 0o700, libc::AT_SYMLINK_NOFOLLOW) })?;
    Ok(())
}

fn names_in(directory: &File) -> io::Result<Vec<CString>> {
    let fd = directory.try_clone()?.into_raw_fd();
    let mut names = Vec::new();
    // SAFETY: the stream takes over the duplicated descriptor and is closed
    // below; an entry is copied before the next one is read.
    unsafe {
        let stream = libc::fdopendir(fd);
        if stream.is_null() {
            let error = io::Error::last_os_error();
            libc::close(fd);
            return Err(error);
        }
        loop {
            // An error looks like the end here; the directory then turns out not
            // to be empty, which is reported.
            let entry = libc::readdir(stream);
            if entry.is_null() {
                break;
            }
            let name = CStr::from_ptr((*entry).d_name.as_ptr());
            if name != c"." && name != c".." {
                names.push(name.to_owned());
            }
        }
        libc::closedir(stream);
    }
    Ok(names)
}

#[cfg(test)]
mod tests;
