//! Going to a place in the viewed file that has to be looked for: its end, or a match of
//! the search. Either may take reading all of it, so this is a job.

use super::FileViewer;
use crate::dialogs::job::{Job, Pace, Progress};
use crate::utils::{fs_util, paths, search_text};

/// Characters looked through in one step.
const STEP_COST: usize = 64 * 1024;
/// What a line costs besides its characters. Without it any number of empty ones would
/// fit into one step.
const LINE_COST: usize = 32;

/// What is looked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    End,
    FirstMatch,
    NextMatch,
    PreviousMatch,
}

pub struct Seek {
    pub target: Target,
    /// Meaningful once it is finished.
    pub is_found: bool,
    pub was_cancelled: bool,
    is_finished: bool,

    query: String,
    /// The line looked at next.
    line: usize,
    /// The `char` in it from which on matches count or, going back, before which.
    edge: usize,
    /// Byte offset where it began, and how many bytes it has gone through of how many.
    start: u64,
    done: u64,
    total: u64,
}

impl FileViewer {
    /// Begin to scroll to the end of the file.
    pub fn seek_end(&mut self) {
        let total = self.lines.size();
        self.seek = Some(Seek {
            total,
            ..Seek::new(Target::End, "")
        });
    }

    /// Begin to scroll to the first occurrence of `query` (see `search_text`) from where
    /// the search began to the end of the file. Meant to be called as the query is typed:
    /// a longer one is looked for from the hit of the shorter one. The position stays
    /// unchanged when there is none; an empty query always "matches".
    pub fn seek_match(&mut self, query: &str) {
        let query = &search_text::folded(query);
        self.exhausted = None;
        if query.is_empty() {
            self.match_hit = None;
        }
        if query.is_empty() || self.is_missing(query) {
            self.seek = Some(Seek {
                is_found: query.is_empty(),
                is_finished: true,
                ..Seek::new(Target::FirstMatch, query)
            });
            return;
        }
        let from = self.first_place(query);
        self.seek_from(Target::FirstMatch, query, from);
    }

    /// Begin to scroll to the next occurrence of `query` after the current hit, or to the
    /// one before it. When it has not been found from where the search began on, there may
    /// still be one before that place. The position stays unchanged when there is none up
    /// to that end of the file.
    pub fn seek_another_match(&mut self, query: &str, forward: bool) {
        let query = &search_text::folded(query);
        let target = if forward {
            Target::NextMatch
        } else {
            Target::PreviousMatch
        };
        let hit = self.match_hit.filter(|_| self.hit_query == *query);
        let is_hopeless = query.is_empty()
            || self.exhausted == Some(forward)
            || (forward && hit.is_none() && self.is_missing(query));
        if is_hopeless {
            self.seek = Some(Seek {
                is_finished: true,
                ..Seek::new(target, query)
            });
            return;
        }
        let from = match (hit, forward) {
            (Some(hit), true) => (hit.line, hit.start + 1),
            (Some(hit), false) => (hit.line, hit.start),
            (None, true) => self.first_place(query), // that search was cancelled
            (None, false) => self.origin,
        };
        self.seek_from(target, query, from);
    }

    fn is_missing(&self, query: &str) -> bool {
        self.missing.as_ref().is_some_and(|m| query.contains(m))
    }

    /// Where the first match of `query` may be, as a line and a `char` in it.
    fn first_place(&self, query: &str) -> (usize, usize) {
        self.match_hit
            .filter(|_| query.starts_with(&self.hit_query))
            .map_or(self.origin, |hit| (hit.line, hit.start))
    }

    fn seek_from(&mut self, target: Target, query: &str, from: (usize, usize)) {
        let (line, edge) = from;
        let start = self.lines.get(line).map_or(0, |line| line.start);
        let total = if target == Target::PreviousMatch {
            start
        } else {
            self.lines.size().saturating_sub(start)
        };
        self.seek = Some(Seek {
            line,
            edge,
            start,
            total,
            ..Seek::new(target, query)
        });
    }

    /// Scan a little more of the file, and scroll to its end if that is reached.
    fn approach_end(&mut self, seek: &mut Seek) {
        self.lines.scan_chunk();
        seek.done = self.lines.position();
        if self.lines.is_finished() {
            let (viewport, cols) = self.screen;
            (self.top, self.top_row) = self.last_top(viewport, self.text_width(cols));
            seek.finish(true);
        }
    }

    /// Look through some more lines, and show the match if there is one in them.
    fn approach_match(&mut self, seek: &mut Seek) {
        let mut cost = 0;
        while cost < STEP_COST && !seek.is_finished {
            cost += if seek.target == Target::PreviousMatch {
                self.look_back(seek)
            } else {
                self.look_ahead(seek)
            };
        }
    }

    /// Look for a match in the next line, scanning further into the file on demand.
    /// Returns what that has cost.
    fn look_ahead(&mut self, seek: &mut Seek) -> usize {
        self.lines.scan(seek.line + 1); // the match may run on into the next piece
        let Some(line) = self.lines.get(seek.line) else {
            self.miss(seek);
            return 0;
        };
        let (length, start) = (line.length, line.start);
        let found = self.occurrences_in(seek.line, &seek.query);
        if let Some(at) = found.into_iter().find(|&(at, _)| at >= seek.edge) {
            self.hit(seek, at);
        }
        seek.done = start.saturating_sub(seek.start);
        seek.line += 1;
        // Not 0 if the line was cut right after the place to start from.
        seek.edge = seek.edge.saturating_sub(length);
        length + LINE_COST
    }

    /// The same, going back. All of that is scanned already.
    fn look_back(&mut self, seek: &mut Seek) -> usize {
        let (length, start) = match self.lines.get(seek.line) {
            Some(line) => (line.length, line.start),
            None => (0, seek.start),
        };
        let found = self.occurrences_in(seek.line, &seek.query);
        if let Some(at) = found.into_iter().rfind(|&(at, _)| at < seek.edge) {
            self.hit(seek, at);
        } else if seek.line == 0 {
            self.miss(seek);
        } else {
            seek.line -= 1;
            seek.edge = usize::MAX;
        }
        seek.done = seek.start.saturating_sub(start);
        length + LINE_COST
    }

    fn hit(&mut self, seek: &mut Seek, (at, length): (usize, usize)) {
        let place = (seek.line, at);
        if seek.target != Target::FirstMatch {
            self.origin = place;
            self.missing = None; // it was so for another origin
            self.exhausted = None;
        }
        self.show_hit(&seek.query, place, length);
        seek.finish(true);
    }

    fn miss(&mut self, seek: &mut Seek) {
        match seek.target {
            Target::FirstMatch => self.missing = Some(seek.query.clone()),
            target => self.exhausted = Some(target == Target::NextMatch),
        }
        seek.finish(false);
    }
}

impl Seek {
    fn new(target: Target, query: &str) -> Seek {
        Seek {
            target,
            is_found: false,
            was_cancelled: false,
            is_finished: false,
            query: query.to_string(),
            line: 0,
            edge: 0,
            start: 0,
            done: 0,
            total: 0,
        }
    }

    fn title(&self) -> &'static str {
        match self.target {
            Target::End => "Reading",
            _ => "Searching",
        }
    }

    fn finish(&mut self, is_found: bool) {
        self.is_found = is_found;
        self.is_finished = true;
    }
}

/// Without anything being looked for the job is finished.
impl Job for FileViewer {
    fn advance(&mut self) -> Pace {
        if let Some(mut seek) = self.seek.take() {
            match seek.target {
                _ if seek.is_finished => {}
                Target::End => self.approach_end(&mut seek),
                _ => self.approach_match(&mut seek),
            }
            self.seek = Some(seek);
        }
        Pace::Busy
    }

    /// What has been scanned so far is not forgotten.
    fn cancel(&mut self) {
        if let Some(seek) = self.seek.as_mut().filter(|seek| !seek.is_finished) {
            seek.was_cancelled = true;
            seek.is_finished = true;
        }
    }

    fn is_finished(&self) -> bool {
        self.seek.as_ref().is_none_or(|seek| seek.is_finished)
    }

    fn progress(&self) -> Progress {
        let (title, done, total) = match &self.seek {
            Some(seek) => (seek.title(), seek.done, seek.total),
            None => ("", 0, 0),
        };
        let name = fs_util::to_string(paths::last_component(&self.path));
        Progress::of_bytes(title, name, done, Some(total))
    }
}

#[cfg(test)]
mod tests;
