use super::*;

#[test]
fn both_dialogs_close_on_enter_escape_and_f1() {
    for key in [Key::Enter, Key::Escape, Key::Function(1)] {
        assert!(matches!(HelpDialog::main().handle(key), HelpOutcome::Close));
        assert!(matches!(
            HelpDialog::viewer().handle(key),
            HelpOutcome::Close
        ));
    }
    assert!(matches!(
        HelpDialog::main().handle(Key::Up),
        HelpOutcome::Stay
    ));
    assert!(matches!(
        HelpDialog::viewer().handle(Key::Up),
        HelpOutcome::Stay
    ));
}

#[test]
fn readme_lists_every_function_key_of_the_browser() {
    let readme = include_str!("../../../README.md");
    for (key, _) in MAIN_ENTRIES {
        if key.starts_with('F') {
            assert!(readme.contains(&format!("`{key}`")), "{key} not in README");
        }
    }
}

#[test]
fn scrolling_stops_at_both_ends() {
    let mut d = HelpDialog::main();
    let last = d.entries.len() - 5;
    d.visible_rows = 5;
    for (key, offset) in [
        (Key::Up, 0),
        (Key::Down, 1),
        (Key::PageDown, 6),
        (Key::PageUp, 1),
        (Key::PageUp, 0),
        (Key::End, last),
        (Key::Down, last),
        (Key::PageDown, last),
        (Key::Up, last - 1),
        (Key::Home, 0),
    ] {
        d.handle(key);
        assert_eq!(d.scroll_offset, offset, "{key:?}");
    }
}
