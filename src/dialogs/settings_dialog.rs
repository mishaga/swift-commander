//! Modal shown by F9: edits the persistent `Settings`. The default-editor chooser
//! (a `ListPicker` on top of this dialog) and three checkboxes; Space or Enter
//! acts on the focused row, Tab and ↑ / ↓ move between rows. Nothing applies
//! until `[ Save ]`; `[ Cancel ]` (also Esc) discards the edits. Rendering lives
//! in `app`; this type owns the state and keyboard behaviour.

use super::editor_dialog;
use super::list_picker::{ListPicker, PickerOutcome};
use crate::settings::Settings;
use crate::terminal::Key;

/// Shown for an empty `default_editor`, i.e. "ask on every F4".
const NOT_SET: &str = "Not set";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsFocus {
    Editor,
    ShowHidden,
    HumanSizes,
    WrapLines,
    Cancel,
    Save,
}

impl SettingsFocus {
    fn next(self) -> SettingsFocus {
        match self {
            SettingsFocus::Editor => SettingsFocus::ShowHidden,
            SettingsFocus::ShowHidden => SettingsFocus::HumanSizes,
            SettingsFocus::HumanSizes => SettingsFocus::WrapLines,
            SettingsFocus::WrapLines => SettingsFocus::Cancel,
            SettingsFocus::Cancel => SettingsFocus::Save,
            SettingsFocus::Save => SettingsFocus::Editor,
        }
    }

    /// The row above. The two buttons share a row, so both lead to the last
    /// setting; the first setting stays put.
    fn above(self) -> SettingsFocus {
        match self {
            SettingsFocus::Editor | SettingsFocus::ShowHidden => SettingsFocus::Editor,
            SettingsFocus::HumanSizes => SettingsFocus::ShowHidden,
            SettingsFocus::WrapLines => SettingsFocus::HumanSizes,
            SettingsFocus::Cancel | SettingsFocus::Save => SettingsFocus::WrapLines,
        }
    }

    /// The row below. From the last setting that is `[ Save ]`, the likelier
    /// button after an edit.
    fn below(self) -> SettingsFocus {
        match self {
            SettingsFocus::WrapLines => SettingsFocus::Save,
            SettingsFocus::Cancel | SettingsFocus::Save => self,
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
    /// `Some` while the editor chooser is open on top of this dialog.
    pub picker: Option<ListPicker>,
    /// Why the last Save failed; the dialog stays open so it can be retried.
    pub error: Option<String>,
}

impl SettingsDialog {
    pub fn new(settings: &Settings) -> SettingsDialog {
        SettingsDialog {
            settings: settings.clone(),
            focus: SettingsFocus::Editor,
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
                    self.settings.editor.default_editor = editor_dialog::EDITORS
                        .iter()
                        .find(|editor| editor.label == label)
                        .map(|editor| editor.command.to_string())
                        .unwrap_or_default(); // "Not set"
                }
            }
            return SettingsOutcome::Stay;
        }

        match key {
            Key::Escape => return SettingsOutcome::Cancel,
            Key::Enter | Key::Char(' ') => return self.activate(),
            Key::Tab => self.focus = self.focus.next(),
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
            SettingsFocus::Editor => self.choose_editor(),
            SettingsFocus::Cancel => return SettingsOutcome::Cancel,
            SettingsFocus::Save => return SettingsOutcome::Save(settings.clone()),
        }
        SettingsOutcome::Stay
    }

    fn choose_editor(&mut self) {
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
