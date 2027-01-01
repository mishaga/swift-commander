use super::*;

/// The dialog's reaction to Enter with `focus`: the direction searched in, or
/// `None` if it closed.
fn enter(focus: SearchFocus) -> Option<Direction> {
    let mut d = ViewerSearchDialog::new("q");
    d.focus = focus;
    match d.handle(Key::Enter) {
        SearchOutcome::Search { direction, query } => {
            assert_eq!(query, "q");
            Some(direction)
        }
        SearchOutcome::Close => None,
        SearchOutcome::Stay => panic!("stayed"),
    }
}

#[test]
fn enter_acts_on_the_focused_control() {
    assert!(enter(SearchFocus::Field) == Some(Direction::Next));
    assert!(enter(SearchFocus::Next) == Some(Direction::Next));
    assert!(enter(SearchFocus::Prev) == Some(Direction::Prev));
    assert!(enter(SearchFocus::Close).is_none());
}

#[test]
fn empty_query_is_not_searched_for() {
    let mut d = ViewerSearchDialog::new("");
    assert!(matches!(d.handle(Key::Enter), SearchOutcome::Stay));
    d.handle(Key::Char('x'));
    assert!(matches!(d.handle(Key::Enter), SearchOutcome::Search { .. }));
    assert!(matches!(d.handle(Key::Escape), SearchOutcome::Close));
}

#[test]
fn focus_walks_the_button_row() {
    let mut d = ViewerSearchDialog::new("q");
    for (key, expected) in [
        (Key::Left, SearchFocus::Field),
        (Key::Tab, SearchFocus::Prev),
        (Key::Left, SearchFocus::Prev),
        (Key::Right, SearchFocus::Next),
        (Key::Right, SearchFocus::Close),
        (Key::Right, SearchFocus::Close),
        (Key::Left, SearchFocus::Next),
        (Key::Left, SearchFocus::Prev),
        (Key::Tab, SearchFocus::Next),
        (Key::Tab, SearchFocus::Close),
        (Key::Tab, SearchFocus::Field),
    ] {
        assert!(matches!(d.handle(key), SearchOutcome::Stay));
        assert!(d.focus == expected, "{key:?}");
    }
}

#[test]
fn shift_tab_cycles_backwards() {
    let mut d = ViewerSearchDialog::new("q");
    for expected in [
        SearchFocus::Close,
        SearchFocus::Next,
        SearchFocus::Prev,
        SearchFocus::Field,
    ] {
        assert!(matches!(d.handle(Key::ShiftTab), SearchOutcome::Stay));
        assert!(d.focus == expected);
    }
}
