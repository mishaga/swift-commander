//! Copies the content of one file, the cheapest way the filesystem has for it.
//!
//! Best is a clone: the copy shares the blocks of the original until either is changed, so it
//! takes neither time nor room. APFS, btrfs and XFS have that, within one disk. Linux can also
//! copy without the bytes going through this process, or even through this computer if the disk
//! is a network one. Whatever fails falls back to reading and writing, which then tells what
//! is wrong, if anything is.
//!
//! Holes of a sparse file stay holes. They are recognised by the zeros read from them, not by
//! asking for them (`SEEK_HOLE`): some filesystems have answered that wrong for a file just
//! written, and a move would then delete the only good copy.

use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use super::fs_util;

/// Zeros are left out in pieces of this size.
const HOLE: usize = 16 * 1024;
static ZEROS: [u8; HOLE] = [0; HOLE];

pub struct FileCopy {
    pub input: File,
    pub output: File,
    way: Way,
}

enum Way {
    /// It is complete; so many bytes are still to be reported.
    Cloned(u64),
    /// Have the system do it.
    #[cfg(target_os = "linux")]
    System,
    Stream,
    /// The same, leaving out the zeros.
    Sparse,
}

/// What went wrong: `read` or `write`, and why.
pub type Failure = (&'static str, io::Error);

impl FileCopy {
    /// Open the file at `src`, whose metadata is `meta`, and create its copy, which must not
    /// exist. It is writable whatever mode it is going to get, and readable by nobody else.
    pub fn start(src: &Path, dst: &Path, meta: &Metadata) -> io::Result<FileCopy> {
        let input = File::open(src)?;
        #[cfg(target_os = "macos")]
        if let Some(output) = clone(&input, dst, meta) {
            let way = Way::Cloned(meta.len());
            return Ok(FileCopy { input, output, way });
        }
        let output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(dst)?;
        #[cfg(target_os = "linux")]
        if meta.len() > 0 && clone(&input, &output) {
            let way = Way::Cloned(meta.len());
            return Ok(FileCopy { input, output, way });
        }
        let mut copy = FileCopy::streaming(input, output);
        if meta.blocks() * 512 < meta.len() {
            copy.way = Way::Sparse; // or compressed, which does no harm
        } else {
            #[cfg(target_os = "linux")]
            {
                copy.way = Way::System;
            }
        }
        Ok(copy)
    }

    /// Simply read from one and write to the other.
    pub fn streaming(input: File, output: File) -> FileCopy {
        let way = Way::Stream;
        FileCopy { input, output, way }
    }

    /// Copy up to `max` bytes more and tell how many that were: 0 at the end. A clone is
    /// reported as a whole.
    pub fn step(&mut self, max: usize) -> Result<u64, Failure> {
        match &mut self.way {
            Way::Cloned(size) => return Ok(std::mem::take(size)),
            #[cfg(target_os = "linux")]
            Way::System => {
                // Nothing copied need not be the end: files in /proc seem to be empty.
                if let Some(copied) = copy_range(&self.input, &self.output, max) {
                    return Ok(copied);
                }
                self.way = Way::Stream;
            }
            Way::Stream | Way::Sparse => {}
        }
        let mut buffer = vec![0u8; max];
        let read = fs_util::read(&mut self.input, &mut buffer).map_err(|e| ("read", e))?;
        let bytes = &buffer[..read];
        match self.way {
            Way::Sparse => write_sparse(&mut self.output, bytes),
            _ => self.output.write_all(bytes),
        }
        .map_err(|e| ("write", e))?;
        Ok(read as u64)
    }
}

/// Write `bytes`, but only move on where they are zeros.
fn write_sparse(output: &mut File, bytes: &[u8]) -> io::Result<()> {
    let mut ends_in_hole = false;
    for piece in bytes.chunks(HOLE) {
        ends_in_hole = piece == &ZEROS[..piece.len()];
        if ends_in_hole {
            output.seek(SeekFrom::Current(piece.len() as i64))?;
        } else {
            output.write_all(piece)?;
        }
    }
    if ends_in_hole {
        // Each time rather than once at the end: a disk without sparse files has to write
        // the zeros after all, which should not take long at once.
        let end = output.stream_position()?;
        output.set_len(end)?;
    }
    Ok(())
}

/// Clone `input` to `dst`. `None` if that is not possible; then there is nothing at `dst`
/// that was not there before.
#[cfg(target_os = "macos")]
fn clone(input: &File, dst: &Path, meta: &Metadata) -> Option<File> {
    use std::ffi::CString;
    use std::fs::{self, Permissions};
    use std::os::macos::fs::MetadataExt as _;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;

    /// Of <sys/clonefile.h>. Without this one a broken link at `dst` would be written through.
    const CLONE_NOFOLLOW: u32 = 1;
    /// Even root gets a copy of its own.
    const CLONE_NOOWNERCOPY: u32 = 2;
    /// A clone has the flags of the original. Any but these (such as "locked") would be in
    /// the way, or are not to be copied (see `metadata`).
    const HARMLESS: u32 = libc::UF_HIDDEN | libc::UF_COMPRESSED | libc::UF_TRACKED;

    if meta.st_flags() & !HARMLESS != 0 {
        return None;
    }
    let path = CString::new(dst.as_os_str().as_bytes()).ok()?;
    // SAFETY: the descriptor is open and `path` is a valid C string.
    let result = unsafe {
        libc::fclonefileat(
            input.as_raw_fd(),
            libc::AT_FDCWD,
            path.as_ptr(),
            CLONE_NOFOLLOW | CLONE_NOOWNERCOPY,
        )
    };
    if result != 0 {
        return None;
    }
    // It has the mode of the original too, which may not even let us open it.
    let output = fs::set_permissions(dst, Permissions::from_mode(0o600))
        .and_then(|()| OpenOptions::new().write(true).open(dst));
    if output.is_err() {
        let _ = fs::remove_file(dst);
    }
    output.ok()
}

/// Make `output`, which is empty, a clone of `input`, if that is possible.
#[cfg(target_os = "linux")]
fn clone(input: &File, output: &File) -> bool {
    // SAFETY: both descriptors are open.
    unsafe { libc::ioctl(output.as_raw_fd(), libc::FICLONE, input.as_raw_fd()) == 0 }
}

/// Have the system copy up to `max` bytes from where the files are. `None` if it did not.
#[cfg(target_os = "linux")]
fn copy_range(input: &File, output: &File, max: usize) -> Option<u64> {
    let here = std::ptr::null_mut::<libc::loff_t>();
    // Not through the C library: older ones have no function for it.
    // SAFETY: both descriptors are open, and no offsets are passed.
    let copied = unsafe {
        libc::syscall(
            libc::SYS_copy_file_range,
            input.as_raw_fd(),
            here,
            output.as_raw_fd(),
            here,
            max,
            0 as libc::c_uint,
        )
    };
    u64::try_from(copied).ok().filter(|copied| *copied > 0)
}

#[cfg(test)]
mod tests;
