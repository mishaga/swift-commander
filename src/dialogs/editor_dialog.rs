//! Modal shown by F4 when neither the settings nor the environment name an editor
//! (or it is not available): pick a console editor to open the selected file in.
//! ↑ / ↓ move through the list; `[ Cancel ]` (also Esc) closes without acting
//! and `[ Edit ]` (also Enter) launches the chosen editor. The list is static —
//! whether a given editor is actually installed is checked by `App` when it is
//! chosen, and a missing one is reported as an error notice. Rendering lives in
//! `app`; this type owns the state and keyboard behaviour.

use std::ffi::OsString;

use crate::terminal::Key;

/// A console editor: the label shown in the list, the command to launch, and any
/// fixed arguments it needs (e.g. `emacs -nw` to stay in the terminal).
pub struct Editor {
    pub label: &'static str,
    pub command: &'static str,
    pub args: &'static [&'static str],
}

/// Common console editors, most widely used first. Add more here as needed —
/// nothing else has to change. The settings file stores the `command`, so
/// commands must stay unique.
pub const EDITORS: &[Editor] = &[
    Editor {
        label: "vim",
        command: "vim",
        args: &[],
    },
    Editor {
        label: "nano",
        command: "nano",
        args: &[],
    },
    Editor {
        label: "neovim (nvim)",
        command: "nvim",
        args: &[],
    },
    Editor {
        label: "micro",
        command: "micro",
        args: &[],
    },
    Editor {
        label: "emacs",
        command: "emacs",
        args: &["-nw"],
    },
    Editor {
        label: "helix (hx)",
        command: "hx",
        args: &[],
    },
    Editor {
        label: "mcedit",
        command: "mcedit",
        args: &[],
    },
    Editor {
        label: "vi",
        command: "vi",
        args: &[],
    },
    Editor {
        label: "joe",
        command: "joe",
        args: &[],
    },
    Editor {
        label: "kakoune (kak)",
        command: "kak",
        args: &[],
    },
];

/// Index into `EDITORS` of the editor launched by `command`.
pub fn index_of(command: &str) -> Option<usize> {
    EDITORS.iter().position(|editor| editor.command == command)
}

/// The editor the user has chosen for all programs: the variable that names it and
/// its value, a shell command which may have arguments (`code --wait`). `$VISUAL`
/// goes first, as it is the one meant for full-screen editors.
pub fn from_environment() -> Option<(&'static str, OsString)> {
    ["VISUAL", "EDITOR"].into_iter().find_map(|variable| {
        let command = std::env::var_os(variable)?;
        let blank = command.as_encoded_bytes().trim_ascii().is_empty();
        (!blank).then_some((variable, command))
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditorFocus {
    List,
    Cancel,
    Edit,
}

impl EditorFocus {
    fn next(self) -> EditorFocus {
        match self {
            EditorFocus::List => EditorFocus::Cancel,
            EditorFocus::Cancel => EditorFocus::Edit,
            EditorFocus::Edit => EditorFocus::List,
        }
    }

    fn previous(self) -> EditorFocus {
        match self {
            EditorFocus::List => EditorFocus::Edit,
            EditorFocus::Cancel => EditorFocus::List,
            EditorFocus::Edit => EditorFocus::Cancel,
        }
    }
}

pub enum EditorOutcome {
    Stay,
    Cancel,
    /// Index into `EDITORS`.
    Confirm(usize),
}

pub struct EditorDialog {
    pub file_name: String,
    pub index: usize,
    pub focus: EditorFocus,
}

impl EditorDialog {
    pub fn new(file_name: impl Into<String>) -> EditorDialog {
        EditorDialog {
            file_name: file_name.into(),
            index: 0,
            focus: EditorFocus::List,
        }
    }

    pub fn handle(&mut self, key: Key) -> EditorOutcome {
        match key {
            Key::Escape => EditorOutcome::Cancel,
            Key::Enter => {
                if self.focus == EditorFocus::Cancel {
                    EditorOutcome::Cancel
                } else {
                    EditorOutcome::Confirm(self.index)
                }
            }
            Key::Tab => {
                self.focus = self.focus.next();
                EditorOutcome::Stay
            }
            Key::ShiftTab => {
                self.focus = self.focus.previous();
                EditorOutcome::Stay
            }
            // ↑ / ↓ always move the editor selection, whatever has focus.
            Key::Up => {
                if self.index > 0 {
                    self.index -= 1;
                }
                EditorOutcome::Stay
            }
            Key::Down => {
                if self.index + 1 < EDITORS.len() {
                    self.index += 1;
                }
                EditorOutcome::Stay
            }
            Key::Left if self.focus != EditorFocus::List => {
                self.focus = EditorFocus::Cancel;
                EditorOutcome::Stay
            }
            Key::Right if self.focus != EditorFocus::List => {
                self.focus = EditorFocus::Edit;
                EditorOutcome::Stay
            }
            _ => EditorOutcome::Stay,
        }
    }
}

#[cfg(test)]
mod tests;
