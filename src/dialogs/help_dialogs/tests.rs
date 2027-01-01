use super::*;

#[test]
fn both_dialogs_close_on_enter_escape_and_f1() {
    for key in [Key::Enter, Key::Escape, Key::Function(1)] {
        assert!(matches!(MainHelpDialog.handle(key), HelpOutcome::Close));
        assert!(matches!(ViewerHelpDialog.handle(key), HelpOutcome::Close));
    }
    assert!(matches!(MainHelpDialog.handle(Key::Up), HelpOutcome::Stay));
    assert!(matches!(
        ViewerHelpDialog.handle(Key::Up),
        HelpOutcome::Stay
    ));
}

#[test]
fn readme_lists_every_function_key_of_the_browser() {
    let readme = include_str!("../../../README.md");
    for (key, _) in MainHelpDialog.entries() {
        if key.starts_with('F') {
            assert!(readme.contains(&format!("`{key}`")), "{key} not in README");
        }
    }
    assert_eq!(ViewerHelpDialog.entries().len(), VIEWER_ENTRIES.len());
}
