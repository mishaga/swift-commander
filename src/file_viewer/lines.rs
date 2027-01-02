//! The lines of the viewed file, of which only those looked at lately are in memory.

use super::ByteSource;
use crate::utils::{fs_util, text};

/// A decoded, sanitised line, or one piece of a line longer than `MAX_LINE`.
pub struct Line {
    pub text: String,
    /// Byte offset where it starts.
    pub start: u64,
    /// 1-based number of the line in the file, the same for all its pieces.
    pub number: usize,
    /// Whether this is a further piece of the line before it.
    pub continues: bool,
    /// Columns it takes, and its number of characters.
    pub width: usize,
    pub length: usize,
    /// Whether each character takes exactly one column, which spares walking
    /// through the line to find a place in it.
    is_plain: bool,
}

impl Line {
    fn new(text: String, start: u64, number: usize, continues: bool) -> Line {
        let (mut width, mut length, mut is_plain) = (0, 0, true);
        for ch in text.chars() {
            let columns = text::char_width(ch);
            width += columns;
            length += 1;
            is_plain &= columns == 1;
        }
        Line {
            text,
            start,
            number,
            continues,
            width,
            length,
            is_plain,
        }
    }

    /// Where each of its rows starts, in characters, when it wraps at `width`
    /// columns. An empty line still takes a row.
    pub fn row_starts(&self, width: usize) -> Vec<usize> {
        if self.is_plain {
            return (0..self.length.max(1)).step_by(width).collect();
        }
        let mut starts = vec![0];
        let mut used = 0;
        for (i, ch) in self.text.chars().enumerate() {
            let columns = text::char_width(ch);
            if used + columns > width && used > 0 {
                starts.push(i);
                used = 0;
            }
            used += columns;
        }
        starts
    }

    pub fn rows(&self, width: usize) -> usize {
        if self.is_plain {
            self.length.div_ceil(width).max(1)
        } else {
            self.row_starts(width).len()
        }
    }

    /// The columns in front of the character at `index`.
    pub fn column_of(&self, index: usize) -> usize {
        if self.is_plain {
            return index.min(self.length);
        }
        self.text.chars().take(index).map(text::char_width).sum()
    }

    /// The first character past the leftmost `columns`, together with how many
    /// columns of a wide character cut in half are left before it.
    pub fn past_column(&self, columns: usize) -> (usize, usize) {
        if self.is_plain {
            return (columns.min(self.length), 0);
        }
        let mut used = 0;
        for (i, ch) in self.text.chars().enumerate() {
            // The marks of the last letter left out go with it.
            if used >= columns && text::char_width(ch) > 0 {
                return (i, used - columns);
            }
            used += text::char_width(ch);
        }
        (self.length, used.saturating_sub(columns))
    }
}

pub const CHUNK_SIZE: usize = 256 * 1024;

/// Bytes after which a line is cut into pieces. A file without line breaks would
/// otherwise be read whole just to show its beginning, and all of a visible line is
/// gone through on every frame.
pub const MAX_LINE: usize = 16 * 1024;

/// How far past `MAX_LINE` a piece may go so as not to split a character: the
/// longest one in UTF-8 has three bytes after the first.
pub const MAX_OVERRUN: usize = 3;

/// A block is full once it has this many bytes or lines. The second limit matters
/// for a file of empty lines, each of which takes much more memory than its byte.
const BLOCK_SIZE: u64 = 64 * 1024;
const BLOCK_LINES: usize = 4096;

/// How many blocks are kept decoded. Any screen must fit, or every frame would read
/// the file again: this is enough for 500 lines of `MAX_LINE` bytes.
const KEPT_BLOCKS: usize = 128;

/// What a byte means for the line it is met in.
enum Boundary {
    None,
    /// The byte ends the line.
    LineBreak,
    /// The line is cut in front of the byte.
    Cut,
}

/// Goes through the bytes of a file and tells where its lines end or are cut. That
/// depends on nothing in front of the line, so reading a block again from its start
/// finds the same lines in it.
#[derive(Default)]
struct Splitter {
    /// Bytes of the current piece so far.
    length: usize,
    /// Whether it goes on with the piece before it.
    continues: bool,
}

impl Splitter {
    /// A cut is put off inside a character, and before a `\r`, which may belong to the
    /// line break; but not for long, as binary data may have nothing else.
    fn take(&mut self, byte: u8) -> Boundary {
        if byte == b'\n' {
            *self = Splitter::default();
            return Boundary::LineBreak;
        }
        if self.length >= MAX_LINE {
            let is_inside = byte & 0xC0 == 0x80 || byte == b'\r';
            if !is_inside || self.length >= MAX_LINE + MAX_OVERRUN {
                self.length = 1;
                self.continues = true;
                return Boundary::Cut;
            }
        }
        self.length += 1;
        Boundary::None
    }
}

/// Some consecutive lines: all that stays in memory about them.
struct Block {
    /// Byte offset and index of its first line.
    start: u64,
    first: usize,
    /// `Line::number` and `Line::continues` of that line.
    number: usize,
    continues: bool,
}

/// Finds the lines of a `ByteSource` on demand. What has been scanned is remembered as
/// a list of blocks, a few dozen bytes for each 64 KB of the file; the text is read
/// again when it is needed, and only the blocks used last are kept.
///
/// A line longer than `MAX_LINE` counts as several `Line`s, so an index here is not a
/// line number.
pub struct Lines {
    source: Box<dyn ByteSource>,
    blocks: Vec<Block>,
    /// Decoded blocks by index, the one used last at the end.
    kept: Vec<(usize, Vec<Line>)>,

    count: usize,    // lines scanned so far
    numbered: usize, // the same, a cut line counting once
    splitter: Splitter,
    line_start: u64, // where the line being scanned began
    position: u64,   // the next byte to scan
    is_finished: bool,
    is_damaged: bool, // the source failed before its end

    /// Why reading failed, until it is reported.
    pub problem: Option<String>,
}

impl Lines {
    pub fn new(source: Box<dyn ByteSource>) -> Lines {
        Lines {
            source,
            blocks: Vec::new(),
            kept: Vec::new(),
            count: 0,
            numbered: 0,
            splitter: Splitter::default(),
            line_start: 0,
            position: 0,
            is_finished: false,
            is_damaged: false,
            problem: None,
        }
    }

    /// How many have been scanned.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Lines of the file scanned so far, a cut one counting once.
    pub fn numbered(&self) -> usize {
        self.numbered
    }

    /// Whether there is nothing more to scan.
    pub fn is_finished(&self) -> bool {
        self.is_finished
    }

    /// Whether the source has been scanned up to its very end.
    pub fn is_complete(&self) -> bool {
        self.is_finished && !self.is_damaged
    }

    /// Bytes scanned so far.
    pub fn position(&self) -> u64 {
        self.position
    }

    /// Size of the source in bytes.
    pub fn size(&self) -> u64 {
        self.source.size()
    }

    // MARK: - Scanning

    /// Ensure lines `0…index` are scanned (or EOF reached).
    pub fn scan(&mut self, through_line: usize) {
        while !self.is_finished && self.count <= through_line {
            self.scan_chunk();
        }
    }

    /// Scan a little further.
    pub fn scan_chunk(&mut self) {
        if self.is_finished {
            return;
        }
        let chunk = self
            .source
            .read(self.position, CHUNK_SIZE)
            .unwrap_or_else(|e| {
                // What there is so far can still be looked at.
                self.is_damaged = true;
                self.problem = Some(fs_util::message(&e));
                Vec::new()
            });
        if chunk.is_empty() {
            // The bytes after the last newline are a line too, possibly an empty
            // one: the trailing blank line of a file ending in \n.
            self.add_line(self.splitter.continues, self.position);
            self.splitter = Splitter::default();
            self.is_finished = true;
        }
        for byte in chunk {
            let continues = self.splitter.continues;
            match self.splitter.take(byte) {
                Boundary::None => {}
                Boundary::LineBreak => self.add_line(continues, self.position + 1),
                Boundary::Cut => self.add_line(continues, self.position),
            }
            self.position += 1;
        }
    }

    /// The line being scanned is over, and the next one starts at `end`.
    fn add_line(&mut self, continues: bool, end: u64) {
        self.numbered += usize::from(!continues);
        let is_full = self.blocks.last().is_none_or(|block| {
            self.line_start - block.start >= BLOCK_SIZE || self.count - block.first >= BLOCK_LINES
        });
        if is_full {
            self.blocks.push(Block {
                start: self.line_start,
                first: self.count,
                number: self.numbered,
                continues,
            });
        }
        self.count += 1;
        self.line_start = end;
    }

    // MARK: - Reading

    /// The line at `index`, if it has been scanned.
    pub fn get(&mut self, index: usize) -> Option<&Line> {
        if index >= self.count {
            return None;
        }
        let block = self.blocks.partition_point(|block| block.first <= index) - 1;
        let offset = index - self.blocks[block].first;
        self.keep(block);
        self.kept.last()?.1.get(offset)
    }

    /// Bring a block to the end of `kept`, decoding it if it is not there.
    fn keep(&mut self, index: usize) {
        // The last block may have grown since it was decoded.
        let count = self.end_of(index).1 - self.blocks[index].first;
        let found = self.kept.iter().rposition(|(kept, _)| *kept == index);
        if let Some(place) = found {
            if self.kept[place].1.len() == count {
                self.kept[place..].rotate_left(1);
                return;
            }
            self.kept.remove(place);
        }
        let lines = self.decode_block(index, count);
        if self.kept.len() >= KEPT_BLOCKS {
            self.kept.remove(0);
        }
        self.kept.push((index, lines));
    }

    /// The byte and the line after a block, and whether that line continues its last one.
    fn end_of(&self, index: usize) -> (u64, usize, bool) {
        match self.blocks.get(index + 1) {
            Some(next) => (next.start, next.first, next.continues),
            None => (self.line_start, self.count, self.splitter.continues),
        }
    }

    /// Read a block again. It always gets `count` lines, whatever has happened to the
    /// file since it was scanned: those that are gone are empty.
    fn decode_block(&mut self, index: usize, count: usize) -> Vec<Line> {
        let (end, _, is_cut) = self.end_of(index);
        let block = &self.blocks[index];
        let (start, mut number) = (block.start, block.number);
        let mut splitter = Splitter {
            length: 0,
            continues: block.continues,
        };
        let bytes = self.read_range(start, end);

        let mut lines = Vec::with_capacity(count);
        let mut from = 0;
        for (i, &byte) in bytes.iter().enumerate() {
            let continues = splitter.continues;
            let (to, next) = match splitter.take(byte) {
                Boundary::None => continue,
                Boundary::LineBreak => (without_cr(&bytes[from..i]), i + 1),
                Boundary::Cut => (&bytes[from..i], i),
            };
            lines.push(Line::new(
                sanitize(&decode(to)),
                start + from as u64,
                number,
                continues,
            ));
            number += usize::from(!splitter.continues);
            from = next;
        }
        // The last line has no end of its own if it is cut, or the last of the file.
        let mut rest = &bytes[from..];
        if !is_cut {
            rest = without_cr(rest);
        }
        lines.truncate(count);
        while lines.len() < count {
            let text = sanitize(&decode(rest));
            let continues = splitter.continues;
            lines.push(Line::new(text, start + from as u64, number, continues));
            splitter = Splitter::default();
            number += 1;
            from = bytes.len();
            rest = &[];
        }
        lines
    }

    /// The bytes from `start` to `end`; fewer, with a `problem`, if they cannot be read.
    fn read_range(&mut self, start: u64, end: u64) -> Vec<u8> {
        let size = (end - start) as usize;
        let mut bytes = Vec::with_capacity(size);
        while bytes.len() < size {
            let position = start + bytes.len() as u64;
            match self.source.read(position, size - bytes.len()) {
                Ok(more) if more.is_empty() => {
                    self.problem = Some("the file has become shorter".to_string());
                    break;
                }
                Ok(more) => bytes.extend(more),
                Err(e) => {
                    self.problem = Some(fs_util::message(&e));
                    break;
                }
            }
        }
        bytes
    }
}

/// A line without the `\r` of its CRLF.
fn without_cr(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Read `bytes` as UTF-8. Those that are not valid are taken for Latin-1, each on its
/// own: a damaged byte does not spoil the text around it, while old Latin-1 texts
/// stay readable and binary files still show something.
fn decode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        out.extend(chunk.invalid().iter().map(|&byte| char::from(byte)));
    }
    out
}

/// Make a line safe to print: expand tabs and replace control characters so they
/// cannot corrupt the terminal layout. Characters that do not show are left out, as
/// `text::fit` would do it later: the offsets of a hit must still be right then.
fn sanitize(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for ch in line.chars() {
        if ch == '\t' {
            out.push_str("    ");
        } else if ch.is_control() {
            // C1 controls too: Latin-1 text may hold 0x9B, which means `ESC [`.
            out.push('.');
        } else {
            out.extend(text::printable(ch));
        }
    }
    out
}

#[cfg(test)]
mod tests;
