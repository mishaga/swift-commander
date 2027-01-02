use super::*;

#[test]
fn enter_selects_except_on_the_other_buttons() {
    for (focus, expected) in [
        (MaskFocus::Field, Some(true)),
        (MaskFocus::Directories, Some(true)),
        (MaskFocus::Cancel, None),
        (MaskFocus::Select, Some(true)),
        (MaskFocus::Deselect, Some(false)),
    ] {
        let mut d = MaskDialog::new("*.a", false);
        d.focus = focus;
        let selects = match d.handle(Key::Enter) {
            MaskOutcome::Confirm { mask, select } => {
                assert!(mask.matches("x.a"));
                Some(select)
            }
            MaskOutcome::Cancel => None,
            MaskOutcome::Stay => panic!("{focus:?}"),
        };
        assert_eq!(selects, expected, "{focus:?}");
    }
    let mut d = MaskDialog::new("*", false);
    assert!(matches!(d.handle(Key::Escape), MaskOutcome::Cancel));
}

#[test]
fn empty_mask_is_reported_until_it_is_edited() {
    let mut d = MaskDialog::new("", false);
    d.focus = MaskFocus::Deselect;
    assert!(matches!(d.handle(Key::Enter), MaskOutcome::Stay));
    assert!(d.error.is_some() && d.focus == MaskFocus::Field);
    d.handle(Key::Char('*'));
    assert!(d.error.is_none());
}

#[test]
fn space_is_typed_in_the_field_and_toggles_the_checkbox() {
    let mut d = MaskDialog::new("a", false);
    d.handle(Key::Char(' '));
    assert!(d.field.text() == "a " && !d.directories);
    d.handle(Key::Tab);
    d.handle(Key::Char(' '));
    assert!(d.field.text() == "a " && d.directories);
    d.handle(Key::Char(' '));
    assert!(!d.directories);
}

#[test]
fn focus_moves_with_tab_and_sideways_on_the_buttons() {
    let mut d = MaskDialog::new("", false);
    for (key, expected) in [
        (Key::Tab, MaskFocus::Directories),
        (Key::Right, MaskFocus::Directories),
        (Key::Tab, MaskFocus::Cancel),
        (Key::Left, MaskFocus::Cancel),
        (Key::Right, MaskFocus::Select),
        (Key::Right, MaskFocus::Deselect),
        (Key::Right, MaskFocus::Deselect),
        (Key::Left, MaskFocus::Select),
        (Key::Tab, MaskFocus::Deselect),
        (Key::Tab, MaskFocus::Field),
        (Key::ShiftTab, MaskFocus::Deselect),
        (Key::ShiftTab, MaskFocus::Select),
        (Key::ShiftTab, MaskFocus::Cancel),
        (Key::ShiftTab, MaskFocus::Directories),
        (Key::ShiftTab, MaskFocus::Field),
    ] {
        assert!(matches!(d.handle(key), MaskOutcome::Stay));
        assert_eq!(d.focus, expected, "{key:?}");
    }
}
