//! A cancellable, progress-reporting file/directory copy — or move — of one or
//! more top-level entries (a marked set is one job).
//!
//! Every source tree is first scanned into a flat list of operations (make
//! directory, copy file, recreate symlink or hard link) so the total byte count is known; then
//! they are carried out. `pump(max_bytes)` performs a bounded slice of either per
//! call, letting the caller redraw the progress and poll for a cancel key between
//! slices.
//!
//! When `is_move` is set the source trees are removed once the copy completes
//! successfully. That is only how a move to another filesystem is carried out: a job
//! that is `renaming_first` simply renames what stays within one. A cancelled or failed
//! job leaves the sources untouched and removes only the partially-written destination
//! — destinations already completed stay in place. Only when everything has been copied
//! are the sources removed, once the copies are safely on the disk; a cancel then keeps
//! what is left of them, and the copies. What has appeared or changed in them since it was
//! looked at is not in the copies, so it stays, and that is reported.
//!
//! Nothing is skipped, and nothing is overwritten unless the request says so
//! (`CopyRequest::replaces`). Even then the copy is first completed in a hidden
//! directory beside the old entry, which stays untouched until the two are exchanged.
//! An entry that cannot be read or copied (a pipe, a device) fails the job before it
//! writes anything, because a move would go on to delete it; and every destination is
//! created exclusively, because a name that was free when the dialog checked may be
//! taken by now.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::vec;

use super::copy_dialog::CopyRequest;
use super::job::{Job, Pace, Progress};
use crate::utils::file_copy::FileCopy;
use crate::utils::fs_util::EntryId;
use crate::utils::removal::{Removal, Stamp};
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
    /// Another name of a file that is copied already, as `original`.
    HardLink {
        original: PathBuf,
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
    /// Put a complete copy in the place of the entry it replaces.
    Replace {
        staged: PathBuf,
        dst: PathBuf,
        victim: EntryId,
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
    /// What to remove if it is left unfinished: `dest`, or the directory the copy is
    /// prepared in when it is to replace something.
    partial: PathBuf,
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
    /// Entries of the current root still to look at, the next one last.
    pending: Vec<(PathBuf, PathBuf)>,
    /// Directories of the current one, parents before their children.
    stamps: Vec<Op>,
    /// What comes last for the current one, if it replaces something.
    replacement: Option<Op>,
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
    root_count: usize,
    dest_name: OsString,
    /// Whether to try renaming an entry before copying it.
    renames: bool,
    /// Whether the copies have to be on the disk before the job goes on, because
    /// something is removed on the strength of them.
    flushes: bool,
    /// Roots not looked at yet.
    waiting: vec::IntoIter<CopyRequest>,
    /// Those to be copied; what could be renamed is not among them.
    roots: Vec<Root>,
    ops: Vec<Op>,
    op_index: usize,
    /// Every entry a move copies, so that nothing else is removed in the end.
    scanned: HashMap<PathBuf, Stamp>,
    /// The copies of files that have other names too, by the identity of the original.
    linked: HashMap<EntryId, PathBuf>,
    /// The file being copied.
    copying: Option<FileCopy>,
    /// Metadata of the file currently being streamed, applied to the copy only
    /// after it is fully written.
    current_meta: Option<Metadata>,
    /// The destination of the root being copied, once this job has created it —
    /// so what was there before, or appeared meanwhile, is never removed.
    partial: Option<PathBuf>,
    /// A replaced entry being removed.
    discarding: Option<Removal>,
}

impl CopyJob {
    /// Copy or move each source to a destination that must be free.
    pub fn new(pairs: Vec<(PathBuf, PathBuf)>, is_move: bool) -> CopyJob {
        let request = |(source, dest)| CopyRequest {
            source,
            dest,
            is_dir: false, // the scan finds out
            replaces: None,
        };
        CopyJob::of_requests(pairs.into_iter().map(request).collect(), is_move)
    }

    pub fn of_requests(requests: Vec<CopyRequest>, is_move: bool) -> CopyJob {
        let dest_name = requests
            .first()
            .map(|request| paths::last_component(&request.dest))
            .unwrap_or_default();
        CopyJob {
            is_move,
            total_bytes: 0,
            copied_bytes: 0,
            current_name: fs_util::to_string(&dest_name),
            is_finished: false,
            was_cancelled: false,
            error: None,
            stage: Stage::Scanning(Scan {
                pending: Vec::new(),
                stamps: Vec::new(),
                replacement: None,
            }),
            root_count: requests.len(),
            dest_name,
            renames: false,
            flushes: is_move || requests.iter().any(|request| request.replaces.is_some()),
            waiting: requests.into_iter(),
            roots: Vec::new(),
            ops: Vec::new(),
            op_index: 0,
            scanned: HashMap::new(),
            linked: HashMap::new(),
            copying: None,
            current_meta: None,
            partial: None,
            discarding: None,
        }
    }

    /// Have every entry renamed if possible, and copied only if that would take it to
    /// another filesystem. Its source is then gone even if this is not a move.
    pub fn renaming_first(mut self) -> CopyJob {
        self.renames = true;
        self
    }

    /// Number of top-level entries in the job.
    pub fn root_count(&self) -> usize {
        self.root_count
    }

    /// Name of the destination — meaningful only when `root_count()` is 1.
    pub fn dest_name(&self) -> OsString {
        self.dest_name.clone()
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
            if let Some(Op::Replace { staged, dst, .. }) = &scan.replacement {
                // The copies will be there when the next root links to them.
                for path in self.linked.values_mut() {
                    if path == staged {
                        path.clone_from(dst);
                    } else if let Ok(inner) = path.strip_prefix(staged) {
                        *path = dst.join(inner);
                    }
                }
            }
            self.ops.extend(scan.replacement.take());
            return self.begin_root();
        };

        let unreadable = |e: io::Error| format!("cannot read {}", fs_util::explain(&src, &e));
        // symlink_metadata does not follow symlinks, so links are detectable.
        let meta = fs::symlink_metadata(&src).map_err(unreadable)?;
        if self.is_move {
            self.scanned.insert(src.clone(), Stamp::of(&meta));
        }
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
            if meta.nlink() > 1 {
                if let Some(original) = self.linked.get(&EntryId::of(&meta)) {
                    self.ops.push(Op::HardLink {
                        original: original.clone(),
                        src,
                        dst,
                        meta,
                    });
                    return Ok(());
                }
                self.linked.insert(EntryId::of(&meta), dst.clone());
            }
            self.total_bytes += meta.len();
            self.ops.push(Op::CopyFile { src, dst, meta });
        } else {
            return Err(format!("{} is not a regular file", name_of(&src)));
        }
        Ok(())
    }

    /// Go on to the next root: rename it, or else have it scanned.
    fn begin_root(&mut self) -> Result<(), String> {
        if self.is_move && self.waiting.len() == self.root_count {
            self.check_places()?;
        }
        let Some(request) = self.waiting.next() else {
            self.stage = Stage::Copying;
            return Ok(());
        };
        let CopyRequest {
            source,
            dest,
            replaces,
            ..
        } = request;
        if self.renames {
            let renamed = match replaces {
                Some(victim) => fs_util::replace(&source, &dest, victim),
                None => fs_util::rename_new_unlocked(&source, &dest).map(|()| None),
            };
            match renamed {
                Ok(aside) => {
                    self.discard(aside);
                    return Ok(());
                }
                // Another filesystem, or a layered one that cannot move a directory.
                Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {}
                Err(e) => return Err(fs_util::explain(&source, &e)),
            }
        }

        let first_op = self.ops.len();
        let mut replacement = None;
        let (partial, target) = match replaces {
            None => (dest.clone(), dest.clone()),
            Some(victim) => {
                // Only named here, and made when it is its turn: the source may be a
                // directory around it, and would be scanned with it.
                let place = paths::deleting_last_component(&dest);
                let staging = fs_util::temp_path(Path::new(&place), ".sc-copy-");
                let staged = staging.join(paths::last_component(&dest));
                self.ops.push(Op::MakeDir {
                    dst: staging.clone(),
                });
                replacement = Some(Op::Replace {
                    staged: staged.clone(),
                    dst: dest.clone(),
                    victim,
                });
                (staging, staged)
            }
        };
        if let Stage::Scanning(scan) = &mut self.stage {
            scan.pending.push((source.clone(), target));
            scan.replacement = replacement;
        }
        self.roots.push(Root {
            source,
            dest,
            partial,
            first_op,
        });
        Ok(())
    }

    /// Refuse to move a directory into itself before anything is touched. The system does
    /// so only within a filesystem: if another disk is mounted in the directory, a move
    /// there would end with the removal of the copy along with the source.
    fn check_places(&self) -> Result<(), String> {
        let requests = self.waiting.as_slice();
        // All of them go to the same directory.
        let place = requests.first().and_then(|request| request.dest.parent());
        let Some(place) = place.and_then(|place| fs::canonicalize(place).ok()) else {
            return Ok(()); // creating the copy will tell what is wrong
        };
        let around: Vec<EntryId> = place
            .ancestors()
            .filter_map(|path| fs::symlink_metadata(path).ok())
            .map(|meta| EntryId::of(&meta))
            .collect();
        let culprit = requests.iter().find(|request| {
            fs::symlink_metadata(&request.source)
                .is_ok_and(|meta| meta.is_dir() && around.contains(&EntryId::of(&meta)))
        });
        culprit.map_or(Ok(()), |request| {
            Err(format!(
                "cannot move {} into itself",
                name_of(&request.source)
            ))
        })
    }

    /// Go on to remove a replaced entry that was set aside. A cancel does not save it:
    /// the new one is in its place.
    fn discard(&mut self, aside: Option<PathBuf>) {
        self.discarding = aside.clone().map(Removal::of_leftovers);
        self.partial = aside;
    }

    /// Remove one more entry of it. What cannot be removed is reported, but stops
    /// nothing.
    fn discard_more(&mut self) {
        let Some(removal) = &mut self.discarding else {
            return;
        };
        match removal.step() {
            Ok(true) => {}
            Ok(false) => {
                self.discarding = None;
                self.partial = None;
            }
            Err(e) => {
                let place = self.partial.as_deref().map(name_of).unwrap_or_default();
                let reason = fs_util::explain(&removal.failed, &e);
                self.error.get_or_insert(format!(
                    "replaced, but the old one is still in {place}: {reason}"
                ));
            }
        }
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
            if self.discarding.is_some() {
                budget = budget.saturating_sub(OPERATION_COST);
                self.discard_more();
                continue;
            }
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
            if let Some(copy) = &mut self.copying {
                let result = match copy.step(budget.min(CHUNK_SIZE)) {
                    Ok(0) => {
                        // The file is fully written; now give it the source's real
                        // permissions (which may be read-only) and the rest.
                        if let Some(meta) = self.current_meta.take() {
                            metadata::copy(&copy.input, &copy.output, &meta, self.is_move);
                        }
                        if self.flushes {
                            // The source, or what the copy replaces, is going to be
                            // deleted, so the copy has to be on the disk by then, and not
                            // just on its way there.
                            budget = 0; // that may take long
                            fs_util::flush(&copy.output).map_err(|e| ("write", e))
                        } else {
                            Ok(())
                        }
                        .map(|()| {
                            self.copying = None;
                            self.advance();
                        })
                    }
                    Ok(copied) => {
                        self.copied_bytes += copied;
                        // A clone is a single step, however big it is.
                        budget = budget.saturating_sub(usize::try_from(copied).unwrap_or(budget));
                        Ok(())
                    }
                    Err(failure) => Err(failure),
                };
                if let Err((verb, e)) = result {
                    let reason = fs_util::message(&e);
                    self.fail(&format!("cannot {verb} {}: {reason}", self.current_name));
                    return;
                }
                continue;
            }

            // Otherwise start the next operation.
            if self.op_index >= self.ops.len() {
                self.finish();
                return;
            }
            budget = budget.saturating_sub(OPERATION_COST);
            // Not every filesystem has hard links, and some allow only so many: then it is one
            // more copy.
            if let Op::HardLink {
                original,
                src,
                dst,
                meta,
            } = &self.ops[self.op_index]
                && fs::hard_link(original, dst).is_err()
            {
                self.total_bytes += meta.len();
                self.ops[self.op_index] = Op::CopyFile {
                    src: src.clone(),
                    dst: dst.clone(),
                    meta: meta.clone(),
                };
            }
            let mut replaced = None;
            let started = match &self.ops[self.op_index] {
                Op::MakeDir { dst } => fs_util::create_private_dir(dst)
                    .map_err(|e| format!("cannot create {}", fs_util::explain(dst, &e))),
                Op::Symlink { target, dst, meta } => std::os::unix::fs::symlink(target, dst)
                    .map(|()| metadata::copy_to_link(dst, meta, self.is_move))
                    .map_err(|e| format!("cannot create {}", fs_util::explain(dst, &e))),
                Op::HardLink { .. } => Ok(()), // made above
                Op::StampDir { src, dst, meta } => self
                    .finish_directory(src, dst, meta)
                    .map_err(|e| format!("cannot write {}", fs_util::explain(dst, &e))),
                Op::Replace {
                    staged,
                    dst,
                    victim,
                } => fs_util::replace(staged, dst, *victim)
                    .map(|aside| {
                        replaced = aside;
                        // Empty by now.
                        let _ = fs::remove_dir(paths::deleting_last_component(staged));
                    })
                    .map_err(|e| format!("cannot replace {}", fs_util::explain(dst, &e))),
                Op::CopyFile { src, dst, meta } => {
                    self.current_name = name_of(dst);
                    match FileCopy::start(src, dst, meta) {
                        Ok(copy) => {
                            self.copying = Some(copy);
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
                self.partial = Some(self.roots[i].partial.clone());
            }
            // A file is done only when its bytes are: the next iterations stream
            // them.
            if self.copying.is_none() {
                self.advance();
            }
            if replaced.is_some() {
                self.discard(replaced);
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
        if self.flushes {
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
            let scanned = std::mem::take(&mut self.scanned);
            self.stage = Stage::Removing(Removal::of_copied(sources, scanned));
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
    /// next source, so one stubborn entry doesn't leave every other duplicated. So does
    /// what is not in the copy.
    fn remove_source(&mut self) {
        let Stage::Removing(removal) = &mut self.stage else {
            return;
        };
        match removal.step() {
            Ok(true) => {}
            Ok(false) => {
                self.is_finished = true;
                if removal.kept > 0 {
                    let name = name_of(&removal.first_kept);
                    let others = match removal.kept - 1 {
                        0 => String::new(),
                        count => format!(" (and {count} more)"),
                    };
                    let reason = format!("{name}{others} is new or has changed meanwhile");
                    self.error.get_or_insert(source_not_removed(&reason));
                }
            }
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
        self.copying = None;
        self.discarding = None;
        match self.partial.take() {
            Some(dest) => self.stage = Stage::Cleaning(Removal::of_leftovers(dest)),
            None => self.is_finished = true,
        }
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
        if let Some(removal) = &self.discarding {
            return Progress {
                title,
                name: self.current_name.clone(),
                fraction: None,
                detail: format!("Removing the replaced: {}", removal.removed),
                can_cancel: true,
            };
        }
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

fn name_of(path: &Path) -> String {
    fs_util::to_string(paths::last_component(path))
}

#[cfg(test)]
mod tests;
