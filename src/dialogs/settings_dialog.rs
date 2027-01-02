//! Modal shown by F9: edits the persistent `Settings`. The default editor and the
//! order of the panels each open a chooser (a `ListPicker` on top of this dialog),
//! the rest are checkboxes; Space or Enter acts on the focused row, Tab and ↑ / ↓ move between rows. Nothing applies
//! until `[ Save ]`; `[ Cancel ]` (also Esc) discards the edits. Rendering lives
//! in `app`; this type owns the state and keyboard behaviour.

use super::editor_dialog;
use super::list_picker::{ListPicker, PickerOutcome};
use crate::settings::Settings;
use crate::sorting::Sorting;
use crate::terminal::Key;

/// Shown for an empty `default_editor`, i.e. "ask on every F4".
const NOT_SET: &str = "Not set";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsFocus {
    SortBy,
    Editor,
    ShowHidden,
    HumanSizes,
    /// An optional column, by its place in `ColumnSettings::switches`.
    Column(usize),
    WrapLines,
    /// Only where there is a Trash (`trash::IS_AVAILABLE`).
    UseTrash,
    Cancel,
    Save,
}

/// The rows from top to bottom, then the two buttons, which share one.
const ORDER: &[SettingsFocus] = &[
    SettingsFocus::SortBy,
    SettingsFocus::Editor,
    SettingsFocus::ShowHidden,
    SettingsFocus::HumanSizes,
    SettingsFocus::Column(0),
    SettingsFocus::Column(1),
    SettingsFocus::Column(2),
    SettingsFocus::Column(3),
    SettingsFocus::Column(4),
    SettingsFocus::Column(5),
    SettingsFocus::WrapLines,
    #[cfg(target_os = "macos")]
    SettingsFocus::UseTrash,
    SettingsFocus::Cancel,
    SettingsFocus::Save,
];
const LAST_SETTING: usize = ORDER.len() - 3;

impl SettingsFocus {
    fn index(self) -> usize {
        ORDER.iter().position(|&focus| focus == self).unwrap_or(0)
    }

    fn next(self) -> SettingsFocus {
        ORDER[(self.index() + 1) % ORDER.len()]
    }

    fn previous(self) -> SettingsFocus {
        ORDER[(self.index() + ORDER.len() - 1) % ORDER.len()]
    }

    /// The row above. Both buttons lead to the last setting; the first setting
    /// stays put.
    fn above(self) -> SettingsFocus {
        ORDER[self.index().saturating_sub(1).min(LAST_SETTING)]
    }

    /// The row below. From the last setting that is `[ Save ]`, the likelier
    /// button after an edit.
    fn below(self) -> SettingsFocus {
        match self {
            SettingsFocus::Cancel | SettingsFocus::Save => self,
            _ if self.index() == LAST_SETTING => SettingsFocus::Save,
            _ => self.next(),
        }
    }
}

pub enum SettingsOutcome {
    Stay,
    Cancel,
    Save(Settings),
}

pub struct SettingsDialog {
    /// The edited copy; the app's own settings change only on Save.
    pub settings: Settings,
    pub focus: SettingsFocus,
    /// `Some` while the chooser of the focused row is open on top of this dialog.
    pub picker: Option<ListPicker>,
    /// Why the last Save failed; the dialog stays open so it can be retried.
    pub error: Option<String>,
}

impl SettingsDialog {
    pub fn new(settings: &Settings) -> SettingsDialog {
        SettingsDialog {
            settings: settings.clone(),
            focus: ORDER[0],
            picker: None,
            error: None,
        }
    }

    /// What the editor row shows: the list's label, `Not set`, or — for a
    /// command typed into the file that is not in the list — that command,
    /// escaped so no control character can reach the terminal.
    pub fn editor_label(&self) -> String {
        let command = &self.settings.editor.default_editor;
        if command.is_empty() {
            return NOT_SET.to_string();
        }
        match editor_dialog::index_of(command) {
            Some(index) => editor_dialog::EDITORS[index].label.to_string(),
            None => format!("{} (unknown)", command.escape_debug()),
        }
    }

    pub fn handle(&mut self, key: Key) -> SettingsOutcome {
        // While the chooser is open, all keys drive it.
        if let Some(picker) = self.picker.as_mut() {
            match picker.handle(key) {
                PickerOutcome::Stay => {}
                PickerOutcome::Cancel => self.picker = None,
                PickerOutcome::Select(label) => {
                    self.picker = None;
                    self.choose(&label);
                }
            }
            return SettingsOutcome::Stay;
        }

        match key {
            Key::Escape => return SettingsOutcome::Cancel,
            Key::Enter | Key::Char(' ') => return self.activate(),
            Key::Tab => self.focus = self.focus.next(),
            Key::ShiftTab => self.focus = self.focus.previous(),
            Key::Up => self.focus = self.focus.above(),
            Key::Down => self.focus = self.focus.below(),
            Key::Left if self.focus == SettingsFocus::Save => self.focus = SettingsFocus::Cancel,
            Key::Right if self.focus == SettingsFocus::Cancel => self.focus = SettingsFocus::Save,
            _ => {}
        }
        SettingsOutcome::Stay
    }

    fn activate(&mut self) -> SettingsOutcome {
        let settings = &mut self.settings;
        match self.focus {
            SettingsFocus::ShowHidden => settings.panels.show_hidden = !settings.panels.show_hidden,
            SettingsFocus::HumanSizes => settings.panels.human_sizes = !settings.panels.human_sizes,
            SettingsFocus::WrapLines => settings.viewer.wrap_lines = !settings.viewer.wrap_lines,
            SettingsFocus::UseTrash => settings.deletion.use_trash = !settings.deletion.use_trash,
            SettingsFocus::Column(index) => settings.panels.columns.toggle(index),
            SettingsFocus::Editor => self.open_editors(),
            SettingsFocus::SortBy => {
                let current = settings.panels.sorting().label();
                self.picker = Some(ListPicker::new("Sort by", Sorting::labels(), Some(current)));
            }
            SettingsFocus::Cancel => return SettingsOutcome::Cancel,
            SettingsFocus::Save => return SettingsOutcome::Save(settings.clone()),
        }
        SettingsOutcome::Stay
    }

    /// Take what was picked in the chooser of the focused row.
    fn choose(&mut self, label: &str) {
        if self.focus == SettingsFocus::SortBy {
            if let Some(sorting) = Sorting::from_label(label) {
                self.settings.panels.sort_by = sorting.key;
                self.settings.panels.sort_reversed = sorting.reversed;
            }
            return;
        }
        self.settings.editor.default_editor = editor_dialog::EDITORS
            .iter()
            .find(|editor| editor.label == label)
            .map(|editor| editor.command.to_string())
            .unwrap_or_default(); // "Not set"
    }

    fn open_editors(&mut self) {
        let labels = editor_dialog::EDITORS.iter().map(|e| e.label.to_string());
        let items = std::iter::once(NOT_SET.to_string()).chain(labels).collect();
        self.picker = Some(ListPicker::new(
            "Default editor",
            items,
            Some(&self.editor_label()),
        ));
    }
}

#[cfg(test)]
mod tests;
