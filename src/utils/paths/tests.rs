use super::*;
use crate::test_support::TempDir;

#[test]
fn join_adds_exactly_one_separator() {
    assert_eq!(join("", "a"), "a");
    assert_eq!(join("/", "a"), "/a");
    assert_eq!(join("/x", "a"), "/x/a");
}

#[test]
fn last_component_ignores_trailing_separators() {
    for (path, expected) in [
        ("/", "/"),
        ("//", "/"),
        ("/a/b", "b"),
        ("/a/b/", "b"),
        ("a", "a"),
    ] {
        assert_eq!(last_component(path), expected, "{path}");
    }
}

#[test]
fn deleting_last_component_gives_the_parent() {
    for (path, expected) in [
        ("/", "/"),
        ("//", "/"),
        ("/a", "/"),
        ("/a/b", "/a"),
        ("/a/b/", "/a"),
        ("a", ""),
    ] {
        assert_eq!(deleting_last_component(path), expected, "{path}");
    }
}

#[test]
fn extension_needs_a_stem_and_a_suffix() {
    for (path, expected) in [
        ("/a/b.txt", "txt"),
        ("x.tar.gz", "gz"),
        (".zshrc", ""),
        ("x.", ""),
        ("x", ""),
    ] {
        assert_eq!(extension(path), expected, "{path}");
    }
}

#[test]
fn tilde_expands_to_a_home_directory() {
    let home = home_dir();
    assert_eq!(expanding_tilde("~"), home);
    assert_eq!(expanding_tilde("~/x"), format!("{home}/x"));
    let root = expanding_tilde("~root/x");
    assert!(root.starts_with('/') && root.ends_with("/x"), "{root}");
}

#[test]
fn other_paths_are_left_alone_by_tilde_expansion() {
    for path in ["/a/~", "a", "~sc-no-such-user/x"] {
        assert_eq!(expanding_tilde(path), path);
    }
}

#[test]
fn standardizing_keeps_dotdot_in_a_relative_path() {
    assert_eq!(standardizing("a//./b/"), "a/b");
    assert_eq!(standardizing("a/../b"), "a/../b");
    assert_eq!(standardizing("./"), ".");
}

#[test]
fn standardizing_cleans_an_absolute_path() {
    assert_eq!(standardizing("/no//such/./dir/"), "/no/such/dir");
    assert_eq!(standardizing("/"), "/");
}

#[test]
fn dotdot_collapses_lexically_through_missing_components() {
    assert_eq!(standardizing("/no-such/dir/../x/./y"), "/no-such/x/y");
    assert_eq!(standardizing("/../.."), "/");
}

#[test]
fn dotdot_follows_symlinks_to_where_they_lead() {
    let dir = TempDir::new();
    let real = standardizing(&format!("{}/x/..", dir.path())); // itself free of links
    dir.dir("a/b/c");
    dir.symlink("a/./b/../b", "relative");
    dir.symlink(&dir.join("a/b/c"), "absolute");

    assert_eq!(standardizing(&dir.join("relative/..")), format!("{real}/a"));
    assert_eq!(
        standardizing(&dir.join("absolute/..")),
        format!("{real}/a/b")
    );
    // Without a `..` the link itself is kept.
    assert!(standardizing(&dir.join("relative")).ends_with("/relative"));
}

#[test]
fn symlink_cycle_does_not_hang() {
    let dir = TempDir::new();
    dir.symlink("two", "one");
    dir.symlink("one", "two");
    assert!(standardizing(&dir.join("one/../x")).ends_with("/x"));
}

#[test]
fn private_prefix_is_dropped_only_when_the_short_form_exists() {
    for (path, expected) in [
        ("/private/etc", "/etc"),
        ("/private", "/private"),
        ("/privateer/etc", "/privateer/etc"),
        ("/private/sc-no-such", "/private/sc-no-such"),
    ] {
        assert_eq!(standardizing(path), expected);
    }
}
