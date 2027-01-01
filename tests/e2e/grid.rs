//! What a terminal shows: a grid of styled cells.

use crate::screen::WIDE_REST;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Style {
    pub reverse: bool,
    pub bold: bool,
    pub underline: bool,
    /// ANSI foreground colour (31 = red …), or 0 for the default one.
    pub colour: u8,
}

pub const RED: u8 = 31;
pub const GREEN: u8 = 32;
pub const YELLOW: u8 = 33;
pub const BLUE: u8 = 34;
pub const PURPLE: u8 = 35;

#[derive(Clone, Copy)]
pub struct Cell {
    pub ch: char,
    pub style: Style,
    /// Number of the frame that painted the cell last.
    pub frame: usize,
}

#[derive(Clone)]
pub struct Grid {
    pub rows: usize,
    pub cols: usize,
    pub cells: Vec<Vec<Cell>>,
}

impl Grid {
    pub fn new(rows: usize, cols: usize) -> Grid {
        let blank = Cell {
            ch: ' ',
            style: Style::default(),
            frame: 0,
        };
        Grid {
            rows,
            cols,
            cells: vec![vec![blank; cols]; rows],
        }
    }

    pub fn line(&self, row: usize) -> String {
        let chars = self.cells[row].iter().map(|c| c.ch);
        chars.filter(|&ch| ch != WIDE_REST).collect()
    }

    pub fn text(&self) -> String {
        let lines: Vec<String> = (0..self.rows).map(|r| self.line(r)).collect();
        lines.join("\n")
    }

    pub fn contains(&self, text: &str) -> bool {
        self.text().contains(text)
    }

    /// The left or right half of the screen, i.e. one panel.
    pub fn half(&self, left: bool) -> Grid {
        let middle = self.cols / 2;
        let range = if left { 0..middle } else { middle..self.cols };
        Grid {
            rows: self.rows,
            cols: range.len(),
            cells: self.cells[..self.rows - 1]
                .iter()
                .map(|row| row[range.clone()].to_vec())
                .chain([Vec::new()])
                .collect(),
        }
    }

    pub fn status(&self) -> String {
        self.line(self.rows - 1)
    }

    pub fn status_colour(&self) -> u8 {
        self.cells[self.rows - 1][0].style.colour
    }

    /// Style of the first occurrence of `text`.
    pub fn style_of(&self, text: &str) -> Style {
        let needle: Vec<char> = text.chars().collect();
        for row in &self.cells {
            let chars: Vec<char> = row.iter().map(|c| c.ch).collect();
            if let Some(col) = chars.windows(needle.len()).position(|w| w == needle) {
                return row[col].style;
            }
        }
        panic!("{text:?} is not on the screen:\n{}", self.text());
    }

    /// Style of the panel entry called `name`. Only the name column counts: the
    /// same text may well be in the path above or in the owner column (CI runs as
    /// `runner`, which starts with `run`).
    pub fn entry_style(&self, name: &str) -> Style {
        let suffix = format!(" {name}");
        for left in [true, false] {
            let half = self.half(left);
            for (i, row) in half.cells.iter().enumerate() {
                let line = half.line(i);
                let line = line.trim_end_matches(['│', ' ']);
                if line.ends_with(&suffix) {
                    return row[line.chars().count() - name.chars().count()].style;
                }
            }
        }
        panic!("no entry {name:?} on the screen:\n{}", self.text());
    }

    /// The panel row under the active cursor, without its borders.
    pub fn selected(&self) -> String {
        for left in [true, false] {
            let half = self.half(left);
            for (i, row) in half.cells.iter().enumerate() {
                if row.len() > 1 && row[1].style.reverse {
                    return half.line(i).trim_matches(['│', ' ']).to_string();
                }
            }
        }
        String::new()
    }
}
