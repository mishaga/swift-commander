//! Low-level terminal handling: raw mode, key decoding, size queries and ANSI
//! escape-sequence helpers. Works on both macOS and Linux.
//!
//! No colours are ever emitted from here — only text attributes (reverse /
//! bold / underline). This way the terminal keeps the user's own colour scheme
//! (e.g. black background, grey text).

use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::stop_signals;

/// A key event read from the terminal in raw mode.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Tab,
    ShiftTab,
    Enter,
    Backspace,
    /// The forward one (`Fn+Backspace` on a Mac keyboard).
    Delete,
    Escape,
    Up,
    Down,
    /// Shift+↑ / Shift+↓ — extend the panel selection while moving.
    ShiftUp,
    ShiftDown,
    Left,
    Right,
    /// Ctrl+← / Ctrl+→ — move by a word in a text field.
    CtrlLeft,
    CtrlRight,
    PageUp,
    PageDown,
    Home,
    End,
    Insert,
    /// F1…F12.
    Function(u8),
    /// Shift+F8. Shift with any other function key is that key alone.
    ShiftF8,
    /// A typed character (ASCII or full Unicode).
    Char(char),
    /// Ctrl+letter or Ctrl+digit, e.g. `Ctrl('s')`, `Ctrl('1')`.
    Ctrl(char),
    /// Text was pasted; `Terminal::take_paste` hands it over.
    Paste,
    /// Terminal window resized (SIGWINCH).
    Resize,
    /// stdin closed.
    Eof,
    Unknown,
}

/// Set by the SIGWINCH handler when the terminal is resized; consumed on the
/// main thread. An atomic is the only thing safe to write from a handler.
static TERMINAL_RESIZED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_window_resize(_signal: libc::c_int) {
    TERMINAL_RESIZED.store(true, Ordering::SeqCst);
}

/// The terminal's settings as the shell left them, read once at startup: whatever
/// a program we ran did to them is not what the user should get back. A static,
/// because a signal handler needs it; reading a `OnceLock` is safe in one.
static ORIGINAL: OnceLock<libc::termios> = OnceLock::new();

/// Whether the terminal is ours now — not given back, nor lent to a program.
static TAKEN: AtomicBool = AtomicBool::new(false);

/// Safe to call from a signal handler.
pub fn is_taken() -> bool {
    TAKEN.load(Ordering::SeqCst)
}

const DISABLE_ENHANCED_KEYS: &str = "\x1b[<u\x1b[>4;0m";
const DISABLE_BRACKETED_PASTE: &str = "\x1b[?2004l";
/// What the terminal sends after pasted text, which starts with `CSI 200 ~`.
const PASTE_END: &[u8] = b"\x1b[201~";
const SHOW_CURSOR: &str = "\x1b[?25h";
const LEAVE_ALT_SCREEN: &str = "\x1b[?1049l";

/// Give the terminal back in one go when the app is about to die. Called from a
/// signal handler, so it must stay async-signal-safe: no allocation, no locks.
pub fn emergency_restore() {
    if !TAKEN.swap(false, Ordering::SeqCst) {
        return;
    }
    for sequence in [
        DISABLE_BRACKETED_PASTE,
        DISABLE_ENHANCED_KEYS,
        SHOW_CURSOR,
        LEAVE_ALT_SCREEN,
    ] {
        // Not for as long as it takes: a stuck terminal must not keep us from dying.
        write_to(libc::STDOUT_FILENO, sequence.as_bytes(), 100);
    }
    if let Some(original) = ORIGINAL.get() {
        // Not TCSAFLUSH: it waits for the output to drain, possibly forever.
        unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, original) };
    }
}

/// Does nothing; see `Terminal::ignore_interrupts`.
extern "C" fn handle_interrupt(_signal: libc::c_int) {}

/// Escape sequence that parks the cursor at `row`, `col` (both 1-based).
///
/// A free function rather than a method: it depends on nothing the terminal
/// owns, and the render code calls it while other parts of the app are already
/// borrowed.
pub fn move_cursor(row: usize, col: usize) -> String {
    format!("\x1b[{row};{col}H")
}

/// Write a string straight to the terminal, bypassing any buffering, so a frame
/// reaches the screen as one uninterrupted burst.
fn write_out(s: &str) {
    write_to(libc::STDOUT_FILENO, s.as_bytes(), -1);
}

/// Write all of `bytes`, giving up only if the terminal is gone or, when it is
/// non-blocking, takes nothing for `patience_ms` (-1 = wait for as long as it takes).
/// Async-signal-safe, as `emergency_restore` needs it.
fn write_to(output: libc::c_int, bytes: &[u8], patience_ms: libc::c_int) {
    let mut rest = bytes;
    while !rest.is_empty() {
        // SAFETY: the pointer and the length are those of a valid slice.
        let n = unsafe { libc::write(output, rest.as_ptr().cast(), rest.len()) };
        if n > 0 {
            rest = &rest[n as usize..];
            continue;
        }
        match std::io::Error::last_os_error().raw_os_error() {
            // A signal landed mid-write.
            Some(libc::EINTR) if n < 0 => {}
            // A program we ran left the terminal non-blocking, and it is not keeping up.
            // Dropping the rest would leave a part of the frame on the screen.
            Some(libc::EAGAIN) if n < 0 => {
                let mut pfd = libc::pollfd {
                    fd: output,
                    events: libc::POLLOUT,
                    revents: 0,
                };
                // SAFETY: one valid pollfd. An interrupted wait (-1) just starts again.
                if unsafe { libc::poll(&mut pfd, 1, patience_ms) } == 0 {
                    return;
                }
            }
            // The terminal is gone and there is nothing useful to do.
            _ => return,
        }
    }
}

pub struct Terminal {
    /// Descriptor keys are read from: standard input, except in tests.
    input: libc::c_int,
    /// Text of the last `Key::Paste`, until it is taken.
    pasted: RefCell<String>,
    pub rows: usize,
    pub cols: usize,
}

impl Terminal {
    pub fn new() -> Self {
        Terminal {
            input: libc::STDIN_FILENO,
            pasted: RefCell::new(String::new()),
            rows: 24,
            cols: 80,
        }
    }

    // MARK: - Raw mode

    /// A no-op when standard input is not a terminal.
    pub fn enable_raw_mode(&self) {
        unsafe {
            if ORIGINAL.get().is_none() {
                let mut state: libc::termios = std::mem::zeroed();
                if libc::tcgetattr(libc::STDIN_FILENO, &mut state) == 0 {
                    let _ = ORIGINAL.set(state);
                }
            }
            TAKEN.store(true, Ordering::SeqCst);
            let Some(mut raw) = ORIGINAL.get().copied() else {
                return;
            };
            raw.c_lflag &= !(libc::ECHO | libc::ICANON | libc::ISIG | libc::IEXTEN);
            raw.c_iflag &= !(libc::IXON | libc::ICRNL | libc::BRKINT | libc::INPCK | libc::ISTRIP);
            raw.c_oflag &= !libc::OPOST;
            raw.c_cflag |= libc::CS8;
            raw.c_cc[libc::VMIN] = 1; // block until at least one byte
            raw.c_cc[libc::VTIME] = 0; // no inter-byte timeout
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &raw);
        }
    }

    pub fn disable_raw_mode(&self) {
        if let Some(original) = ORIGINAL.get() {
            unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, original) };
        }
        TAKEN.store(false, Ordering::SeqCst);
    }

    /// Undo what a program did to the modes of the terminal while it had it. Unlike
    /// `disable_raw_mode` this keeps what has been typed meanwhile.
    pub fn restore_modes(&self) {
        if let Some(original) = ORIGINAL.get() {
            unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSADRAIN, original) };
        }
    }

    // MARK: - Resize (SIGWINCH)

    /// Start reacting to terminal resizes. A resize then either interrupts a
    /// blocking `read_key` (which returns `Key::Resize`) or is reported by
    /// `consume_resize()` for resizes that land between reads.
    pub fn observe_resize(&self) {
        // Install via sigaction without SA_RESTART so SIGWINCH interrupts a
        // blocking read()/poll() with EINTR (rather than transparently
        // restarting it), letting read_key() report the resize promptly.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handle_window_resize as *const () as usize;
            libc::sigemptyset(&mut action.sa_mask);
            action.sa_flags = 0;
            libc::sigaction(libc::SIGWINCH, &action, std::ptr::null_mut());
        }
    }

    pub fn stop_observing_resize(&self) {
        unsafe {
            libc::signal(libc::SIGWINCH, libc::SIG_DFL);
        }
    }

    /// Returns true once if a resize happened since the last call.
    pub fn consume_resize(&self) -> bool {
        TERMINAL_RESIZED.swap(false, Ordering::SeqCst)
    }

    // MARK: - Screen lifecycle

    pub fn enter_alt_screen(&self) {
        write_out("\x1b[?1049h");
    }

    pub fn leave_alt_screen(&self) {
        write_out(LEAVE_ALT_SCREEN);
    }

    pub fn hide_cursor(&self) {
        write_out("\x1b[?25l");
    }

    pub fn show_cursor(&self) {
        write_out(SHOW_CURSOR);
    }

    /// Ask the terminal to report key combos that have no classic byte encoding
    /// (Ctrl+1, Ctrl+3, …): the kitty keyboard protocol (flag 1, "disambiguate
    /// escape codes", and flag 4, "report alternate keys", without which Ctrl+S in a
    /// Russian layout is only Ctrl+ы) and xterm's modifyOtherKeys. Each terminal honours the
    /// scheme it knows and ignores the other; `read_key()` decodes both
    /// resulting formats (`CSI code;mods u` and `CSI 27;mods;code ~`). Terminals
    /// that support neither (e.g. macOS Terminal.app) still deliver the classic
    /// control bytes, which cover Ctrl+letters and Ctrl+2/4/5/6/7.
    ///
    /// modifyOtherKeys is requested at level **2**, not 1, and the difference is
    /// the whole reason Ctrl+3 works. Level 1 only reports combos that have no
    /// legacy encoding — so Ctrl+1 arrives as an escape sequence, but Ctrl+3
    /// keeps its legacy byte, which is `0x1B`: the very same byte the Escape key
    /// sends, making the two impossible to tell apart. Level 2 reports modified
    /// keys as escape sequences even when a legacy code exists, so Ctrl+3 comes
    /// through as `CSI 27;5;51 ~`. Ctrl+letters and Ctrl+2/4/5/6 then also
    /// arrive as sequences rather than control bytes; `read_key()` handles both,
    /// so nothing else changes.
    pub fn enable_enhanced_keys(&self) {
        write_out("\x1b[>5u\x1b[>4;2m");
    }

    /// Undo `enable_enhanced_keys()` (pop the kitty flags, reset
    /// modifyOtherKeys) so the shell gets the terminal back in its default
    /// keyboard mode.
    pub fn disable_enhanced_keys(&self) {
        write_out(DISABLE_ENHANCED_KEYS);
    }

    /// Ask the terminal to mark pasted text, so that it can be told from typing:
    /// otherwise every line break in it would act as Enter and run a command.
    pub fn enable_bracketed_paste(&self) {
        write_out("\x1b[?2004h");
    }

    pub fn disable_bracketed_paste(&self) {
        write_out(DISABLE_BRACKETED_PASTE);
    }

    /// Hand the terminal to an external full-screen program (e.g. a file
    /// editor): restore cooked mode and the main screen and stop intercepting
    /// resizes, so the program has full control. Pair with `resume()`.
    pub fn suspend(&self) {
        self.ignore_interrupts();
        self.stop_observing_resize();
        self.disable_bracketed_paste();
        self.disable_enhanced_keys();
        self.show_cursor();
        self.leave_alt_screen();
        self.disable_raw_mode();
    }

    /// Retake the terminal after `suspend()`: raw mode, alt screen, hidden
    /// cursor and resize handling, as during normal operation. The caller then
    /// repaints.
    pub fn resume(&mut self) {
        self.enable_raw_mode();
        self.enter_alt_screen();
        self.hide_cursor();
        self.enable_enhanced_keys();
        self.enable_bracketed_paste();
        self.observe_resize();
        self.stop_ignoring_interrupts();
    }

    /// Survive Ctrl+C and Ctrl+\ while another program has the terminal. It
    /// shares our process group, so the keys that stop it signal us as well. An
    /// empty handler rather than `SIG_IGN`: a handler is reset in the program
    /// being launched, while `SIG_IGN` would be inherited by it.
    fn ignore_interrupts(&self) {
        unsafe {
            for signal in [libc::SIGINT, libc::SIGQUIT] {
                libc::signal(signal, handle_interrupt as *const () as usize);
            }
        }
    }

    fn stop_ignoring_interrupts(&self) {
        stop_signals::observe();
    }

    pub fn update_size(&mut self) {
        let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
        let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ as _, &mut ws) };
        if ok == 0 && ws.ws_row > 0 && ws.ws_col > 0 {
            self.rows = ws.ws_row as usize;
            self.cols = ws.ws_col as usize;
        }
    }

    // MARK: - Output

    /// Write a full pre-built frame in one shot to minimise flicker.
    pub fn present(&self, frame: &str) {
        let mut out = String::with_capacity(frame.len() + 4);
        out.push_str("\x1b[0m");
        out.push_str(frame);
        write_out(&out);
    }

    /// Write arbitrary text to the terminal (used for the banner and footer
    /// around an interactive command, once the TUI has been suspended).
    pub fn write(&self, s: &str) {
        write_out(s);
    }

    // MARK: - Input

    fn read_byte(&self) -> Option<u8> {
        let mut b: u8 = 0;
        let n = unsafe { libc::read(self.input, &mut b as *mut u8 as *mut libc::c_void, 1) };
        if n == 1 { Some(b) } else { None }
    }

    /// True if there is input pending within `timeout_ms` milliseconds.
    fn input_ready(&self, timeout_ms: i32) -> bool {
        let mut pfd = libc::pollfd {
            fd: self.input,
            events: libc::POLLIN,
            revents: 0,
        };
        let n = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        n > 0 && (pfd.revents & libc::POLLIN) != 0
    }

    /// Read a key only if one arrives within `timeout_ms`, else `None`. Used to
    /// poll for a cancel key during a long operation without blocking it.
    pub fn read_key_if_ready(&self, timeout_ms: i32) -> Option<Key> {
        if self.input_ready(timeout_ms) {
            Some(self.read_key())
        } else {
            None
        }
    }

    /// Read and decode a single key press (blocking).
    pub fn read_key(&self) -> Key {
        let mut b: u8 = 0;
        let n = unsafe { libc::read(self.input, &mut b as *mut u8 as *mut libc::c_void, 1) };
        if n == 0 {
            return Key::Eof; // stdin closed
        }
        if n < 0 {
            let error = std::io::Error::last_os_error().raw_os_error();
            if self.consume_resize() {
                return Key::Resize;
            }
            return match error {
                Some(libc::EINTR) => Key::Unknown,
                // A program we ran left the input non-blocking.
                Some(libc::EAGAIN) => {
                    self.input_ready(-1);
                    Key::Unknown
                }
                // The terminal is gone (EIO on Linux); trying again would spin.
                _ => Key::Eof,
            };
        }
        match b {
            0x00 => Key::Ctrl('2'), // NUL: Ctrl-2 (also Ctrl-Space) classically
            0x09 => Key::Tab,
            0x0A | 0x0D => Key::Enter,
            0x7F => Key::Backspace, // DEL — what modern terminals send for Backspace
            0x1B => self.read_escape_sequence(),
            0x01..=0x1A => {
                // Classic control letters: Ctrl-A … Ctrl-Z (Tab/Enter caught
                // above). 0x08 lands here as Ctrl('h'); terminals whose
                // Backspace sends 0x08 instead of DEL are covered by TextField
                // treating Ctrl-H as erase.
                Key::Ctrl((0x60 + b) as char)
            }
            0x1C..=0x1F => {
                // FS/GS/RS/US: what most terminals send for Ctrl-4 … Ctrl-7.
                Key::Ctrl((b + 0x18) as char)
            }
            _ => self.decode_text(b),
        }
    }

    /// Decode a typed character from `first` plus any UTF-8 continuation bytes,
    /// so input in any language (Cyrillic, CJK, Arabic, …) becomes one key.
    fn decode_text(&self, first: u8) -> Key {
        if first < 0x80 {
            // Printable ASCII becomes a character; other control bytes are ignored.
            return if first >= 0x20 {
                Key::Char(first as char)
            } else {
                Key::Unknown
            };
        }
        // Multi-byte UTF-8: the lead byte encodes how many bytes follow.
        let extra = if first & 0xE0 == 0xC0 {
            1
        } else if first & 0xF0 == 0xE0 {
            2
        } else if first & 0xF8 == 0xF0 {
            3
        } else {
            return Key::Unknown; // stray continuation or invalid lead byte
        };

        let mut bytes = vec![first];
        for _ in 0..extra {
            // Continuation bytes arrive together with the lead byte; bail if not.
            if !self.input_ready(50) {
                return Key::Unknown;
            }
            match self.read_byte() {
                Some(cont) if cont & 0xC0 == 0x80 => bytes.push(cont),
                _ => return Key::Unknown,
            }
        }
        match std::str::from_utf8(&bytes)
            .ok()
            .and_then(|s| s.chars().next())
        {
            Some(ch) => Key::Char(ch),
            None => Key::Unknown,
        }
    }

    /// Collect pasted text up to its end marker. There is no timeout: giving up
    /// early would turn the rest of the text into key presses.
    fn read_paste(&self) -> Key {
        let mut bytes: Vec<u8> = Vec::new();
        while !bytes.ends_with(PASTE_END) {
            let mut b: u8 = 0;
            let n = unsafe { libc::read(self.input, &mut b as *mut u8 as *mut libc::c_void, 1) };
            if n == 1 {
                bytes.push(b);
                continue;
            }
            match std::io::Error::last_os_error().raw_os_error() {
                // A resize; its flag stays set for the run loop.
                Some(libc::EINTR) if n < 0 && !stop_signals::is_pending() => {}
                Some(libc::EAGAIN) if n < 0 => {
                    self.input_ready(-1);
                }
                _ => return Key::Eof,
            }
        }
        bytes.truncate(bytes.len() - PASTE_END.len());
        self.pasted
            .replace(String::from_utf8_lossy(&bytes).into_owned());
        Key::Paste
    }

    /// The text of the `Key::Paste` just read.
    pub fn take_paste(&self) -> String {
        self.pasted.take()
    }

    fn read_escape_sequence(&self) -> Key {
        // Some terminals put an ESC of its own in front of a sequence for Alt, which
        // is ignored with these keys; a repeated Esc looks the same.
        let b1 = loop {
            // A lone ESC with nothing following.
            if !self.input_ready(30) {
                return Key::Escape;
            }
            match self.read_byte() {
                None => return Key::Escape,
                Some(0x1B) => {}
                Some(byte) => break byte,
            }
        };

        if b1 == 0x4F {
            // SS3: many terminals (incl. macOS Terminal, iTerm2, xterm) send
            // F1-F4 as ESC O P/Q/R/S rather than CSI.
            // With nothing after it this is Alt+Shift+O. Waiting for more would eat
            // the next key, and hold up a task that only looks for a cancel key.
            let next = self.input_ready(30).then(|| self.read_byte()).flatten();
            let Some(b2) = next else {
                return Key::Unknown;
            };
            return match b2 {
                0x41 => Key::Up,
                0x42 => Key::Down,
                0x43 => Key::Right,
                0x44 => Key::Left,
                0x48 => Key::Home,
                0x46 => Key::End,
                0x4D => Key::Enter, // the keypad's
                0x50..=0x53 => Key::Function(b2 - 0x4F),
                _ => Key::Unknown,
            };
        }
        if b1 == 0x0D {
            // Shift+Enter in macOS Terminal.app. Elsewhere it is Alt+Enter, which
            // cannot be told from it and may as well be Enter.
            return Key::Enter;
        }
        if b1 != 0x5B {
            // Not CSI but Alt with a key, which means nothing to us. Taking it for
            // Esc would close a dialog with all that is typed in it. The character
            // may have more bytes.
            self.decode_text(b1);
            return Key::Unknown;
        }

        // CSI: parameter bytes (digits, ';', ':', …) followed by one final byte.
        let mut params = String::new();
        let mut final_byte: u8 = 0;
        while self.input_ready(30) {
            let Some(nb) = self.read_byte() else { break };
            if (0x30..=0x3F).contains(&nb) {
                params.push(nb as char);
            } else {
                final_byte = nb;
                break;
            }
        }

        // A modified arrow arrives as `CSI 1;m A/B` (xterm and kitty alike,
        // `m` = 1 + Shift 1 / Alt 2 / Ctrl 4). Only two mean anything to us:
        // Shift+↑/↓ extends the panel selection, Ctrl+←/→ moves by a word.
        let mods = csi_numbers(&params)
            .get(1)
            .map_or(1, |&mods| without_locks(mods));
        let shifted = mods == 2;
        let with_ctrl = mods == 5;
        match final_byte {
            0x41 if shifted => Key::ShiftUp,
            0x42 if shifted => Key::ShiftDown,
            0x41 => Key::Up,
            0x42 => Key::Down,
            0x43 if with_ctrl => Key::CtrlRight,
            0x44 if with_ctrl => Key::CtrlLeft,
            0x43 => Key::Right,
            0x44 => Key::Left,
            0x48 => Key::Home,
            0x46 => Key::End,
            0x5A => Key::ShiftTab, // 'Z', the classic back-tab
            0x50..=0x53 => Key::Function(final_byte - 0x4F), // CSI 1;n P..S = F1-F4
            0x7E if params == "200" => self.read_paste(),
            0x7E => map_csi_tilde(&params), // '~'
            0x75 => map_csi_u(&params),     // 'u' (kitty / CSI-u)
            _ => Key::Unknown,
        }
    }
}

/// Numbers in a CSI parameter string: "27;5;49" → [27, 5, 49]. Kitty may attach
/// sub-parameters with ':' (e.g. shifted key, event type) — only the leading
/// number of each field is taken here; see also `base_layout_code`.
fn csi_numbers(params: &str) -> Vec<i32> {
    params
        .split(';')
        .map(|field| {
            field
                .split(':')
                .next()
                .unwrap_or("")
                .parse::<i32>()
                .unwrap_or(0)
        })
        .collect()
}

/// A `CSI … ~` sequence: legacy navigation/function keys by their first number,
/// plus xterm's modifyOtherKeys report `CSI 27;mods;code ~` for combos with no
/// classic encoding (this is how Ctrl+1 / Ctrl+3 arrive).
fn map_csi_tilde(params: &str) -> Key {
    let nums = csi_numbers(params);
    if nums.len() >= 3 && nums[0] == 27 {
        return modified_key(nums[2], nums[1]);
    }
    match nums.first().copied() {
        Some(1) => Key::Home,
        Some(2) => Key::Insert,
        Some(3) => Key::Delete,
        Some(4) => Key::End,
        Some(5) => Key::PageUp,
        Some(6) => Key::PageDown,
        Some(11) => Key::Function(1),
        Some(12) => Key::Function(2),
        Some(13) => Key::Function(3),
        Some(14) => Key::Function(4),
        Some(15) => Key::Function(5),
        Some(17) => Key::Function(6),
        Some(18) => Key::Function(7),
        Some(19) if nums.get(1).is_some_and(|&mods| without_locks(mods) == 2) => Key::ShiftF8,
        Some(19) => Key::Function(8),
        Some(20) => Key::Function(9),
        Some(21) => Key::Function(10),
        Some(23) => Key::Function(11),
        Some(24) => Key::Function(12),
        // What macOS Terminal.app sends for Shift+F8. In other terminals it is F16, or
        // even Shift+F6 (rxvt).
        Some(29) if cfg!(target_os = "macos") => Key::ShiftF8,
        _ => Key::Unknown,
    }
}

/// A `CSI code;mods u` sequence (kitty keyboard protocol / xterm CSI-u). With
/// the "disambiguate" flag on, the terminal reports Esc and every Ctrl combo
/// this way instead of as raw control bytes.
fn map_csi_u(params: &str) -> Key {
    let nums = csi_numbers(params);
    let Some(&code) = nums.first() else {
        return Key::Unknown;
    };
    let mods = if nums.len() > 1 { nums[1] } else { 1 };
    // Without a modifier the key is typed text, which has to stay as it is.
    if without_locks(mods) != 1
        && code > 0x7F
        && let Some(base) = base_layout_code(params)
    {
        return modified_key(base, mods);
    }
    modified_key(code, mods)
}

/// What the key pressed stands for in the US layout, which kitty reports third in
/// the first field (`CSI 1099::115;5u` is Ctrl+ы, on the key of S). Meant for
/// layouts without Latin letters only: in Dvorak or AZERTY a shortcut is the letter
/// the user sees, not the one in its place on a US keyboard.
fn base_layout_code(params: &str) -> Option<i32> {
    params.split(';').next()?.split(':').nth(2)?.parse().ok()
}

/// `mods` without Caps Lock (64) and Num Lock (128), which the kitty protocol
/// reports along with the modifiers held: they must not turn Esc or Ctrl+S into
/// another key.
fn without_locks(mods: i32) -> i32 {
    ((mods - 1).max(0) & !(64 | 128)) + 1
}

/// A key `code` (Unicode codepoint) reported with a modifier bitmask
/// (`mods` = 1 + Shift 1 / Alt 2 / Ctrl 4): only plain Ctrl combos on printable
/// ASCII, Shift+Tab and the keys Shift does not change are meaningful to us;
/// everything else is ignored.
fn modified_key(code: i32, mods: i32) -> Key {
    let mods = without_locks(mods);
    if mods == 1 {
        return plain_key(code);
    }
    if mods == 2 {
        return match code {
            9 => Key::ShiftTab,
            // Enter (the keypad's too), Esc, Space and Backspace: Shift is often still
            // held from the letter before. Not the letters themselves: kitty reports
            // their code without Shift, so Shift+A would type a small one.
            13 | 27 | 32 | 127 | 57414 => plain_key(code),
            _ => Key::Unknown,
        };
    }
    if mods != 5 || !(0x20..=0x7E).contains(&code) {
        return Key::Unknown;
    }
    let lower = if (0x41..=0x5A).contains(&code) {
        code + 0x20
    } else {
        code
    };
    Key::Ctrl(lower as u8 as char)
}

/// A key reported through one of the escape formats with **no** modifier held.
///
/// Both schemes are asked only to disambiguate modified keys, so in practice
/// this covers Esc (the one key the kitty protocol always reports this way).
/// Typed characters are mapped too, so that a terminal reporting more
/// aggressively than requested — or one left in a louder mode by a program that
/// exited without restoring it — still delivers usable input instead of
/// swallowing every keystroke.
fn plain_key(code: i32) -> Key {
    match code {
        27 => Key::Escape,
        13 => Key::Enter,
        9 => Key::Tab,
        127 => Key::Backspace,
        57414 => Key::Enter, // the keypad's
        // Other keys without a character (kitty numbers them from the Private
        // Use Area): media keys, the keypad's navigation, …
        0xE000..=0xF8FF => Key::Unknown,
        c if c >= 0x20 && c != 0x7F => match char::from_u32(c as u32) {
            Some(ch) => Key::Char(ch),
            None => Key::Unknown,
        },
        _ => Key::Unknown,
    }
}

#[cfg(test)]
mod tests;
