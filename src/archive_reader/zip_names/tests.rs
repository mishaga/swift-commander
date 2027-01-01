use super::*;
use crate::archive_reader::zip_names::test_zip;
use crate::test_support::TempDir;

fn detected(names: &[&[u8]], flags: u16) -> bool {
    let dir = TempDir::new();
    let path = dir.file("x.zip", test_zip(names, flags, b""));
    are_cp866(Path::new(&path))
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

#[test]
fn garbage_is_survived() {
    let dir = TempDir::new();
    assert!(!are_cp866(Path::new(&dir.join("none"))));
    for content in [
        b"".to_vec(),
        b"PK\x05\x06".to_vec(),
        [&b"PK\x05\x06"[..], &[0xFF; 18]].concat(),
        [&b"PK\x01\x02"[..], &[0xFF; 50]].concat(),
    ] {
        assert!(!are_cp866(Path::new(&dir.file("x.zip", content))));
    }
}

#[test]
fn unicode_name_in_the_extra_field_wins() {
    assert!(has_field(
        b"\x01\x00\x02\x00ab\x75\x70\x00\x00",
        UNICODE_PATH
    ));
    assert!(!has_field(b"\x01\x00\x02\x00ab", UNICODE_PATH));
    assert!(!has_field(b"\x01\x00\xff\xff", UNICODE_PATH));
}
