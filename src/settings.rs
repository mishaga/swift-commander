//! The user's persistent settings (F9), stored as TOML in
//! `$XDG_CONFIG_HOME/swift-commander/config.toml`, or under `~/.config` when
//! that variable is unset. The file is only created by the first Save; until
//! then — and for every key it leaves out — the defaults below apply.

use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::sorting::{SortKey, Sorting};
use crate::utils::fs_util;

const APP_NAME: &str = env!("CARGO_PKG_NAME");
const FILE_NAME: &str = "config.toml";

/// Mirrors the file: a field per section, and in each section a field per key,
/// under the same names. `serde(default)` fills in whatever the file leaves out.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub panels: PanelSettings,
    pub editor: EditorSettings,
    pub viewer: ViewerSettings,
    pub deletion: DeletionSettings,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct PanelSettings {
    /// Whether the panels list entries whose name starts with a dot.
    pub show_hidden: bool,
    /// Whether sizes start out human-readable; Ctrl+H flips it for the session.
    pub human_sizes: bool,
    /// The order the panels start out in; Ctrl+O picks another for the session.
    pub sort_by: SortKey,
    pub sort_reversed: bool,
    pub columns: ColumnSettings,
}

/// The optional columns shown at the start; Ctrl+1 … Ctrl+6 flip them for the
/// session.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct ColumnSettings {
    pub permissions: bool,
    pub owner: bool,
    pub group: bool,
    pub size: bool,
    pub created: bool,
    pub modified: bool,
}

impl ColumnSettings {
    /// The switch of each column and its title, in the order they are shown in.
    pub fn switches(&mut self) -> [(&'static str, &mut bool); 6] {
        [
            ("Permission", &mut self.permissions),
            ("Owner", &mut self.owner),
            ("Group", &mut self.group),
            ("Size", &mut self.size),
            ("Created", &mut self.created),
            ("Modified", &mut self.modified),
        ]
    }

    pub fn toggle(&mut self, index: usize) {
        if let Some((_, shown)) = self.switches().into_iter().nth(index) {
            *shown = !*shown;
        }
    }
}

impl Default for ColumnSettings {
    fn default() -> ColumnSettings {
        ColumnSettings {
            permissions: true,
            owner: true,
            group: true,
            size: true,
            created: false,
            modified: false,
        }
    }
}

impl PanelSettings {
    pub fn sorting(&self) -> Sorting {
        Sorting {
            key: self.sort_by,
            reversed: self.sort_reversed,
        }
    }
}

impl Default for PanelSettings {
    fn default() -> PanelSettings {
        PanelSettings {
            show_hidden: true,
            human_sizes: true,
            sort_by: SortKey::default(),
            sort_reversed: false,
            columns: ColumnSettings::default(),
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct DeletionSettings {
    /// Whether F8 moves entries to the Trash; Shift+F8 deletes them in any case.
    /// Means nothing where there is no Trash (`trash::IS_AVAILABLE`), but is kept
    /// there, as the file may be shared between computers.
    pub use_trash: bool,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct EditorSettings {
    /// Command of the editor F4 launches, or empty to ask every time. Kept as
    /// written in the file even when it names no editor we know, so that saving
    /// an unrelated setting does not drop it.
    pub default_editor: String,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ViewerSettings {
    /// Whether the viewer opens files with wrapping on; W flips it per file.
    pub wrap_lines: bool,
}

impl Settings {
    /// Read the settings file. A missing one simply means the defaults. One that
    /// cannot be used also yields the defaults, as a whole rather than key by
    /// key, together with a message for the status bar.
    pub fn load() -> (Settings, Option<String>) {
        let Some(path) = config_file() else {
            return (Settings::default(), None);
        };
        let problem = match fs::read_to_string(&path) {
            Ok(content) => match toml::from_str(&content) {
                Ok(settings) => return (settings, None),
                Err(e) => parse_problem(&content, &e),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (Settings::default(), None),
            Err(e) => fs_util::message(&e),
        };
        (
            Settings::default(),
            Some(format!("{FILE_NAME} ignored: {problem}")),
        )
    }

    /// Write the settings file, creating its directory if needed. The file is
    /// replaced as a whole: comments and keys we do not know are not kept.
    ///
    /// Written in place rather than through a rename, so a config symlinked
    /// into a dotfiles repository stays a symlink.
    pub fn save(&self) -> Result<(), String> {
        let path = config_file().ok_or("no home directory")?;
        let content = toml::to_string(self).map_err(|e| e.to_string())?;

        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory).map_err(|e| fs_util::message(&e))?;
        }
        fs::write(&path, content).map_err(|e| fs_util::message(&e))
    }
}

fn config_dir() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute()) // also rules out an empty value
        .or_else(|| env::home_dir().map(|h| h.join(".config")))?;
    Some(base.join(APP_NAME))
}

fn config_file() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join(FILE_NAME))
}

/// A parse error squeezed into the one line a status bar has; the crate's own
/// `Display` spans several, quoting the source.
fn parse_problem(content: &str, error: &toml::de::Error) -> String {
    let message = error.message().replace('\n', ", ");
    match error.span().and_then(|span| content.get(..span.start)) {
        Some(before) => format!("line {}: {message}", before.matches('\n').count() + 1),
        None => message,
    }
}

#[cfg(test)]
mod tests;
