//! Extraction of one entry of an archive, running alongside the app.

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};

use super::{ArchiveReader, Backend, failure};
use crate::utils::fs_util;

/// A tool at work, unpacking into a directory of our own. Dropping it stops the
/// tool and removes the directory with everything in it, so that a failed or
/// cancelled extraction leaves nothing behind.
pub struct Extraction {
    child: Child,
    running: bool,
    backend: Backend,
    scratch: PathBuf,
    /// What was asked for, for the messages.
    inner: PathBuf,
    /// Where the entry appears inside `scratch`.
    extracted: PathBuf,
    /// A directory the archive has nothing in.
    is_empty_directory: bool,

    /// Files the tool is going to write, in this order, and how many of them it
    /// is known to be done with.
    expected: Vec<(PathBuf, Option<u64>)>,
    complete: usize,
    complete_bytes: u64,
}

impl Extraction {
    /// Start extracting the entry at `inner` (a single file, or a directory and
    /// its whole subtree).
    pub fn start(
        reader: &ArchiveReader,
        inner: &Path,
        is_directory: bool,
    ) -> Result<Extraction, String> {
        let scratch = fs_util::create_temp_dir("sc-extract-")
            .map_err(|_| "cannot create a temporary directory")?;
        let started = Extraction::start_in(&scratch, reader, inner, is_directory);
        if started.is_none() {
            let _ = fs_util::remove_item(&scratch);
        }
        started.ok_or_else(|| failure("extract", inner, b""))
    }

    fn start_in(
        scratch: &Path,
        reader: &ArchiveReader,
        inner: &Path,
        is_directory: bool,
    ) -> Option<Extraction> {
        let root = scratch.join("files");
        fs::create_dir(&root).ok()?;
        // The tools recreate the member's full inner path, so the result lands
        // at the path of the member actually pulled — which is the hard link's
        // target when `inner` names one, since that is where the bytes are.
        let source = reader.resolve(inner);
        let extracted = root.join(&source);

        let patterns = reader.patterns(&source, is_directory);
        let mut command = match reader.backend.extract_into(&reader.path, &patterns, &root) {
            Some(mut command) => {
                command.stdout(Stdio::null());
                command
            }
            None => {
                let mut command = reader.backend.read(&reader.path, &patterns[0])?;
                command.stdout(File::create(&extracted).ok()?);
                command
            }
        };
        // Into a file: nobody reads a pipe while the tool is running, and it
        // would wait forever once that is full.
        command.stderr(File::create(complaint_file(scratch)).ok()?);

        let expected = reader.files_under(&source);
        let mut expected: Vec<_> = expected
            .into_iter()
            .map(|(file, size)| (root.join(file), size))
            .collect();
        expected.dedup();
        Some(Extraction {
            child: command.spawn().ok()?,
            running: true,
            backend: reader.backend,
            scratch: scratch.to_path_buf(),
            inner: inner.to_path_buf(),
            extracted,
            is_empty_directory: is_directory
                && reader.children.get(inner).is_none_or(Vec::is_empty),
            expected,
            complete: 0,
            complete_bytes: 0,
        })
    }

    /// `None` while the tool is running; then where the entry is, to be moved
    /// away before this is dropped, or a human-readable error. A damaged file
    /// must not pass for a good one, so the tool's verdict counts as well.
    pub fn poll(&mut self) -> Option<Result<PathBuf, String>> {
        let status = match self.child.try_wait() {
            Ok(None) => return None,
            Ok(Some(status)) => Some(status),
            Err(_) => None,
        };
        self.running = false;
        // Not `fs_util::exists`: a member that is a symbolic link usually points
        // at something that was not extracted alongside it, and following the
        // link here would read that as "nothing came out".
        let came_out = fs_util::entry_exists(&self.extracted);
        let succeeded = status.is_some_and(|s| self.backend.succeeded(s.code()));
        // unzip matches no files in an empty directory and calls that a failure,
        // so it is recreated here.
        let recreated =
            self.is_empty_directory && !came_out && fs::create_dir_all(&self.extracted).is_ok();
        Some(if recreated || came_out && succeeded {
            Ok(self.extracted.clone())
        } else {
            let complaint = fs::read(complaint_file(&self.scratch)).unwrap_or_default();
            Err(failure("extract", &self.inner, &complaint))
        })
    }

    /// Bytes written so far, judging by the files that have appeared.
    pub fn written(&mut self) -> u64 {
        while let Some((file, size)) = self.expected.get(self.complete) {
            let Ok(meta) = fs::symlink_metadata(file) else {
                break;
            };
            if size.is_none_or(|size| meta.len() < size) {
                return self.complete_bytes + meta.len();
            }
            self.complete_bytes += meta.len();
            self.complete += 1;
        }
        self.complete_bytes
    }

    /// The file being written.
    pub fn current(&self) -> &Path {
        self.expected
            .get(self.complete)
            .or(self.expected.last())
            .map_or(&self.inner, |(file, _)| file)
    }
}

impl Drop for Extraction {
    fn drop(&mut self) {
        if self.running {
            // The whole group: GNU tar has a decompressor working for it.
            // SAFETY: the child is not waited for yet, so the id is still its own.
            unsafe { libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL) };
            let _ = self.child.wait();
        }
        let _ = fs_util::remove_item(&self.scratch);
    }
}

fn complaint_file(scratch: &Path) -> PathBuf {
    scratch.join("complaint")
}

impl ArchiveReader {
    /// Bytes extracting all of `entries` will write, or `None` if the archive
    /// does not tell.
    pub fn size_of<'a>(&self, entries: impl Iterator<Item = &'a Path>) -> Option<u64> {
        let roots: HashSet<PathBuf> = entries.map(|inner| self.resolve(inner)).collect();
        self.files
            .iter()
            .filter(|file| file.ancestors().any(|path| roots.contains(path)))
            .map(|file| self.sizes.get(file).copied())
            .sum()
    }
}
