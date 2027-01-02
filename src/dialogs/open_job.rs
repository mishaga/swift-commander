//! A cancellable opening of an archive, to be browsed.

use std::path::Path;

use super::job::{Job, Pace, Progress};
use crate::archive_reader::{ArchiveReader, OpenFailure, Opened, Opening};
use crate::utils::{fs_util, paths};

pub struct OpenJob {
    /// The archive, once it is open.
    pub reader: Option<ArchiveReader>,
    pub was_cancelled: bool,
    pub error: Option<String>,

    name: String,
    /// `None` once it is over.
    opening: Option<Opening>,
}

impl OpenJob {
    /// `None` if the file at `path` is not called like an archive.
    pub fn new(path: &Path) -> Option<OpenJob> {
        Some(OpenJob {
            reader: None,
            was_cancelled: false,
            error: None,
            name: fs_util::to_string(paths::last_component(path)),
            opening: Some(Opening::new(path)?),
        })
    }
}

impl Job for OpenJob {
    fn advance(&mut self) -> Pace {
        let result = match self.opening.as_mut().map(Opening::advance) {
            Some(Opened::NotYet(pace)) => return pace,
            Some(Opened::Done(result)) => result,
            None => return Pace::Busy,
        };
        self.opening = None;
        let name = &self.name;
        match *result {
            Ok(reader) => self.reader = Some(reader),
            Err(OpenFailure::NoTool(program)) => {
                self.error = Some(format!("Cannot open {name}: {program} is not installed"));
            }
            Err(OpenFailure::Unreadable) => self.error = Some(format!("Cannot read {name}")),
        }
        Pace::Busy
    }

    fn cancel(&mut self) {
        self.was_cancelled = true;
        self.opening = None;
    }

    fn is_finished(&self) -> bool {
        self.opening.is_none()
    }

    fn progress(&self) -> Progress {
        let found = self.opening.as_ref().map_or(0, Opening::found);
        Progress {
            title: "Opening",
            name: self.name.clone(),
            fraction: None,
            detail: format!("{found} entries found"),
            can_cancel: true,
        }
    }
}

#[cfg(test)]
mod tests;
