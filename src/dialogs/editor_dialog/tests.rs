use std::collections::HashSet;

use super::*;

#[test]
fn commands_are_unique_and_found_by_index_of() {
    let commands: HashSet<_> = EDITORS.iter().map(|e| e.command).collect();
    assert_eq!(commands.len(), EDITORS.len());
    for (i, editor) in EDITORS.iter().enumerate() {
        assert_eq!(index_of(editor.command), Some(i));
    }
    assert_eq!(index_of("ed"), None);
}

#[test]
fn arrows_move_the_selection_within_the_list() {
    let mut d = EditorDialog::new("x");
    d.handle(Key::Up);
    assert_eq!(d.index, 0);
    for _ in 0..EDITORS.len() + 3 {
        d.handle(Key::Down);
    }
    assert_eq!(d.index, EDITORS.len() - 1);
    d.handle(Key::Up);
    assert!(matches!(d.handle(Key::Enter), EditorOutcome::Confirm(i) if i == EDITORS.len() - 2));
}

#[test]
fn escape_and_the_cancel_button_cancel() {
    let mut d = EditorDialog::new("x");
    assert!(matches!(d.handle(Key::Escape), EditorOutcome::Cancel));
    d.handle(Key::Tab);
    assert!(matches!(d.handle(Key::Enter), EditorOutcome::Cancel));
}

#[test]
fn sideways_keys_work_on_the_buttons_only() {
    let mut d = EditorDialog::new("x");
    let focus = |f: EditorFocus| f as usize;
    for (key, expected) in [
        (Key::Right, EditorFocus::List),
        (Key::Left, EditorFocus::List),
        (Key::Tab, EditorFocus::Cancel),
        (Key::Right, EditorFocus::Edit),
        (Key::Left, EditorFocus::Cancel),
        (Key::Tab, EditorFocus::Edit),
        (Key::Tab, EditorFocus::List),
    ] {
        assert!(matches!(d.handle(key), EditorOutcome::Stay));
        assert_eq!(focus(d.focus), focus(expected), "{key:?}");
    }
}

#[test]
fn shift_tab_cycles_backwards() {
    let mut d = EditorDialog::new("x");
    for expected in [EditorFocus::Edit, EditorFocus::Cancel, EditorFocus::List] {
        assert!(matches!(d.handle(Key::ShiftTab), EditorOutcome::Stay));
        assert!(d.focus == expected);
    }
}
