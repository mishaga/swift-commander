//! A read-only, scrollable text view of a single file (the F3 "view" mode).

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use crate::utils::text;

/// Sequential byte source for the viewer: a file on disk (read in chunks, never
/// fully loaded) or an in-memory blob (e.g. a file extracted from an archive).
pub trait ByteSource {
    /// Total size in bytes, for the position percentage.
    fn size(&self) -> u64;
    /// Read up to `count` bytes from the current position; an empty vector at EOF.
    fn read(&mut self, count: usize) -> Vec<u8>;
}

/// Reads a file lazily through an open file handle — the file is never loaded
/// into memory in full.
pub struct FileByteSource {
    size: u64,
    handle: File,
}

impl FileByteSource {
    pub fn new(path: impl AsRef<Path>) -> io::Result<FileByteSource> {
        let handle = File::open(path)?;
        let size = handle.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(FileByteSource { size, handle })
    }
}

impl ByteSource for FileByteSource {
    fn size(&self) -> u64 {
        self.size
    }

    fn read(&mut self, count: usize) -> Vec<u8> {
        let mut buf = vec![0u8; count];
        match self.handle.read(&mut buf) {
            Ok(n) => {
                buf.truncate(n);
                buf
            }
            Err(_) => Vec::new(),
        }
    }
}

/// Serves bytes from an already in-memory blob.
pub struct DataByteSource {
    data: Vec<u8>,
    cursor: usize,
}

impl DataByteSource {
    pub fn new(data: Vec<u8>) -> DataByteSource {
        DataByteSource { data, cursor: 0 }
    }
}

impl ByteSource for DataByteSource {
    fn size(&self) -> u64 {
        self.data.len() as u64
    }

    fn read(&mut self, count: usize) -> Vec<u8> {
        if self.cursor >= self.data.len() {
            return Vec::new();
        }
        let end = (self.cursor + count).min(self.data.len());
        let slice = self.data[self.cursor..end].to_vec();
        self.cursor = end;
        slice
    }
}

/// A located search hit: which line, and the `char` range of the matched text
/// within it. Offsets count characters, not columns.
#[derive(Clone, Copy)]
pub struct Match {
    pub line: usize,
    pub start: usize,
    pub length: usize,
}

/// One screen row of the viewer body: the slice of a line that lands on it.
pub struct Row {
    /// 1-based line number, or `None` on the continuation rows of a wrapped
    /// line (those get a blank gutter).
    pub number: Option<usize>,
    /// The visible part of the line. With wrapping on it is at most the text
    /// width; with wrapping off it runs from the horizontal offset to the end
    /// of the line, so the caller's `fit` still marks an overlong row with `~`.
    pub text: String,
    /// `(start, length)` in `char`s within `text` of the part of the current
    /// search hit that falls on this row, if any.
    pub hit: Option<(usize, usize)>,
}

/// Where the viewport currently sits, for the status bar.
pub struct Position {
    /// 1-based first visible line.
    pub first: usize,
    /// 1-based last visible line.
    pub last: usize,
    /// Lines scanned so far.
    pub loaded: usize,
    /// Whole file scanned.
    pub complete: bool,
    /// 0…100, by byte offset.
    pub percent: u64,
}

/// A decoded, sanitised line.
struct Line {
    text: String,
    /// Columns it takes, and its number of characters.
    width: usize,
    length: usize,
    /// Whether each character takes exactly one column, which spares walking
    /// through the line to find a place in it.
    is_plain: bool,
}

impl Line {
    fn new(text: String) -> Line {
        let (mut width, mut length, mut is_plain) = (0, 0, true);
        for ch in text.chars() {
            let columns = text::char_width(ch);
            width += columns;
            length += 1;
            is_plain &= columns == 1;
        }
        Line {
            text,
            width,
            length,
            is_plain,
        }
    }

    /// Where each of its rows starts, in characters, when it wraps at `width`
    /// columns. An empty line still takes a row.
    fn row_starts(&self, width: usize) -> Vec<usize> {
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

    fn rows(&self, width: usize) -> usize {
        if self.is_plain {
            self.length.div_ceil(width).max(1)
        } else {
            self.row_starts(width).len()
        }
    }

    /// The columns in front of the character at `index`.
    fn column_of(&self, index: usize) -> usize {
        if self.is_plain {
            return index.min(self.length);
        }
        self.text.chars().take(index).map(text::char_width).sum()
    }

    /// The first character past the leftmost `columns`, together with how many
    /// columns of a wide character cut in half are left before it.
    fn past_column(&self, columns: usize) -> (usize, usize) {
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

const CHUNK_SIZE: usize = 256 * 1024;

/// Lines are read and decoded on demand from a `ByteSource`, so opening a huge
/// file is cheap: only the lines needed for the current viewport (plus those
/// already scrolled past) are held in memory. Pressing End reads to the end on
/// demand, like a pager.
pub struct FileViewer {
    pub path: String,
    /// Index of the first visible line (vertical scroll offset).
    pub top: usize,
    /// With wrapping on, which of `top`'s wrapped rows is the first visible
    /// one — so a line longer than the whole screen can still be scrolled
    /// through. Always 0 with wrapping off.
    top_row: usize,
    /// Whether long lines wrap onto further rows (`W`; the setting
    /// `wrap_lines` picks the initial state). When off, each
    /// line takes one row and the overflow is reached with ← / →.
    pub wrap: bool,
    /// Horizontal scroll offset in columns, used only with wrapping off.
    pub left: usize,

    /// The most recent search hit, so the viewer can highlight the matched text.
    /// `None` until a search matches; left untouched by a search that finds
    /// nothing.
    pub match_hit: Option<Match>,
    /// What `match_hit` is a match of.
    hit_query: String,

    source: Box<dyn ByteSource>,

    cache: Vec<Line>, // lines scanned so far
    starts: Vec<u64>, // byte offset where each cached line starts
    carry: Vec<u8>,   // bytes of the line currently being read
    line_start: u64,  // byte offset where `carry` began
    pos: u64,         // absolute offset of the next byte to read
    finished: bool,   // whole source consumed
}

impl FileViewer {
    pub fn new(path: String, source: Box<dyn ByteSource>, wrap: bool) -> FileViewer {
        FileViewer {
            path,
            top: 0,
            top_row: 0,
            wrap,
            left: 0,
            match_hit: None,
            hit_query: String::new(),
            source,
            cache: Vec::new(),
            starts: Vec::new(),
            carry: Vec::new(),
            line_start: 0,
            pos: 0,
            finished: false,
        }
    }

    // MARK: - Layout

    /// Width of the line-number gutter: enough digits for every line scanned
    /// so far (it grows as more of the file is read).
    pub fn number_width(&self) -> usize {
        self.cache.len().max(1).to_string().len()
    }

    /// Columns left for text once the number gutter and its two-space
    /// separator are taken out of `cols`. Never 0, so wrapping stays defined
    /// on an absurdly narrow terminal.
    pub fn text_width(&self, cols: usize) -> usize {
        cols.saturating_sub(self.number_width() + 2).max(1)
    }

    /// Screen rows the line at `index` takes at `width`: one unless wrapping
    /// is on.
    fn rows_for(&self, index: usize, width: usize) -> usize {
        if !self.wrap {
            return 1;
        }
        self.cache.get(index).map_or(1, |line| line.rows(width))
    }

    /// The `(line, row)` positions that fill a `viewport` of screen rows from
    /// the current top, stopping early at EOF. Every row is a single line with
    /// wrapping off; with it on, a line contributes each of its wrapped rows.
    fn layout(&self, viewport: usize, width: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::with_capacity(viewport);
        let (mut line, mut row) = (self.top, self.top_row);
        while out.len() < viewport && line < self.cache.len() {
            let rows = self.rows_for(line, width).max(row + 1);
            out.extend((row..rows).map(|row| (line, row)));
            line += 1;
            row = 0;
        }
        out.truncate(viewport);
        out
    }

    /// The topmost position that still fills a `viewport` of rows: scrolling
    /// past it would only add blank rows below the end of the file. Walks back
    /// from the last scanned line, so it is meant for a fully scanned source.
    fn last_top(&self, viewport: usize, width: usize) -> (usize, usize) {
        let mut remaining = viewport;
        let mut line = self.cache.len();
        while line > 0 {
            line -= 1;
            let rows = self.rows_for(line, width);
            if rows >= remaining {
                return (line, rows - remaining);
            }
            remaining -= rows;
        }
        (0, 0)
    }

    // MARK: - Lazy scanning

    /// Ensure lines `0…index` are scanned (or EOF reached).
    fn scan(&mut self, through_line: usize) {
        while !self.finished && self.cache.len() <= through_line {
            let chunk = self.source.read(CHUNK_SIZE);
            if chunk.is_empty() {
                // Flush the final segment (bytes after the last newline, possibly
                // empty — matching the trailing blank line of a file ending in \n).
                let bytes = std::mem::take(&mut self.carry);
                let start = self.line_start;
                self.append_line(&bytes, start);
                self.finished = true;
                break;
            }
            for byte in chunk {
                if byte == 0x0A {
                    // '\n' ends a line
                    let bytes = std::mem::take(&mut self.carry);
                    let start = self.line_start;
                    self.append_line(&bytes, start);
                    self.line_start = self.pos + 1;
                } else {
                    self.carry.push(byte);
                }
                self.pos += 1;
            }
        }
    }

    fn append_line(&mut self, bytes: &[u8], start: u64) {
        // Prefer UTF-8; fall back to Latin-1 so binary files still show
        // something. Splitting only on '\n' keeps each line's bytes a complete
        // UTF-8 run.
        let text = match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => bytes.iter().map(|&b| b as char).collect(),
        };
        self.cache.push(Line::new(sanitize(&text)));
        self.starts.push(start);
    }

    // MARK: - Viewport

    /// Scan enough for the current viewport and clamp the scroll position.
    /// `viewport` lines is an upper bound on what wrapping can need, since
    /// every line takes at least one row.
    pub fn prepare(&mut self, viewport: usize, cols: usize) {
        self.scan(self.top + viewport);
        let width = self.text_width(cols);
        if self.finished {
            let limit = self.last_top(viewport, width);
            if (self.top, self.top_row) > limit {
                (self.top, self.top_row) = limit;
            }
        }
        // A resize or a wrap toggle can leave the sub-row past the end of its
        // line; keep it inside.
        self.top_row = if self.wrap {
            self.top_row.min(self.rows_for(self.top, width) - 1)
        } else {
            0
        };
    }

    /// The rows that fill the viewport, in order. Fewer than `viewport` rows
    /// come back when the file ends first. Call `prepare` first.
    pub fn rows(&self, viewport: usize, cols: usize) -> Vec<Row> {
        let width = self.text_width(cols);
        let layout = self.layout(viewport, width);
        let mut rows = Vec::with_capacity(layout.len());
        for of_line in layout.chunk_by(|a, b| a.0 == b.0) {
            let index = of_line[0].0;
            let line = &self.cache[index];
            let chars: Vec<char> = line.text.chars().collect();
            let starts = if self.wrap {
                line.row_starts(width)
            } else {
                Vec::new()
            };
            for &(_, row) in of_line {
                // The `char` range of the line this row shows, and the blanks in
                // front of it, for the half of a wide character that is seen.
                let (from, to, blanks) = if self.wrap {
                    let end = starts.get(row + 1).copied().unwrap_or(chars.len());
                    (starts[row], end, 0)
                } else {
                    let (from, blanks) = line.past_column(self.left);
                    (from, chars.len(), blanks)
                };
                let mut text = text::spaces(blanks);
                text.extend(&chars[from..to]);
                let hit = self
                    .match_hit
                    .filter(|hit| hit.line == index)
                    .and_then(|hit| {
                        let lo = hit.start.max(from);
                        let hi = (hit.start + hit.length).min(to);
                        (lo < hi).then(|| (blanks + lo - from, hi - lo))
                    });
                rows.push(Row {
                    number: (row == 0).then_some(index + 1),
                    text,
                    hit,
                });
            }
        }
        rows
    }

    // MARK: - Navigation

    /// Up one screen row: the previous wrapped row of the same line, or the
    /// last row of the line above.
    pub fn move_up(&mut self, cols: usize) {
        if self.top_row > 0 {
            self.top_row -= 1;
        } else if self.top > 0 {
            self.top -= 1;
            self.top_row = self.rows_for(self.top, self.text_width(cols)) - 1;
        }
    }

    /// Down one screen row. Clamped in `prepare()`.
    pub fn move_down(&mut self, cols: usize) {
        if self.top_row + 1 < self.rows_for(self.top, self.text_width(cols)) {
            self.top_row += 1;
        } else {
            self.top += 1;
            self.top_row = 0;
        }
    }

    pub fn page_up(&mut self, n: usize, cols: usize) {
        for _ in 0..n {
            self.move_up(cols);
        }
    }

    /// Clamped in `prepare()`. Steps one row at a time so a page of wrapped
    /// rows is a page of what was on screen, not `n` whole lines.
    pub fn page_down(&mut self, n: usize, cols: usize) {
        for _ in 0..n {
            self.move_down(cols);
        }
    }

    pub fn scroll_to_top(&mut self) {
        self.top = 0;
        self.top_row = 0;
    }

    pub fn scroll_to_end(&mut self, viewport: usize, cols: usize) {
        self.scan(usize::MAX); // read to EOF on demand
        (self.top, self.top_row) = self.last_top(viewport, self.text_width(cols));
    }

    /// Switch line wrapping on or off. Both the horizontal offset and the
    /// sub-row only mean something in one of the modes, so they reset.
    pub fn toggle_wrap(&mut self) {
        self.wrap = !self.wrap;
        self.left = 0;
        self.top_row = 0;
    }

    /// One column to the left (wrapping off only).
    pub fn scroll_left(&mut self) {
        if !self.wrap {
            self.left = self.left.saturating_sub(1);
        }
    }

    /// One column to the right (wrapping off only), but no further than
    /// brings the end of the longest visible line on screen — scrolling into
    /// blank space would look like the file had ended. Never scrolls back
    /// (a search may already have revealed a hit beyond that limit).
    pub fn scroll_right(&mut self, viewport: usize, cols: usize) {
        if self.wrap {
            return;
        }
        let width = self.text_width(cols);
        let longest = (self.top..self.top + viewport)
            .filter_map(|i| self.cache.get(i))
            .map(|line| line.width)
            .max()
            .unwrap_or(0);
        let limit = longest.saturating_sub(width);
        if self.left < limit {
            self.left += 1;
        }
    }

    // MARK: - Search

    /// Find the next occurrence of `query` (case-insensitive) and scroll to it:
    /// the one after the current hit when this repeats the last search, else the
    /// first one from the top of the screen on. Scans further into the file on
    /// demand. Returns true on a match; leaves the position unchanged when
    /// nothing is found before EOF.
    pub fn find_forward(&mut self, query: &str, viewport: usize, cols: usize) -> bool {
        if query.is_empty() {
            return false;
        }
        let (mut line, mut from) = match self.last_hit(query, viewport, cols) {
            Some(hit) => (hit.line, hit.start + hit.length),
            None => (self.top, 0),
        };
        loop {
            self.scan(line);
            let Some(text) = self.cache.get(line) else {
                return false; // EOF, no match
            };
            if let Some(start) = occurrences(query, &text.text)
                .into_iter()
                .find(|&s| s >= from)
            {
                self.show_hit(query, line, start, viewport, cols);
                return true;
            }
            line += 1;
            from = 0;
        }
    }

    /// Find the previous occurrence of `query` (case-insensitive) and scroll to
    /// it: the one before the current hit when this repeats the last search,
    /// else the last one above the top of the screen. Only already scanned lines
    /// lie there, so no further scanning is needed. Returns true on a match;
    /// leaves the position unchanged otherwise.
    pub fn find_backward(&mut self, query: &str, viewport: usize, cols: usize) -> bool {
        if query.is_empty() {
            return false;
        }
        let (last, before) = match self.last_hit(query, viewport, cols) {
            Some(hit) => (hit.line, hit.start),
            None => (self.top, 0),
        };
        for line in (0..=last).rev() {
            let text = self.cache.get(line).map_or("", |line| &line.text);
            let found = occurrences(query, text)
                .into_iter()
                .rfind(|&start| line < last || start < before);
            if let Some(start) = found {
                self.show_hit(query, line, start, viewport, cols);
                return true;
            }
        }
        false
    }

    /// The hit a repeated search continues from. Its line need not be the top
    /// one: near the end of the file it cannot be scrolled up that far. Once it
    /// has been scrolled off the screen, a search starts from what is there.
    fn last_hit(&self, query: &str, viewport: usize, cols: usize) -> Option<Match> {
        let hit = self.match_hit.filter(|_| self.hit_query == query)?;
        self.layout(viewport, self.text_width(cols))
            .iter()
            .any(|&(line, _)| line == hit.line)
            .then_some(hit)
    }

    /// Make the occurrence at `line` / `start` the current hit and scroll so it is
    /// on screen: its line at the top, and sideways (or
    /// down through a line that wraps past the whole viewport) as needed so
    /// the matched text itself is visible, not just its line.
    fn show_hit(&mut self, query: &str, line: usize, start: usize, viewport: usize, cols: usize) {
        let hit = Match {
            line,
            start,
            length: query.chars().count(),
        };
        self.hit_query = query.to_string();
        let width = self.text_width(cols);
        self.top = hit.line;
        self.top_row = 0;
        self.match_hit = Some(hit);
        let Some(line) = self.cache.get(line) else {
            return;
        };
        if self.wrap {
            let starts = line.row_starts(width);
            let row = starts.partition_point(|&start| start <= hit.start) - 1;
            self.top_row = row.saturating_sub(viewport.saturating_sub(1));
            return;
        }
        let first = line.column_of(hit.start);
        let end = line.column_of(hit.start + hit.length);
        if first < self.left || end > self.left + width {
            self.left = first.saturating_sub(width / 2);
        }
    }

    // MARK: - Status

    pub fn position(&self, viewport: usize, cols: usize) -> Position {
        let visible = self.layout(viewport, self.text_width(cols));
        let first = visible.first().map_or(0, |&(line, _)| line + 1);
        // 1-based number of the last line with a row on screen — also the
        // index of the line after it, whose start offset is the bytes shown.
        let last = visible.last().map_or(0, |&(line, _)| line + 1);
        let bottom_offset = self.starts.get(last).copied().unwrap_or(self.source.size());
        let total = self.source.size();
        // An empty source is "fully read" by definition, so it reports 100%.
        let percent = match (bottom_offset * 100).checked_div(total) {
            Some(p) => p.min(100),
            None => 100,
        };
        Position {
            first,
            last,
            loaded: self.cache.len(),
            complete: self.finished,
            percent,
        }
    }
}

/// Where `query` occurs in `line`, ignoring case, as `char` offsets. Comparison
/// folds each character individually, so a found range lines up one-to-one with
/// what gets highlighted.
fn occurrences(query: &str, line: &str) -> Vec<usize> {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let haystack: Vec<char> = line.chars().map(lower).collect();
    let needle: Vec<char> = query.chars().map(lower).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    haystack
        .windows(needle.len())
        .enumerate()
        .filter(|(_, window)| *window == needle)
        .map(|(start, _)| start)
        .collect()
}

/// Make a line safe to print: expand tabs and replace control characters so they
/// cannot corrupt the terminal layout. Characters that do not show are left out, as
/// `text::fit` would do it later: the offsets of a hit must still be right then.
fn sanitize(line: &str) -> String {
    let trimmed = line.strip_suffix('\r').unwrap_or(line); // handle CRLF
    let mut out = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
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
