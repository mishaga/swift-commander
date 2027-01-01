//! Modal shown by Ctrl+L: creates a link to the entry under the cursor inside
//! `dest_dir` (the other panel's directory — the same place F5 / F6 would put
//! it). Has an editable name field (pre-filled with the source's name), a
//! `Symlink` / `Hard link` radio choice (symlink by default) and the buttons
//! `[ Cancel ]` (also Esc) and `[ Create ]`. Enter creates from the name field
//! and the radio row alike. Rendering lives in `app`; this type owns the state
//! and keyboard behaviour.

use super::text_field::TextField;
use crate::components::file_name;
use crate::terminal::Key;
use crate::utils::paths;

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
}

pub enum LinkOutcome {
    Stay,
    Cancel,
    /// Create a link at `link_path` pointing to (symlink) or sharing the inode
    /// of (hard link) `source_path`.
    Confirm {
        source_path: String,
        link_path: String,
        kind: LinkKind,
    },
}

pub struct LinkDialog {
    /// Absolute path of the entry being linked to.
    pub source_path: String,
    pub source_name: String,
    /// Whether the source is a real directory (not a symlink to one): those
    /// cannot be hard-linked, which is reported before touching the disk.
    pub source_is_dir: bool,
    pub dest_dir: String,
    pub field: TextField,
    pub kind: LinkKind,
    pub focus: LinkFocus,
    pub error: Option<String>,
}

impl LinkDialog {
    pub fn new(source_dir: &str, source_name: &str, source_is_dir: bool, dest_dir: &str) -> Self {
        LinkDialog {
            source_path: paths::join(source_dir, source_name),
            source_name: source_name.to_string(),
            source_is_dir,
            dest_dir: dest_dir.to_string(),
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
        let name = self.field.text();
        let problem = file_name::validation_error(&name, &self.dest_dir).or_else(|| {
            // `validation_error` follows symlinks, so a broken link already
            // sitting under this name would slip through it.
            let path = paths::join(&self.dest_dir, &name);
            std::fs::symlink_metadata(path)
                .is_ok()
                .then(|| "Target already exists".to_string())
        });
        if let Some(problem) = problem {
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
            link_path: paths::join(&self.dest_dir, &name),
            kind: self.kind,
        }
    }
}

#[cfg(test)]
mod tests;
