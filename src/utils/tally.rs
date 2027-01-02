//! Adds up what directories hold, for F3.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::hash::Hash;

/// The content of a file with several names (hard links) has one `Id` and counts once:
/// within each directory, and also in the total.
pub struct Tally<Id> {
    /// The sizes of the directories that are complete.
    pub sizes: HashMap<OsString, u64>,
    pub total: u64,
    /// Files in the total.
    pub files: usize,

    /// Size of what has been added since the last `finish`.
    current: u64,
    seen: HashSet<Id>,
    seen_in_current: HashSet<Id>,
}

impl<Id: Copy + Eq + Hash> Tally<Id> {
    pub fn new() -> Tally<Id> {
        Tally {
            sizes: HashMap::new(),
            total: 0,
            files: 0,
            current: 0,
            seen: HashSet::new(),
            seen_in_current: HashSet::new(),
        }
    }

    /// Add a file. `id` is `None` if it has no other name.
    pub fn add(&mut self, size: u64, id: Option<Id>) {
        if id.is_none_or(|id| self.seen_in_current.insert(id)) {
            self.current += size;
        }
        if id.is_none_or(|id| self.seen.insert(id)) {
            self.total += size;
            self.files += 1;
        }
    }

    /// Go on to the next entry. What was added since the last one is the size of the
    /// directory `name`, unless that is `None`.
    pub fn finish(&mut self, name: Option<&OsStr>) {
        if let Some(name) = name {
            self.sizes.insert(name.to_owned(), self.current);
        }
        self.current = 0;
        self.seen_in_current.clear();
    }
}
