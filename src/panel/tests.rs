use super::*;
use crate::dialogs::job::Job;
use crate::dialogs::open_job::OpenJob;
use crate::file_viewer::ByteSource;
use crate::test_support::{TempDir, is_root, tool};

fn open(dir: &TempDir, show_hidden: bool) -> Panel {
    Panel::new(dir.path(), show_hidden, Sorting::default())
}

fn names(panel: &Panel) -> Vec<&str> {
    let names = panel.items.iter().map(|i| i.name.to_str());
    names.map(Option::unwrap).collect()
}

fn selected(panel: &Panel) -> &str {
    panel.selected_item().unwrap().name.to_str().unwrap()
}

fn select(panel: &mut Panel, name: &str) {
    panel.select_entry(Some(OsStr::new(name)));
    assert_eq!(selected(panel), name);
}

/// A panel in a directory holding `x.tar` with `sub/deep/b.txt` and `a.txt`.
fn archive_panel(dir: &TempDir) -> Panel {
    dir.file("in/a.txt", "A");
    dir.file("in/sub/deep/b.txt", "B");
    tool(&dir.join("in"), "tar", &["-cf", "../x.tar", "a.txt", "sub"]);
    let mut panel = open(dir, true);
    select(&mut panel, "x.tar");
    panel
}

/// What the viewer would show of the selected entry, or where in the archive that is.
fn view(panel: &Panel) -> Result<Option<Vec<u8>>, String> {
    Ok(match panel.open_selected()? {
        Viewable::File(mut source) => Some(source.read(0, 100).unwrap()),
        Viewable::Member(inner) => Some(inner.into_os_string().into_encoded_bytes()),
        Viewable::Nothing => None,
    })
}

/// Press Enter, and open the archive if it is one. Returns the problem, if any.
fn enter(panel: &mut Panel) -> Option<String> {
    match panel.enter() {
        Entered::Done => {}
        Entered::File(path) => {
            let mut job = OpenJob::new(&path)?;
            while !job.is_finished() {
                job.advance();
            }
            if let Some(reader) = job.reader {
                panel.enter_opened(reader);
            }
            return job.error;
        }
        Entered::Failed(problem) => return Some(problem),
    }
    None
}

#[test]
fn cursor_stays_within_the_list() {
    let dir = TempDir::new();
    for name in ["a", "b", "c"] {
        dir.file(name, "");
    }
    let mut p = open(&dir, true);
    p.move_up();
    assert_eq!(p.selected_index, 0);
    p.move_down();
    assert_eq!(p.selected_index, 1);
    p.page_down(10);
    p.move_down();
    assert_eq!(p.selected_index, 3);
    p.page_up(2);
    assert_eq!(p.selected_index, 1);
    p.move_to_bottom();
    assert_eq!(p.selected_index, 3);
    p.move_up();
    p.move_to_top();
    assert_eq!(p.selected_index, 0);
}

#[test]
fn hidden_entries_follow_the_setting() {
    let dir = TempDir::new();
    dir.file(".dot", "");
    dir.file("plain", "");
    let mut p = open(&dir, false);
    assert_eq!(names(&p), ["..", "plain"]);
    select(&mut p, "plain");
    p.set_show_hidden(true);
    assert_eq!(names(&p), ["..", ".dot", "plain"]);
    assert_eq!(selected(&p), "plain");
    p.items.clear();
    p.set_show_hidden(false);
    assert_eq!(names(&p), ["..", "plain"]);
}

#[test]
fn reload_clamps_the_cursor_and_forgets_vanished_marks() {
    let dir = TempDir::new();
    dir.file("a", "");
    let b = dir.file("b", "");
    let mut p = open(&dir, true);
    p.move_to_bottom();
    p.invert_marks();
    fs::remove_file(b).unwrap();
    p.reload();
    assert_eq!(selected(&p), "a");
    assert_eq!(p.marked, HashSet::from(["a".into()]));
    p.reload_selecting("missing");
    assert_eq!(selected(&p), "a");
}

#[test]
fn marks_toggle_sweep_and_invert() {
    let dir = TempDir::new();
    for name in ["a", "b", "c"] {
        dir.file(name, "");
    }
    let mut p = open(&dir, true);
    p.toggle_mark(); // ".." is never marked
    assert!(p.marked.is_empty());
    p.toggle_mark();
    assert_eq!(selected(&p), "b");
    p.toggle_mark_up();
    assert_eq!(selected(&p), "a");
    assert_eq!(p.marked.len(), 2);
    p.toggle_mark();
    assert_eq!(p.marked, HashSet::from(["b".into()]));
    p.invert_marks();
    assert_eq!(p.marked, HashSet::from(["a".into(), "c".into()]));
    p.items.clear();
    p.toggle_mark();
    assert_eq!(p.marked.len(), 2);
}

#[test]
fn marks_by_mask_keep_the_others() {
    let dir = TempDir::new();
    for name in ["a.txt", "b.txt", "c.jpg", ".hidden.txt"] {
        dir.file(name, "");
    }
    dir.dir("d.txt");
    dir.symlink("d.txt", "link.txt");
    let mut p = open(&dir, false);
    let (texts, all) = (Mask::new("*.txt").unwrap(), Mask::new("*").unwrap());
    p.marked.insert("c.jpg".into());

    assert_eq!(p.mark_matching(&texts, false, true), Some(3)); // the link is no directory
    assert_eq!(p.mark_matching(&texts, false, true), Some(0));
    let expected = ["a.txt", "b.txt", "c.jpg", "link.txt"];
    assert_eq!(p.marked, expected.map(OsString::from).into());
    assert_eq!(p.mark_matching(&all, true, true), Some(1));
    assert!(p.marked.contains(OsStr::new("d.txt")) && !p.marked.contains(OsStr::new("..")));

    assert_eq!(p.mark_matching(&texts, false, false), Some(3));
    assert_eq!(p.marked, ["c.jpg", "d.txt"].map(OsString::from).into());
    let none = Mask::new("*.png").unwrap();
    assert_eq!(p.mark_matching(&none, true, true), None);
}

#[test]
fn jump_finds_a_prefix_ignoring_case() {
    let dir = TempDir::new();
    dir.file("Alpha", "");
    dir.file("beta", "");
    let mut p = open(&dir, true);
    assert!(p.jump_to_match("BE"));
    assert_eq!(selected(&p), "beta");
    assert!(!p.jump_to_match("x") && !p.jump_to_match(""));
    assert_eq!(selected(&p), "beta");
}

#[test]
fn jump_prefers_a_prefix_to_the_middle_of_a_name() {
    let dir = TempDir::new();
    for name in ["a-Report", "b-report", "c", "report"] {
        dir.file(name, "");
    }
    let mut p = open(&dir, true);
    assert!(p.jump_to_match("rep"));
    assert_eq!(selected(&p), "report");
    assert!(p.jump_to_match("-rep"));
    assert_eq!(selected(&p), "a-Report");
}

#[test]
fn other_matches_go_around_the_list() {
    let dir = TempDir::new();
    for name in ["a-Report", "b-report", "c", "report"] {
        dir.file(name, "");
    }
    let mut p = open(&dir, true);
    for (forward, expected) in [
        (true, "a-Report"),
        (true, "b-report"),
        (true, "report"),
        (true, "a-Report"),
        (false, "report"),
        (false, "b-report"),
        (false, "a-Report"),
    ] {
        assert!(p.jump_to_another_match("rep", forward));
        assert_eq!(selected(&p), expected);
    }
    for forward in [true, false] {
        assert!(p.jump_to_another_match("a-r", forward)); // the only one
        assert!(!p.jump_to_another_match("x", forward));
        assert!(!p.jump_to_another_match("", forward));
        assert_eq!(selected(&p), "a-Report");
    }
}

#[test]
fn entering_and_leaving_directories() {
    let dir = TempDir::new();
    dir.dir("other");
    dir.dir("sub");
    dir.file("file", "");
    dir.symlink("sub", "to-sub");
    let mut p = open(&dir, true);

    select(&mut p, "sub");
    assert_eq!(enter(&mut p), None);
    assert_eq!(p.path, paths::standardizing(dir.join("sub")));
    assert_eq!(enter(&mut p), None); // the cursor is on ".."
    assert_eq!(selected(&p), "sub");

    select(&mut p, "to-sub");
    enter(&mut p);
    assert!(p.path.ends_with("to-sub"));
    p.go_up();
    select(&mut p, "file");
    assert_eq!(enter(&mut p), None); // not an archive: nothing happens
    assert_eq!(selected(&p), "file");

    p.change_directory("");
    assert_eq!(p.path, Path::new("/"));
    p.go_up();
    assert_eq!(p.path, Path::new("/"));
}

#[test]
fn archive_is_browsed_like_a_directory() {
    let dir = TempDir::new();
    let mut p = archive_panel(&dir);
    assert_eq!(enter(&mut p), None);
    assert_eq!(names(&p), ["..", "sub", "a.txt"]);
    assert!(p.display_path().ends_with("/x.tar"));

    select(&mut p, "a.txt");
    assert_eq!(enter(&mut p), None); // files are for F3
    assert!(p.selected_display_path().ends_with("/x.tar/a.txt"));
    assert_eq!(view(&p), Ok(Some(b"a.txt".to_vec())));

    select(&mut p, "sub");
    assert_eq!(view(&p), Ok(None));
    enter(&mut p);
    p.move_down();
    enter(&mut p);
    assert!(p.display_path().ends_with("/x.tar/sub/deep"));
    assert_eq!(names(&p), ["..", "b.txt"]);

    enter(&mut p);
    assert_eq!(selected(&p), "deep");
    p.go_up();
    assert_eq!(selected(&p), "sub");
    p.go_up();
    assert!(p.archive.is_none());
    assert_eq!(selected(&p), "x.tar");
    p.exit_archive(); // a no-op outside one
    assert_eq!(selected(&p), "x.tar");
}

#[test]
fn changing_directory_leaves_the_archive() {
    let dir = TempDir::new();
    let mut p = archive_panel(&dir);
    enter(&mut p);
    p.change_directory(dir.join("in"));
    assert!(p.archive.is_none());
    assert_eq!(names(&p), ["..", "sub", "a.txt"]);
}

#[test]
fn unreadable_archive_is_reported() {
    let dir = TempDir::new();
    dir.file("bad.zip", "not a zip");
    let mut p = open(&dir, true);
    select(&mut p, "bad.zip");
    assert_eq!(enter(&mut p).as_deref(), Some("Cannot read bad.zip"));
}

#[test]
fn only_readable_files_can_be_viewed() {
    let dir = TempDir::new();
    dir.dir("sub");
    let file = dir.file("file", "text");
    dir.file("locked", "");
    dir.symlink("sub", "to-sub");
    dir.symlink("nowhere", "broken");
    tool(&dir.path(), "mkfifo", &["pipe"]);
    let mut p = open(&dir, true);

    for name in ["..", "sub", "to-sub"] {
        select(&mut p, name);
        assert_eq!(view(&p), Ok(None), "{name}");
    }
    select(&mut p, "file");
    assert_eq!(view(&p), Ok(Some(b"text".to_vec())));
    assert_eq!(p.selected_display_path(), file);

    dir.chmod("locked", 0);
    for (name, problem) in [
        ("broken", "No such file or directory"),
        ("pipe", "not a regular file"),
        ("locked", "Permission denied"),
    ] {
        if name == "locked" && is_root() {
            continue;
        }
        select(&mut p, name);
        assert_eq!(view(&p), Err(format!("Cannot view {name}: {problem}")));
    }
}

#[test]
fn unreadable_directory_is_not_entered() {
    if is_root() {
        return; // nothing is denied
    }
    let dir = TempDir::new();
    dir.dir("closed");
    dir.chmod("closed", 0);
    let mut p = open(&dir, true);
    select(&mut p, "closed");
    assert_eq!(
        enter(&mut p).as_deref(),
        Some("Cannot open closed: Permission denied")
    );
    assert_eq!(p.path, Path::new(&dir.path()));
    dir.chmod("closed", 0o700);
}

#[test]
fn empty_panel_has_nothing_selected() {
    let dir = TempDir::new();
    let mut p = open(&dir, true);
    assert_eq!(
        p.selected_path(),
        Some(paths::deleting_last_component(dir.path()))
    );
    p.items.clear();
    assert_eq!(p.selected_path(), None);
    assert_eq!(enter(&mut p), None);
    assert_eq!(p.selected_display_path(), dir.path());
}

#[test]
fn reload_keeps_the_cursor_on_its_entry() {
    let dir = TempDir::new();
    for name in ["b", "c", "d", "e"] {
        dir.file(name, "");
    }
    let mut p = open(&dir, true);
    select(&mut p, "c");
    dir.file("a", "");
    p.reload();
    assert_eq!(selected(&p), "c");
    fs::remove_file(dir.join("a")).unwrap();
    fs::remove_file(dir.join("b")).unwrap();
    p.reload();
    assert_eq!(selected(&p), "c");
    // Gone itself: the next one still there, or the last one above.
    fs::remove_file(dir.join("c")).unwrap();
    fs::remove_file(dir.join("d")).unwrap();
    p.reload();
    assert_eq!(selected(&p), "e");
    fs::remove_file(dir.join("e")).unwrap();
    p.reload();
    assert_eq!(selected(&p), "..");
}

#[test]
fn deleted_directory_is_left() {
    let dir = TempDir::new();
    let mut p = open(&dir, true);
    p.change_directory(dir.dir("a/b/c"));
    p.change_directory(dir.join("a/b/c"));
    p.toggle_mark();
    fs::remove_dir_all(dir.join("a/b")).unwrap();
    dir.file("a/file", "");
    p.reload();
    assert_eq!(p.path, Path::new(&dir.join("a")));
    assert_eq!((names(&p), selected(&p)), (vec!["..", "file"], ".."));
    // A file took its place.
    fs::remove_dir_all(dir.join("a")).unwrap();
    dir.file("a", "");
    p.reload();
    assert_eq!(p.path, Path::new(&dir.path()));
}

#[test]
fn deleted_archive_is_left() {
    let dir = TempDir::new();
    let mut p = archive_panel(&dir);
    enter(&mut p);
    p.reload();
    assert!(p.archive.is_some());
    fs::remove_file(dir.join("x.tar")).unwrap();
    p.reload();
    assert!(p.archive.is_none());
    assert_eq!(names(&p), ["..", "in"]);
}

#[test]
fn order_can_be_changed() {
    let dir = TempDir::new();
    dir.file("a", "1");
    dir.file("b", "123");
    let mut p = open(&dir, true);
    select(&mut p, "a");
    p.set_sorting(Sorting::from_label("Size, largest first").unwrap());
    assert_eq!(names(&p), ["..", "b", "a"]);
    assert_eq!(selected(&p), "a");
}

/// macOS filesystems do not allow such names.
#[cfg(target_os = "linux")]
#[test]
fn names_that_are_not_utf8_are_usable() {
    let dir = TempDir::new();
    let root = PathBuf::from(dir.path());
    let name = OsStr::from_bytes(b"\xef\xf0");
    fs::create_dir(root.join(name)).unwrap();
    fs::write(root.join(name).join(name), "text").unwrap();
    let mut p = open(&dir, true);
    p.move_down();
    assert_eq!(enter(&mut p), None);
    assert_eq!(p.path, root.join(name));
    p.move_down();
    assert_eq!(view(&p), Ok(Some(b"text".to_vec())));
    p.go_up();
    assert_eq!(p.selected_path(), Some(root.join(name)));
}
