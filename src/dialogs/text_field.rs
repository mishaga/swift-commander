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

    /// Whether it belongs to a word, for moving by words. A byte that is not UTF-8
    /// is most likely a letter in some old encoding.
    fn is_word(self) -> bool {
        match self {
            Piece::Char(ch) => ch.is_alphanumeric(),
            Piece::Byte(_) => true,
        }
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
            // The whole letter, as the caret covers it: its marks would otherwise
            // move over to the letter before.
            Key::Delete => {
                let end = self.right_of(self.caret);
                return self.pieces.drain(self.caret..end).next().is_some();
            }
            Key::Left => return self.move_to(self.left_of(self.caret)),
            Key::Right => return self.move_to(self.right_of(self.caret)),
            Key::CtrlLeft => return self.move_to(self.word_start()),
            Key::CtrlRight => return self.move_to(self.word_end()),
            Key::Home | Key::Ctrl('a') => self.caret = 0,
            Key::End | Key::Ctrl('e') => self.caret = self.pieces.len(),
            _ => return false,
        }
        true
    }

    /// Put the caret at `position`, returning whether that is another place.
    fn move_to(&mut self, position: usize) -> bool {
        let moved = position != self.caret;
        self.caret = position;
        moved
    }

    /// The place one letter to the left of `position`; a letter is passed together
    /// with its marks.
    fn left_of(&self, position: usize) -> usize {
        let mut at = position.saturating_sub(1);
        while at > 0 && self.pieces[at].width() == 0 {
            at -= 1;
        }
        at
    }

    /// The place one letter to the right of `position`.
    fn right_of(&self, position: usize) -> usize {
        let mut at = (position + 1).min(self.pieces.len());
        while self.pieces.get(at).is_some_and(|p| p.width() == 0) {
            at += 1;
        }
        at
    }

    /// The start of the word at or before the caret. As in a shell, punctuation
    /// separates words too, so the parts of a path or a file name are words.
    fn word_start(&self) -> usize {
        let mut at = self.caret;
        for in_word in [false, true] {
            while at > 0 && self.pieces[self.left_of(at)].is_word() == in_word {
                at = self.left_of(at);
            }
        }
        at
    }

    /// The end of the word at or after the caret.
    fn word_end(&self) -> usize {
        let mut at = self.caret;
        for in_word in [false, true] {
            while self.pieces.get(at).is_some_and(|p| p.is_word() == in_word) {
                at = self.right_of(at);
            }
        }
        at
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
