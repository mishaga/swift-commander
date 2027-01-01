use super::*;
use crate::test_support::visible;

fn press(field: &mut TextField, keys: &[Key]) -> Vec<bool> {
    keys.iter().map(|&key| field.handle(key)).collect()
}

#[test]
fn typing_inserts_at_the_caret() {
    let mut field = TextField::new("ac");
    press(&mut field, &[Key::Left, Key::Char('b')]);
    assert_eq!(field.text(), "abc");
    press(
        &mut field,
        &[Key::Home, Key::Char('>'), Key::End, Key::Char('<')],
    );
    assert_eq!(field.text(), ">abc<");
}

#[test]
fn backspace_and_ctrl_h_both_erase() {
    let mut field = TextField::new("abc");
    press(&mut field, &[Key::Backspace, Key::Ctrl('h')]);
    assert_eq!(field.text(), "a");
    assert!(!field.is_empty());
    press(&mut field, &[Key::Backspace]);
    assert!(field.is_empty());
}

#[test]
fn keys_that_change_nothing_are_not_consumed() {
    let mut field = TextField::new("a");
    assert_eq!(press(&mut field, &[Key::Right, Key::Tab]), [false, false]);
    assert_eq!(
        press(
            &mut field,
            &[Key::Left, Key::Left, Key::Backspace, Key::Right]
        ),
        [true, false, false, true]
    );
}

#[test]
fn render_is_exactly_as_wide_as_asked() {
    let field = TextField::new("abcdef");
    assert_eq!(field.render(0, true), "");
    assert_eq!(visible(&field.render(4, true)), "def "); // scrolled to the caret
    assert_eq!(visible(&field.render(8, false)), "abcdef  ");
    assert_eq!(visible(&TextField::new("a\nb\t").render(5, false)), "a↵b? ");
    assert!(field.render(4, true).contains(style::REVERSE));
    assert!(!field.render(4, false).contains(style::REVERSE));
}
