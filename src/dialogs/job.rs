//! What the operations that take a while have in common. The run loop drives one
//! in small steps, showing its progress and polling for a cancel key in between.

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
}

pub trait Job {
    /// Do a small piece of the work: a fraction of what fits between two frames.
    fn advance(&mut self) -> Pace;
    /// Stop, leaving nothing half-written. The job is finished then.
    fn cancel(&mut self);
    fn is_finished(&self) -> bool;
    fn progress(&self) -> Progress;
}
