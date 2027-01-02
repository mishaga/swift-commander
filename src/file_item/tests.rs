use super::*;
use crate::test_support::TempDir;

fn item(name: &str, perm: u32) -> FileItem {
    let mut item = FileItem::make(name.into(), Path::new("/sc-no-such-path"));
    item.perm = perm;
    item
}

#[test]
fn listing_has_everything_and_the_parent() {
    let dir = TempDir::new();
    dir.file("b", "");
    dir.file("A", "");
    dir.file("c", "");
    dir.dir("z");
    dir.dir("Y");
    let items = FileItem::list(dir.path());
    let mut names: Vec<_> = items.iter().map(FileItem::display_name).collect();
    names.sort();
    assert_eq!(names, ["..", "A", "Y", "b", "c", "z"]);
}

#[test]
fn root_has_no_parent_entry() {
    assert!(FileItem::list("/").iter().all(|i| i.name != ".."));
}

#[test]
fn unreadable_directory_still_offers_the_way_up() {
    assert_eq!(FileItem::list("sc-no-such-dir").len(), 1);
}

#[test]
fn metadata_is_read_without_following_links() {
    let dir = TempDir::new();
    dir.file("file", "12345");
    dir.chmod("file", 0o750);
    dir.symlink("file", "good");
    dir.symlink("nowhere", "broken");
    let items = FileItem::list(dir.path());
    let get = |name: &str| items.iter().find(|i| i.name == name).unwrap();

    let file = get("file");
    assert_eq!((file.size, file.perm), (Some(5), 0o750));
    assert!(file.created.is_some() && file.modified.is_some());
    assert_eq!(Some(&file.owner), system_accounts::current_user().as_ref());
    assert_eq!(file.link_target, None);

    assert!(get("good").is_symlink && !get("good").link_broken);
    assert_eq!(get("good").link_target.as_deref(), Some(Path::new("file")));
    assert!(get("broken").link_broken);

    dir.dir("sub");
    dir.symlink("sub", "to-dir");
    let items = FileItem::list(dir.path());
    let leading: Vec<_> = items.iter().filter(|i| i.leads_to_dir()).collect();
    assert_eq!(leading.len(), 3); // "..", "sub" and the link
}

#[test]
fn vanished_entry_has_placeholders() {
    let item = item("x", 0);
    assert_eq!((item.owner.as_str(), item.group.as_str()), ("?", "?"));
    assert_eq!(item.size, Some(0));
    assert!(item.modified.is_none());
}

#[test]
fn indicator_and_permissions_show_the_kind() {
    let mut i = item("x", 0o754);
    assert_eq!(
        (i.indicator(), i.permissions().as_str()),
        (" ", "-rwxr-xr--")
    );
    i.is_dir = true;
    assert_eq!(
        (i.indicator(), i.permissions().as_str()),
        ("/", "drwxr-xr--")
    );
    i.is_symlink = true;
    assert_eq!(
        (i.indicator(), i.permissions().as_str()),
        ("@", "lrwxr-xr--")
    );
}

#[test]
fn only_regular_files_are_executables_or_archives() {
    let mut i = item("x.TAR.GZ", 0o755);
    assert!(i.is_executable() && i.is_archive());
    assert!(item("x.jar", 0).is_archive() && item("x.gz", 0).is_archive());
    assert!(!item("x.txt", 0o644).is_executable());
    assert!(!item("x.txt", 0o644).is_archive());
    i.is_dir = true;
    assert!(!i.is_executable() && !i.is_archive());
}

#[test]
fn later_changes_do_not_move_the_creation_time() {
    let dir = TempDir::new();
    dir.file("file", "");
    dir.symlink("file", "link");
    #[cfg(not(target_os = "macos"))]
    if birth_time(Path::new(&dir.join("file"))).is_none() {
        return; // not recorded here
    }
    let created = |name: &str| FileItem::make(name.into(), Path::new(&dir.join(name))).created;
    let before = created("file");
    std::thread::sleep(std::time::Duration::from_millis(50));
    dir.chmod("file", 0o700);
    dir.symlink("file", "later-link");
    assert_eq!(created("file"), before);
    assert!(created("later-link") > before); // its own time, not the file's
}

#[cfg(not(target_os = "macos"))]
#[test]
fn raw_timestamps_before_1970_are_supported() {
    use std::time::{Duration, UNIX_EPOCH};
    assert_eq!(system_time(2, 5), Some(UNIX_EPOCH + Duration::new(2, 5)));
    assert_eq!(
        system_time(-2, 500_000_000),
        Some(UNIX_EPOCH - Duration::from_millis(1500))
    );
}

#[test]
fn special_bits_and_files_are_shown() {
    for (perm, shown) in [
        (0o1777, "-rwxrwxrwt"),
        (0o4755, "-rwsr-xr-x"),
        (0o2755, "-rwxr-sr-x"),
        (0o7644, "-rwSr-Sr-T"),
    ] {
        assert_eq!(item("x", perm).permissions(), shown);
    }
    let dir = TempDir::new();
    let path = std::ffi::CString::new(dir.join("x.tar")).unwrap();
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o700) }, 0);
    let _socket = std::os::unix::net::UnixListener::bind(dir.join("s")).unwrap();
    let items = FileItem::list(dir.path());
    let get = |name: &str| items.iter().find(|i| i.name == name).unwrap();
    let pipe = get("x.tar");
    assert_eq!((pipe.indicator(), &pipe.permissions()[..1]), ("|", "p"));
    assert!(!pipe.is_archive() && !pipe.is_executable());
    assert_eq!(get("s").indicator(), "=");
    let null = FileItem::make("null".into(), Path::new("/dev/null"));
    assert_eq!((null.indicator(), &null.permissions()[..1]), ("-", "c"));
}
