use super::*;
use crate::test_support::TempDir;

/// A dialog about copying `names` from `from` to `to`, where `taken` are.
fn dialog(dir: &TempDir, names: &[&str], taken: &[&str]) -> ConflictDialog {
    for name in taken {
        dir.file(&format!("to/{name}"), "old");
    }
    let request = |name: &&str| CopyRequest {
        source: dir.file(&format!("from/{name}"), "new").into(),
        dest: dir.join(&format!("to/{name}")).into(),
        is_dir: false,
        replaces: None,
    };
    let requests = names.iter().map(request).collect();
    let mut dialog = ConflictDialog::new(requests, CopyMode::Copy, None);
    if !taken.is_empty() {
        assert!(matches!(dialog.proceed(), ConflictOutcome::Stay));
    }
    dialog
}

fn choose(dialog: &mut ConflictDialog, choice: ConflictChoice) -> ConflictOutcome {
    assert!(dialog.choices().contains(&choice), "{choice:?}");
    while dialog.focus != choice {
        dialog.handle(Key::Down);
    }
    dialog.handle(Key::Enter)
}

/// Names of the settled entries, `!` marking those that replace something.
fn settled(outcome: ConflictOutcome) -> Vec<String> {
    let ConflictOutcome::Confirm(requests) = outcome else {
        panic!("not confirmed");
    };
    let name = |r: &CopyRequest| {
        let mark = if r.replaces.is_some() { "!" } else { "" };
        fs_util::to_string(paths::last_component(&r.dest)) + mark
    };
    requests.iter().map(name).collect()
}

#[test]
fn nothing_is_asked_when_all_names_are_free() {
    let dir = TempDir::new();
    let mut d = dialog(&dir, &["a", "b"], &[]);
    assert_eq!(settled(d.proceed()), ["a", "b"]);
}

#[test]
fn conflicts_are_settled_one_by_one() {
    let dir = TempDir::new();
    let mut d = dialog(&dir, &["a", "b", "c", "free"], &["a", "b", "c"]);
    assert!(d.focus == ConflictChoice::Skip);
    assert!(matches!(d.handle(Key::Enter), ConflictOutcome::Stay));
    assert!(matches!(
        choose(&mut d, ConflictChoice::Replace),
        ConflictOutcome::Stay
    ));
    assert!(d.focus == ConflictChoice::Skip); // not what was chosen last
    assert!(!d.choices().contains(&ConflictChoice::SkipAll));
    assert_eq!(
        settled(choose(&mut d, ConflictChoice::Rename)),
        ["free", "b!", "c (2)"]
    );
}

#[test]
fn conflicts_are_settled_together() {
    let dir = TempDir::new();
    let names = ["a", "b.txt", "free"];
    for (choice, expected) in [
        (ConflictChoice::SkipAll, vec!["free"]),
        (ConflictChoice::ReplaceAll, vec!["free", "a!", "b.txt!"]),
        (
            ConflictChoice::RenameAll,
            vec!["free", "a (2)", "b (2).txt"],
        ),
    ] {
        let mut d = dialog(&dir, &names, &names[..2]);
        assert_eq!(settled(choose(&mut d, choice)), expected);
    }
}

#[test]
fn single_entry_cannot_be_skipped_but_renamed() {
    let dir = TempDir::new();
    let mut d = dialog(&dir, &["a"], &["a", "b"]);
    assert_eq!(
        d.choices(),
        [
            ConflictChoice::Replace,
            ConflictChoice::Rename,
            ConflictChoice::Cancel
        ]
    );
    assert!(d.focus == ConflictChoice::Rename);
    d.field = TextField::new("b");
    assert!(matches!(d.handle(Key::Enter), ConflictOutcome::Stay));
    assert_eq!(d.error.as_deref(), Some("Target already exists"));
    d.handle(Key::Char('/'));
    assert!(d.error.is_none());
    d.handle(Key::Enter);
    assert_eq!(d.error.as_deref(), Some("Name cannot contain '/'"));
    d.handle(Key::Backspace);
    d.handle(Key::Char('3'));
    assert_eq!(settled(d.handle(Key::Enter)), ["b3"]);
}

#[test]
fn new_name_may_not_be_that_of_another_entry() {
    let dir = TempDir::new();
    let mut d = dialog(&dir, &["a", "a (2)"], &["a"]);
    assert_eq!(d.field.text(), "a (3)");
    d.field = TextField::new("a (2)");
    choose(&mut d, ConflictChoice::Rename);
    assert_eq!(d.error.as_deref(), Some("Target already exists"));
}

#[test]
fn escape_and_cancel_call_everything_off() {
    let dir = TempDir::new();
    let mut d = dialog(&dir, &["a", "b"], &["a", "b"]);
    d.handle(Key::Enter);
    assert!(matches!(d.handle(Key::Escape), ConflictOutcome::Cancel));
    d.handle(Key::ShiftTab);
    assert!(d.focus == ConflictChoice::Cancel);
    assert!(matches!(d.handle(Key::Enter), ConflictOutcome::Cancel));
}

#[test]
fn source_is_never_replaced_or_removed_with_its_directory() {
    let dir = TempDir::new();
    dir.file("tree/tree/inner", "");
    dir.file("x.tar", "");
    dir.symlink("tree", "link");
    let choices = |source: &str, dest: &str, archive: Option<&str>| {
        let request = CopyRequest {
            source: dir.join(source).into(),
            dest: dir.join(dest).into(),
            is_dir: true,
            replaces: None,
        };
        let archive = archive.map(|name| PathBuf::from(dir.join(name)));
        ConflictDialog::new(vec![request], CopyMode::Copy, archive.as_deref()).choices()
    };
    for (source, dest, archive) in [
        ("tree", "tree", None),
        ("tree/tree", "tree", None),
        ("link/tree", "tree", None),
        ("link/tree", "link", None),
        ("link/tree", "tree/tree", None),
        ("inside", "x.tar", Some("x.tar")),
    ] {
        let offered = choices(source, dest, archive);
        assert!(
            !offered.contains(&ConflictChoice::Replace),
            "{source} {dest}"
        );
    }
    for (source, dest) in [("x.tar", "tree"), ("tree", "link"), ("tree", "x.tar")] {
        assert!(choices(source, dest, None).contains(&ConflictChoice::Replace));
    }
}

#[test]
fn the_rest_is_asked_about_after_replacing_what_can_be() {
    let dir = TempDir::new();
    let mut d = dialog(&dir, &["a", "b", "c"], &["a", "b", "c"]);
    d.pending[1].can_replace = false;
    assert_eq!(d.replaceable(), (2, 0));
    assert!(matches!(
        choose(&mut d, ConflictChoice::ReplaceAll),
        ConflictOutcome::Stay
    ));
    assert_eq!(d.field.text(), "b (2)");
    assert_eq!(settled(d.handle(Key::Enter)), ["a!", "c!"]);
}

#[test]
fn extension_stays_at_the_end() {
    for (name, start) in [
        ("a.txt", 1),
        ("a", 1),
        (".bashrc", 7),
        ("a.tar.gz", 1),
        (".tar.gz", 4),
        ("a.b.c", 3),
    ] {
        assert_eq!(extension_start(OsStr::new(name)), start, "{name}");
    }
}
