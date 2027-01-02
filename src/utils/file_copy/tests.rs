use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::test_support::TempDir;

fn start(dir: &TempDir, src: &str, dst: &str) -> io::Result<FileCopy> {
    let src = dir.join(src);
    let meta = fs::metadata(&src)?;
    FileCopy::start(Path::new(&src), Path::new(&dir.join(dst)), &meta)
}

/// Go on to the end and tell how many bytes were reported.
fn finish(copy: &mut FileCopy, max: usize) -> u64 {
    let mut total = 0;
    loop {
        match copy.step(max).unwrap() {
            0 => return total,
            copied => total += copied,
        }
    }
}

#[test]
fn content_is_the_same_whichever_way_it_goes() {
    let dir = TempDir::new();
    let content: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    dir.file("a", &content);
    dir.chmod("a", 0o400);
    for (index, unclonable) in [false, true].into_iter().enumerate() {
        if unclonable {
            dir.forbid_cloning("a");
        }
        let name = format!("b{index}");
        let mut copy = start(&dir, "a", &name).unwrap();
        let mode = copy.output.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(finish(&mut copy, 30_000), 100_000);
        assert_eq!(fs::read(dir.join(&name)).unwrap(), content);
    }
}

#[test]
fn what_exists_is_not_overwritten() {
    let dir = TempDir::new();
    dir.file("a", "new");
    dir.file("b", "old");
    dir.symlink("nowhere", "link");
    for taken in ["b", "link"] {
        let error = start(&dir, "a", taken).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    }
    assert_eq!(fs::read(dir.join("b")).unwrap(), b"old");
    assert!(!fs_util::entry_exists(dir.join("nowhere")));
}

#[cfg(target_os = "macos")]
#[test]
fn a_clone_is_made_on_apfs_unless_flags_are_in_the_way() {
    let dir = TempDir::new();
    dir.file("a", "data");
    let mut copy = start(&dir, "a", "b").unwrap();
    assert!(matches!(copy.way, Way::Cloned(4)));
    copy.output.write_all(b"DATA!").unwrap();
    assert_eq!(fs::read(dir.join("a")).unwrap(), b"data");
    dir.forbid_cloning("a");
    assert!(matches!(start(&dir, "a", "c").unwrap().way, Way::Stream));
}

#[cfg(target_os = "linux")]
#[test]
fn files_that_seem_to_be_empty_are_read() {
    let dir = TempDir::new();
    let (src, dst) = (Path::new("/proc/self/status"), dir.join("b"));
    let meta = fs::metadata(src).unwrap();
    assert_eq!(meta.len(), 0);
    let mut copy = FileCopy::start(src, Path::new(&dst), &meta).unwrap();
    assert!(finish(&mut copy, 1000) > 0);
    assert!(fs::read_to_string(dst).unwrap().starts_with("Name:"));
}

#[test]
fn holes_stay_holes() {
    const SIZE: u64 = 20 << 20;
    let dir = TempDir::new();
    let path = dir.file("a", "start");
    let mut file = OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start(10 << 20)).unwrap();
    file.write_all(b"middle").unwrap();
    file.set_len(SIZE).unwrap();
    file.sync_all().unwrap();
    if file.metadata().unwrap().blocks() * 512 >= SIZE {
        return; // no sparse files here
    }
    dir.forbid_cloning("a");
    let mut copy = start(&dir, "a", "b").unwrap();
    // Steps that do not fit the holes.
    assert_eq!(finish(&mut copy, 100_001), SIZE);
    copy.output.sync_all().unwrap();
    assert!(fs::read(&path).unwrap() == fs::read(dir.join("b")).unwrap());
    let used = copy.output.metadata().unwrap().blocks() * 512;
    assert!(used < SIZE / 4, "{used}");
}

/// Only where the temporary directory is on btrfs or XFS, and nothing else is tested there.
#[cfg(target_os = "linux")]
#[test]
fn clones_are_used_where_there_are_any() {
    let dir = TempDir::new();
    dir.file("a", "data");
    dir.file("probe", "");
    let open = |name: &str| {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.join(name))
    };
    let has_clones = clone(&open("a").unwrap(), &open("probe").unwrap());
    let copy = start(&dir, "a", "b").unwrap();
    assert_eq!(matches!(copy.way, Way::Cloned(4)), has_clones);
    assert!(has_clones || matches!(copy.way, Way::System));
}
