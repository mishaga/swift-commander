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
            "z y C.rs a.txt b.txt",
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
fn directories_not_counted_come_after_the_counted() {
    for reversed in [false, true] {
        let mut items = [item("a", true, 0, 0), item("b", true, 1, 0)];
        items[0].size = None;
        let key = SortKey::Size;
        Sorting { key, reversed }.sort(&mut items);
        assert_eq!(items[0].name, "b");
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

fn sorted_names(items: &mut [FileItem]) -> String {
    Sorting::default().sort(items);
    let names: Vec<_> = items.iter().map(|i| i.display_name()).collect();
    names.join(" ")
}

#[test]
fn numbers_in_names_go_by_their_value() {
    let expected = "1 a a1b2 a1b10 a2 a002 a10 a99999999999999999999998 a99999999999999999999999 b";
    let mut items: Vec<_> = expected
        .split(' ')
        .rev()
        .map(|name| item(name, false, 0, 0))
        .collect();
    // The same number: as it is written.
    assert_eq!(
        sorted_names(&mut items),
        expected.replace("a2 a002", "a002 a2")
    );
}

#[test]
fn links_to_directories_are_among_the_directories() {
    let link = |name: &str, link_to_dir| FileItem {
        is_symlink: true,
        link_to_dir,
        ..item(name, false, 0, 0)
    };
    let mut items = [
        link("a-file", false),
        item("c", true, 0, 0),
        link("b", true),
        item("a", false, 0, 0),
    ];
    assert_eq!(sorted_names(&mut items), "b c a a-file");
}
