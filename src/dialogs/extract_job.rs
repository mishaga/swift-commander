//! A cancellable extraction of one or more entries of an archive onto the real
//! filesystem. They are unpacked together next to where they go, and then moved there
//! one by one, so a failure or a cancel usually leaves none of them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::vec;

use super::copy_dialog::CopyRequest;
use super::copy_job::CopyJob;
use super::job::{Job, Pace, Progress};
use crate::archive_reader::{ArchiveReader, Extraction};
use crate::utils::removal::Removal;
use crate::utils::{fs_util, paths, search_text};

/// Most bytes of names given to one run of the tool: the system limits how long its
/// arguments may be (to 1 MB on macOS, with the environment).
const MAX_NAMES: usize = 128 * 1024;
/// What a name takes besides its own bytes: a pointer, the prefix and the like.
const NAME_OVERHEAD: usize = 16;

pub struct ExtractJob {
    /// Number of entries to extract.
    pub root_count: usize,
    /// Name the entry gets — meaningful only when `root_count` is 1.
    pub dest_name: OsString,
    pub was_cancelled: bool,
    pub error: Option<String>,
    /// What is missing although nothing has failed, see `Extraction::loss`.
    pub loss: Option<String>,
    is_finished: bool,

    reader: Rc<ArchiveReader>,
    /// Entries still to be unpacked, those of each run of the tool together. Nearly
    /// always there is just one.
    batches: vec::IntoIter<Vec<CopyRequest>>,
    /// Two names to be given that differ only in case, until it is known that the disk has
    /// room for both.
    twins: Option<(OsString, OsString)>,
    /// The entries being unpacked. Empty once that is done.
    batch: Vec<CopyRequest>,
    /// The tool unpacking them into a temporary directory, which stays until all of
    /// them are moved out of it.
    extraction: Option<Extraction>,
    /// Unpacked entries, and where they go.
    unpacked: VecDeque<CopyRequest>,
    /// `Some` while one is being copied there because it cannot be moved, or replaces
    /// another.
    carrying: Option<CopyJob>,
    /// Temporary directory being removed, with whatever is still in it.
    leftovers: Option<Removal>,
    /// Whether it has failed or was cancelled, and only cleans up.
    is_stopping: bool,

    total_bytes: Option<u64>,
    /// Bytes of the batches already extracted.
    done_bytes: u64,
    /// The same, with those of the batch in progress.
    written_bytes: u64,
}

impl ExtractJob {
    pub fn new(reader: Rc<ArchiveReader>, requests: Vec<CopyRequest>) -> ExtractJob {
        ExtractJob {
            root_count: requests.len(),
            dest_name: requests
                .first()
                .map(|r| paths::last_component(&r.dest))
                .unwrap_or_default(),
            was_cancelled: false,
            error: None,
            loss: None,
            is_finished: false,
            twins: twins(&requests),
            total_bytes: reader.size_of(requests.iter().map(|r| r.source.as_path())),
            reader,
            batches: batches(requests, MAX_NAMES).into_iter(),
            batch: Vec::new(),
            extraction: None,
            unpacked: VecDeque::new(),
            carrying: None,
            leftovers: None,
            is_stopping: false,
            done_bytes: 0,
            written_bytes: 0,
        }
    }

    fn step(&mut self) -> Result<Pace, String> {
        if let Some(job) = &mut self.carrying {
            let pace = job.advance();
            if job.is_finished {
                let problem = job.error.take();
                self.carrying = None;
                if let Some(problem) = problem.filter(|_| !self.is_stopping) {
                    return Err(problem);
                }
            }
            return Ok(pace);
        }
        if let Some(leftovers) = &mut self.leftovers {
            if !leftovers.clean() {
                self.leftovers = None;
            }
            return Ok(Pace::Busy);
        }
        if self.is_stopping {
            self.is_finished = true;
            return Ok(Pace::Busy);
        }
        if let Some(request) = self.unpacked.pop_front() {
            self.deliver(request)?;
            return Ok(Pace::Busy);
        }
        if let Some(extraction) = &mut self.extraction {
            if self.batch.is_empty() {
                self.done_bytes = self.written_bytes;
                self.leftovers = self.extraction.take().map(Extraction::stop);
                return Ok(Pace::Busy);
            }
            self.written_bytes = self.done_bytes + extraction.written();
            let Some(result) = extraction.poll() else {
                return Ok(Pace::Waiting);
            };
            let files = result?;
            self.written_bytes = self.done_bytes + extraction.written();
            self.unpacked = self.deliveries(files);
            return Ok(Pace::Busy);
        }
        let Some(batch) = self.batches.next() else {
            self.is_finished = true;
            return Ok(Pace::Busy);
        };
        let entries: Vec<_> = batch.iter().map(|r| (r.source.clone(), r.is_dir)).collect();
        // All of them go to the same directory.
        let place = batch.first().and_then(|r| r.dest.parent());
        let place = place.unwrap_or(Path::new("/"));
        if let Some((one, other)) = self.twins.take()
            && fs_util::ignores_case(place).unwrap_or(false)
        {
            let (one, other) = (fs_util::to_string(one), fs_util::to_string(other));
            return Err(format!(
                "{one} and {other} differ only in case, extract them one by one"
            ));
        }
        let extraction = Extraction::start(&self.reader, &entries, place)?;
        self.loss = self.loss.take().or(extraction.loss.clone());
        self.extraction = Some(extraction);
        self.batch = batch;
        Ok(Pace::Busy)
    }

    /// Pair the unpacked `files` with their destinations. A hard link whose bytes
    /// belong to another entry goes first, while that one is still there.
    fn deliveries(&mut self, files: Vec<PathBuf>) -> VecDeque<CopyRequest> {
        let reader = &self.reader;
        let (links, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.batch)
            .into_iter()
            .zip(files)
            .partition(|(request, _)| reader.is_hard_link(&request.source));
        let all = links.into_iter().chain(others);
        all.map(|(request, file)| CopyRequest {
            source: file,
            ..request
        })
        .collect()
    }

    /// Put an unpacked entry where it belongs: move it, unless another one still needs it.
    fn deliver(&mut self, request: CopyRequest) -> Result<(), String> {
        let CopyRequest { source, dest, .. } = &request;
        let is_shared = self
            .unpacked
            .iter()
            .any(|other| source.starts_with(&other.source));
        if !is_shared && request.replaces.is_none() {
            match fs_util::rename_new_unlocked(source, dest) {
                Ok(()) => return Ok(()),
                // A layered filesystem may be unable to move a directory.
                Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {}
                Err(e) => return Err(format!("cannot write {}", fs_util::explain(dest, &e))),
            }
        }
        // What is replaced may take long to remove.
        let job = CopyJob::of_requests(vec![request], false);
        self.carrying = Some(if is_shared { job } else { job.renaming_first() });
        Ok(())
    }

    /// Do nothing more but clean up: first the destination, then what was unpacked.
    fn stop(&mut self) {
        self.is_stopping = true;
        if let Some(job) = &mut self.carrying {
            job.cancel();
        }
        if let Some(extraction) = self.extraction.take() {
            self.leftovers = Some(extraction.stop());
        }
        self.is_finished = self.carrying.is_none() && self.leftovers.is_none();
    }
}

/// Two of the names `requests` ask for that differ only in case.
fn twins(requests: &[CopyRequest]) -> Option<(OsString, OsString)> {
    let mut seen = HashMap::new();
    requests.iter().find_map(|request| {
        let name = paths::last_component(&request.dest);
        let other = seen.insert(folded(&request.dest), name.clone())?;
        (other != name).then_some((other, name))
    })
}

fn folded(path: &Path) -> String {
    search_text::folded(&path.to_string_lossy())
}

/// Divide `requests` so that the names in each part take at most `limit` bytes, unless
/// it is a single one. Entries whose names in the archive differ only in case are not unpacked
/// together: one may end up in the place of the other.
fn batches(requests: Vec<CopyRequest>, limit: usize) -> Vec<Vec<CopyRequest>> {
    let mut batches: Vec<Vec<CopyRequest>> = Vec::new();
    let mut used = 0;
    let mut names = HashSet::new();
    for request in requests {
        let length = request.source.as_os_str().len() + NAME_OVERHEAD;
        used += length;
        match batches.last_mut() {
            Some(batch) if used <= limit && names.insert(folded(&request.source)) => {
                batch.push(request);
            }
            _ => {
                used = length;
                names = HashSet::from([folded(&request.source)]);
                batches.push(vec![request]);
            }
        }
    }
    batches
}

impl Job for ExtractJob {
    fn advance(&mut self) -> Pace {
        self.step().unwrap_or_else(|problem| {
            self.error = Some(problem);
            self.stop();
            Pace::Busy
        })
    }

    fn cancel(&mut self) {
        // Once everything is in its place there is nothing left to cancel.
        let is_done = self.leftovers.is_some() && self.batches.len() == 0;
        if !self.is_stopping && !is_done {
            self.was_cancelled = true;
            self.stop();
        }
    }

    fn is_finished(&self) -> bool {
        self.is_finished
    }

    fn progress(&self) -> Progress {
        const TITLE: &str = "Extracting";
        if let Some(job) = &self.carrying {
            return Progress {
                title: TITLE,
                ..job.progress()
            };
        }
        let name = match &self.extraction {
            Some(extraction) => extraction.current(),
            None => fs_util::to_string(&self.dest_name),
        };
        if let Some(leftovers) = &self.leftovers {
            return Progress::of_cleanup(TITLE, name, leftovers.removed);
        }
        Progress::of_bytes(TITLE, name, self.written_bytes, self.total_bytes)
    }
}

#[cfg(test)]
mod tests;
