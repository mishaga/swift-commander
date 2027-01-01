use super::*;
use crate::test_support::TempDir;

fn dialog(names: &[&str], dest: &str) -> CopyDialog {
    let items = names
        .iter()
        .map(|name| CopyItem {
            name: name.into(),
            source: format!("/src/{name}").into(),
            is_dir: false,
        })
        .collect();
    CopyDialog::new(items, dest, CopyMode::Copy)
}

#[test]
fn single_entry_can_be_renamed_on_the_way() {
    let dir = TempDir::new();
    let mut d = dialog(&["a"], &dir.path());
    assert!(!d.is_multi());
    d.handle(Key::Char('2'));
    let CopyOutcome::Confirm(requests) = d.handle(Key::Enter) else {
        panic!("not confirmed");
    };
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].source, PathBuf::from("/src/a"));
    assert_eq!(requests[0].dest, PathBuf::from(dir.join("a2")));
}

#[test]
fn bad_single_name_returns_to_the_field() {
    let dir = TempDir::new();
    dir.file("a", "");
    let mut d = dialog(&["a"], &dir.path());
    d.focus = CopyFocus::Copy;
    assert!(matches!(d.handle(Key::Enter), CopyOutcome::Stay));
    assert_eq!(d.error.as_deref(), Some("Target already exists"));
    assert!(d.focus == CopyFocus::Field);
    d.handle(Key::Char('2'));
    assert!(d.error.is_none());
}

#[test]
fn marked_set_keeps_its_names() {
    let dir = TempDir::new();
    let mut d = dialog(&["a", "b"], &dir.path());
    let CopyOutcome::Confirm(requests) = d.handle(Key::Enter) else {
        panic!("not confirmed");
    };
    let dests: Vec<_> = requests.into_iter().map(|r| r.dest).collect();
    assert_eq!(dests, [dir.join("a"), dir.join("b")].map(PathBuf::from));
}

#[test]
fn marked_set_never_overwrites() {
    let dir = TempDir::new();
    dir.symlink("nowhere", "b"); // broken, but there
    let mut d = dialog(&["a", "b"], &dir.path());
    assert!(matches!(d.handle(Key::Enter), CopyOutcome::Stay));
    assert_eq!(d.error.as_deref(), Some("\"b\" already exists"));
}

#[test]
fn focus_visits_the_field_only_when_there_is_one() {
    let mut single = dialog(&["a"], "/");
    for (key, expected) in [
        (Key::Left, CopyFocus::Field),
        (Key::Up, CopyFocus::Field),
        (Key::Tab, CopyFocus::Cancel),
        (Key::Tab, CopyFocus::Copy),
        (Key::Left, CopyFocus::Cancel),
        (Key::Right, CopyFocus::Copy),
        (Key::Tab, CopyFocus::Field),
    ] {
        assert!(matches!(single.handle(key), CopyOutcome::Stay));
        assert!(single.focus == expected, "{key:?}");
    }
    let mut multi = dialog(&["a", "b"], "/");
    multi.handle(Key::Tab);
    assert!(multi.focus == CopyFocus::Cancel);
    multi.handle(Key::Tab);
    assert!(multi.focus == CopyFocus::Copy);
    multi.handle(Key::ShiftTab);
    assert!(multi.focus == CopyFocus::Cancel);
    multi.handle(Key::ShiftTab);
    assert!(multi.focus == CopyFocus::Copy);
}

#[test]
fn escape_and_the_cancel_button_cancel() {
    let mut d = dialog(&["a"], "/");
    assert!(matches!(d.handle(Key::Escape), CopyOutcome::Cancel));
    d.handle(Key::Tab);
    assert!(matches!(d.handle(Key::Enter), CopyOutcome::Cancel));
}

#[test]
fn verb_follows_the_mode() {
    assert_eq!(dialog(&["a"], "/").verb(), "Copy");
    assert_eq!(CopyMode::Move.verb(), "Move");
    assert_eq!(CopyMode::Extract.verb(), "Extract");
}

#[test]
fn shift_tab_cycles_backwards() {
    let mut d = dialog(&["a"], "/");
    for expected in [CopyFocus::Copy, CopyFocus::Cancel, CopyFocus::Field] {
        assert!(matches!(d.handle(Key::ShiftTab), CopyOutcome::Stay));
        assert!(d.focus == expected);
    }
}
