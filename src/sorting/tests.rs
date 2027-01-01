use std::time::{Duration, UNIX_EPOCH};

use super::*;

fn item(name: &str, is_dir: bool, size: u64, age: u64) -> FileItem {
    let time = Some(UNIX_EPOCH + Duration::from_secs(1000 - age));
    FileItem {
        is_dir,
        size: Some(size),
        modified: time,
        created: time,
        ..FileItem::in_archive(name)
    }
}

fn sorted(key: SortKey, reversed: bool) -> String {
    let mut items = [
        item("b.txt", false, 1, 3),
        item("z", true, 9, 1),
        item("C.rs", false, 3, 1),
        item("y", true, 5, 2),
        item("a.txt", false, 2, 2),
        item("..", true, 0, 0),
    ];
    Sorting { key, reversed }.sort(&mut items);
    let names: Vec<_> = items.iter().map(|i| i.display_name()).collect();
    names.join(" ")
}

#[test]
fn every_key_orders_both_ways() {
    for (key, natural, reversed) in [
        (
            SortKey::Name,
            "y z a.txt b.txt C.rs",
            "z y C.rs b.txt a.txt",
        ),
        (
            SortKey::Extension,
            "y z C.rs a.txt b.txt",
            "y z a.txt b.txt C.rs",
        ),
        (
            SortKey::Size,
            "y z C.rs a.txt b.txt",
            "y z b.txt a.txt C.rs",
        ),
        (
            SortKey::Modified,
            "z y C.rs a.txt b.txt",
            "y z b.txt a.txt C.rs",
        ),
        (
            SortKey::Created,
            "z y C.rs a.txt b.txt",
            "y z b.txt a.txt C.rs",
        ),
    ] {
        assert_eq!(sorted(key, false), format!(".. {natural}"), "{key:?}");
        assert_eq!(sorted(key, true), format!(".. {reversed}"), "{key:?}");
    }
}

#[test]
fn labels_lead_back_to_their_order() {
    for label in Sorting::labels() {
        assert_eq!(Sorting::from_label(&label).unwrap().label(), label);
    }
    assert_eq!(Sorting::from_label("none"), None);
    assert_eq!(Sorting::default().label(), "Name, A to Z");
}
