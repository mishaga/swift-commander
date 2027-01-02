//! Modal that asks what to do with the entries of a copy, a move or an extraction
//! whose names are taken where they go: one after another, or all at once. Rendering
//! lives in `app`; this type owns the decisions and the keyboard behaviour.
//!
//! Nothing is touched until every conflict is settled, so Esc calls the whole operation off.

use std::collections::{HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::{self, Metadata};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::copy_dialog::{CopyMode, CopyRequest};
use super::text_field::TextField;
use crate::components::file_name;
use crate::terminal::Key;
use crate::utils::fs_util::{self, EntryId};
use crate::utils::paths;

/// What can be done about a conflict. Each is a row of the dialog.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConflictChoice {
    Skip,
    Replace,
    /// Use the name in the field, which is part of this row.
    Rename,
    SkipAll,
    ReplaceAll,
    /// Give every entry a free name made from its own.
    RenameAll,
    Cancel,
}

pub enum ConflictOutcome {
    /// Keep the dialog open.
    Stay,
    /// Close, do nothing at all.
    Cancel,
    /// All is settled. Nothing is left if every entry was skipped.
    Confirm(Vec<CopyRequest>),
}

/// An entry whose name is taken.
pub struct Conflict {
    pub request: CopyRequest,
    /// What is there already.
    pub existing: Metadata,
    /// The entry itself, unless it is in an archive.
    pub original: Option<Metadata>,
    /// False if replacing would destroy the very thing that is being copied.
    pub can_replace: bool,
}

pub struct ConflictDialog {
    pub mode: CopyMode,
    /// Name for the entry in question, suggested at first.
    pub field: TextField,
    pub focus: ConflictChoice,
    pub error: Option<String>,

    /// Whether there are other entries to go on with when one is skipped.
    is_multi: bool,
    settled: Vec<CopyRequest>,
    /// The first one is being asked about.
    pending: VecDeque<Conflict>,
    /// Where the entries go, including those still pending: no other may be given such a name.
    taken: HashSet<PathBuf>,
}

impl ConflictDialog {
    /// `archive` is the one the entries come from, if they do. Call `proceed` next: there
    /// may be nothing to ask.
    pub fn new(
        requests: Vec<CopyRequest>,
        mode: CopyMode,
        archive: Option<&Path>,
    ) -> ConflictDialog {
        let mut dialog = ConflictDialog {
            mode,
            field: TextField::new(""),
            focus: ConflictChoice::Cancel,
            error: None,
            is_multi: requests.len() > 1,
            settled: Vec::new(),
            pending: VecDeque::new(),
            taken: requests.iter().map(|r| r.dest.clone()).collect(),
        };
        for request in requests {
            // Moving `readme` to `README` may find itself there.
            let is_itself =
                mode == CopyMode::Move && fs_util::is_same_entry(&request.source, &request.dest);
            match fs::symlink_metadata(&request.dest) {
                Ok(existing) if !is_itself => dialog.pending.push_back(Conflict {
                    original: match archive {
                        Some(_) => None,
                        None => fs::symlink_metadata(&request.source).ok(),
                    },
                    can_replace: !fs_util::is_or_holds(
                        &request.dest,
                        archive.unwrap_or(&request.source),
                    ),
                    existing,
                    request,
                }),
                _ => dialog.settled.push(request),
            }
        }
        dialog
    }

    /// The conflict being asked about.
    pub fn current(&self) -> Option<&Conflict> {
        self.pending.front()
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// How many entries `ReplaceAll` is about, and how many of them would replace a
    /// directory.
    pub fn replaceable(&self) -> (usize, usize) {
        let all = || self.pending.iter().filter(|c| c.can_replace);
        (all().count(), all().filter(|c| c.existing.is_dir()).count())
    }

    /// The choices there are for the current conflict, from top to bottom.
    pub fn choices(&self) -> Vec<ConflictChoice> {
        let can_replace = self.current().is_some_and(|c| c.can_replace);
        let more = self.pending.len() > 1;
        [
            (ConflictChoice::Skip, self.is_multi),
            (ConflictChoice::Replace, can_replace),
            (ConflictChoice::Rename, true),
            (ConflictChoice::SkipAll, more),
            (
                ConflictChoice::ReplaceAll,
                more && can_replace && self.replaceable().0 > 1,
            ),
            (ConflictChoice::RenameAll, more),
            (ConflictChoice::Cancel, true),
        ]
        .into_iter()
        .filter_map(|(choice, is_offered)| is_offered.then_some(choice))
        .collect()
    }

    /// Ask about the next conflict, or finish if there is none.
    pub fn proceed(&mut self) -> ConflictOutcome {
        let Some(conflict) = self.pending.front() else {
            return ConflictOutcome::Confirm(std::mem::take(&mut self.settled));
        };
        self.field = TextField::new(self.free_name(&conflict.request));
        self.error = None;
        // Enter pressed once too often must not replace anything.
        self.focus = if self.is_multi {
            ConflictChoice::Skip
        } else {
            ConflictChoice::Rename
        };
        ConflictOutcome::Stay
    }

    // MARK: - Input

    pub fn handle(&mut self, key: Key) -> ConflictOutcome {
        match key {
            Key::Escape => return ConflictOutcome::Cancel,
            Key::Enter => return self.choose(),
            Key::Down | Key::Tab => self.move_focus(1),
            Key::Up | Key::ShiftTab => self.move_focus(-1),
            _ if self.focus == ConflictChoice::Rename && self.field.handle(key) => {
                self.error = None;
            }
            _ => {}
        }
        ConflictOutcome::Stay
    }

    fn move_focus(&mut self, step: isize) {
        let choices = self.choices();
        let at = choices.iter().position(|c| *c == self.focus).unwrap_or(0);
        let next = (at as isize + step).rem_euclid(choices.len() as isize);
        self.focus = choices[next as usize];
    }

    fn choose(&mut self) -> ConflictOutcome {
        match self.focus {
            ConflictChoice::Cancel => return ConflictOutcome::Cancel,
            ConflictChoice::Skip => {
                self.pending.pop_front();
            }
            ConflictChoice::SkipAll => self.pending.clear(),
            ConflictChoice::Replace => {
                let conflict = self.pending.pop_front();
                self.settled.extend(conflict.map(Conflict::replacing));
            }
            ConflictChoice::ReplaceAll => {
                // The others still have to be asked about.
                let (replaced, others): (VecDeque<_>, _) =
                    self.pending.drain(..).partition(|c| c.can_replace);
                self.pending = others;
                self.settled
                    .extend(replaced.into_iter().map(Conflict::replacing));
            }
            ConflictChoice::Rename => {
                let name = self.field.name();
                if let Some(problem) = self.name_error(&name) {
                    self.error = Some(problem);
                    return ConflictOutcome::Stay;
                }
                self.rename_first(&name);
            }
            ConflictChoice::RenameAll => {
                while let Some(conflict) = self.pending.front() {
                    let name = self.free_name(&conflict.request);
                    self.rename_first(&name);
                }
            }
        }
        self.proceed()
    }

    // MARK: - Names

    fn name_error(&self, name: &OsStr) -> Option<String> {
        let dest = self.current()?.request.dest.with_file_name(name);
        file_name::syntax_error(name).or_else(|| {
            self.is_taken(&dest)
                .then(|| "Target already exists".to_string())
        })
    }

    fn is_taken(&self, dest: &Path) -> bool {
        self.taken.contains(dest) || fs_util::entry_exists(dest)
    }

    fn rename_first(&mut self, name: &OsStr) {
        if let Some(Conflict { mut request, .. }) = self.pending.pop_front() {
            request.dest.set_file_name(name);
            self.taken.insert(request.dest.clone());
            self.settled.push(request);
        }
    }

    /// The name of an entry with the lowest number that makes it free: `a (2).txt`.
    fn free_name(&self, request: &CopyRequest) -> OsString {
        let name = paths::last_component(&request.dest);
        let split = if request.is_dir {
            name.len()
        } else {
            extension_start(&name)
        };
        let (stem, extension) = name.as_bytes().split_at(split);
        let mut number = 2;
        loop {
            let mut candidate = OsStr::from_bytes(stem).to_os_string();
            candidate.push(format!(" ({number})"));
            candidate.push(OsStr::from_bytes(extension));
            if !self.is_taken(&request.dest.with_file_name(&candidate)) {
                return candidate;
            }
            number += 1;
        }
    }
}

impl Conflict {
    fn replacing(self) -> CopyRequest {
        CopyRequest {
            replaces: Some(EntryId::of(&self.existing)),
            ..self.request
        }
    }
}

/// Where the extension of a file name starts, with its dot. `.tar.gz` is a single one, and a
/// leading dot starts none.
fn extension_start(name: &OsStr) -> usize {
    const TAR: &[u8] = b".tar";
    let name = name.as_bytes();
    match name.iter().rposition(|byte| *byte == b'.') {
        None | Some(0) => name.len(),
        Some(dot) if dot > TAR.len() && name[..dot].ends_with(TAR) => dot - TAR.len(),
        Some(dot) => dot,
    }
}

#[cfg(test)]
mod tests;
