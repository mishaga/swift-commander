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
    /// does not tell apart go by name.
    pub fn sort(self, items: &mut [FileItem]) {
        items.sort_by_cached_key(|item| Place {
            sorting: self,
            group: (item.name != "..", !item.is_dir),
            // The size of a directory says nothing about what is in it.
            size: item.size.filter(|_| !item.is_dir),
            time: match self.key {
                SortKey::Created => item.created,
                _ => item.modified,
            },
            extension: match self.key {
                SortKey::Extension if !item.is_dir => lowercase_extension(item),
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

/// Everything the place of one entry depends on.
#[derive(PartialEq, Eq)]
struct Place {
    sorting: Sorting,
    group: (bool, bool),
    size: Option<u64>,
    time: Option<std::time::SystemTime>,
    extension: String,
    name: String,
    exact_name: OsString,
}

impl Ord for Place {
    fn cmp(&self, other: &Place) -> Ordering {
        let by_name = self.name.cmp(&other.name);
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
