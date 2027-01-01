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
    ] {
        d.focus = focus;
        assert!(matches!(d.handle(Key::Char(' ')), SettingsOutcome::Stay));
    }
    d.focus = SettingsFocus::Save;
    let SettingsOutcome::Save(saved) = d.handle(Key::Enter) else {
        panic!("not saved");
    };
    assert!(!saved.panels.show_hidden && !saved.panels.human_sizes && saved.viewer.wrap_lines);
}

#[test]
fn focus_moves_by_rows_and_between_the_buttons() {
    use SettingsFocus::*;
    let mut d = dialog("");
    for (key, expected) in [
        (Key::Up, Editor),
        (Key::Left, Editor),
        (Key::Down, ShowHidden),
        (Key::Down, HumanSizes),
        (Key::Down, WrapLines),
        (Key::Down, Save),
        (Key::Down, Save),
        (Key::Left, Cancel),
        (Key::Down, Cancel),
        (Key::Right, Save),
        (Key::Up, WrapLines),
        (Key::Up, HumanSizes),
        (Key::Up, ShowHidden),
        (Key::Up, Editor),
        (Key::Tab, ShowHidden),
        (Key::Tab, HumanSizes),
        (Key::Tab, WrapLines),
        (Key::Tab, Cancel),
        (Key::Tab, Save),
        (Key::Tab, Editor),
    ] {
        assert!(matches!(d.handle(key), SettingsOutcome::Stay));
        assert!(d.focus == expected, "{key:?}");
    }
    d.focus = Cancel;
    assert!(matches!(d.handle(Key::Enter), SettingsOutcome::Cancel));
}
