//! Modal that asks for a name and creates a directory inside `parent_dir`.
//! Buttons: `[ Cancel ]` (also Esc) and `[ Create ]` (also Enter). Uses the
//! shared `TextField` for input; rendering lives in `app`.

use std::ffi::OsString;
use std::path::PathBuf;

use super::text_field::TextField;
use crate::components::file_name;
use crate::terminal::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MkdirFocus {
    Field,
    Cancel,
    Create,
}

impl MkdirFocus {
    fn next(self) -> MkdirFocus {
        match self {
            MkdirFocus::Field => MkdirFocus::Cancel,
            MkdirFocus::Cancel => MkdirFocus::Create,
            MkdirFocus::Create => MkdirFocus::Field,
        }
    }

    fn previous(self) -> MkdirFocus {
        match self {
            MkdirFocus::Field => MkdirFocus::Create,
            MkdirFocus::Cancel => MkdirFocus::Field,
            MkdirFocus::Create => MkdirFocus::Cancel,
        }
    }
}

pub enum MkdirOutcome {
    Stay,
    Cancel,
    Confirm(PathBuf),
}

pub struct MkdirDialog {
    pub parent_dir: PathBuf,
    pub field: TextField,
    pub focus: MkdirFocus,
    pub error: Option<String>,
}

impl MkdirDialog {
    pub fn new(parent_dir: impl Into<PathBuf>) -> MkdirDialog {
        MkdirDialog {
            parent_dir: parent_dir.into(),
            field: TextField::new(""),
            focus: MkdirFocus::Field,
            error: None,
        }
    }

    pub fn name(&self) -> OsString {
        self.field.name()
    }

    pub fn handle(&mut self, key: Key) -> MkdirOutcome {
        match key {
            Key::Escape => return MkdirOutcome::Cancel,
            Key::Enter => {
                return if self.focus == MkdirFocus::Cancel {
                    MkdirOutcome::Cancel
                } else {
                    self.confirm()
                };
            }
            Key::Tab => {
                self.focus = self.focus.next();
                return MkdirOutcome::Stay;
            }
            Key::ShiftTab => {
                self.focus = self.focus.previous();
                return MkdirOutcome::Stay;
            }
            Key::Left if self.focus != MkdirFocus::Field => {
                self.focus = MkdirFocus::Cancel;
                return MkdirOutcome::Stay;
            }
            Key::Right if self.focus != MkdirFocus::Field => {
                self.focus = MkdirFocus::Create;
                return MkdirOutcome::Stay;
            }
            _ => {}
        }
        if self.focus == MkdirFocus::Field && self.field.handle(key) {
            self.error = None;
        }
        MkdirOutcome::Stay
    }

    fn confirm(&mut self) -> MkdirOutcome {
        let name = self.name();
        if let Some(problem) = file_name::validation_error(&name, &self.parent_dir) {
            self.error = Some(problem);
            self.focus = MkdirFocus::Field;
            return MkdirOutcome::Stay;
        }
        MkdirOutcome::Confirm(self.parent_dir.join(&name))
    }
}

#[cfg(test)]
mod tests;
