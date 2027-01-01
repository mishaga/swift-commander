use super::*;
use crate::test_support::TempDir;

fn job(dir: &TempDir, names: &[&str]) -> DeleteJob {
    DeleteJob::new(names.iter().map(|name| dir.join(name).into()).collect())
}

#[test]
fn everything_is_deleted_in_slices() {
    let dir = TempDir::new();
    for i in 0..BATCH {
        dir.file(&format!("tree/{i}"), "");
    }
    let mut j = job(&dir, &["tree"]);
    assert_eq!((j.root_count, j.name.to_str()), (1, Some("tree")));
    j.advance();
    assert!(!j.is_finished());
    assert_eq!(j.progress().detail, format!("{} removed", BATCH - 1));
    while !j.is_finished() {
        j.advance();
    }
    assert_eq!(j.error, None);
    assert!(!fs_util::entry_exists(dir.join("tree")));
}

#[test]
fn failure_stops_the_job() {
    let dir = TempDir::new();
    dir.file("b", "");
    let mut j = job(&dir, &["none", "b"]);
    assert_eq!(j.progress().name, "2 items");
    j.advance();
    assert!(j.is_finished());
    assert_eq!(j.error.as_deref(), Some("none: No such file or directory"));
    assert!(fs_util::entry_exists(dir.join("b")));
}

#[test]
fn cancel_keeps_the_rest() {
    let dir = TempDir::new();
    dir.file("a", "");
    let mut j = job(&dir, &["a"]);
    j.cancel();
    assert!(j.is_finished() && j.was_cancelled);
    assert!(fs_util::entry_exists(dir.join("a")));
}
