use super::*;
use crate::test_support::TempDir;

#[test]
fn find_looks_a_bare_name_up_on_path() {
    assert!(find("sh").unwrap().ends_with("sh"));
    assert_eq!(find("sc-no-such-program"), None);
}

#[test]
fn find_checks_a_path_in_place() {
    let dir = TempDir::new();
    let plain = dir.file("plain", "");
    assert_eq!(find("/bin/sh"), Some("/bin/sh".into()));
    assert_eq!(find(&plain), None);
}

#[test]
fn run_returns_the_status_of_a_program_that_started() {
    let dir = TempDir::new();
    let args = ["-c", "touch made; exit 3"];
    assert_eq!(run("/bin/sh", &args, Some(Path::new(&dir.path()))), Some(3));
    assert!(fs_util::entry_exists(dir.join("made")));
    assert_eq!(run("/bin/sh", &["-c", "kill -9 $$"], None), Some(-1));
    assert_eq!(run("/no/such/program", &args, None), None);
}

#[test]
fn capture_returns_the_status_and_the_output() {
    let script = "echo out; echo oops >&2; exit 3";
    let output = capture("/bin/sh", &["-c", script], None).unwrap();
    assert_eq!((output.status, output.stderr.as_str()), (3, "oops\n"));
    assert_eq!(output.stdout, b"out\n");
}

#[test]
fn capture_runs_in_the_given_directory() {
    let dir = TempDir::new();
    let path = dir.path();
    let output = capture("/bin/sh", &["-c", "touch made"], Some(Path::new(&path))).unwrap();
    assert_eq!((output.status, output.stderr.as_str()), (0, ""));
    assert!(fs_util::entry_exists(dir.join("made")));
}

#[test]
fn capture_reports_a_killed_child_as_minus_one() {
    let output = capture("/bin/sh", &["-c", "kill -9 $$"], None).unwrap();
    assert_eq!(output.status, -1);
}

#[test]
fn capture_fails_when_the_program_cannot_start() {
    assert!(capture("/no/such/program", &[], None).is_none());
}
