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

#[test]
fn bytes_that_are_not_utf8_are_kept() {
    let name = OsStr::from_bytes(b"a\xef\xf0.txt");
    let mut field = TextField::new(name);
    assert_eq!(field.name(), name);
    assert_eq!(field.text(), "a\u{FFFD}\u{FFFD}.txt");
    press(&mut field, &[Key::Home, Key::Right, Key::Char('b')]);
    assert_eq!(field.name(), OsStr::from_bytes(b"ab\xef\xf0.txt"));
}

#[test]
fn wide_characters_and_marks_keep_the_width() {
    let text = "中文и\u{306}字";
    for width in 1..12 {
        for steps in 0..5 {
            let mut field = TextField::new(text);
            press(&mut field, &vec![Key::Left; steps]);
            let strip = field.render(width, true);
            assert_eq!(text::width(&visible(&strip)), width, "{width} {steps}");
            if width > 1 {
                assert!(strip.contains(style::REVERSE), "{width} {steps}");
            }
        }
    }
}

#[test]
fn caret_passes_a_letter_with_its_marks() {
    let mut field = TextField::new("aи\u{306}");
    press(&mut field, &[Key::Left, Key::Char('b')]);
    assert_eq!(field.text(), "abи\u{306}");
    press(&mut field, &[Key::Right, Key::Char('c')]);
    assert_eq!(field.text(), "abи\u{306}c");
    // Erasing takes them one by one.
    press(&mut field, &[Key::Left, Key::Backspace]);
    assert_eq!(field.text(), "abиc");
}

#[test]
fn delete_erases_under_the_caret() {
    let mut field = TextField::new("abc");
    assert_eq!(press(&mut field, &[Key::Delete]), [false]); // nothing at the end
    press(&mut field, &[Key::Home, Key::Delete]);
    assert_eq!(field.text(), "bc");
    press(&mut field, &[Key::Right, Key::Delete, Key::Char('d')]);
    assert_eq!(field.text(), "bd");
    // A letter goes with its marks.
    let mut field = TextField::new("aи\u{306}b");
    press(&mut field, &[Key::Home, Key::Right, Key::Delete]);
    assert_eq!(field.text(), "ab");
}

#[test]
fn ctrl_a_and_ctrl_e_jump_to_the_ends() {
    let mut field = TextField::new("abc");
    press(
        &mut field,
        &[
            Key::Ctrl('a'),
            Key::Char('<'),
            Key::Ctrl('e'),
            Key::Char('>'),
        ],
    );
    assert_eq!(field.text(), "<abc>");
}

#[test]
fn ctrl_arrows_move_by_words() {
    let text = OsStr::from_bytes("cp  my-фай\u{306}л.txt /tmp/".as_bytes());
    let mut field = TextField::new(text);
    let mut stops = Vec::new();
    while field.handle(Key::CtrlLeft) {
        stops.push(field.caret);
    }
    assert_eq!(stops, [18, 13, 7, 4, 0]);
    stops.clear();
    while field.handle(Key::CtrlRight) {
        stops.push(field.caret);
    }
    assert_eq!(stops, [2, 6, 12, 16, 21, 22]);

    // Bytes that are not UTF-8 do not break a word.
    let mut field = TextField::new(OsStr::from_bytes(b"x caf\xe9s"));
    press(&mut field, &[Key::CtrlLeft]);
    assert_eq!(field.caret, 2);
}
