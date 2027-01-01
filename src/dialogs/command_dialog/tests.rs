use super::*;

#[test]
fn enter_confirms_the_trimmed_command() {
    let mut dialog = CommandDialog::new("l");
    assert!(matches!(
        dialog.handle(Key::Char('s')),
        CommandOutcome::Stay
    ));
    dialog.handle(Key::Char(' '));
    assert!(matches!(dialog.handle(Key::Enter), CommandOutcome::Confirm(c) if c == "ls"));
}

#[test]
fn empty_command_and_escape_cancel() {
    assert!(matches!(
        CommandDialog::new("  ").handle(Key::Enter),
        CommandOutcome::Cancel
    ));
    assert!(matches!(
        CommandDialog::new("ls").handle(Key::Escape),
        CommandOutcome::Cancel
    ));
}
