//! A read-only, scrollable text view of a single file (the F3 "view" mode).

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

use crate::utils::text;

mod lines;

use lines::Lines;

/// Byte source for the viewer: a file on disk, or a stand-in for one in the
/// tests.
pub trait ByteSource {
    /// Total size in bytes, for the position percentage.
    fn size(&self) -> u64;
    /// Read up to `count` bytes from `offset` on; an empty vector at EOF.
    fn read(&mut self, offset: u64, count: usize) -> io::Result<Vec<u8>>;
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

    fn read(&mut self, offset: u64, count: usize) -> io::Result<Vec<u8>> {
        let mut buf = vec![0u8; count];
        let n = loop {
            match self.handle.read_at(&mut buf, offset) {
                // As in `fs_util::read`.
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                result => break result?,
            }
        };
        buf.truncate(n);
        Ok(buf)
    }
}

/// A located search hit: which line (an index into `Lines`), and the `char`
/// range of the matched text within it. Offsets count characters, not columns.
/// The range may run on into the next piece of a line that was cut.
#[derive(Clone, Copy)]
pub struct Match {
    pub line: usize,
    pub start: usize,
    pub length: usize,
}

/// One screen row of the viewer body: the slice of a line that lands on it.
pub struct Row {
    /// 1-based line number, or `None` on the continuation rows of a wrapped or
    /// cut line (those get a blank gutter).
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

/// Lines are read and decoded on demand from a `ByteSource`, so opening a huge
/// file is cheap. Pressing End reads to the end on demand, like a pager, but the text
/// passed on the way is not held in memory, see `Lines`.
///
/// A line longer than `lines::MAX_LINE` is kept as several `Line`s. To everything that
/// moves around they are lines of their own; only the numbers shown, and a search
/// for text that lies across a cut, treat them as one.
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
    /// nothing. It outlives the search bar.
    pub match_hit: Option<Match>,
    /// What `match_hit` is a match of.
    hit_query: String,
    /// Where the search began: the first match from here on is shown, as a line and
    /// a `char` in it. ↑ / ↓ move it along with the hit.
    origin: (usize, usize),
    /// A query known not to occur after `origin`, so that nothing containing it has to
    /// be looked for: that would read the rest of the file again on each key.
    missing: Option<String>,
    /// The direction (forward or not) in which there are no more matches, for the same
    /// reason: the key may be held down.
    exhausted: Option<bool>,

    lines: Lines,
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
            origin: (0, 0),
            missing: None,
            exhausted: None,
            lines: Lines::new(source),
        }
    }

    // MARK: - Layout

    /// Width of the line-number gutter: enough digits for every line scanned
    /// so far (it grows as more of the file is read).
    pub fn number_width(&self) -> usize {
        self.lines.numbered().max(1).to_string().len()
    }

    /// Columns left for text once the number gutter and its two-space
    /// separator are taken out of `cols`. Never 0, so wrapping stays defined
    /// on an absurdly narrow terminal.
    pub fn text_width(&self, cols: usize) -> usize {
        cols.saturating_sub(self.number_width() + 2).max(1)
    }

    /// Screen rows the line at `index` takes at `width`: one unless wrapping
    /// is on.
    fn rows_for(&mut self, index: usize, width: usize) -> usize {
        if !self.wrap {
            return 1;
        }
        self.lines.get(index).map_or(1, |line| line.rows(width))
    }

    /// The `(line, row)` positions that fill a `viewport` of screen rows from
    /// the current top, stopping early at EOF. Every row is a single line with
    /// wrapping off; with it on, a line contributes each of its wrapped rows.
    fn layout(&mut self, viewport: usize, width: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::with_capacity(viewport);
        let (mut line, mut row) = (self.top, self.top_row);
        while out.len() < viewport && line < self.lines.count() {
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
    fn last_top(&mut self, viewport: usize, width: usize) -> (usize, usize) {
        let mut remaining = viewport;
        let mut line = self.lines.count();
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

    // MARK: - Viewport

    /// Scan enough for the current viewport and clamp the scroll position.
    /// `viewport` lines is an upper bound on what wrapping can need, since
    /// every line takes at least one row.
    pub fn prepare(&mut self, viewport: usize, cols: usize) {
        self.lines.scan(self.top + viewport);
        let width = self.text_width(cols);
        if self.lines.is_finished() {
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
    pub fn rows(&mut self, viewport: usize, cols: usize) -> Vec<Row> {
        let width = self.text_width(cols);
        let layout = self.layout(viewport, width);
        let mut rows = Vec::with_capacity(layout.len());
        for of_line in layout.chunk_by(|a, b| a.0 == b.0) {
            let index = of_line[0].0;
            let covered = self.hit_in(index);
            let Some(line) = self.lines.get(index) else {
                break;
            };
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
                    let start = starts.get(row).copied().unwrap_or(end);
                    (start, end, 0)
                } else {
                    let (from, blanks) = line.past_column(self.left);
                    (from, chars.len(), blanks)
                };
                let mut text = text::spaces(blanks);
                text.extend(&chars[from..to]);
                let hit = covered.and_then(|(start, end)| {
                    let lo = start.max(from);
                    let hi = end.min(to);
                    (lo < hi).then(|| (blanks + lo - from, hi - lo))
                });
                rows.push(Row {
                    number: (row == 0 && !line.continues).then_some(line.number),
                    text,
                    hit,
                });
            }
        }
        rows
    }

    /// The `char` range of the line at `index` that the current hit covers; its end
    /// may lie past the end of the line.
    fn hit_in(&mut self, index: usize) -> Option<(usize, usize)> {
        let hit = self.match_hit?;
        let end = hit.start + hit.length;
        if hit.line == index {
            return Some((hit.start, end));
        }
        // The rest of a hit that lies across a cut.
        if hit.line + 1 != index || !self.lines.get(index)?.continues {
            return None;
        }
        Some((0, end.saturating_sub(self.lines.get(hit.line)?.length)))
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
        self.lines.scan(usize::MAX); // read to EOF on demand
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
            .filter_map(|i| self.lines.get(i).map(|line| line.width))
            .max()
            .unwrap_or(0);
        let limit = longest.saturating_sub(width);
        if self.left < limit {
            self.left += 1;
        }
    }

    // MARK: - Search

    /// Forget the last search and begin a new one from the top of the screen.
    pub fn start_search(&mut self) {
        self.match_hit = None;
        self.origin = (self.top, 0);
        self.missing = None;
        self.exhausted = None;
    }

    /// Scroll to the first occurrence of `query` (case-insensitive) from where the
    /// search began to the end of the file. Meant to be called as the query is typed: a longer one is looked for from the hit of the shorter one, so
    /// that typing it reads the file once at most. Returns false, leaving the position
    /// unchanged, when there is none; an empty query always "matches".
    pub fn find(&mut self, query: &str, viewport: usize, cols: usize) -> bool {
        self.exhausted = None;
        if query.is_empty() {
            self.match_hit = None;
            return true;
        }
        if self.missing.as_ref().is_some_and(|m| query.contains(m)) {
            return false;
        }
        let from = self
            .match_hit
            .filter(|_| query.starts_with(&self.hit_query))
            .map_or(self.origin, |hit| (hit.line, hit.start));
        let found = self.first_match(query, from);
        match found {
            Some(place) => self.show_hit(query, place, viewport, cols),
            None => self.missing = Some(query.to_string()),
        }
        found.is_some()
    }

    /// Scroll to the next occurrence of `query` after the current hit, or to the one
    /// before it. When it has not been found from where the search began on, there may
    /// still be one before that place. Returns false, leaving the position unchanged,
    /// when there is none up to that end of the file.
    pub fn find_another(
        &mut self,
        query: &str,
        forward: bool,
        viewport: usize,
        cols: usize,
    ) -> bool {
        if query.is_empty() || self.exhausted == Some(forward) {
            return false;
        }
        let hit = self.match_hit.filter(|_| self.hit_query == query);
        let found = match (hit, forward) {
            (Some(hit), true) => self.first_match(query, (hit.line, hit.start + 1)),
            (Some(hit), false) => self.last_match(query, (hit.line, hit.start)),
            (None, true) => None, // `find` has looked there
            (None, false) => self.last_match(query, self.origin),
        };
        if let Some(place) = found {
            self.origin = place;
            self.missing = None; // it was so for another origin
            self.exhausted = None;
            self.show_hit(query, place, viewport, cols);
        } else {
            self.exhausted = Some(forward);
        }
        found.is_some()
    }

    /// The first occurrence of `query` not before `from`, as a line and a `char` in it.
    /// Scans further into the file on demand.
    fn first_match(&mut self, query: &str, from: (usize, usize)) -> Option<(usize, usize)> {
        let (mut line, mut from) = from;
        loop {
            self.lines.scan(line + 1); // the match may run on into the next piece
            let length = self.lines.get(line)?.length;
            let found = self.occurrences_in(line, query);
            if let Some(start) = found.into_iter().find(|&start| start >= from) {
                return Some((line, start));
            }
            line += 1;
            // Not 0 if the line was cut right after the place to start from.
            from = from.saturating_sub(length);
        }
    }

    /// The last occurrence of `query` before `until`. All of that is scanned already.
    fn last_match(&mut self, query: &str, until: (usize, usize)) -> Option<(usize, usize)> {
        (0..=until.0).rev().find_map(|line| {
            let places = self.occurrences_in(line, query).into_iter();
            places
                .map(|start| (line, start))
                .rfind(|&place| place < until)
        })
    }

    /// Where `query` starts in the line at `index`, as `char` offsets, including the
    /// matches that end in the next piece of a cut line.
    fn occurrences_in(&mut self, index: usize, query: &str) -> Vec<usize> {
        let overlap = query.chars().count().saturating_sub(1);
        let next = self.lines.get(index + 1).filter(|next| next.continues);
        let more: Option<String> = next.map(|next| next.text.chars().take(overlap).collect());
        match (self.lines.get(index), more) {
            (Some(line), Some(more)) => occurrences(query, &format!("{}{more}", line.text)),
            (Some(line), None) => occurrences(query, &line.text),
            (None, _) => Vec::new(),
        }
    }

    /// Make the occurrence at `place` the current hit and scroll so it is
    /// on screen: its line at the top, and sideways (or
    /// down through a line that wraps past the whole viewport) as needed so
    /// the matched text itself is visible, not just its line.
    fn show_hit(&mut self, query: &str, place: (usize, usize), viewport: usize, cols: usize) {
        let (line, start) = place;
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
        let Some(line) = self.lines.get(line) else {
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

    /// Why the file could not be read as far as needed; each problem is told once.
    pub fn take_problem(&mut self) -> Option<String> {
        self.lines.problem.take()
    }

    pub fn position(&mut self, viewport: usize, cols: usize) -> Position {
        let visible = self.layout(viewport, self.text_width(cols));
        let mut number = |place: Option<&(usize, usize)>| {
            let line = place.and_then(|&(line, _)| self.lines.get(line));
            line.map_or(0, |line| line.number)
        };
        let first = number(visible.first());
        let last = number(visible.last());
        // The bytes shown end where the line after the last visible one starts.
        let below = visible.last().map_or(0, |&(line, _)| line + 1);
        let total = self.lines.size();
        let bottom_offset = self.lines.get(below).map_or(total, |line| line.start);
        // An empty source is "fully read" by definition, so it reports 100%.
        let percent = match (bottom_offset * 100).checked_div(total) {
            Some(p) => p.min(100),
            None => 100,
        };
        Position {
            first,
            last,
            loaded: self.lines.numbered(),
            complete: self.lines.is_complete(),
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

#[cfg(test)]
mod tests;
