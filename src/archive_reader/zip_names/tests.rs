use std::path::Path;

use super::*;
use crate::test_support::TempDir;

fn detected(names: &[&[u8]], flags: usize) -> bool {
    let dir = TempDir::new();
    let path = dir.file("x.zip", test_zip(names, flags as u16, b""));
    are_cp866(&ZipDirectory::read(Path::new(&path)).unwrap())
}

#[test]
fn russian_names_are_recognised() {
    for names in [
        &[&b"\x8f\xa0\xaf\xaa\xa0/"[..]][..], // Папка/
        &[b"a.txt", b"\xa4\xae\xaa-v2.txt"],  // док-v2.txt
        &[b"\xf0\xa6 \xfc 5.txt"],            // ёж № 5.txt
    ] {
        assert!(detected(names, 0), "{names:?}");
        assert!(!detected(names, UTF8_FLAG), "{names:?}");
    }
}

#[test]
fn other_names_are_left_alone() {
    for names in [
        &[&b"plain.txt"[..]][..],
        &["привет.txt".as_bytes()], // UTF-8 that is not marked
        &[b"caf\x82.txt"],          // café in CP437
        &[b"\xcf\xf0\xe8.txt"],     // При in CP1251
        &[],
    ] {
        assert!(!detected(names, 0), "{names:?}");
    }
}
