use super::*;
use crate::test_support::visible;

#[test]
fn caret_stays_within_the_nine_bits() {
    let mut editor = PermissionsEditor::new(0);
    editor.move_left();
    assert_eq!(editor.caret, 0);
    for _ in 0..20 {
        editor.move_right();
    }
    assert_eq!(editor.caret, 8);
    editor.move_left();
    assert_eq!(editor.caret, 7);
}

#[test]
fn toggle_flips_only_the_bit_under_the_caret() {
    let mut editor = PermissionsEditor::new(0o4755);
    editor.move_right();
    editor.toggle();
    assert_eq!(editor.octal(), "4555"); // setuid survives
    editor.toggle();
    assert_eq!(editor.octal(), "4755");
}

#[test]
fn render_reverses_the_caret_only_when_focused() {
    let editor = PermissionsEditor::new(0o644);
    assert_eq!(visible(&editor.render(true)), "rw-r--r--");
    assert!(editor.render(true).starts_with(style::REVERSE));
    assert!(!editor.render(false).contains(style::REVERSE));
}

#[test]
fn only_a_different_mode_counts_as_changed() {
    let mut editor = PermissionsEditor::new(0o644);
    assert_eq!(editor.changed(), None);
    editor.toggle();
    assert_eq!(editor.changed(), Some(0o244));
    editor.toggle();
    assert_eq!(editor.changed(), None);
}
