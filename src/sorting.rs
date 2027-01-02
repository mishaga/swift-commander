//! The order a panel lists its entries in.

use std::cmp::{Ordering, Reverse};
use std::ffi::OsString;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::file_item::FileItem;
use crate::utils::fs_util;

/// What entries are ordered by. Saved in the settings file under these names.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SortKey {
    #[default]
    Name,
    Extension,
    Size,
    Modified,
    Created,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Sorting {
    pub key: SortKey,
    /// Against the natural order of the key, which is from A to Z for names, but
    /// the largest and the newest first for the rest.
    pub reversed: bool,
}

/// Every order there is, with its name in the choosers.
const CHOICES: [(SortKey, bool, &str); 10] = [
    (SortKey::Name, false, "Name, A to Z"),
    (SortKey::Name, true, "Name, Z to A"),
    (SortKey::Extension, false, "Extension, A to Z"),
    (SortKey::Extension, true, "Extension, Z to A"),
    (SortKey::Size, false, "Size, largest first"),
    (SortKey::Size, true, "Size, smallest first"),
    (SortKey::Modified, false, "Modified, newest first"),
    (SortKey::Modified, true, "Modified, oldest first"),
    (SortKey::Created, false, "Created, newest first"),
    (SortKey::Created, true, "Created, oldest first"),
];

impl Sorting {
    pub fn labels() -> Vec<String> {
        CHOICES
            .iter()
            .map(|(.., label)| label.to_string())
            .collect()
    }

    pub fn label(self) -> &'static str {
        CHOICES
            .iter()
            .find(|(key, reversed, _)| (*key, *reversed) == (self.key, self.reversed))
            .map_or("", |(.., label)| label)
    }

    pub fn from_label(label: &str) -> Option<Sorting> {
        CHOICES
            .iter()
            .find(|(.., l)| *l == label)
            .map(|&(key, reversed, _)| Sorting { key, reversed })
    }

    /// Order `items`: ".." first, then directories, then files. Entries the key
    /// does not tell apart go by name. A link to a directory counts as one. By size,
    /// those of unknown size come last in either direction.
    pub fn sort(self, items: &mut [FileItem]) {
        // That of a link to a directory says nothing about what is in it.
        let size = |item: &FileItem| item.size.filter(|_| !item.link_to_dir);
        items.sort_by_cached_key(|item| Place {
            sorting: self,
            group: (
                item.name != "..",
                !item.leads_to_dir(),
                self.key == SortKey::Size && size(item).is_none(),
            ),
            size: size(item),
            time: match self.key {
                SortKey::Created => item.created,
                _ => item.modified,
            },
            extension: match self.key {
                SortKey::Extension if !item.leads_to_dir() => lowercase_extension(item),
                _ => String::new(),
            },
            name: fs_util::to_string(&item.name).to_lowercase(),
            exact_name: item.name.clone(),
        });
    }
}

fn lowercase_extension(item: &FileItem) -> String {
    let extension = Path::new(&item.name).extension().unwrap_or_default();
    fs_util::to_string(extension).to_lowercase()
}

/// Compare names the way people do: a number in them goes by its value, so that
/// `file2` comes before `file10`.
fn natural_order(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        let (number_a, number_b) = (leading_digits(a), leading_digits(b));
        if !number_a.is_empty() && !number_b.is_empty() {
            (a, b) = (&a[number_a.len()..], &b[number_b.len()..]);
            // Of any length, so not parsed: without zeros in front the longer one
            // is the greater.
            let value_a = number_a.trim_start_matches('0');
            let value_b = number_b.trim_start_matches('0');
            let order = (value_a.len(), value_a).cmp(&(value_b.len(), value_b));
            if order.is_ne() {
                return order;
            }
            continue;
        }
        let (mut rest_a, mut rest_b) = (a.chars(), b.chars());
        match (rest_a.next(), rest_b.next()) {
            (None, None) => return Ordering::Equal,
            (x, y) if x != y => return x.cmp(&y),
            _ => (a, b) = (rest_a.as_str(), rest_b.as_str()),
        }
    }
}

fn leading_digits(text: &str) -> &str {
    let end = text.find(|ch: char| !ch.is_ascii_digit());
    &text[..end.unwrap_or(text.len())]
}

/// Everything the place of one entry depends on.
#[derive(PartialEq, Eq)]
struct Place {
    sorting: Sorting,
    group: (bool, bool, bool),
    size: Option<u64>,
    time: Option<std::time::SystemTime>,
    extension: String,
    name: String,
    exact_name: OsString,
}

impl Ord for Place {
    fn cmp(&self, other: &Place) -> Ordering {
        let by_name = natural_order(&self.name, &other.name);
        let by_key = match self.sorting.key {
            SortKey::Name => by_name,
            SortKey::Extension => self.extension.cmp(&other.extension),
            SortKey::Size => Reverse(self.size).cmp(&Reverse(other.size)),
            SortKey::Modified | SortKey::Created => Reverse(self.time).cmp(&Reverse(other.time)),
        };
        let by_key = if self.sorting.reversed {
            by_key.reverse()
        } else {
            by_key
        };
        self.group
            .cmp(&other.group)
            .then(by_key)
            .then(by_name)
            .then_with(|| self.exact_name.cmp(&other.exact_name))
    }
}

impl PartialOrd for Place {
    fn partial_cmp(&self, other: &Place) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests;
