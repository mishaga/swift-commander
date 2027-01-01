//! String helpers for fixed-width terminal layout. Widths are measured in
//! terminal columns: a CJK character or an emoji takes two, a combining mark none.
//!
//! Everything shown passes through these helpers, so they are also where control
//! characters are stopped: a file name may contain any of them, and an escape
//! sequence in one would otherwise be obeyed by the terminal.

use super::char_width;

/// What to show for `ch`. A control character gets a stand-in (C1 ones too:
/// U+009B starts an escape sequence just like `ESC [`).
///
/// `None` for characters that only affect their neighbours: joiners, emoji
/// modifiers, direction overrides. Terminals disagree on how wide the result is
/// (a family emoji is two columns in one and six in another), while the parts on
/// their own are the same everywhere; and an override could disguise a name.
pub fn printable(ch: char) -> Option<char> {
    match ch {
        '\u{AD}'
        | '\u{61C}'
        | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{FEFF}'
        | '\u{1F3FB}'..='\u{1F3FF}'
        | '\u{E0000}'..='\u{E0FFF}' => None,
        _ if ch.is_control() => Some('?'),
        _ => Some(ch),
    }
}

/// Columns `ch` takes once it has gone through `printable`.
pub fn char_width(ch: char) -> usize {
    printable(ch).map_or(0, char_width::of)
}

/// The longest start of `s` that fits `width` columns, and the columns it takes.
fn head(s: &str, width: usize) -> (String, usize) {
    let mut out = String::new();
    let mut used = 0;
    for ch in s.chars().filter_map(printable) {
        let w = char_width::of(ch);
        if used + w > width {
            break;
        }
        out.push(ch);
        used += w;
    }
    (out, used)
}

/// The longest end of `s` that fits `width` columns, and the columns it takes.
/// It never starts with a combining mark cut off from its letter.
fn tail(s: &str, width: usize) -> (String, usize) {
    let chars: Vec<char> = s.chars().filter_map(printable).collect();
    let mut start = chars.len();
    let mut used = 0;
    for (i, &ch) in chars.iter().enumerate().rev() {
        let w = char_width::of(ch);
        if used + w > width {
            break;
        }
        used += w;
        if w > 0 {
            start = i;
        }
    }
    (chars[start..].iter().collect(), used)
}

/// Pad with trailing spaces, or truncate with a trailing `~`, to exactly `width`.
pub fn fit(s: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let (mut out, mut used) = if self::width(s) > width {
        let (mut out, used) = head(s, width - 1);
        out.push('~');
        (out, used + 1)
    } else {
        head(s, width)
    };
    // Also after the `~`: a wide character may not have fitted by one column.
    while used < width {
        out.push(' ');
        used += 1;
    }
    out
}

/// Like `fit`, but when too long keeps the RIGHTMOST characters and marks the
/// cut with a leading `...`. Use for paths, where the tail (the current
/// directory) matters more than the root.
pub fn fit_tail(s: &str, width: usize) -> String {
    const ELLIPSIS: &str = "...";
    if self::width(s) <= width {
        return fit(s, width);
    }
    let mark = if width > ELLIPSIS.len() { ELLIPSIS } else { "" };
    let (end, used) = tail(s, width - mark.len());
    format!("{mark}{end}{}", spaces(width - mark.len() - used))
}

/// Left-justify (pad right) to `width`, truncating with `~` if needed.
pub fn pad(s: &str, width: usize) -> String {
    fit(s, width)
}

/// Right-justify (pad left) to `width`, keeping the rightmost characters if too
/// long.
pub fn rjust(s: &str, width: usize) -> String {
    let (end, used) = tail(s, width);
    format!("{}{end}", spaces(width - used))
}

/// Number of display columns `s` occupies.
pub fn width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

/// A run of `n` spaces (never negative — callers pass saturating differences).
pub fn spaces(n: usize) -> String {
    " ".repeat(n)
}

#[cfg(test)]
mod tests;
