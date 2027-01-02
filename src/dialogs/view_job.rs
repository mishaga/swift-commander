//! A cancellable unpacking of one file of an archive, to be viewed.

use std::path::Path;

use super::job::{Job, Pace, Progress};
use crate::archive_reader::{ArchiveReader, Extraction};
use crate::file_viewer::FileByteSource;
use crate::utils::{fs_util, paths};

pub struct ViewJob {
    /// The unpacked file, once it is there. It has no name any more: what is open
    /// can be read all the same, and nothing has to be removed later.
    pub source: Option<FileByteSource>,
    pub was_cancelled: bool,
    pub error: Option<String>,
    is_finished: bool,

    name: String,
    extraction: Option<Extraction>,
    total_bytes: Option<u64>,
    written_bytes: u64,
}

impl ViewJob {
    pub fn new(reader: &ArchiveReader, inner: &Path) -> ViewJob {
        let (extraction, error) = match Extraction::read(reader, inner) {
            Ok(extraction) => (Some(extraction), None),
            Err(problem) => (None, Some(problem)),
        };
        ViewJob {
            source: None,
            was_cancelled: false,
            is_finished: error.is_some(),
            error,
            name: fs_util::to_string(paths::last_component(inner)),
            extraction,
            total_bytes: reader.size_of(std::iter::once(inner)),
            written_bytes: 0,
        }
    }

    fn open(&mut self, files: &[impl AsRef<Path>]) -> Result<(), String> {
        for file in files {
            let source = FileByteSource::new(file)
                .map_err(|e| format!("Cannot view {}: {}", self.name, fs_util::message(&e)))?;
            self.source = Some(source);
        }
        Ok(())
    }
}

impl Job for ViewJob {
    fn advance(&mut self) -> Pace {
        let Some(extraction) = &mut self.extraction else {
            return Pace::Busy;
        };
        self.written_bytes = extraction.written();
        let Some(result) = extraction.poll() else {
            return Pace::Waiting;
        };
        self.error = result.and_then(|files| self.open(&files)).err();
        self.extraction = None; // removes the file
        self.is_finished = true;
        Pace::Busy
    }

    fn cancel(&mut self) {
        self.was_cancelled = true;
        self.extraction = None;
        self.is_finished = true;
    }

    fn is_finished(&self) -> bool {
        self.is_finished
    }

    fn progress(&self) -> Progress {
        Progress::of_bytes(
            "Unpacking",
            self.name.clone(),
            self.written_bytes,
            self.total_bytes,
        )
    }
}

#[cfg(test)]
mod tests;
