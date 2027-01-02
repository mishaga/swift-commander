use super::*;
use crate::test_support::{TempDir, lock_accounts};

fn dialog(directory: &str) -> InfoDialog {
    InfoDialog::new(
        directory,
        "a",
        InfoKind::File,
        Some(1),
        None,
        None,
        0o644,
        "root",
        "sc-g",
    )
}

fn stay(d: &mut InfoDialog, key: Key) {
    assert!(matches!(d.handle(key), InfoOutcome::Stay), "{key:?}");
}

#[test]
fn unchanged_entry_confirms_without_validation() {
    let dir = TempDir::new();
    dir.file("a", "");
    let mut d = dialog(&dir.path());
    let InfoOutcome::Confirm {
        old_path,
        new_name,
        perm,
        owner,
        group,
    } = d.handle(Key::Enter)
    else {
        panic!("not confirmed");
    };
    assert_eq!((old_path, new_name), (dir.join("a").into(), "a".into()));
    assert_eq!((perm, owner, group), (None, None, None));
}

#[test]
fn bad_new_name_is_reported_until_edited() {
    let dir = TempDir::new();
    dir.file("ab", "");
    let mut d = dialog(&dir.path());
    stay(&mut d, Key::Char('b'));
    d.focus = InfoFocus::Save;
    stay(&mut d, Key::Enter);
    assert_eq!(d.error.as_deref(), Some("Target already exists"));
    assert!(d.focus == InfoFocus::Name);
    stay(&mut d, Key::Char('c'));
    assert!(d.error.is_none());
}

#[test]
fn space_and_enter_toggle_the_permission_bit() {
    let mut d = dialog("/");
    d.focus = InfoFocus::Perms;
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
        (InfoFocus::Owner, "Select user"),
        (InfoFocus::Group, "Select group"),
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
    use InfoFocus::*;
    let mut d = dialog("/");
    stay(&mut d, Key::Left);
    stay(&mut d, Key::Char('>'));
    stay(&mut d, Key::Right);
    stay(&mut d, Key::Char('<'));
    assert_eq!(d.field.text(), ">a<");
    for (from, key, expected) in [
        (Owner, Key::Left, Owner),
        (Group, Key::Right, Group),
        (Save, Key::Left, Cancel),
        (Cancel, Key::Right, Save),
    ] {
        d.focus = from;
        stay(&mut d, key);
        assert!(d.focus == expected);
    }
}

#[test]
fn tab_cycles_and_cancel_works_from_button_and_escape() {
    use InfoFocus::*;
    let mut d = dialog("/");
    for expected in [Owner, Group, Perms, Cancel, Save, Name] {
        stay(&mut d, Key::Tab);
        assert!(d.focus == expected);
    }
    assert!(matches!(d.handle(Key::Escape), InfoOutcome::Cancel));
    d.focus = Cancel;
    stay(&mut d, Key::Char('x'));
    assert!(matches!(d.handle(Key::Enter), InfoOutcome::Cancel));
}

#[test]
fn shift_tab_cycles_backwards() {
    let mut d = dialog("/");
    for expected in [
        InfoFocus::Save,
        InfoFocus::Cancel,
        InfoFocus::Perms,
        InfoFocus::Group,
        InfoFocus::Owner,
        InfoFocus::Name,
    ] {
        assert!(matches!(d.handle(Key::ShiftTab), InfoOutcome::Stay));
        assert!(d.focus == expected);
    }
}
