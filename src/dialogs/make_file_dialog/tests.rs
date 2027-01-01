use super::*;
use crate::test_support::{TempDir, lock_accounts};

fn dialog(directory: &str) -> MakeFileDialog {
    MakeFileDialog::new(directory, "root", "sc-g")
}

fn stay(d: &mut MakeFileDialog, key: Key) {
    assert!(matches!(d.handle(key), MakeFileOutcome::Stay), "{key:?}");
}

#[test]
fn enter_confirms_the_typed_name_with_the_defaults() {
    let dir = TempDir::new();
    let mut d = dialog(&dir.path());
    stay(&mut d, Key::Char('n'));
    let MakeFileOutcome::Confirm {
        path,
        perm,
        owner,
        group,
    } = d.handle(Key::Enter)
    else {
        panic!("not confirmed");
    };
    assert_eq!(path, dir.join("n"));
    assert_eq!((perm, owner, group), (DEFAULT_PERM, None, None));
}

#[test]
fn bad_new_name_is_reported_until_edited() {
    let dir = TempDir::new();
    dir.file("b", "");
    let mut d = dialog(&dir.path());
    stay(&mut d, Key::Char('b'));
    d.focus = MakeFileFocus::Create;
    stay(&mut d, Key::Enter);
    assert_eq!(d.error.as_deref(), Some("Target already exists"));
    assert!(d.focus == MakeFileFocus::Name);
    stay(&mut d, Key::Char('c'));
    assert!(d.error.is_none());
}

#[test]
fn space_and_enter_toggle_the_permission_bit() {
    let mut d = dialog("/");
    d.focus = MakeFileFocus::Perms;
    stay(&mut d, Key::Right);
    stay(&mut d, Key::Char(' '));
    assert_eq!(d.perms.perm, 0o444);
    stay(&mut d, Key::Left);
    stay(&mut d, Key::Enter);
    assert_eq!(d.perms.perm, 0o044);
}

#[test]
fn space_and_enter_open_the_choosers() {
    let _accounts = lock_accounts();
    for (focus, title) in [
        (MakeFileFocus::Owner, "Select user"),
        (MakeFileFocus::Group, "Select group"),
    ] {
        for key in [Key::Char(' '), Key::Enter] {
            let mut d = dialog("/");
            d.focus = focus;
            stay(&mut d, key);
            assert_eq!(d.picker_mut().unwrap().title, title);
            stay(&mut d, Key::Escape); // closes only the chooser
            assert!(d.picker_mut().is_none());
        }
    }
}

#[test]
fn sideways_keys_depend_on_the_focus() {
    use MakeFileFocus::*;
    let mut d = dialog("/");
    stay(&mut d, Key::Char('a'));
    stay(&mut d, Key::Left);
    stay(&mut d, Key::Char('>'));
    stay(&mut d, Key::Right);
    stay(&mut d, Key::Char('<'));
    assert_eq!(d.field.text(), ">a<");
    for (from, key, expected) in [
        (Owner, Key::Left, Owner),
        (Group, Key::Right, Group),
        (Create, Key::Left, Cancel),
        (Cancel, Key::Right, Create),
    ] {
        d.focus = from;
        stay(&mut d, key);
        assert!(d.focus == expected);
    }
}

#[test]
fn tab_cycles_and_cancel_works_from_button_and_escape() {
    use MakeFileFocus::*;
    let mut d = dialog("/");
    for expected in [Owner, Group, Perms, Cancel, Create, Name] {
        stay(&mut d, Key::Tab);
        assert!(d.focus == expected);
    }
    assert!(matches!(d.handle(Key::Escape), MakeFileOutcome::Cancel));
    d.focus = Cancel;
    stay(&mut d, Key::Char('x'));
    assert!(matches!(d.handle(Key::Enter), MakeFileOutcome::Cancel));
}

#[test]
fn shift_tab_cycles_backwards() {
    let mut d = dialog("/");
    for expected in [
        MakeFileFocus::Create,
        MakeFileFocus::Cancel,
        MakeFileFocus::Perms,
        MakeFileFocus::Group,
        MakeFileFocus::Owner,
        MakeFileFocus::Name,
    ] {
        assert!(matches!(d.handle(Key::ShiftTab), MakeFileOutcome::Stay));
        assert!(d.focus == expected);
    }
}
