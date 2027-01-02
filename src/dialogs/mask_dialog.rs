//! Modal (Ctrl+G) that asks for a mask, such as `*.jpg;*.png`, by which entries are
//! marked or unmarked. Enter marks, unless `[ Cancel ]` or `[ Deselect ]` has the focus.

use super::text_field::TextField;
use crate::terminal::Key;
use crate::utils::mask::Mask;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskFocus {
    Field,
    Directories,
    Cancel,
    Select,
    Deselect,
}

impl MaskFocus {
    fn next(self) -> MaskFocus {
        match self {
            MaskFocus::Field => MaskFocus::Directories,
            MaskFocus::Directories => MaskFocus::Cancel,
            MaskFocus::Cancel => MaskFocus::Select,
            MaskFocus::Select => MaskFocus::Deselect,
            MaskFocus::Deselect => MaskFocus::Field,
        }
    }

    fn previous(self) -> MaskFocus {
        match self {
            MaskFocus::Field => MaskFocus::Deselect,
            MaskFocus::Directories => MaskFocus::Field,
            MaskFocus::Cancel => MaskFocus::Directories,
            MaskFocus::Select => MaskFocus::Cancel,
            MaskFocus::Deselect => MaskFocus::Select,
        }
    }
}

pub enum MaskOutcome {
    Stay,
    Cancel,
    /// Mark what the mask matches, or unmark it if not `select`.
    Confirm {
        mask: Mask,
        select: bool,
    },
}

pub struct MaskDialog {
    pub field: TextField,
    /// Whether directories are meant too. Not by default: `*` and F8 would delete more
    /// than one may have thought of.
    pub directories: bool,
    pub focus: MaskFocus,
    pub error: Option<String>,
}

impl MaskDialog {
    /// Starts with what was used the last time.
    pub fn new(mask: &str, directories: bool) -> MaskDialog {
        MaskDialog {
            field: TextField::new(mask),
            directories,
            focus: MaskFocus::Field,
            error: None,
        }
    }

    pub fn handle(&mut self, key: Key) -> MaskOutcome {
        match (key, self.focus) {
            (Key::Escape, _) | (Key::Enter, MaskFocus::Cancel) => return MaskOutcome::Cancel,
            (Key::Enter, focus) => return self.confirm(focus != MaskFocus::Deselect),
            (Key::Tab, focus) => self.focus = focus.next(),
            (Key::ShiftTab, focus) => self.focus = focus.previous(),
            (_, MaskFocus::Field) => {
                if self.field.handle(key) {
                    self.error = None;
                }
            }
            (Key::Char(' '), MaskFocus::Directories) => self.directories = !self.directories,
            (Key::Left, MaskFocus::Select | MaskFocus::Deselect) => {
                self.focus = self.focus.previous();
            }
            (Key::Right, MaskFocus::Cancel | MaskFocus::Select) => self.focus = self.focus.next(),
            _ => {}
        }
        MaskOutcome::Stay
    }

    fn confirm(&mut self, select: bool) -> MaskOutcome {
        match Mask::new(&self.field.text()) {
            Some(mask) => MaskOutcome::Confirm { mask, select },
            None => {
                self.error = Some("Enter a mask".to_string());
                self.focus = MaskFocus::Field;
                MaskOutcome::Stay
            }
        }
    }
}

#[cfg(test)]
mod tests;
