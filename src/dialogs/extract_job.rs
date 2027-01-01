//! A cancellable extraction of one or more entries of an archive onto the real
//! filesystem, one after another. It stops at the first failure; entries
//! extracted before that, or before a cancel, stay in place.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::vec;

use super::copy_dialog::CopyRequest;
use super::copy_job::CopyJob;
use super::job::{Job, Pace, Progress};
use crate::archive_reader::{ArchiveReader, Extraction};
use crate::utils::{byte_size, fs_util, paths};

pub struct ExtractJob {
    /// Number of entries to extract.
    pub root_count: usize,
    /// Name the entry gets — meaningful only when `root_count` is 1.
    pub dest_name: OsString,
    pub was_cancelled: bool,
    pub error: Option<String>,
    is_finished: bool,

    reader: Rc<ArchiveReader>,
    requests: vec::IntoIter<CopyRequest>,
    /// The tool unpacking an entry into a temporary directory, and where the
    /// entry goes from there.
    extraction: Option<(Extraction, PathBuf)>,
    /// `Some` while an unpacked entry is being carried to another filesystem.
    carrying: Option<CopyJob>,

    total_bytes: Option<u64>,
    /// Bytes of the entries already extracted.
    done_bytes: u64,
    /// The same, with those of the entry in progress.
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
            is_finished: false,
            total_bytes: reader.size_of(requests.iter().map(|r| r.source.as_path())),
            reader,
            requests: requests.into_iter(),
            extraction: None,
            carrying: None,
            done_bytes: 0,
            written_bytes: 0,
        }
    }

    fn step(&mut self) -> Result<Pace, String> {
        if let Some(job) = &mut self.carrying {
            let pace = job.advance();
            if job.is_finished {
                if let Some(problem) = job.error.take() {
                    return Err(problem);
                }
                self.entry_done();
            }
            return Ok(pace);
        }
        if let Some((extraction, dest)) = &mut self.extraction {
            self.written_bytes = self.done_bytes + extraction.written();
            let Some(result) = extraction.poll() else {
                return Ok(Pace::Waiting);
            };
            let extracted = result?;
            self.written_bytes = self.done_bytes + extraction.written();
            match fs::rename(&extracted, &*dest) {
                Ok(()) => self.entry_done(),
                Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
                    // Not a move: the original goes with its directory.
                    self.carrying = Some(CopyJob::new(vec![(extracted, dest.clone())], false));
                }
                Err(_) => {
                    let name = fs_util::to_string(paths::last_component(dest));
                    return Err(format!("cannot write {name}"));
                }
            }
            return Ok(Pace::Busy);
        }
        match self.requests.next() {
            Some(r) => {
                let extraction = Extraction::start(&self.reader, &r.source, r.is_dir)?;
                self.extraction = Some((extraction, r.dest));
            }
            None => self.is_finished = true,
        }
        Ok(Pace::Busy)
    }

    fn entry_done(&mut self) {
        self.done_bytes = self.written_bytes;
        self.carrying = None;
        self.extraction = None; // removes the temporary directory
    }

    fn stop(&mut self) {
        // First what writes into the destination, then what it reads from.
        if let Some(mut job) = self.carrying.take() {
            job.cancel();
        }
        self.extraction = None;
        self.is_finished = true;
    }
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
        self.was_cancelled = true;
        self.stop();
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
        let written = byte_size::human(self.written_bytes);
        Progress {
            title: TITLE,
            name: match &self.extraction {
                Some((extraction, _)) => {
                    fs_util::to_string(paths::last_component(extraction.current()))
                }
                None => fs_util::to_string(&self.dest_name),
            },
            fraction: self.total_bytes.map(|total| match total {
                0 => 0.0,
                total => (self.written_bytes as f64 / total as f64).min(1.0),
            }),
            detail: match self.total_bytes {
                Some(total) => format!("{written} of {}", byte_size::human(total)),
                None => written,
            },
        }
    }
}

#[cfg(test)]
mod tests;
