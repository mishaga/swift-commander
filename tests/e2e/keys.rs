//! Key presses as the bytes a terminal sends.

pub const TAB: &str = "\t";
pub const SHIFT_TAB: &str = "\x1b[Z";
pub const ENTER: &str = "\r";
pub const BACKSPACE: &str = "\x7f";
/// The kitty form: a bare ESC byte makes the app wait for more.
pub const ESC: &str = "\x1b[27u";
pub const UP: &str = "\x1b[A";
pub const DOWN: &str = "\x1b[B";
pub const RIGHT: &str = "\x1b[C";
pub const LEFT: &str = "\x1b[D";
pub const CTRL_RIGHT: &str = "\x1b[1;5C";
pub const CTRL_LEFT: &str = "\x1b[1;5D";
pub const SHIFT_UP: &str = "\x1b[1;2A";
pub const SHIFT_DOWN: &str = "\x1b[1;2B";
pub const HOME: &str = "\x1b[H";
pub const END: &str = "\x1b[F";
pub const PAGE_UP: &str = "\x1b[5~";
pub const PAGE_DOWN: &str = "\x1b[6~";
pub const INSERT: &str = "\x1b[2~";
pub const DELETE: &str = "\x1b[3~";
pub const F1: &str = "\x1bOP";
pub const F2: &str = "\x1bOQ";
pub const F3: &str = "\x1bOR";
pub const F4: &str = "\x1bOS";
pub const F5: &str = "\x1b[15~";
pub const F6: &str = "\x1b[17~";
pub const F7: &str = "\x1b[18~";
pub const F8: &str = "\x1b[19~";
#[cfg(target_os = "macos")] // only the tests of the Trash press it
pub const SHIFT_F8: &str = "\x1b[19;2~";
pub const F9: &str = "\x1b[20~";
pub const F10: &str = "\x1b[21~";
pub const F12: &str = "\x1b[24~";

/// Text pasted into the terminal, line breaks turned into Enter as terminals do.
pub fn pasted(text: &str) -> String {
    format!("\x1b[200~{}\x1b[201~", text.replace('\n', "\r"))
}

/// Ctrl plus a letter or digit, in the xterm modifyOtherKeys form.
pub fn ctrl(ch: char) -> String {
    format!("\x1b[27;5;{}~", ch as u32)
}
