//! A cancellable count of what directories hold.
//!
//! It adds up the lengths of the files, like those in the Size column, not the space they
//! take on the disk. Symlinks are not followed, and other filesystems mounted inside are
//! left out: `/proc` has no size, and macOS shows the same files at two places.

use std::ffi::OsString;
use std::fs::{self, Metadata, ReadDir};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::vec;

use super::job::{Job, Pace, Progress};
use crate::utils::fs_util::{self, EntryId};
use crate::utils::tally::Tally;
use crate::utils::{byte_size, paths};

/// Entries looked at between two polls for a key.
const BATCH: usize = 64;

/// The entry being counted.
struct Root {
    name: OsString,
    is_dir: bool,
    device: u64,
    /// Whether all in it could be read so far.
    is_complete: bool,
}

pub struct SizeJob {
    pub root_count: usize,
    /// Name of the first entry — meaningful only when `root_count` is 1.
    pub name: OsString,
    pub tally: Tally<EntryId>,
    /// Entries that could not be read, so that the total is too small.
    pub unreadable: usize,
    pub was_cancelled: bool,
    is_finished: bool,

    waiting: vec::IntoIter<PathBuf>,
    root: Option<Root>,
    /// Directories of the root still to be read.
    directories: Vec<PathBuf>,
    /// The one being read. No other is open, however deep the tree is.
    reading: Option<ReadDir>,
}

impl SizeJob {
    pub fn new(paths: Vec<PathBuf>) -> SizeJob {
        SizeJob {
            root_count: paths.len(),
            name: paths.first().map(paths::last_component).unwrap_or_default(),
            tally: Tally::new(),
            unreadable: 0,
            was_cancelled: false,
            is_finished: false,
            waiting: paths.into_iter(),
            root: None,
            directories: Vec::new(),
            reading: None,
        }
    }

    /// Look at one more entry.
    fn step(&mut self) {
        if let Some(reading) = &mut self.reading {
            match reading.next() {
                Some(Ok(entry)) => match entry.metadata() {
                    Ok(meta) => self.add(&meta, || entry.path()),
                    Err(e) => self.note_failure(&e),
                },
                Some(Err(e)) => {
                    self.reading = None;
                    self.note_failure(&e);
                }
                None => self.reading = None,
            }
        } else if let Some(directory) = self.directories.pop() {
            match fs::read_dir(directory) {
                Ok(reading) => self.reading = Some(reading),
                Err(e) => self.note_failure(&e),
            }
        } else if let Some(root) = self.root.take() {
            let is_counted = root.is_dir && root.is_complete;
            self.tally.finish(is_counted.then_some(&root.name));
        } else if let Some(path) = self.waiting.next() {
            self.begin(path);
        } else {
            self.is_finished = true;
        }
    }

    fn begin(&mut self, path: PathBuf) {
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                self.root = Some(Root {
                    name: paths::last_component(&path),
                    is_dir: meta.is_dir(),
                    device: meta.dev(),
                    is_complete: true,
                });
                self.add(&meta, || path);
            }
            Err(_) => self.unreadable += 1,
        }
    }

    fn add(&mut self, meta: &Metadata, path: impl FnOnce() -> PathBuf) {
        if meta.is_dir() {
            if self.root.as_ref().is_some_and(|r| r.device == meta.dev()) {
                self.directories.push(path());
            }
        } else if meta.is_file() {
            let id = (meta.nlink() > 1).then(|| EntryId::of(meta));
            self.tally.add(meta.len(), id);
        }
    }

    fn note_failure(&mut self, error: &io::Error) {
        // What has just been deleted is not missing from the total.
        if error.kind() != io::ErrorKind::NotFound {
            self.unreadable += 1;
            if let Some(root) = &mut self.root {
                root.is_complete = false;
            }
        }
    }
}

impl Job for SizeJob {
    fn advance(&mut self) -> Pace {
        for _ in 0..BATCH {
            if self.is_finished {
                break;
            }
            self.step();
        }
        Pace::Busy
    }

    fn cancel(&mut self) {
        self.was_cancelled = true;
        self.is_finished = true;
    }

    fn is_finished(&self) -> bool {
        self.is_finished
    }

    fn progress(&self) -> Progress {
        let (size, files) = (byte_size::human(self.tally.total), self.tally.files);
        Progress {
            title: "Counting",
            name: match self.root_count {
                1 => fs_util::to_string(&self.name),
                count => format!("{count} items"),
            },
            fraction: None,
            detail: format!("{size}, {files} files"),
            can_cancel: true,
        }
    }
}

#[cfg(test)]
mod tests;
