//! A single-line editable text field: owns its content and caret, processes
//! editing keys, and renders itself as a fixed-width strip. Shared by dialogs.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use crate::terminal::Key;
use crate::utils::{style, text};

/// A piece of the content. A file name may have bytes that are not UTF-8; they
/// are kept, so that a name left alone, or changed elsewhere, stays what it was.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Piece {
    Char(char),
    Byte(u8),
}

impl Piece {
    fn to_char(self) -> char {
        match self {
            Piece::Char(ch) => ch,
            Piece::Byte(_) => char::REPLACEMENT_CHARACTER,
        }
    }

    /// What it looks like, or `None` if it does not show.
    fn shown(self) -> Option<char> {
        match self {
            Piece::Char('\n') => Some('↵'), // a pasted command may have several lines
            _ => text::printable(self.to_char()),
        }
    }

    /// Columns it takes: 0 if it merges with the piece before it.
    fn width(self) -> usize {
        self.shown().map_or(0, text::char_width)
    }
}

pub struct TextField {
    pieces: Vec<Piece>,
    caret: usize,
}

impl TextField {
    pub fn new(initial: impl AsRef<OsStr>) -> TextField {
        let mut pieces = Vec::new();
        for chunk in initial.as_ref().as_bytes().utf8_chunks() {
            pieces.extend(chunk.valid().chars().map(Piece::Char));
            pieces.extend(chunk.invalid().iter().copied().map(Piece::Byte));
        }
        let caret = pieces.len();
        TextField { pieces, caret }
    }

    /// The content as text. For a file name use `name`.
    pub fn text(&self) -> String {
        self.pieces.iter().map(|piece| piece.to_char()).collect()
    }

    /// The content byte for byte.
    pub fn name(&self) -> OsString {
        let mut bytes = Vec::new();
        for piece in &self.pieces {
            match piece {
                Piece::Char(ch) => bytes.extend(ch.encode_utf8(&mut [0; 4]).as_bytes()),
                Piece::Byte(byte) => bytes.push(*byte),
            }
        }
        OsString::from_vec(bytes)
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// Process an editing key, returning true if it was consumed. The caller
    /// decides which keys to offer (e.g. it may reserve ←/→ for its own button
    /// navigation and only delegate them while the field has focus).
    pub fn handle(&mut self, key: Key) -> bool {
        match key {
            Key::Char(ch) => {
                self.pieces.insert(self.caret, Piece::Char(ch));
                self.caret += 1;
            }
            // Ctrl-H erases like readline does — and keeps Backspace working on
            // terminals that send 0x08 (decoded as Ctrl-H) instead of DEL.
            Key::Backspace | Key::Ctrl('h') => {
                if self.caret == 0 {
                    return false;
                }
                self.pieces.remove(self.caret - 1);
                self.caret -= 1;
            }
            // Sideways the caret passes a letter together with its marks.
            Key::Left => {
                if self.caret == 0 {
                    return false;
                }
                self.caret -= 1;
                while self.caret > 0 && self.pieces[self.caret].width() == 0 {
                    self.caret -= 1;
                }
            }
            Key::Right => {
                if self.caret >= self.pieces.len() {
                    return false;
                }
                self.caret += 1;
                while self.pieces.get(self.caret).is_some_and(|p| p.width() == 0) {
                    self.caret += 1;
                }
            }
            Key::Home => self.caret = 0,
            Key::End => self.caret = self.pieces.len(),
            _ => return false,
        }
        true
    }

    /// Render exactly `width` columns: an underlined strip with a reversed caret
    /// cell when focused, scrolled horizontally so the caret stays visible.
    pub fn render(&self, width: usize, focused: bool) -> String {
        // The first piece shown: as many as fit up to the caret, whose own cell
        // is a blank at the end of the text.
        let mut start = self.caret;
        let mut used = self.pieces.get(self.caret).map_or(1, |p| p.width().max(1));
        while start > 0 && used + self.pieces[start - 1].width() <= width {
            start -= 1;
            used += self.pieces[start].width();
        }
        // Not in the middle of a letter that did not fit.
        while start < self.caret && self.pieces[start].width() == 0 {
            start += 1;
        }

        let mut out = String::new();
        let mut cell = |content: &str, at_caret: bool| {
            out.push_str(if focused && at_caret {
                style::REVERSE
            } else {
                style::UNDERLINE
            });
            out.push_str(content);
            out.push_str(style::RESET);
        };
        let mut column = 0;
        let mut at = start;
        while let Some(piece) = self.pieces.get(at) {
            let first = at;
            let mut content: String = piece.shown().into_iter().collect();
            let mut cell_width = piece.width();
            if cell_width == 0 {
                content.insert(0, ' '); // a mark with no letter to sit on
                cell_width = 1;
            }
            if column + cell_width > width {
                break;
            }
            at += 1;
            while let Some(mark) = self.pieces.get(at).filter(|p| p.width() == 0) {
                content.extend(mark.shown());
                at += 1;
            }
            cell(&content, (first..at).contains(&self.caret));
            column += cell_width;
        }
        for blank in column..width {
            cell(" ", blank == column && self.caret == self.pieces.len());
        }
        out
    }
}

#[cfg(test)]
mod tests;
