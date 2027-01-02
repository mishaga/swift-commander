//! A cancellable, progress-reporting file/directory copy — or move — of one or
//! more top-level entries (a marked set is one job).
//!
//! Every source tree is first scanned into a flat list of operations (make
//! directory, copy file, recreate symlink) so the total byte count is known; then
//! they are carried out. `pump(max_bytes)` performs a bounded slice of either per
//! call, letting the caller redraw the progress and poll for a cancel key between
//! slices.
//!
//! When `is_move` is set the source trees are removed once the copy completes
//! successfully; this is how a cross-filesystem move is carried out (a
//! same-filesystem move is an instant rename handled by `App`, never reaching
//! this type). A cancelled or failed job leaves the sources untouched and
//! removes only the partially-written destination — destinations already
//! completed stay in place. Only when everything has been copied are the sources
//! removed, once the copies are safely on the disk; a cancel then keeps what is left of them, and the copies.
//!
//! Nothing is skipped and nothing is overwritten. An entry that cannot be read
//! or copied (a pipe, a device) fails the job before it writes anything, because
//! a move would go on to delete it; and every destination is created exclusively,
//! because a name that was free when the dialog checked may be taken by now.

use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use super::job::{Job, Pace, Progress};
use crate::utils::removal::Removal;
use crate::utils::{byte_size, fs_util, metadata, paths};

enum Op {
    MakeDir {
        dst: PathBuf,
    },
    Symlink {
        target: PathBuf,
        dst: PathBuf,
        meta: Metadata,
    },
    CopyFile {
        src: PathBuf,
        dst: PathBuf,
        meta: Metadata,
    },
    /// Give a directory its mode, timestamps and so on. Done after everything else in
    /// the tree: writing into a directory changes its mtime, and a read-only one
    /// cannot be written into, nor removed again if the job fails.
    StampDir {
        src: PathBuf,
        dst: PathBuf,
        meta: Metadata,
    },
}

const CHUNK_SIZE: usize = 256 * 1024;

/// What an operation costs besides the bytes it copies. Without it any number of
/// empty files would fit into one slice.
const OPERATION_COST: usize = 16 * 1024;

/// One top-level entry being copied: where it comes from, where it lands, and
/// where its operations start in `ops`.
struct Root {
    source: PathBuf,
    dest: PathBuf,
    first_op: usize,
}

/// What the job is busy with.
enum Stage {
    Scanning(Scan),
    Copying,
    /// Removing the sources of a move.
    Removing(Removal),
    /// Removing what was partially written, after a failure or a cancel.
    Cleaning(Removal),
}

/// Progress of the walk over the source trees.
struct Scan {
    /// The next root to walk.
    root: usize,
    /// Entries of the current one still to look at, the next one last.
    pending: Vec<(PathBuf, PathBuf)>,
    /// Directories of the current one, parents before their children.
    stamps: Vec<Op>,
}

pub struct CopyJob {
    /// When true this is the copy half of a move: delete the sources on success.
    pub is_move: bool,

    pub total_bytes: u64,
    pub copied_bytes: u64,
    pub current_name: String,
    pub is_finished: bool,
    pub was_cancelled: bool,
    pub error: Option<String>,

    stage: Stage,
    roots: Vec<Root>,
    ops: Vec<Op>,
    op_index: usize,
    input: Option<File>,
    output: Option<File>,
    /// Metadata of the file currently being streamed, applied to the copy only
    /// after it is fully written.
    current_meta: Option<Metadata>,
    /// The destination of the root being copied, once this job has created it —
    /// so what was there before, or appeared meanwhile, is never removed.
    partial: Option<PathBuf>,
}

impl CopyJob {
    pub fn new(pairs: Vec<(PathBuf, PathBuf)>, is_move: bool) -> CopyJob {
        CopyJob {
            is_move,
            total_bytes: 0,
            copied_bytes: 0,
            current_name: pairs
                .first()
                .map(|(_, dest)| name_of(dest))
                .unwrap_or_default(),
            is_finished: false,
            was_cancelled: false,
            error: None,
            stage: Stage::Scanning(Scan {
                root: 0,
                pending: Vec::new(),
                stamps: Vec::new(),
            }),
            roots: pairs
                .into_iter()
                .map(|(source, dest)| Root {
                    source,
                    dest,
                    first_op: 0,
                })
                .collect(),
            ops: Vec::new(),
            op_index: 0,
            input: None,
            output: None,
            current_meta: None,
            partial: None,
        }
    }

    /// Number of top-level entries in the job.
    pub fn root_count(&self) -> usize {
        self.roots.len()
    }

    /// Name of the destination — meaningful only when `root_count()` is 1.
    pub fn dest_name(&self) -> OsString {
        self.roots
            .first()
            .map(|root| paths::last_component(&root.dest))
            .unwrap_or_default()
    }

    /// Copy progress in `0…1`. Treated as complete when there is nothing to copy
    /// (e.g. only empty files or directories).
    pub fn fraction(&self) -> f64 {
        if self.total_bytes == 0 {
            return if self.is_finished { 1.0 } else { 0.0 };
        }
        (self.copied_bytes as f64 / self.total_bytes as f64).min(1.0)
    }

    // MARK: - Scanning

    /// Look at the next entry and queue the operations that copy it.
    fn scan(&mut self) -> Result<(), String> {
        let Stage::Scanning(scan) = &mut self.stage else {
            return Ok(());
        };
        let Some((src, dst)) = scan.pending.pop() else {
            // The tree is complete: its directories are stamped once everything
            // is in them, children before their parents.
            self.ops.extend(scan.stamps.drain(..).rev());
            match self.roots.get_mut(scan.root) {
                Some(root) => {
                    root.first_op = self.ops.len();
                    scan.pending.push((root.source.clone(), root.dest.clone()));
                    scan.root += 1;
                }
                None => self.stage = Stage::Copying,
            }
            return Ok(());
        };

        let unreadable = |e: io::Error| format!("cannot read {}", fs_util::explain(&src, &e));
        // symlink_metadata does not follow symlinks, so links are detectable.
        let meta = fs::symlink_metadata(&src).map_err(unreadable)?;
        if meta.is_symlink() {
            let target = fs::read_link(&src).map_err(unreadable)?;
            self.ops.push(Op::Symlink { target, dst, meta });
        } else if meta.is_dir() {
            self.ops.push(Op::MakeDir { dst: dst.clone() });
            for child in fs_util::children(&src)
                .map_err(unreadable)?
                .into_iter()
                .rev()
            {
                let copy = dst.join(child.file_name().unwrap_or_default());
                scan.pending.push((child, copy));
            }
            scan.stamps.push(Op::StampDir { src, dst, meta });
        } else if meta.is_file() {
            fs_util::check_readable(&src).map_err(unreadable)?;
            self.total_bytes += meta.len();
            self.ops.push(Op::CopyFile { src, dst, meta });
        } else {
            return Err(format!("{} is not a regular file", name_of(&src)));
        }
        Ok(())
    }

    // MARK: - Copying

    /// Perform up to roughly `max_bytes` of work, then return so the caller can
    /// refresh the UI and check for cancellation.
    pub fn pump(&mut self, max_bytes: usize) {
        if self.is_finished {
            return;
        }
        let mut budget = max_bytes;

        while budget > 0 && !self.is_finished {
            match &mut self.stage {
                Stage::Scanning(_) => {
                    budget = budget.saturating_sub(OPERATION_COST);
                    if let Err(problem) = self.scan() {
                        self.fail(&problem);
                    }
                    continue;
                }
                Stage::Removing(_) => {
                    budget = budget.saturating_sub(OPERATION_COST);
                    self.remove_source();
                    continue;
                }
                Stage::Cleaning(leftovers) => {
                    self.is_finished = !leftovers.clean();
                    return;
                }
                Stage::Copying => {}
            }

            // Continue an in-progress file copy.
            if let (Some(input), Some(output)) = (&mut self.input, &mut self.output) {
                let want = budget.min(CHUNK_SIZE);
                let mut buffer = vec![0u8; want];
                let read = match fs_util::read(input, &mut buffer) {
                    Ok(n) => n,
                    Err(e) => {
                        let problem = format!(
                            "cannot read {}: {}",
                            self.current_name,
                            fs_util::message(&e)
                        );
                        self.fail(&problem);
                        return;
                    }
                };
                if read == 0 {
                    // The file is fully written; now give it the source's real
                    // permissions (which may be read-only) and the rest.
                    if let Some(meta) = self.current_meta.take() {
                        metadata::copy(input, output, &meta, self.is_move);
                    }
                    if self.is_move {
                        // The source is going to be deleted, so the copy has to be
                        // on the disk by then, and not just on its way there.
                        if let Err(e) = fs_util::flush(output) {
                            let problem = format!(
                                "cannot write {}: {}",
                                self.current_name,
                                fs_util::message(&e)
                            );
                            self.fail(&problem);
                            return;
                        }
                        budget = 0; // that may have taken long
                    }
                    self.close_streams();
                    self.advance();
                } else {
                    if let Err(e) = output.write_all(&buffer[..read]) {
                        let problem = format!(
                            "cannot write {}: {}",
                            self.current_name,
                            fs_util::message(&e)
                        );
                        self.fail(&problem);
                        return;
                    }
                    self.copied_bytes += read as u64;
                    budget -= read;
                }
                continue;
            }

            // Otherwise start the next operation.
            if self.op_index >= self.ops.len() {
                self.finish();
                return;
            }
            budget = budget.saturating_sub(OPERATION_COST);
            let started = match &self.ops[self.op_index] {
                Op::MakeDir { dst } => fs_util::create_private_dir(dst)
                    .map_err(|e| format!("cannot create {}", fs_util::explain(dst, &e))),
                Op::Symlink { target, dst, meta } => std::os::unix::fs::symlink(target, dst)
                    .map(|()| {
                        if self.is_move {
                            metadata::give_link_to_owner(dst, meta);
                        }
                    })
                    .map_err(|e| format!("cannot create {}", fs_util::explain(dst, &e))),
                Op::StampDir { src, dst, meta } => self
                    .finish_directory(src, dst, meta)
                    .map_err(|e| format!("cannot write {}", fs_util::explain(dst, &e))),
                Op::CopyFile { src, dst, meta } => {
                    self.current_name = name_of(dst);
                    match open_pair(src, dst) {
                        Ok((input, output)) => {
                            self.input = Some(input);
                            self.output = Some(output);
                            self.current_meta = Some(meta.clone());
                            Ok(())
                        }
                        Err(e) => Err(format!("cannot copy {}", fs_util::explain(dst, &e))),
                    }
                }
            };
            if let Err(problem) = started {
                self.fail(&problem);
                return;
            }
            if let Ok(i) = self.root_at(self.op_index) {
                self.partial = Some(self.roots[i].dest.clone());
            }
            // A file is done only when its bytes are: the next iterations stream
            // them.
            if self.input.is_none() {
                self.advance();
            }
        }
    }

    /// Give a directory that is complete the metadata of its original. Where it
    /// cannot be opened it stays without: that is no reason to fail.
    fn finish_directory(&self, src: &Path, dst: &Path, meta: &Metadata) -> io::Result<()> {
        let (Ok(original), Ok(copy)) = (File::open(src), File::open(dst)) else {
            return Ok(());
        };
        metadata::copy(&original, &copy, meta, self.is_move);
        if self.is_move {
            fs_util::flush(&copy)?;
        }
        Ok(())
    }

    /// The root whose first operation is `op`, if there is one.
    fn root_at(&self, op: usize) -> Result<usize, usize> {
        self.roots.binary_search_by_key(&op, |root| root.first_op)
    }

    /// Step to the next operation. Past the last one of a root, its destination
    /// is complete and stays whatever happens next.
    fn advance(&mut self) {
        self.op_index += 1;
        if self.op_index == self.ops.len() || self.root_at(self.op_index).is_ok() {
            self.partial = None;
        }
    }

    /// Abort the copy and go on to remove whatever was partially written;
    /// destinations already fully copied are left in place.
    pub fn cancel(&mut self) {
        match self.stage {
            Stage::Cleaning(_) => return,
            Stage::Removing(_) => self.error = Some(source_not_removed("cancelled")),
            _ => {}
        }
        self.was_cancelled = true;
        self.stop();
    }

    // MARK: - Helpers

    /// Everything is copied. For a move, go on to remove the source trees.
    fn finish(&mut self) {
        if self.is_move {
            if let Err(e) = self.settle() {
                self.fail(&format!("cannot write the copy: {}", fs_util::message(&e)));
                return;
            }
            let sources = self.roots.iter().map(|root| root.source.clone());
            self.stage = Stage::Removing(Removal::new(sources));
        } else {
            self.is_finished = true;
        }
    }

    /// Have the disk itself store everything that was flushed to it, along with the
    /// names of the copies. All of them are in one directory.
    fn settle(&self) -> io::Result<()> {
        let Some(root) = self.roots.first() else {
            return Ok(());
        };
        let Ok(directory) = File::open(paths::deleting_last_component(&root.dest)) else {
            return Ok(()); // it may be writable without being readable
        };
        match directory.sync_all() {
            Err(e) if !matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOTSUP)) => Err(e),
            _ => Ok(()),
        }
    }

    /// Remove one more entry of the sources. Only a failure is reported (the copy
    /// itself already succeeded), the first one; the removal goes on with the
    /// next source, so one stubborn entry doesn't leave every other duplicated.
    fn remove_source(&mut self) {
        let Stage::Removing(removal) = &mut self.stage else {
            return;
        };
        match removal.step() {
            Ok(more) => self.is_finished = !more,
            Err(e) => {
                let problem = source_not_removed(&fs_util::explain(&removal.failed, &e));
                self.error.get_or_insert(problem);
            }
        }
    }

    fn fail(&mut self, message: &str) {
        self.error = Some(message.to_string());
        self.stop();
    }

    /// Write nothing more. What is left to do is to remove the destination being
    /// written, if the job got as far as creating it.
    fn stop(&mut self) {
        self.close_streams();
        match self.partial.take() {
            Some(dest) => self.stage = Stage::Cleaning(Removal::of_leftovers(dest)),
            None => self.is_finished = true,
        }
    }

    fn close_streams(&mut self) {
        if let Some(mut out) = self.output.take() {
            let _ = out.flush();
        }
        self.input = None;
    }
}

impl Job for CopyJob {
    fn advance(&mut self) -> Pace {
        self.pump(4 * CHUNK_SIZE);
        Pace::Busy
    }

    fn cancel(&mut self) {
        CopyJob::cancel(self);
    }

    fn is_finished(&self) -> bool {
        self.is_finished
    }

    fn progress(&self) -> Progress {
        let title = if self.is_move { "Moving" } else { "Copying" };
        let (fraction, detail) = match &self.stage {
            Stage::Scanning(_) => (None, format!("Scanning: {} found", self.ops.len())),
            Stage::Copying => (
                Some(self.fraction()),
                format!(
                    "{} of {}",
                    byte_size::human(self.copied_bytes),
                    byte_size::human(self.total_bytes)
                ),
            ),
            Stage::Removing(removal) => (None, format!("Removing the source: {}", removal.removed)),
            Stage::Cleaning(leftovers) => {
                return Progress::of_cleanup(title, self.current_name.clone(), leftovers.removed);
            }
        };
        Progress {
            title,
            name: self.current_name.clone(),
            fraction,
            detail,
            can_cancel: true,
        }
    }
}

fn source_not_removed(reason: &str) -> String {
    format!("copied, but source not removed: {reason}")
}

/// Open a file and create its copy, writable whatever mode it is going to get,
/// and until then readable by nobody else.
fn open_pair(src: &Path, dst: &Path) -> io::Result<(File, File)> {
    let input = File::open(src)?;
    let output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dst)?;
    Ok((input, output))
}

fn name_of(path: &Path) -> String {
    fs_util::to_string(paths::last_component(path))
}

#[cfg(test)]
mod tests;
