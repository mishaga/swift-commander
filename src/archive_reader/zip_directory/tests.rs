use super::*;
use crate::test_support::TempDir;

/// The start of a central directory header made by `system`, with a mode and a time.
fn header(system: u8, mode: u16, date: u16, time: u16) -> Vec<u8> {
    let mut header = vec![0; HEADER_LENGTH];
    header[5] = system;
    header[12..14].copy_from_slice(&time.to_le_bytes());
    header[14..16].copy_from_slice(&date.to_le_bytes());
    header[40..42].copy_from_slice(&mode.to_le_bytes());
    header
}

fn details(header: &[u8], extra: &[u8]) -> Details {
    let mut details = Details::default();
    let name = b"";
    Member {
        header,
        name,
        extra,
    }
    .describe(&mut details);
    details
}

#[test]
fn garbage_is_survived() {
    let dir = TempDir::new();
    assert!(ZipDirectory::read(Path::new(&dir.join("none"))).is_none());
    for content in [
        b"".to_vec(),
        b"PK\x05\x06".to_vec(),
        [&b"PK\x05\x06"[..], &[0xFF; 18]].concat(),
    ] {
        let path = dir.file("x.zip", content);
        assert!(ZipDirectory::read(Path::new(&path)).is_none());
    }
    let cut = ZipDirectory::new([&b"PK\x01\x02"[..], &[0xFF; 50]].concat());
    assert_eq!(cut.members().count(), 0);
}

#[test]
fn extra_fields_are_found() {
    let extra = b"\x01\x00\x02\x00ab\x75\x70\x00\x00";
    assert_eq!(field(extra, 0x7075), Some(&b""[..]));
    assert_eq!(field(extra, 1), Some(&b"ab"[..]));
    assert_eq!(field(b"\x01\x00\x02\x00ab", 0x7075), None);
    assert_eq!(field(b"\x01\x00\xff\xff", 0x7075), None);
    assert_eq!(field(b"\x01\x00\xff\xff", 1), None);
}

#[test]
fn permissions_come_only_from_unix() {
    let of = |system, mode| {
        let details = details(&header(system, mode, 0, 0), b"");
        (details.perm, details.is_symlink)
    };
    assert_eq!(of(3, 0o100750), (Some(0o750), false));
    assert_eq!(of(19, 0o120777), (Some(0o777), true));
    assert_eq!(of(3, 0), (None, false));
    assert_eq!(of(0, 0o100750), (None, false));
}

#[test]
fn unix_time_is_preferred_to_the_local_one() {
    let (date, time) = (46 << 9 | 8 << 5 | 12, 16 << 11 | 31 << 5 | 2);
    let header = header(0, 0, date, time);
    let local = date_format::from_local((2026, 8, 12), (16, 31, 4));
    assert!(local.is_some());
    assert_eq!(details(&header, b"").modified, local);
    let unix = b"\x55\x54\x05\x00\x01\xe8\x03\x00\x00";
    assert_eq!(
        details(&header, unix).modified,
        date_format::from_unix(1000)
    );
    let access_only = b"\x55\x54\x05\x00\x02\xe8\x03\x00\x00";
    assert_eq!(details(&header, access_only).modified, local);
    assert_eq!(details(&[0; HEADER_LENGTH], b"").modified, None);
}
