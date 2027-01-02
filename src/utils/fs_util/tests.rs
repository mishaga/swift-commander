use super::*;
use crate::test_support::TempDir;

#[test]
fn kinds_of_entries_are_told_apart() {
    let dir = TempDir::new();
    let file = dir.file("file", "");
    dir.dir("sub");
    let to_dir = dir.symlink("sub", "to-dir");
    let broken = dir.symlink("nowhere", "broken");

    assert!(is_directory(&to_dir));
    assert!(!is_directory(&file) && !is_directory(&broken));
    assert!(entry_exists(&broken) && !entry_exists(dir.join("none")));
    assert!(is_regular_file(&file) && !is_regular_file(&to_dir));
}

#[test]
fn remove_item_removes_files_and_trees() {
    let dir = TempDir::new();
    let file = dir.file("file", "");
    dir.file("tree/deep/file", "");

    remove_item(&file).unwrap();
    remove_item(dir.join("tree")).unwrap();

    assert!(!entry_exists(&file) && !entry_exists(dir.join("tree")));
    assert!(remove_item(&file).is_err());
}

#[test]
fn remove_item_does_not_follow_a_symlink() {
    let dir = TempDir::new();
    let kept = dir.file("tree/file", "");
    let link = dir.symlink("tree", "link");

    remove_item(&link).unwrap();

    assert!(fs::symlink_metadata(&link).is_err());
    assert!(entry_exists(&kept));
}

#[test]
fn renaming_never_replaces_an_entry() {
    let dir = TempDir::new();
    let file = dir.file("file", "new");
    dir.file("taken", "old");
    dir.dir("empty");
    dir.symlink("nowhere", "broken");
    for taken in ["taken", "empty", "broken"] {
        let error = rename_new(&file, dir.join(taken)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists, "{taken}");
    }
    assert_eq!(fs::read_to_string(dir.join("taken")).unwrap(), "old");
    // A plain rename lets a directory replace an empty one.
    dir.file("full/inner", "");
    assert!(rename_new(dir.join("full"), dir.join("empty")).is_err());

    rename_new(&file, dir.join("free")).unwrap();
    assert_eq!(fs::read_to_string(dir.join("free")).unwrap(), "new");
    let error = rename_new(&file, dir.join("other")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn letter_case_can_be_changed_by_renaming() {
    let dir = TempDir::new();
    rename_new(dir.file("readme", ""), dir.join("README")).unwrap();
    let names: Vec<_> = children(Path::new(&dir.path())).unwrap();
    assert_eq!(names, [PathBuf::from(dir.join("README"))]);
}

#[test]
fn interrupted_read_is_repeated() {
    struct Interrupted(bool);
    impl Read for Interrupted {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if std::mem::replace(&mut self.0, true) {
                buffer[0] = b'x';
                return Ok(1);
            }
            Err(io::ErrorKind::Interrupted.into())
        }
    }
    let mut buffer = [0; 4];
    assert_eq!(read(&mut Interrupted(false), &mut buffer).unwrap(), 1);
    assert_eq!(buffer[0], b'x');
}

#[test]
fn files_and_directories_are_flushed() {
    let dir = TempDir::new();
    flush(&File::create(dir.join("a")).unwrap()).unwrap();
    flush(&File::open(dir.path()).unwrap()).unwrap();
}

#[test]
fn same_entry_is_one_listed_under_another_case() {
    let dir = TempDir::new();
    let old = dir.file("readme", "");
    let new = dir.join("README");
    // Which of the two it is depends on the filesystem.
    assert_eq!(is_same_entry(&old, &new), entry_exists(&new));
    assert!(!is_same_entry(&old, &old));
    fs::hard_link(&old, dir.join("other")).unwrap();
    assert!(!is_same_entry(&old, dir.join("other")));
    if !entry_exists(&new) {
        fs::hard_link(&old, &new).unwrap();
        assert!(!is_same_entry(&old, &new)); // two entries, one inode
    }
}

#[test]
fn mode_of_a_link_is_not_the_mode_of_its_target() {
    let dir = TempDir::new();
    let file = dir.file("file", "");
    dir.chmod("file", 0o600);
    let link = dir.symlink("file", "link");
    let result = set_mode(&link, 0o711);
    assert_eq!(result.is_ok(), cfg!(target_os = "macos"));
    let mode = |path: &str| fs::symlink_metadata(path).unwrap().mode() & 0o777;
    assert_eq!(mode(&file), 0o600);
    set_mode(&file, 0o640).unwrap();
    assert_eq!(mode(&file), 0o640);
    assert!(set_mode(dir.join("none"), 0o600).is_err());
}

#[test]
fn only_regular_files_with_an_execute_bit_are_executable() {
    let dir = TempDir::new();
    let file = dir.file("tool", "");
    assert!(!is_executable_file(&file));
    dir.chmod("tool", 0o755);
    assert!(is_executable_file(&file));
    assert!(!is_executable_file(dir.path()));
    assert!(!is_executable_file(dir.join("none")));
}

#[test]
fn message_drops_the_error_number() {
    let denied = io::Error::from_raw_os_error(libc::EACCES);
    assert_eq!(message(&denied), "Permission denied");
    assert_eq!(message(&io::Error::other("plain")), "plain");
}

#[test]
fn temp_dirs_are_private_and_never_shared() {
    let create = || create_temp_dir(&std::env::temp_dir(), "sc-x-").unwrap();
    let first = create();
    // Whoever made a directory under one of the next names, it is passed over.
    let (stem, id) = first.to_str().unwrap().rsplit_once('-').unwrap();
    let id: usize = id.parse().unwrap();
    let taken = PathBuf::from(format!("{stem}-{}", id + 1));
    fs::create_dir_all(&taken).unwrap();

    let threads: Vec<_> = (0..8).map(|_| std::thread::spawn(create)).collect();
    let mut made: Vec<PathBuf> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    made.push(first);
    for path in &made {
        assert_ne!(*path, taken);
        let mode = fs::metadata(path).unwrap().mode();
        assert_eq!(mode & 0o777, 0o700, "{path:?}");
        fs::remove_dir(path).unwrap(); // fails if two of them are the same
    }
    fs::remove_dir(taken).unwrap();
}

#[test]
fn to_string_converts_a_path() {
    assert_eq!(to_string("/a/b"), "/a/b");
    let broken = std::ffi::OsStr::from_bytes(b"\xef.txt");
    assert_eq!(to_string(broken), "\u{FFFD}.txt");
}

#[test]
fn write_protected_tree_is_discarded() {
    let dir = TempDir::new();
    let kept = dir.file("outside/file", "");
    dir.chmod("outside", 0o555);
    dir.file("tree/locked/closed/file", "");
    dir.symlink("../../outside", "tree/locked/link");
    dir.chmod("tree/locked/closed", 0);
    dir.chmod("tree/locked", 0o555);
    discard(Path::new(&dir.join("tree")));
    assert!(!entry_exists(dir.join("tree")));
    assert!(entry_exists(&kept)); // neither removed nor unlocked
    let mode = fs::metadata(dir.join("outside")).unwrap().mode();
    assert_eq!(mode & 0o777, 0o555);
    dir.chmod("outside", 0o755);
}

#[test]
fn write_protected_directory_is_moved_with_its_mode() {
    let dir = TempDir::new();
    dir.file("from/locked/file", "");
    dir.dir("to");
    dir.chmod("from/locked", 0o555);
    let (src, dst) = (dir.join("from/locked"), dir.join("to/locked"));
    let (src, dst) = (Path::new(&src), Path::new(&dst));
    let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o777;

    fs::create_dir(dst).unwrap();
    assert!(rename_new_unlocked(src, dst).is_err());
    assert_eq!(mode(src), 0o555); // as it was after a failure, too
    fs::remove_dir(dst).unwrap();
    rename_new_unlocked(src, dst).unwrap();
    assert_eq!(mode(dst), 0o555);
    dir.chmod("to/locked", 0o755);
}
