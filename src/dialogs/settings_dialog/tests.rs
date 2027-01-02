use super::*;

fn dialog(editor: &str) -> SettingsDialog {
    let mut settings = Settings::default();
    settings.editor.default_editor = editor.to_string();
    SettingsDialog::new(&settings)
}

#[test]
fn editor_label_names_known_unset_and_unknown_editors() {
    assert_eq!(dialog("").editor_label(), "Not set");
    assert_eq!(dialog("nvim").editor_label(), "neovim (nvim)");
    assert_eq!(dialog("e\x1bd").editor_label(), "e\\u{1b}d (unknown)");
}

#[test]
fn chooser_sets_and_unsets_the_editor() {
    let mut d = dialog("");
    d.focus = SettingsFocus::Editor;
    d.handle(Key::Enter);
    d.handle(Key::Down);
    d.handle(Key::Enter);
    assert!(d.picker.is_none());
    assert_eq!(d.settings.editor.default_editor, "vim");

    d.handle(Key::Char(' '));
    d.handle(Key::Home);
    d.handle(Key::Enter);
    assert_eq!(d.settings.editor.default_editor, "");
}

#[test]
fn escape_closes_the_chooser_before_the_dialog() {
    let mut d = dialog("vim");
    d.handle(Key::Enter);
    assert!(matches!(d.handle(Key::Escape), SettingsOutcome::Stay));
    assert!(d.picker.is_none());
    assert!(matches!(d.handle(Key::Escape), SettingsOutcome::Cancel));
}

#[test]
fn checkboxes_flip_and_save_hands_them_over() {
    let mut d = dialog("");
    for focus in [
        SettingsFocus::ShowHidden,
        SettingsFocus::HumanSizes,
        SettingsFocus::WrapLines,
        SettingsFocus::UseTrash,
        SettingsFocus::Column(0),
        SettingsFocus::Column(5),
    ] {
        d.focus = focus;
        assert!(matches!(d.handle(Key::Char(' ')), SettingsOutcome::Stay));
    }
    d.focus = SettingsFocus::Save;
    let SettingsOutcome::Save(saved) = d.handle(Key::Enter) else {
        panic!("not saved");
    };
    let columns = saved.panels.columns;
    assert!(!columns.permissions && columns.owner && columns.modified);
    assert!(!saved.panels.show_hidden && !saved.panels.human_sizes && saved.viewer.wrap_lines);
    assert!(saved.deletion.use_trash);
}

#[test]
fn focus_moves_by_rows_and_between_the_buttons() {
    use SettingsFocus::*;
    let mut d = dialog("");
    for (key, expected) in [
        (Key::Up, SortBy),
        (Key::Left, SortBy),
        (Key::Down, Editor),
        (Key::Down, ShowHidden),
        (Key::Down, HumanSizes),
        (Key::Down, Column(0)),
        (Key::Down, Column(1)),
        (Key::Down, Column(2)),
        (Key::Down, Column(3)),
        (Key::Down, Column(4)),
        (Key::Down, Column(5)),
        (Key::Down, WrapLines),
        #[cfg(target_os = "macos")]
        (Key::Down, UseTrash),
        (Key::Down, Save),
        (Key::Down, Save),
        (Key::Left, Cancel),
        (Key::Down, Cancel),
        (Key::Right, Save),
        #[cfg(target_os = "macos")]
        (Key::Up, UseTrash),
        (Key::Up, WrapLines),
        (Key::Up, Column(5)),
        (Key::Down, WrapLines),
        #[cfg(target_os = "macos")]
        (Key::Tab, UseTrash),
        (Key::Tab, Cancel),
        (Key::Tab, Save),
        (Key::Tab, SortBy),
        (Key::Tab, Editor),
        (Key::Up, SortBy),
    ] {
        assert!(matches!(d.handle(key), SettingsOutcome::Stay));
        assert!(d.focus == expected, "{key:?}");
    }
    d.focus = Cancel;
    assert!(matches!(d.handle(Key::Enter), SettingsOutcome::Cancel));
}

#[test]
fn order_is_picked_from_a_list() {
    let mut d = dialog("vim");
    d.focus = SettingsFocus::SortBy;
    d.handle(Key::Enter);
    d.handle(Key::End);
    d.handle(Key::Enter);
    assert!(d.picker.is_none());
    assert_eq!(d.settings.panels.sorting().label(), "Created, oldest first");
    assert_eq!(d.settings.editor.default_editor, "vim");
}

#[test]
fn shift_tab_cycles_backwards() {
    let mut d = dialog("");
    for expected in [
        SettingsFocus::Save,
        SettingsFocus::Cancel,
        #[cfg(target_os = "macos")]
        SettingsFocus::UseTrash,
        SettingsFocus::WrapLines,
    ] {
        assert!(matches!(d.handle(Key::ShiftTab), SettingsOutcome::Stay));
        assert!(d.focus == expected);
    }
}
