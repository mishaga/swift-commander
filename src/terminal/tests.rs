use std::io::{Read, Write};
use std::os::fd::AsRawFd;

use super::*;
use crate::test_support::TempDir;

/// Every key `bytes` decode to, up to the end of input. Read from a file, which
/// is always ready, so nothing here depends on timing.
fn decode(bytes: &[u8]) -> Vec<Key> {
    let dir = TempDir::new();
    let file = std::fs::File::open(dir.file("keys", bytes)).unwrap();
    let mut term = Terminal::new();
    term.input = file.as_raw_fd();
    let mut keys = Vec::new();
    loop {
        match term.read_key() {
            Key::Eof => return keys,
            key => keys.push(key),
        }
    }
}

#[test]
fn control_bytes() {
    for (byte, key) in [
        (0x00, Key::Ctrl('2')),
        (0x01, Key::Ctrl('a')),
        (0x08, Key::Ctrl('h')),
        (0x09, Key::Tab),
        (0x0A, Key::Enter),
        (0x0D, Key::Enter),
        (0x1A, Key::Ctrl('z')),
        (0x1C, Key::Ctrl('4')),
        (0x1F, Key::Ctrl('7')),
        (0x7F, Key::Backspace),
    ] {
        assert_eq!(decode(&[byte]), [key], "{byte:#x}");
    }
}

#[test]
fn text_in_any_language() {
    let keys: Vec<Key> = "a ~я漢🙂".chars().map(Key::Char).collect();
    assert_eq!(decode("a ~я漢🙂".as_bytes()), keys);
}

#[test]
fn broken_utf8_is_unknown() {
    for bytes in [
        &b"\x80"[..],    // a stray continuation byte
        b"\xD0",         // cut short
        b"\xD0a",        // not a continuation
        b"\xED\xA0\x80", // a surrogate: well-formed bytes, no such character
    ] {
        assert_eq!(decode(bytes), [Key::Unknown], "{bytes:x?}");
    }
    assert_eq!(Terminal::new().decode_text(0x1B), Key::Unknown);
}

#[test]
fn escape_sequences() {
    for (bytes, key) in [
        ("\x1b", Key::Escape),
        ("\x1b\x1b", Key::Escape),
        // Alt
        ("\x1bx", Key::Unknown),
        ("\x1bя", Key::Unknown),
        ("\x1b\x7f", Key::Unknown),
        ("\x1b\x1b[A", Key::Up),
        // SS3
        ("\x1bO", Key::Unknown), // Alt+Shift+O
        ("\x1bOA", Key::Up),
        ("\x1bOB", Key::Down),
        ("\x1bOC", Key::Right),
        ("\x1bOD", Key::Left),
        ("\x1bOH", Key::Home),
        ("\x1bOF", Key::End),
        ("\x1bOP", Key::Function(1)),
        ("\x1bOS", Key::Function(4)),
        ("\x1bOZ", Key::Unknown),
        // CSI
        ("\x1b[", Key::Unknown),
        ("\x1b[A", Key::Up),
        ("\x1b[B", Key::Down),
        ("\x1b[C", Key::Right),
        ("\x1b[D", Key::Left),
        ("\x1b[H", Key::Home),
        ("\x1b[F", Key::End),
        ("\x1b[1;2A", Key::ShiftUp),
        ("\x1b[1;2B", Key::ShiftDown),
        ("\x1b[1;5A", Key::Up),
        ("\x1b[1;2P", Key::Function(1)),
        ("\x1b[1;5C", Key::CtrlRight),
        ("\x1b[1;5D", Key::CtrlLeft),
        ("\x1b[1;2C", Key::Right),
        ("\x1b[1;3D", Key::Left),
        ("\x1b[Z", Key::ShiftTab),
        ("\x1b[3~", Key::Delete),
        // the Linux console
        ("\x1b[[A", Key::Function(1)),
        ("\x1b[[E", Key::Function(5)),
        ("\x1b[[F", Key::Unknown),
        ("\x1b[[", Key::Unknown),
        // kitty / CSI-u
        ("\x1b[27u", Key::Escape),
        ("\x1b[115;5u", Key::Ctrl('s')),
        ("\x1b[115:83;5:1u", Key::Ctrl('s')),
        // … in a layout without Latin letters: the key's place in the US one counts
        ("\x1b[1099::115;5u", Key::Ctrl('s')),
        ("\x1b[1099:1067:115;5:1u", Key::Ctrl('s')),
        ("\x1b[1099::115;69u", Key::Ctrl('s')), // Caps Lock
        ("\x1b[1099::115;3u", Key::Unknown),    // Alt
        ("\x1b[1099::115;1u", Key::Char('ы')),
        ("\x1b[1099;5u", Key::Unknown), // the terminal did not tell
        ("\x1b[1099::;5u", Key::Unknown),
        ("\x1b[111::115;5u", Key::Ctrl('o')), // Dvorak
        ("\x1b[9;2u", Key::ShiftTab),
        ("\x1b[9;5u", Key::Unknown), // Ctrl+Tab
        ("\x1b[13;2u", Key::Enter),
        ("\x1b[27;2u", Key::Escape),
        ("\x1b[32;2u", Key::Char(' ')),
        ("\x1b[127;2u", Key::Backspace),
        ("\x1b[57414;2u", Key::Enter),
        ("\x1b[127;66u", Key::Backspace), // Caps Lock
        ("\x1b[127;4u", Key::Unknown),    // Shift+Alt
        ("\x1b[97;2u", Key::Unknown),     // the letter without its Shift
        ("\x1b[u", Key::Unknown),
        ("\x1b[57414u", Key::Enter), // on the keypad
        ("\x1b[57417u", Key::Left),
        ("\x1b[57418;5u", Key::CtrlRight),
        ("\x1b[57419;2u", Key::ShiftUp),
        ("\x1b[57420;65u", Key::Down), // Caps Lock
        ("\x1b[57421u", Key::PageUp),
        ("\x1b[57422u", Key::PageDown),
        ("\x1b[57423u", Key::Home),
        ("\x1b[57424u", Key::End),
        ("\x1b[57425u", Key::Insert),
        ("\x1b[57426u", Key::Delete),
        ("\x1b[57430u", Key::Unknown), // a media key
        // … with Caps Lock (64) and Num Lock (128) on
        ("\x1b[27;129u", Key::Escape),
        ("\x1b[27;193u", Key::Escape),
        ("\x1b[115;133u", Key::Ctrl('s')),
        ("\x1b[115;69u", Key::Ctrl('s')),
        ("\x1b[115;131u", Key::Unknown), // Alt
        ("\x1b[1;130A", Key::ShiftUp),
        ("\x1b[1;129B", Key::Down),
        ("\x1b[1;133D", Key::CtrlLeft),
        ("\x1b[9;130u", Key::ShiftTab),
        // xterm modifyOtherKeys
        ("\x1b[27;5;51~", Key::Ctrl('3')),
        ("\x1b[27;5;83~", Key::Ctrl('s')),
        ("\x1b[27;1;27~", Key::Escape),
        ("\x1b[27;2;9~", Key::ShiftTab),
        ("\x1b[27;2;13~", Key::Enter),
        ("\x1b[27;2;27~", Key::Escape),
        ("\x1b[27;2;32~", Key::Char(' ')),
        ("\x1b[27;2;127~", Key::Backspace),
        // the keypad's Enter
        ("\x1bOM", Key::Enter),
        // Shift+Enter in macOS Terminal.app
        ("\x1b\r", Key::Enter),
    ] {
        assert_eq!(decode(bytes.as_bytes()), [key], "{bytes:?}");
    }
}

#[test]
fn tilde_sequences() {
    for (number, key) in [
        (1, Key::Home),
        (2, Key::Insert),
        (3, Key::Delete),
        (4, Key::End),
        (5, Key::PageUp),
        (6, Key::PageDown),
        (7, Key::Home),
        (8, Key::End),
        (11, Key::Function(1)),
        (12, Key::Function(2)),
        (13, Key::Function(3)),
        (14, Key::Function(4)),
        (15, Key::Function(5)),
        (17, Key::Function(6)),
        (18, Key::Function(7)),
        (19, Key::Function(8)),
        (20, Key::Function(9)),
        (21, Key::Function(10)),
        (23, Key::Function(11)),
        (24, Key::Function(12)),
        (99, Key::Unknown),
    ] {
        assert_eq!(map_csi_tilde(&number.to_string()), key, "{number}");
    }
}

#[test]
fn shift_matters_with_f8_only() {
    for (params, key) in [
        ("19;2", Key::ShiftF8),
        ("19;66", Key::ShiftF8), // with Caps Lock
        ("19;1", Key::Function(8)),
        ("19;65", Key::Function(8)),
        ("19;5", Key::Function(8)), // Ctrl
        ("18;2", Key::Function(7)),
    ] {
        assert_eq!(map_csi_tilde(params), key, "{params}");
    }
    let from_terminal_app = map_csi_tilde("29");
    assert_eq!(from_terminal_app == Key::ShiftF8, cfg!(target_os = "macos"));
}

#[test]
fn only_plain_ctrl_combinations_mean_anything() {
    assert_eq!(modified_key('a' as i32, 5), Key::Ctrl('a'));
    assert_eq!(modified_key('a' as i32, 3), Key::Unknown); // Alt
    assert_eq!(modified_key(0x44F, 5), Key::Unknown); // not ASCII
}

#[test]
fn unmodified_reports_are_ordinary_keys() {
    for (code, key) in [
        (27, Key::Escape),
        (13, Key::Enter),
        (9, Key::Tab),
        (127, Key::Backspace),
        (0x44F, Key::Char('я')),
        (0xD800, Key::Unknown),
        (5, Key::Unknown),
    ] {
        assert_eq!(plain_key(code), key, "{code}");
    }
}

#[test]
fn pending_input_is_polled_without_blocking() {
    let (reader, mut writer) = std::io::pipe().unwrap();
    let mut term = Terminal::new();
    term.input = reader.as_raw_fd();
    assert_eq!(term.read_key_if_ready(0), None);
    writer.write_all(b"x").unwrap();
    assert_eq!(term.read_key_if_ready(1000), Some(Key::Char('x')));
    // With the writer still open nothing follows these, so the decoder gives up.
    writer.write_all(b"\x1b").unwrap();
    assert_eq!(term.read_key(), Key::Escape);
    writer.write_all(b"\xD0").unwrap();
    assert_eq!(term.read_key(), Key::Unknown);
    writer.write_all(b"\x1bO").unwrap();
    assert_eq!(term.read_key(), Key::Unknown);
    writer.write_all(b"P").unwrap();
    assert_eq!(term.read_key(), Key::Char('P')); // not F1
}

#[test]
fn failed_read_reports_a_pending_resize_once() {
    let mut term = Terminal::new();
    term.input = -1;
    assert_eq!(term.read_key(), Key::Eof);
    handle_window_resize(libc::SIGWINCH);
    assert_eq!(term.read_key(), Key::Resize);
    assert_eq!(term.read_key(), Key::Eof);
}

#[test]
fn input_left_non_blocking_is_waited_for() {
    let (reader, mut writer) = std::io::pipe().unwrap();
    unsafe { libc::fcntl(reader.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    let mut term = Terminal::new();
    term.input = reader.as_raw_fd();
    let typing = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(20));
        writer.write_all(b"x").unwrap();
        writer
    });
    assert_eq!(term.read_key(), Key::Unknown); // returns once there is input
    assert_eq!(term.read_key(), Key::Char('x'));
    drop(typing.join().unwrap());
}

#[test]
fn output_left_non_blocking_is_waited_for() {
    let (mut reader, writer) = std::io::pipe().unwrap();
    unsafe { libc::fcntl(writer.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    let frame: Vec<u8> = (0..1_000_000).map(|i| (i % 251) as u8).collect(); // no pipe holds it
    let reading = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let mut shown = Vec::new();
        reader.read_to_end(&mut shown).unwrap();
        shown
    });
    write_to(writer.as_raw_fd(), &frame, -1);
    drop(writer);
    assert!(reading.join().unwrap() == frame);
}

#[test]
fn stuck_output_is_given_up_when_patience_runs_out() {
    let (reader, writer) = std::io::pipe().unwrap();
    unsafe { libc::fcntl(writer.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    write_to(writer.as_raw_fd(), &[0; 1_000_000], 1); // returns, though nobody reads
    drop(reader);
}

#[test]
fn cursor_is_addressed_by_row_then_column() {
    assert_eq!(move_cursor(3, 14), "\x1b[3;14H");
}

#[test]
fn pasted_text_is_one_key() {
    let (reader, mut writer) = std::io::pipe().unwrap();
    let mut term = Terminal::new();
    term.input = reader.as_raw_fd();
    writer
        .write_all("\x1b[200~ls\rя\x1b[A\x1b[201~x\x1b[201~\x1b[200~cut".as_bytes())
        .unwrap();
    drop(writer);
    assert_eq!(term.read_key(), Key::Paste);
    assert_eq!(term.take_paste(), "ls\rя\x1b[A");
    assert_eq!(term.take_paste(), "");
    assert_eq!(term.read_key(), Key::Char('x'));
    assert_eq!(term.read_key(), Key::Unknown); // an end without a start
    assert_eq!(term.read_key(), Key::Eof); // the end never came
}

#[test]
fn paste_arriving_in_pieces_is_waited_for() {
    let (reader, mut writer) = std::io::pipe().unwrap();
    unsafe { libc::fcntl(reader.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    let mut term = Terminal::new();
    term.input = reader.as_raw_fd();
    writer.write_all(b"\x1b[200~a").unwrap();
    let pasting = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(60));
        writer.write_all(b"b\x1b[201~").unwrap();
        writer
    });
    assert_eq!(term.read_key(), Key::Paste);
    assert_eq!(term.take_paste(), "ab");
    drop(pasting.join().unwrap());
}

#[test]
fn frame_is_taken_apart_by_rows() {
    let frame = format!(
        "{}\x1b[7mone\x1b[0m{}two{}над{}",
        move_cursor(1, 1),
        move_cursor(12, 1),
        move_cursor(1, 2),
        move_cursor(3, 1),
    );
    let rows = rows_of(&frame);
    assert_eq!(rows[&1], "\x1b[1;1H\x1b[7mone\x1b[0m\x1b[1;2Hнад");
    assert_eq!(rows[&12], "\x1b[12;1Htwo");
    assert_eq!(rows.keys().copied().collect::<Vec<_>>(), [1, 3, 12]);
}
