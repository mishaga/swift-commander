//! The two help modals — one for the file browser (F1) and one for the file
//! viewer (F1 while viewing). Each lists its hotkeys with a short description
//! and has a single `[ OK ]` button; only the key list differs.

use crate::terminal::Key;

pub enum HelpOutcome {
    Stay,
    Close,
}

/// (key, description) rows shown in the browser's help body.
pub const MAIN_ENTRIES: &[(&str, &str)] = &[
    ("Tab", "Switch panel"),
    ("↑ / ↓", "Move cursor"),
    ("PgUp / PgDn", "Move by a page"),
    ("Home / End", "Jump to top / bottom"),
    ("Enter", "Open directory or archive"),
    ("Backspace", "Go up one directory"),
    ("Space / Insert", "Select entries for F5 / F6 / F8"),
    ("Shift+↑ / Shift+↓", "Select and move up / down"),
    ("*", "Invert selection (select all when none)"),
    ("Ctrl+G", "Select / deselect by mask (*.jpg;*.png)"),
    ("a … z, any text", "Start typing a shell command to run"),
    ("/, Ctrl+S", "Search by name (↑ / ↓: previous / next match)"),
    ("Ctrl+R", "Reload both panels, repaint the screen"),
    ("Ctrl+C", "Open an empty command prompt"),
    ("Ctrl+H", "Toggle human-readable file sizes"),
    (
        "Ctrl+1 … Ctrl+6",
        "Toggle Perm/Owner/Group/Size/Created/Modified columns",
    ),
    ("Ctrl+O", "Choose the order of the entries"),
    ("Ctrl+T", "Touch (create file)"),
    ("Ctrl+L", "Create a symlink / hard link in the other panel"),
    ("F1", "Show this help"),
    ("F2", "File info / rename / permissions / owner"),
    ("F3", "View file / count the size of directories"),
    ("F4", "Edit file in a console editor"),
    ("F5", "Copy / unarchive to the other panel"),
    ("F6", "Move / rename to the other panel"),
    ("F7", "Create directory"),
    ("F8", "Delete"),
    #[cfg(target_os = "macos")]
    ("Shift+F8", "Delete for good, even if F8 uses the Trash"),
    ("F9", "Settings"),
    ("F10", "Quit"),
];

/// (key, description) rows shown in the file viewer's help body.
pub const VIEWER_ENTRIES: &[(&str, &str)] = &[
    ("↑ / ↓", "Scroll one line"),
    ("PgUp / PgDn", "Scroll by a screenful"),
    ("Home / End", "Jump to start / end of file"),
    (
        "← / →",
        "Scroll sideways through long lines (when not wrapped)",
    ),
    ("W", "Toggle line wrapping"),
    ("/, F7, Ctrl+S", "Search (↑ / ↓: previous / next match)"),
    ("F1", "Show this help"),
    ("F10 / Esc", "Close the viewer"),
];

/// A help modal. When its list is longer than the screen it scrolls, the button
/// staying where it is.
pub struct HelpDialog {
    pub title: &'static str,
    pub entries: &'static [(&'static str, &'static str)],
    /// The first row shown.
    pub scroll_offset: usize,
    /// Rows currently drawn, kept in sync during rendering, which also stops the
    /// scrolling at the end.
    pub visible_rows: usize,
}

impl HelpDialog {
    /// Help for the file browser (F1).
    pub fn main() -> HelpDialog {
        HelpDialog::new("Help", MAIN_ENTRIES)
    }

    /// Help for the file viewer (F1 while viewing).
    pub fn viewer() -> HelpDialog {
        HelpDialog::new("File viewer help", VIEWER_ENTRIES)
    }

    fn new(title: &'static str, entries: &'static [(&'static str, &'static str)]) -> HelpDialog {
        HelpDialog {
            title,
            entries,
            scroll_offset: 0,
            visible_rows: entries.len(),
        }
    }

    pub fn handle(&mut self, key: Key) -> HelpOutcome {
        let last = self.entries.len().saturating_sub(self.visible_rows);
        let offset = self.scroll_offset;
        self.scroll_offset = match key {
            Key::Enter | Key::Escape | Key::Function(1) => return HelpOutcome::Close,
            Key::Up => offset.saturating_sub(1),
            Key::Down => offset + 1,
            Key::PageUp => offset.saturating_sub(self.visible_rows),
            Key::PageDown => offset + self.visible_rows,
            Key::Home => 0,
            Key::End => last,
            _ => offset,
        }
        .min(last);
        HelpOutcome::Stay
    }
}

#[cfg(test)]
mod tests;
