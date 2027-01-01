use super::*;

fn picker(current: Option<&str>) -> ListPicker {
    let items = ["a", "b", "c", "d", "e"].map(str::to_string).to_vec();
    ListPicker::new("Pick", items, current)
}

fn index_after(picker: &mut ListPicker, key: Key) -> usize {
    assert!(matches!(picker.handle(key), PickerOutcome::Stay));
    picker.index
}

#[test]
fn starts_on_the_current_item_or_the_first() {
    assert_eq!(picker(Some("c")).index, 2);
    assert_eq!(picker(Some("?")).index, 0);
    assert_eq!(picker(None).index, 0);
}

#[test]
fn navigation_stops_at_both_ends() {
    let mut p = picker(None);
    p.visible_rows = 3;
    let steps = [
        (Key::Up, 0),
        (Key::Down, 1),
        (Key::PageDown, 4),
        (Key::PageDown, 4),
        (Key::Down, 4),
        (Key::Up, 3),
        (Key::PageUp, 0),
        (Key::End, 4),
        (Key::Home, 0),
        (Key::Tab, 0),
    ];
    for (key, expected) in steps {
        assert_eq!(index_after(&mut p, key), expected, "{key:?}");
    }
}

#[test]
fn enter_selects_and_escape_cancels() {
    let mut p = picker(Some("d"));
    assert!(matches!(p.handle(Key::Enter), PickerOutcome::Select(item) if item == "d"));
    assert!(matches!(p.handle(Key::Escape), PickerOutcome::Cancel));
}

#[test]
fn enter_on_an_empty_list_cancels() {
    let mut p = ListPicker::new("Pick", Vec::new(), None);
    assert!(matches!(p.handle(Key::Enter), PickerOutcome::Cancel));
}
