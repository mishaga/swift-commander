//! A cancellable deletion of one or more top-level entries. It stops at the first
//! failure; what was removed before that, or before a cancel, stays removed.

use std::ffi::OsString;
use std::path::PathBuf;

use super::job::{Job, Pace, Progress};
use crate::utils::removal::Removal;
use crate::utils::{fs_util, paths};

/// Entries removed per step.
const BATCH: usize = 64;

pub struct DeleteJob {
    /// Number of top-level entries.
    pub root_count: usize,
    /// Name of the entry — meaningful only when `root_count` is 1.
    pub name: OsString,
    pub was_cancelled: bool,
    pub error: Option<String>,
    is_finished: bool,
    removal: Removal,
}

impl DeleteJob {
    pub fn new(paths: Vec<PathBuf>) -> DeleteJob {
        DeleteJob {
            root_count: paths.len(),
            name: paths.first().map(paths::last_component).unwrap_or_default(),
            was_cancelled: false,
            error: None,
            is_finished: false,
            removal: Removal::new(paths),
        }
    }
}

impl Job for DeleteJob {
    fn advance(&mut self) -> Pace {
        for _ in 0..BATCH {
            match self.removal.step() {
                Ok(true) => {}
                Ok(false) => {
                    self.is_finished = true;
                    break;
                }
                Err(e) => {
                    self.error = Some(fs_util::explain(&self.removal.failed, &e));
                    self.is_finished = true;
                    break;
                }
            }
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
        Progress {
            title: "Deleting",
            name: match self.root_count {
                1 => fs_util::to_string(&self.name),
                count => format!("{count} items"),
            },
            fraction: None,
            detail: format!("{} removed", self.removal.removed),
            can_cancel: true,
        }
    }
}

#[cfg(test)]
mod tests;
