use super::*;
use crate::test_support::TempDir;

#[test]
fn unusable_names_are_explained() {
    let dir = TempDir::new();
    dir.file("taken", "");
    dir.symlink("nowhere", "broken");
    for (name, problem) in [
        ("", "Name cannot be empty"),
        (".", "Invalid name"),
        ("..", "Invalid name"),
        ("a/b", "Name cannot contain '/'"),
        ("a\tb", "Name has invalid characters"),
        ("a\x7f", "Name has invalid characters"),
        ("taken", "Target already exists"),
        ("broken", "Target already exists"),
    ] {
        assert_eq!(
            validation_error(name, &dir.path()).as_deref(),
            Some(problem),
            "{name:?}"
        );
    }
}

#[test]
fn free_name_is_accepted() {
    let dir = TempDir::new();
    assert_eq!(validation_error("новый файл", &dir.path()), None);
}

#[test]
fn letter_case_of_a_name_can_be_changed() {
    let dir = TempDir::new();
    let source = dir.file("readme", "");
    dir.file("taken", "");
    assert_eq!(rename_error(&source, "README", &dir.path()), None);
    for name in ["taken", "readme"] {
        let problem = rename_error(&source, name, &dir.path());
        assert_eq!(problem.as_deref(), Some("Target already exists"));
    }
}
