use super::*;

fn dialog() -> DeleteDialog {
    let targets = ["a", "b"].map(|n| (n.into(), format!("/x/{n}").into()));
    DeleteDialog::new(targets.to_vec(), false, false)
}

#[test]
fn enter_confirms_every_target() {
    assert!(
        matches!(dialog().handle(Key::Enter), DeleteOutcome::Confirm(paths) if paths == ["/x/a", "/x/b"].map(PathBuf::from))
    );
}

#[test]
fn escape_and_the_cancel_button_cancel() {
    assert!(matches!(
        dialog().handle(Key::Escape),
        DeleteOutcome::Cancel
    ));
    let mut d = dialog();
    d.handle(Key::Left);
    assert!(matches!(d.handle(Key::Enter), DeleteOutcome::Cancel));
}

#[test]
fn keys_move_between_the_buttons() {
    let mut d = dialog();
    for (key, cancel_focused) in [
        (Key::Tab, true),
        (Key::Tab, false),
        (Key::Left, true),
        (Key::Up, true),
        (Key::Right, false),
    ] {
        assert!(matches!(d.handle(key), DeleteOutcome::Stay));
        assert_eq!(d.focus == DeleteFocus::Cancel, cancel_focused, "{key:?}");
    }
}

#[test]
fn shift_tab_cycles_backwards() {
    let mut d = dialog();
    for expected in [DeleteFocus::Cancel, DeleteFocus::Delete] {
        assert!(matches!(d.handle(Key::ShiftTab), DeleteOutcome::Stay));
        assert!(d.focus == expected);
    }
}
