//! Modal shown by Ctrl+L: creates a link to the entry under the cursor inside
//! `dest_dir` (the other panel's directory — the same place F5 / F6 would put
//! it). Has an editable name field (pre-filled with the source's name), a
//! `Symlink` / `Hard link` radio choice (symlink by default) and the buttons
//! `[ Cancel ]` (also Esc) and `[ Create ]`. Enter creates from the name field
//! and the radio row alike. Rendering lives in `app`; this type owns the state
//! and keyboard behaviour.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::text_field::TextField;
use crate::components::file_name;
use crate::terminal::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Symlink,
    Hard,
}

impl LinkKind {
    pub fn label(self) -> &'static str {
        match self {
            LinkKind::Symlink => "Symlink",
            LinkKind::Hard => "Hard link",
        }
    }

    fn other(self) -> LinkKind {
        match self {
            LinkKind::Symlink => LinkKind::Hard,
            LinkKind::Hard => LinkKind::Symlink,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LinkFocus {
    Name,
    Kind,
    Cancel,
    Create,
}

impl LinkFocus {
    fn next(self) -> LinkFocus {
        match self {
            LinkFocus::Name => LinkFocus::Kind,
            LinkFocus::Kind => LinkFocus::Cancel,
            LinkFocus::Cancel => LinkFocus::Create,
            LinkFocus::Create => LinkFocus::Name,
        }
    }

    fn previous(self) -> LinkFocus {
        match self {
            LinkFocus::Name => LinkFocus::Create,
            LinkFocus::Kind => LinkFocus::Name,
            LinkFocus::Cancel => LinkFocus::Kind,
            LinkFocus::Create => LinkFocus::Cancel,
        }
    }
}

pub enum LinkOutcome {
    Stay,
    Cancel,
    /// Create a link at `link_path` pointing to (symlink) or sharing the inode
    /// of (hard link) `source_path`.
    Confirm {
        source_path: PathBuf,
        link_path: PathBuf,
        kind: LinkKind,
    },
}

pub struct LinkDialog {
    /// Absolute path of the entry being linked to.
    pub source_path: PathBuf,
    pub source_name: OsString,
    /// Whether the source is a real directory (not a symlink to one): those
    /// cannot be hard-linked, which is reported before touching the disk.
    pub source_is_dir: bool,
    pub dest_dir: PathBuf,
    pub field: TextField,
    pub kind: LinkKind,
    pub focus: LinkFocus,
    pub error: Option<String>,
}

impl LinkDialog {
    pub fn new(
        source_dir: impl AsRef<Path>,
        source_name: impl AsRef<OsStr>,
        source_is_dir: bool,
        dest_dir: impl Into<PathBuf>,
    ) -> Self {
        let source_name = source_name.as_ref();
        LinkDialog {
            source_path: source_dir.as_ref().join(source_name),
            source_name: source_name.to_os_string(),
            source_is_dir,
            dest_dir: dest_dir.into(),
            field: TextField::new(source_name),
            kind: LinkKind::Symlink,
            focus: LinkFocus::Name,
            error: None,
        }
    }

    pub fn handle(&mut self, key: Key) -> LinkOutcome {
        match key {
            Key::Escape => return LinkOutcome::Cancel,
            Key::Enter => {
                return if self.focus == LinkFocus::Cancel {
                    LinkOutcome::Cancel
                } else {
                    self.confirm()
                };
            }
            Key::Tab => {
                self.focus = self.focus.next();
                return LinkOutcome::Stay;
            }
            Key::ShiftTab => {
                self.focus = self.focus.previous();
                return LinkOutcome::Stay;
            }
            // On the radio row ←/→ pick the option on that side and Space flips
            // between the two; on the buttons ←/→ move between them.
            Key::Left | Key::Right if self.focus == LinkFocus::Kind => {
                self.kind = if key == Key::Left {
                    LinkKind::Symlink
                } else {
                    LinkKind::Hard
                };
                self.error = None;
                return LinkOutcome::Stay;
            }
            Key::Char(' ') if self.focus == LinkFocus::Kind => {
                self.kind = self.kind.other();
                self.error = None;
                return LinkOutcome::Stay;
            }
            Key::Left if self.focus != LinkFocus::Name => {
                self.focus = LinkFocus::Cancel;
                return LinkOutcome::Stay;
            }
            Key::Right if self.focus != LinkFocus::Name => {
                self.focus = LinkFocus::Create;
                return LinkOutcome::Stay;
            }
            _ => {}
        }
        if self.focus == LinkFocus::Name && self.field.handle(key) {
            self.error = None;
        }
        LinkOutcome::Stay
    }

    fn confirm(&mut self) -> LinkOutcome {
        let name = self.field.name();
        if let Some(problem) = file_name::validation_error(&name, &self.dest_dir) {
            self.error = Some(problem);
            self.focus = LinkFocus::Name;
            return LinkOutcome::Stay;
        }
        if self.kind == LinkKind::Hard && self.source_is_dir {
            self.error = Some("Cannot hard-link a directory".to_string());
            self.focus = LinkFocus::Kind;
            return LinkOutcome::Stay;
        }
        LinkOutcome::Confirm {
            source_path: self.source_path.clone(),
            link_path: self.dest_dir.join(&name),
            kind: self.kind,
        }
    }
}

#[cfg(test)]
mod tests;
