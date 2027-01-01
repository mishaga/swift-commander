//! Removes files and directory trees one entry at a time, so that a long removal
//! can show progress and be stopped.
//!
//! Inside a tree everything is addressed relative to an open directory and
//! symlinks are not followed: whoever replaces a directory by a link while it is
//! being removed must not get us to empty the place the link leads to.

use std::collections::VecDeque;
use std::ffi::{CStr, CString, OsStr};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

/// A directory being emptied.
struct Level {
    directory: File,
    /// Its name in the level above, or its whole path if it is a root.
    name: CString,
    /// What is left in it. Listed in advance: reading on while entries disappear
    /// may skip some.
    entries: Vec<CString>,
}

pub struct Removal {
    roots: VecDeque<PathBuf>,
    levels: Vec<Level>,
    /// Entries removed so far, at any depth.
    pub removed: usize,
    /// The entry the last failure was about: a path for a root, or just a name.
    pub failed: PathBuf,
}

impl Removal {
    pub fn new(roots: impl IntoIterator<Item = PathBuf>) -> Removal {
        Removal {
            roots: roots.into_iter().collect(),
            levels: Vec::new(),
            removed: 0,
            failed: PathBuf::new(),
        }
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
            } else if let Some(Level { name, .. }) = self.levels.pop() {
                let result = self.unlink(&name, libc::AT_REMOVEDIR);
                self.note_failure(&name, result)?;
            }
            return Ok(true);
        }
        let Some(root) = self.roots.pop_front() else {
            return Ok(false);
        };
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
        if !is_directory(self.parent(), name)? {
            return self.unlink(name, 0);
        }
        match open_directory(self.parent(), name) {
            Ok(directory) => {
                let entries = names_in(&directory)?;
                self.levels.push(Level {
                    directory,
                    name: name.to_owned(),
                    entries,
                });
                Ok(())
            }
            // An empty directory can go even if we may not look inside.
            Err(e) => self.unlink(name, libc::AT_REMOVEDIR).map_err(|_| e),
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
        self.levels
            .last()
            .map_or(libc::AT_FDCWD, |level| level.directory.as_raw_fd())
    }
}

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

/// Whether the entry itself is a directory; a link to one is not.
fn is_directory(parent: libc::c_int, name: &CStr) -> io::Result<bool> {
    // SAFETY: `name` is a valid C string and `meta` is ours to fill.
    unsafe {
        let mut meta: libc::stat = std::mem::zeroed();
        check(libc::fstatat(
            parent,
            name.as_ptr(),
            &mut meta,
            libc::AT_SYMLINK_NOFOLLOW,
        ))?;
        Ok(meta.st_mode & libc::S_IFMT == libc::S_IFDIR)
    }
}

fn open_directory(parent: libc::c_int, name: &CStr) -> io::Result<File> {
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `name` is a valid C string; the new descriptor is owned by nobody
    // else.
    unsafe { check(libc::openat(parent, name.as_ptr(), flags)).map(|fd| File::from_raw_fd(fd)) }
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
