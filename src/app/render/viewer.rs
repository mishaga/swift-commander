//! The F3 file viewer, which takes the whole screen.

use super::notice_colour;
use crate::app::{App, NoticeKind};
use crate::terminal::move_cursor;
use crate::utils::{style, text};

impl App {
    pub(in crate::app) fn render_viewer(&mut self, rows: usize, cols: usize) -> String {
        let content_height = rows.saturating_sub(2).max(1); // minus header and status bars
        self.viewer_rows = content_height;
        self.viewer_cols = cols;

        let Some(viewer) = self.viewer.as_mut() else {
            return String::new();
        };
        // Scan only as far as this viewport needs, and clamp the scroll offset.
        viewer.prepare(content_height, cols);
        if let Some(problem) = viewer.problem.take() {
            self.notice = Some((format!("Cannot read on: {problem}"), NoticeKind::Error));
        }

        // Header bar with the file path.
        let mut frame = format!(
            "{}{}{}{}",
            move_cursor(1, 1),
            style::REVERSE,
            text::fit(&format!(" View  {}", viewer.path), cols),
            style::RESET
        );

        // File body with line numbers (width grows as more lines are scanned).
        // The viewer hands over each row already cut to the wrap / horizontal
        // scroll state; a wrapped line's continuation rows get a blank gutter.
        // The current search hit is reverse-highlighted on its row(s). Rows
        // past the end of the file are blank.
        let num_w = viewer.number_width();
        let body_rows = viewer.rows(content_height, cols);
        for i in 0..content_height {
            let body = match body_rows.get(i) {
                Some(row) => {
                    let gutter = match row.number {
                        Some(n) => text::rjust(&n.to_string(), num_w),
                        None => text::spaces(num_w),
                    };
                    let full = format!("{gutter}  {}", row.text);
                    match row.hit {
                        Some((start, length)) => {
                            highlighted_line(&full, cols, num_w + 2 + start, length)
                        }
                        None => text::fit(&full, cols),
                    }
                }
                None => text::fit("", cols),
            };
            frame.push_str(&move_cursor(2 + i, 1));
            frame.push_str(&body);
        }

        // Status bar: position plus key hints. The total is only known once the
        // file has been fully scanned; until then show "+" and a byte
        // percentage. A transient notice (e.g. a failed search) replaces the
        // position and tints the bar to match its severity.
        let p = viewer.position(content_height, cols);
        let total = if p.complete {
            p.loaded.to_string()
        } else {
            format!("{}+", p.loaded)
        };
        // The `W` hint doubles as the wrap indicator; when scrolled sideways
        // the first visible column is shown, so blank rows (lines shorter than
        // the offset) do not read as the end of the file.
        let hint = if viewer.wrap {
            " F1 Help  F7 Search  W Unwrap  F10 Quit "
        } else {
            " F1 Help  F7 Search  W Wrap  F10 Quit "
        };
        let column = if viewer.left > 0 {
            format!("  col {}", viewer.left + 1)
        } else {
            String::new()
        };
        let (info, colour) = match self.notice.as_ref() {
            Some((notice, kind)) => (format!(" {notice}"), notice_colour(*kind)),
            None => (
                format!(
                    " line {}-{}/{total}  {}%{column}",
                    p.first, p.last, p.percent
                ),
                "",
            ),
        };
        let avail = cols.saturating_sub(text::width(hint));
        frame.push_str(&move_cursor(rows, 1));
        frame.push_str(style::REVERSE);
        frame.push_str(colour);
        frame.push_str(&text::fit(
            &format!("{}{hint}", text::fit(&info, avail)),
            cols,
        ));
        frame.push_str(style::RESET);

        frame
    }
}

/// Fit `line` to `width` columns, then reverse-highlight the visible portion of
/// the character range [from, from+length). The escapes wrap the already sized
/// text (per the width-accounting rule); an off-screen range is a no-op.
fn highlighted_line(line: &str, width: usize, from: usize, length: usize) -> String {
    let fitted: Vec<char> = text::fit(line, width).chars().collect(); // exactly `width` chars
    let lo = from;
    let hi = (from + length).min(fitted.len());
    if lo >= hi {
        return fitted.into_iter().collect();
    }
    let head: String = fitted[..lo].iter().collect();
    let mid: String = fitted[lo..hi].iter().collect();
    let tail: String = fitted[hi..].iter().collect();
    format!("{head}{}{mid}{}{tail}", style::REVERSE, style::RESET)
}

#[cfg(test)]
mod tests;
