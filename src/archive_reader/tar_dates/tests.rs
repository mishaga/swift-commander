use super::*;

fn local(date: (i32, i32, i32), clock: (i32, i32, i32)) -> SystemTime {
    date_format::from_local(date, clock).unwrap()
}

#[test]
fn gnu_dates() {
    let expected = Some(local((2026, 8, 12), (16, 31, 0)));
    assert_eq!(gnu(b"2026-08-12", b"16:31"), expected);
    let with_seconds = Some(local((2026, 8, 12), (16, 31, 5)));
    assert_eq!(gnu(b"2026-08-12", b"16:31:05"), with_seconds);
    for (date, clock) in [
        ("users", "16:31"),
        ("2026-08", "16:31"),
        ("2026-08-12", "x"),
    ] {
        assert_eq!(gnu(date.as_bytes(), clock.as_bytes()), None);
    }
}

#[test]
fn libarchive_dates() {
    let now = local((2027, 1, 2), (12, 0, 0));
    let read = |text: &str| {
        let fields: Vec<&[u8]> = text.split(' ').map(str::as_bytes).collect();
        libarchive(&fields, now)
    };
    let near = |date| Some((local(date, (16, 31, 0)), false));
    assert_eq!(read("Jan 2 16:31"), near((2027, 1, 2)));
    assert_eq!(read("Aug 12 16:31"), near((2026, 8, 12)));
    assert_eq!(read("12 Aug 16:31"), near((2026, 8, 12)));
    assert_eq!(read("May 3 16:31"), near((2027, 5, 3)));
    let day = Some((local((2019, 8, 12), (0, 0, 0)), true));
    assert_eq!(read("Aug 12 2019"), day);
    assert_eq!(read("12 Aug 2019"), day);
    for wrong in ["12 авг. 16:31", "Aug 32 2019", "users 12 Aug", "Aug 12"] {
        assert_eq!(read(wrong), None, "{wrong}");
    }
}
