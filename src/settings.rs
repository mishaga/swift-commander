//! The user's persistent settings (F9), stored as TOML in
//! `$XDG_CONFIG_HOME/swift-commander/config.toml`, or under `~/.config` when
//! that variable is unset. The file is only created by the first Save; until
//! then — and for every key it leaves out — the defaults below apply.

use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

use toml::{Table, Value};

use crate::utils::fs_util;

const APP_NAME: &str = env!("CARGO_PKG_NAME");
const FILE_NAME: &str = "config.toml";

// Section and key names, shared by reading and writing.
const SHOW_HIDDEN: (&str, &str) = ("panels", "show_hidden");
const HUMAN_SIZES: (&str, &str) = ("panels", "human_sizes");
const DEFAULT_EDITOR: (&str, &str) = ("editor", "default_editor");
const WRAP_LINES: (&str, &str) = ("viewer", "wrap_lines");

#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    /// Whether the panels list entries whose name starts with a dot.
    pub show_hidden: bool,
    /// Whether sizes start out human-readable; Ctrl+H flips it for the session.
    pub human_sizes: bool,
    /// Command of the editor F4 launches, or empty to ask every time. Kept as
    /// written in the file even when it names no editor we know, so that saving
    /// an unrelated setting does not drop it.
    pub default_editor: String,
    /// Whether the viewer opens files with wrapping on; W flips it per file.
    pub wrap_lines: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            show_hidden: true,
            human_sizes: true,
            default_editor: String::new(),
            wrap_lines: false,
        }
    }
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
            Ok(content) => match Settings::parse(&content) {
                Ok(settings) => return (settings, None),
                Err(problem) => problem,
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (Settings::default(), None),
            Err(e) => fs_util::message(&e),
        };
        (
            Settings::default(),
            Some(format!("{FILE_NAME} ignored: {problem}")),
        )
    }

    fn parse(content: &str) -> Result<Settings, String> {
        let table: Table = content.parse().map_err(|e| parse_problem(content, &e))?;
        let defaults = Settings::default();
        Ok(Settings {
            show_hidden: read_bool(&table, SHOW_HIDDEN, defaults.show_hidden)?,
            human_sizes: read_bool(&table, HUMAN_SIZES, defaults.human_sizes)?,
            default_editor: match lookup(&table, DEFAULT_EDITOR)? {
                Some(value) => value
                    .as_str()
                    .ok_or_else(|| wrong_type(DEFAULT_EDITOR, "a string"))?
                    .to_string(),
                None => defaults.default_editor,
            },
            wrap_lines: read_bool(&table, WRAP_LINES, defaults.wrap_lines)?,
        })
    }

    /// Write the settings file, creating its directory if needed. Keys we do not
    /// know (say, written by a newer version) are carried over from the current
    /// file; comments are not, and a file that does not parse is replaced.
    ///
    /// Written in place rather than through a rename, so a config symlinked
    /// into a dotfiles repository stays a symlink.
    pub fn save(&self) -> Result<(), String> {
        let path = config_file().ok_or("no home directory")?;
        let mut table: Table = fs::read_to_string(&path)
            .ok()
            .and_then(|content| content.parse().ok())
            .unwrap_or_default();
        store(&mut table, SHOW_HIDDEN, self.show_hidden.into());
        store(&mut table, HUMAN_SIZES, self.human_sizes.into());
        store(
            &mut table,
            DEFAULT_EDITOR,
            self.default_editor.as_str().into(),
        );
        store(&mut table, WRAP_LINES, self.wrap_lines.into());

        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory).map_err(|e| fs_util::message(&e))?;
        }
        fs::write(&path, table.to_string()).map_err(|e| fs_util::message(&e))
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

/// The value at `section.key`, `None` when either is absent.
fn lookup<'a>(table: &'a Table, (section, key): (&str, &str)) -> Result<Option<&'a Value>, String> {
    match table.get(section) {
        Some(Value::Table(entries)) => Ok(entries.get(key)),
        Some(_) => Err(format!("{section} must be a section")),
        None => Ok(None),
    }
}

fn read_bool(table: &Table, name: (&str, &str), default: bool) -> Result<bool, String> {
    match lookup(table, name)? {
        Some(value) => value
            .as_bool()
            .ok_or_else(|| wrong_type(name, "true or false")),
        None => Ok(default),
    }
}

fn wrong_type((section, key): (&str, &str), expected: &str) -> String {
    format!("{section}.{key} must be {expected}")
}

/// Set `section.key`, replacing whatever non-section sits under that name.
fn store(table: &mut Table, (section, key): (&str, &str), value: Value) {
    let entry = table
        .entry(section)
        .or_insert_with(|| Value::Table(Table::new()));
    if !entry.is_table() {
        *entry = Value::Table(Table::new());
    }
    if let Some(entries) = entry.as_table_mut() {
        entries.insert(key.to_string(), value);
    }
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
