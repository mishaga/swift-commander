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
fn run_reports_only_whether_the_program_started() {
    let dir = TempDir::new();
    let args = ["-c", "touch made; exit 3"];
    assert!(run("/bin/sh", &args, Some(Path::new(&dir.path()))));
    assert!(fs_util::exists(dir.join("made")));
    assert!(!run("/no/such/program", &args, None));
}

#[test]
fn capture_returns_status_and_stderr() {
    let script = "echo out; echo oops >&2; exit 3";
    assert_eq!(
        capture("/bin/sh", &["-c", script], None),
        Some((3, "oops\n".to_string()))
    );
}

#[test]
fn capture_runs_in_the_given_directory() {
    let dir = TempDir::new();
    assert_eq!(
        capture(
            "/bin/sh",
            &["-c", "touch made"],
            Some(Path::new(&dir.path()))
        ),
        Some((0, String::new()))
    );
    assert!(fs_util::exists(dir.join("made")));
}

#[test]
fn capture_reports_a_killed_child_as_minus_one() {
    let (status, _) = capture("/bin/sh", &["-c", "kill -9 $$"], None).unwrap();
    assert_eq!(status, -1);
}

#[test]
fn capture_fails_when_the_program_cannot_start() {
    assert_eq!(capture("/no/such/program", &[], None), None);
}
