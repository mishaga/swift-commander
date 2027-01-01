use super::*;
use crate::test_support::TempDir;

#[test]
fn unusable_names_are_explained() {
    let dir = TempDir::new();
    dir.file("taken", "");
    for (name, problem) in [
        ("", "Name cannot be empty"),
        (".", "Invalid name"),
        ("..", "Invalid name"),
        ("a/b", "Name cannot contain '/'"),
        ("a\tb", "Name has invalid characters"),
        ("a\x7f", "Name has invalid characters"),
        ("taken", "Target already exists"),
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
