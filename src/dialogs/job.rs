//! What the operations that take a while have in common. The run loop drives one
//! in small steps, showing its progress and polling for a cancel key in between.

use crate::utils::byte_size;

/// Whether a job has work of its own to do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pace {
    /// More to do at once.
    Busy,
    /// It waits for another program, so there is no point in asking at once.
    Waiting,
}

/// What the progress dialog shows.
pub struct Progress {
    pub title: &'static str,
    /// The entry being worked on.
    pub name: String,
    /// Share of the work done, in `0…1`, if it is known how much there is.
    pub fraction: Option<f64>,
    /// How much is done, in words.
    pub detail: String,
    /// False while it is cleaning up after itself, which has to be done in any case.
    pub can_cancel: bool,
}

impl Progress {
    /// Progress of writing `total` bytes, if it is known how many there are.
    pub fn of_bytes(title: &'static str, name: String, written: u64, total: Option<u64>) -> Self {
        let done = byte_size::human(written);
        Progress {
            title,
            name,
            fraction: total.map(|total| match total {
                0 => 0.0,
                total => (written as f64 / total as f64).min(1.0),
            }),
            detail: match total {
                Some(total) => format!("{done} of {}", byte_size::human(total)),
                None => done,
            },
            can_cancel: true,
        }
    }

    /// Progress of removing what was left unfinished, `removed` entries so far.
    pub fn of_cleanup(title: &'static str, name: String, removed: usize) -> Self {
        Progress {
            title,
            name,
            fraction: None,
            detail: format!("Cleaning up: {removed} removed"),
            can_cancel: false,
        }
    }
}

pub trait Job {
    /// Do a small piece of the work: a fraction of what fits between two frames.
    fn advance(&mut self) -> Pace;
    /// Stop, leaving nothing half-written. Removing that may take long too, so the job
    /// is not always finished then, and has to be advanced until it is. A second call
    /// changes nothing.
    fn cancel(&mut self);
    fn is_finished(&self) -> bool;
    fn progress(&self) -> Progress;
}
