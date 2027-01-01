use super::*;
use crate::test_support::TempDir;

/// What a path function gives, as text that is easy to compare: a `Path` equals
/// another one also if they are written differently.
macro_rules! as_text {
    ($($function:ident),*) => {
        $(fn $function(path: &str) -> String {
            super::$function(path).to_str().unwrap().to_string()
        })*
    };
}
as_text!(deleting_last_component, expanding_tilde, standardizing);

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
fn tilde_expands_to_a_home_directory() {
    let home = home_dir().to_str().unwrap().to_string();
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
fn private_prefix_is_dropped_only_when_the_short_form_is_the_same() {
    // `/private` is where macOS keeps them; elsewhere these are unrelated.
    let etc = if cfg!(target_os = "macos") {
        "/etc"
    } else {
        "/private/etc"
    };
    for (path, expected) in [
        ("/private/etc", etc),
        ("/private", "/private"),
        ("/privateer/etc", "/privateer/etc"),
        ("/private/sc-no-such", "/private/sc-no-such"),
    ] {
        assert_eq!(standardizing(path), expected);
    }
}

#[test]
fn names_that_are_not_utf8_are_kept() {
    let name = OsStr::from_bytes(b"\xef\xf0");
    let path = Path::new("/no-such").join(name);
    assert_eq!(last_component(&path), name);
    assert_eq!(super::standardizing(path.join("x/..")), path);
}
