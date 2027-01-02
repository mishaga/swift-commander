//! A terminal emulator with just enough in it for what the app emits.
//!
//! It also enforces the rules the app's rendering relies on. Nothing ever clears the screen, so
//! a whole frame has to repaint every cell and stay inside it, and one with changes only has
//! to repaint the rows it touches. And a whole frame that is drawn because of a SIGWINCH must
//! not change anything: if it does, the frames before it have left something out.

use crate::grid::{Cell, Grid, Style};

/// How a frame that repaints everything starts, and one with changes only
/// (`Terminal::present`).
const WHOLE_FRAME: &[u8] = b"\x1b[0m\x1b[?25l";
const PARTIAL_FRAME: &[u8] = b"\x1b[0m\x1b[1;1H";

pub struct Screen {
    /// The screen as it was when the last finished frame was complete.
    pub shown: Grid,
    /// Frames started so far; all but the last are known to be complete.
    pub frames: usize,
    /// Everything received, escape sequences included.
    pub raw: Vec<u8>,
    grid: Grid,
    /// Frames up to this one may have been laid out for another size.
    resized_at: usize,
    /// Whether the frame being received is a whole one.
    is_whole: bool,
    /// Whole frames up to this one may bring changes.
    pub changing_until: usize,
    row: usize,
    col: usize,
    style: Style,
    /// Off while the app has handed the terminal over: what is written then goes
    /// to the main screen, which is not modelled.
    alternate: bool,
    pending: Vec<u8>,
}

impl Screen {
    pub fn new(rows: usize, cols: usize) -> Screen {
        Screen {
            shown: Grid::new(rows, cols),
            frames: 0,
            raw: Vec::new(),
            grid: Grid::new(rows, cols),
            resized_at: 0,
            is_whole: false,
            changing_until: 1,
            row: 0,
            col: 0,
            style: Style::default(),
            alternate: false,
            pending: Vec::new(),
        }
    }

    pub fn resize(&mut self, rows: usize, cols: usize) {
        self.grid = Grid::new(rows, cols);
        self.resized_at = self.frames + 1;
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.raw.extend_from_slice(bytes);
        self.pending.extend_from_slice(bytes);
        let pending = std::mem::take(&mut self.pending);
        let mut at = 0;
        while let Some(length) = token(&pending[at..]) {
            let rest = &pending[at..];
            if rest.starts_with(WHOLE_FRAME) {
                self.start_frame(true);
            } else if rest.starts_with(PARTIAL_FRAME) {
                self.start_frame(false);
            }
            self.apply(&rest[..length]);
            at += length;
        }
        self.pending = pending[at..].to_vec();
    }

    /// Write `text` over the screen, as another program may.
    pub fn scribble(&mut self, text: &str) {
        for grid in [&mut self.grid, &mut self.shown] {
            for (cell, ch) in grid.cells[3].iter_mut().zip(text.chars()) {
                cell.ch = ch;
            }
        }
    }

    fn start_frame(&mut self, is_whole: bool) {
        if self.frames > self.resized_at {
            self.check_repainted();
            if self.is_whole && self.frames > self.changing_until.max(self.resized_at + 1) {
                self.check_unchanged();
            }
        }
        self.shown = self.grid.clone();
        self.frames += 1;
        self.is_whole = is_whole;
    }

    /// The frame just received has repainted what `shown` has from those before it.
    fn check_unchanged(&self) {
        for (r, (old, new)) in self.shown.cells.iter().zip(&self.grid.cells).enumerate() {
            let differs = |(a, b): (&Cell, &Cell)| (a.ch, a.style) != (b.ch, b.style);
            if let Some(c) = old.iter().zip(new).position(differs) {
                panic!(
                    "cell {r}:{c} was out of date before frame {}:\n{}\n\nnow:\n{}",
                    self.frames,
                    self.shown.text(),
                    self.grid.text()
                );
            }
        }
    }

    fn check_repainted(&self) {
        if self.grid.contains("Terminal too small") {
            return;
        }
        for (r, row) in self.grid.cells.iter().enumerate() {
            let is_touched = row.iter().any(|cell| cell.frame == self.frames);
            if !self.is_whole && !is_touched {
                continue;
            }
            if let Some(c) = row.iter().position(|cell| cell.frame != self.frames) {
                panic!(
                    "frame {} left cell {r}:{c} unpainted:\n{}",
                    self.frames,
                    self.grid.text()
                );
            }
        }
    }

    fn apply(&mut self, token: &[u8]) {
        match token {
            b"\n" => self.row = (self.row + 1).min(self.grid.rows - 1),
            b"\r" => self.col = 0,
            [0x1b, b'[', params @ .., last] => {
                self.control(std::str::from_utf8(params).unwrap(), *last)
            }
            [0x1b, ..] => {}                                           // broken off
            _ => self.print(std::str::from_utf8(token).unwrap_or("")), // or half a character
        }
    }

    fn control(&mut self, params: &str, last: u8) {
        if params.starts_with(['?', '>', '<']) {
            if params == "?1049" {
                self.alternate = last == b'h';
                self.changing_until = self.changing_until.max(self.frames + 1);
            }
            return; // other modes change nothing visible
        }
        let numbers: Vec<usize> = params.split(';').map(|n| n.parse().unwrap_or(0)).collect();
        match last {
            b'H' => (self.row, self.col) = (numbers[0] - 1, numbers[1] - 1),
            b'm' => match numbers[0] {
                0 => self.style = Style::default(),
                1 => self.style.bold = true,
                4 => self.style.underline = true,
                7 => self.style.reverse = true,
                colour => self.style.colour = colour as u8,
            },
            _ => {}
        }
    }

    fn print(&mut self, text: &str) {
        if !self.alternate {
            return;
        }
        let settled = self.frames > self.resized_at;
        for ch in text.chars() {
            let width = char_width(ch);
            if width == 0 {
                // It goes onto the character before it. A cell holds only one,
                // so that is all there is to check.
                assert!(self.col > 0, "{ch:?} has nothing to sit on");
                continue;
            }
            if width == 2 {
                self.put(WIDE_REST, settled, 1);
            }
            self.put(ch, settled, 0);
            self.col += width;
        }
    }

    fn put(&mut self, ch: char, settled: bool, offset: usize) {
        {
            let col = self.col + offset;
            let cell = self
                .grid
                .cells
                .get_mut(self.row)
                .and_then(|row| row.get_mut(col));
            match cell {
                Some(cell) => {
                    cell.ch = ch;
                    cell.style = self.style;
                    cell.frame = self.frames;
                }
                None if settled => panic!("{ch:?} printed at {}:{col}", self.row),
                None => {}
            }
        }
    }
}

/// What the second cell of a wide character holds.
pub const WIDE_REST: char = '\0';

/// Columns a character takes, as far as the tests go.
fn char_width(ch: char) -> usize {
    match ch {
        '\u{300}'..='\u{36F}' => 0,
        '\u{1100}'..='\u{115F}' | '\u{2E80}'..='\u{A4CF}' | '\u{AC00}'..='\u{D7A3}' => 2,
        '\u{FF01}'..='\u{FF60}' | '\u{1F300}'..='\u{1FAFF}' => 2,
        _ => 1,
    }
}

/// Length of the first complete token of `bytes` (an escape sequence or one
/// character), or `None` if more bytes are needed to tell. A reset is held back
/// until what follows it shows whether it starts a frame.
fn token(bytes: &[u8]) -> Option<usize> {
    let may_start = |start: &[u8]| bytes.len() < start.len() && start.starts_with(bytes);
    if may_start(WHOLE_FRAME) || may_start(PARTIAL_FRAME) {
        return None;
    }
    let length = match bytes[0] {
        0x1b if bytes.get(1) == Some(&0x1b) => 1,
        0x1b => {
            let rest = bytes.get(2..)?;
            let ends = |b: &u8| (0x40..0x7f).contains(b) || *b == 0x1b;
            let end = rest.iter().position(ends)?;
            // Another escape breaks an unfinished sequence off: the app was
            // killed in the middle of writing it.
            end + if rest[end] == 0x1b { 2 } else { 3 }
        }
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    };
    // The same may happen to a character.
    let broken_off = bytes
        .iter()
        .skip(1)
        .take(length - 1)
        .position(|&b| b == 0x1b);
    let length = match broken_off {
        Some(at) if bytes[0] != 0x1b => at + 1,
        _ => length,
    };
    (bytes.len() >= length).then_some(length)
}
