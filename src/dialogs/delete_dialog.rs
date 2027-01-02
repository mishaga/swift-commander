//! Confirmation modal for deleting the entry under the cursor — or every
//! marked entry — or for moving it to the Trash. Two buttons, `[ Cancel ]` (also
//! Esc) and `[ Delete ]` or `[ Move ]` (also Enter); no text input. Rendering lives in `app`; this type owns the focus
//! state and key behaviour.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::terminal::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeleteFocus {
    Cancel,
    Delete,
}

impl DeleteFocus {
    fn toggled(self) -> DeleteFocus {
        match self {
            DeleteFocus::Cancel => DeleteFocus::Delete,
            DeleteFocus::Delete => DeleteFocus::Cancel,
        }
    }
}

pub enum DeleteOutcome {
    /// Keep the dialog open.
    Stay,
    /// Close, delete nothing.
    Cancel,
    /// Delete these paths.
    Confirm(Vec<PathBuf>),
}

pub struct DeleteDialog {
    /// `(name, full path)` of every entry to delete.
    pub targets: Vec<(OsString, PathBuf)>,
    /// Any directory among the targets — drives the warning wording.
    pub is_directory: bool,
    /// Whether they go to the Trash rather than for good.
    pub to_trash: bool,
    /// Delete is focused by default so Enter confirms; Esc always cancels.
    pub focus: DeleteFocus,
}

impl DeleteDialog {
    pub fn new(
        targets: Vec<(OsString, PathBuf)>,
        is_directory: bool,
        to_trash: bool,
    ) -> DeleteDialog {
        DeleteDialog {
            targets,
            is_directory,
            to_trash,
            focus: DeleteFocus::Delete,
        }
    }

    pub fn handle(&mut self, key: Key) -> DeleteOutcome {
        match key {
            Key::Escape => return DeleteOutcome::Cancel,
            Key::Enter => {
                return if self.focus == DeleteFocus::Cancel {
                    DeleteOutcome::Cancel
                } else {
                    DeleteOutcome::Confirm(
                        self.targets.iter().map(|(_, path)| path.clone()).collect(),
                    )
                };
            }
            Key::Tab | Key::ShiftTab => self.focus = self.focus.toggled(),
            Key::Left => self.focus = DeleteFocus::Cancel,
            Key::Right => self.focus = DeleteFocus::Delete,
            _ => {}
        }
        DeleteOutcome::Stay
    }
}

#[cfg(test)]
mod tests;
