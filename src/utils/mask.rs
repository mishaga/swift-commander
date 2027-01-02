//! Masks of file names, such as `*.jpg;*.png`.
//!
//! `*` stands for any characters or none, `?` for exactly one, and `;` separates masks, any of
//! which will do. There are no `[sets]`: brackets are common in names, and would have to be
//! escaped. Names are compared as in the searches (see `search_text`).

use super::search_text;

pub struct Mask {
    patterns: Vec<Vec<char>>,
}

impl Mask {
    /// `None` if there is nothing in `text` to compare names with.
    pub fn new(text: &str) -> Option<Mask> {
        let patterns: Vec<Vec<char>> = text
            .split(';')
            .map(str::trim)
            .filter(|pattern| !pattern.is_empty())
            .map(|pattern| search_text::folded(pattern).chars().collect())
            .collect();
        (!patterns.is_empty()).then_some(Mask { patterns })
    }

    /// Whether the whole of `name` is as one of the patterns tells.
    pub fn matches(&self, name: &str) -> bool {
        let name: Vec<char> = search_text::folded(name).chars().collect();
        self.patterns.iter().any(|pattern| fits(pattern, &name))
    }
}

/// On a mismatch only the last `*` is given one more character: what the ones before it took
/// need not change. So many of them do not make it slow.
fn fits(pattern: &[char], name: &[char]) -> bool {
    let (mut at, mut place) = (0, 0);
    // What follows the last `*`, and where in the name that was tried.
    let mut retry: Option<(usize, usize)> = None;
    while place < name.len() {
        match pattern.get(at) {
            Some('*') => {
                at += 1;
                retry = Some((at, place));
            }
            Some(&ch) if ch == '?' || ch == name[place] => {
                at += 1;
                place += 1;
            }
            _ => {
                let Some((after, tried)) = retry else {
                    return false;
                };
                (at, place) = (after, tried + 1);
                retry = Some((at, place));
            }
        }
    }
    pattern[at..].iter().all(|ch| *ch == '*')
}

#[cfg(test)]
mod tests;
