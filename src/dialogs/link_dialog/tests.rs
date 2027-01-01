use super::*;
use crate::test_support::TempDir;

fn error_of(d: &mut LinkDialog) -> String {
    assert!(matches!(d.handle(Key::Enter), LinkOutcome::Stay));
    d.error.clone().unwrap()
}

#[test]
fn enter_creates_a_symlink_named_like_the_source() {
    let dir = TempDir::new();
    let mut d = LinkDialog::new("/src", "a", false, dir.path());
    let LinkOutcome::Confirm {
        source_path,
        link_path,
        kind,
    } = d.handle(Key::Enter)
    else {
        panic!("not confirmed");
    };
    assert_eq!(
        (source_path, link_path),
        ("/src/a".into(), dir.join("a").into())
    );
    assert!(kind == LinkKind::Symlink);
}

#[test]
fn taken_names_are_refused_even_by_a_broken_link() {
    let dir = TempDir::new();
    dir.file("file", "");
    dir.symlink("nowhere", "broken");
    for name in ["file", "broken"] {
        let mut d = LinkDialog::new("/src", name, false, dir.path());
        d.focus = LinkFocus::Create;
        assert_eq!(error_of(&mut d), "Target already exists");
        assert!(d.focus == LinkFocus::Name);
        d.handle(Key::Char('2'));
        assert!(d.error.is_none());
    }
}

#[test]
fn directory_cannot_be_hard_linked() {
    let dir = TempDir::new();
    let mut d = LinkDialog::new("/src", "a", true, dir.path());
    d.kind = LinkKind::Hard;
    assert_eq!(error_of(&mut d), "Cannot hard-link a directory");
    assert!(d.focus == LinkFocus::Kind);
    d.handle(Key::Char(' '));
    assert!(d.error.is_none() && d.kind == LinkKind::Symlink);
}

#[test]
fn radio_row_picks_the_kind() {
    let mut d = LinkDialog::new("/src", "a", false, "/");
    d.focus = LinkFocus::Kind;
    for (key, label) in [
        (Key::Right, "Hard link"),
        (Key::Left, "Symlink"),
        (Key::Char(' '), "Hard link"),
        (Key::Char(' '), "Symlink"),
    ] {
        d.handle(key);
        assert_eq!(d.kind.label(), label, "{key:?}");
    }
}

#[test]
fn focus_cycles_and_cancel_works_from_button_and_escape() {
    let mut d = LinkDialog::new("/src", "a", false, "/");
    for (key, expected) in [
        (Key::Left, LinkFocus::Name),
        (Key::Up, LinkFocus::Name),
        (Key::Tab, LinkFocus::Kind),
        (Key::Tab, LinkFocus::Cancel),
        (Key::Right, LinkFocus::Create),
        (Key::Tab, LinkFocus::Name),
        (Key::Tab, LinkFocus::Kind),
        (Key::Tab, LinkFocus::Cancel),
        (Key::Tab, LinkFocus::Create),
        (Key::Left, LinkFocus::Cancel),
    ] {
        assert!(matches!(d.handle(key), LinkOutcome::Stay));
        assert!(d.focus == expected, "{key:?}");
    }
    assert!(matches!(d.handle(Key::Enter), LinkOutcome::Cancel));
    assert!(matches!(d.handle(Key::Escape), LinkOutcome::Cancel));
}

#[test]
fn shift_tab_cycles_backwards() {
    let mut d = LinkDialog::new("/src", "a", false, "/");
    for expected in [
        LinkFocus::Create,
        LinkFocus::Cancel,
        LinkFocus::Kind,
        LinkFocus::Name,
    ] {
        assert!(matches!(d.handle(Key::ShiftTab), LinkOutcome::Stay));
        assert!(d.focus == expected);
    }
}
