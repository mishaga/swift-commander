//! A cancellable move of one or more entries to the Trash. It stops at the first
//! failure; what was moved before that, or before a cancel, stays in the Trash.

use std::ffi::OsString;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::Child;

use super::job::{Job, Pace, Progress};
use crate::utils::{fs_util, paths, trash};

/// Entries given to one run of the command: enough for its start not to matter, few
/// enough for the progress to be seen and for the arguments to fit.
const BATCH: usize = 64;

pub struct TrashJob {
    /// Number of entries.
    pub root_count: usize,
    /// Name of the entry — meaningful only when `root_count` is 1.
    pub name: OsString,
    pub was_cancelled: bool,
    pub error: Option<String>,
    is_finished: bool,
    program: &'static str,
    paths: Vec<PathBuf>,
    /// How many of `paths` have been moved.
    moved: usize,
    /// The command moving the next `BATCH` of them.
    child: Option<Child>,
}

impl TrashJob {
    pub fn new(paths: Vec<PathBuf>) -> TrashJob {
        TrashJob::with_program(trash::PROGRAM, paths)
    }

    fn with_program(program: &'static str, paths: Vec<PathBuf>) -> TrashJob {
        TrashJob {
            root_count: paths.len(),
            name: paths.first().map(paths::last_component).unwrap_or_default(),
            was_cancelled: false,
            error: None,
            is_finished: false,
            program,
            paths,
            moved: 0,
            child: None,
        }
    }

    fn step(&mut self) -> Result<Pace, String> {
        let explain = |e: io::Error| fs_util::explain(self.program, &e);
        let rest = &self.paths[self.moved..];
        let batch = &rest[..rest.len().min(BATCH)];
        let Some(child) = &mut self.child else {
            if batch.is_empty() {
                self.is_finished = true;
            } else {
                self.child = Some(trash::start(self.program, batch).map_err(explain)?);
            }
            return Ok(Pace::Busy);
        };
        let Some(status) = child.try_wait().map_err(explain)? else {
            return Ok(Pace::Waiting);
        };
        let mut complaint = Vec::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_end(&mut complaint);
        }
        self.child = None;

        // The command takes an entry that is in the Trash already for a success, and
        // leaves it where it is.
        let left = batch.iter().find(|path| fs_util::entry_exists(path));
        if status.success() && left.is_none() {
            self.moved += batch.len();
            return Ok(Pace::Busy);
        }
        let name = left.map(|path| fs_util::to_string(paths::last_component(path)));
        Err(match (status.success(), name) {
            (true, Some(name)) => format!("{name} is in the Trash already"),
            (_, name) => {
                let complaint = String::from_utf8_lossy(&complaint);
                match (trash::reason(&complaint), name) {
                    (Some(reason), _) => reason.to_string(),
                    (None, Some(name)) => format!("could not move {name}"),
                    (None, None) => format!("{} failed", self.program),
                }
            }
        })
    }
}

impl Job for TrashJob {
    fn advance(&mut self) -> Pace {
        self.step().unwrap_or_else(|problem| {
            self.error = Some(problem);
            self.is_finished = true;
            Pace::Busy
        })
    }

    /// The command renames entries, so stopping it leaves none of them half-moved.
    fn cancel(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.was_cancelled = true;
        self.is_finished = true;
    }

    fn is_finished(&self) -> bool {
        self.is_finished
    }

    fn progress(&self) -> Progress {
        Progress {
            title: "Moving to the Trash",
            name: match self.root_count {
                1 => fs_util::to_string(&self.name),
                count => format!("{count} items"),
            },
            fraction: None,
            detail: format!("{} moved", self.moved),
            can_cancel: true,
        }
    }
}

#[cfg(test)]
mod tests;
