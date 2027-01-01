use super::*;
use crate::test_support::TempDir;

#[test]
fn enter_confirms_the_typed_name() {
    let dir = TempDir::new();
    let mut d = MkdirDialog::new(dir.path());
    d.handle(Key::Char('n'));
    assert!(matches!(d.handle(Key::Enter), MkdirOutcome::Confirm(p) if p == dir.join("n")));
}

#[test]
fn bad_name_is_reported_until_it_is_edited() {
    let dir = TempDir::new();
    let mut d = MkdirDialog::new(dir.path());
    d.focus = MkdirFocus::Create;
    assert!(matches!(d.handle(Key::Enter), MkdirOutcome::Stay));
    assert!(d.error.is_some() && d.focus == MkdirFocus::Field);
    d.handle(Key::Char('n'));
    assert!(d.error.is_none());
}

#[test]
fn escape_and_the_cancel_button_cancel() {
    let mut d = MkdirDialog::new("/");
    assert!(matches!(d.handle(Key::Escape), MkdirOutcome::Cancel));
    d.handle(Key::Tab);
    assert!(matches!(d.handle(Key::Enter), MkdirOutcome::Cancel));
}

#[test]
fn focus_moves_with_tab_and_sideways_on_the_buttons() {
    let mut d = MkdirDialog::new("/");
    for (key, expected) in [
        (Key::Left, MkdirFocus::Field),
        (Key::Tab, MkdirFocus::Cancel),
        (Key::Char('x'), MkdirFocus::Cancel),
        (Key::Right, MkdirFocus::Create),
        (Key::Left, MkdirFocus::Cancel),
        (Key::Tab, MkdirFocus::Create),
        (Key::Tab, MkdirFocus::Field),
    ] {
        assert!(matches!(d.handle(key), MkdirOutcome::Stay));
        assert!(d.focus == expected, "{key:?}");
    }
    assert_eq!(d.name(), ""); // typing on a button goes nowhere
}

#[test]
fn shift_tab_cycles_backwards() {
    let mut d = MkdirDialog::new("/");
    for expected in [MkdirFocus::Create, MkdirFocus::Cancel, MkdirFocus::Field] {
        assert!(matches!(d.handle(Key::ShiftTab), MkdirOutcome::Stay));
        assert!(d.focus == expected);
    }
}
