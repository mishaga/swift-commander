//! Finds out whether the names in a ZIP file are in CP866.
//!
//! The format says nothing about it: a name is either marked as UTF-8 or is in
//! whatever the system that made the archive used, which for Russian versions of
//! Windows is CP866. The tools have to be told, so the central directory is read
//! here, just for the names.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Length of the record at the very end of the file, without its comment.
const END_LENGTH: usize = 22;
/// The comment after it may be this long.
const MAX_COMMENT: usize = 0xFFFF;
/// Length of a central directory header, without the name and what follows.
const HEADER_LENGTH: usize = 46;
/// Enough for a million names; a bigger directory is not worth the wait.
const MAX_DIRECTORY: u64 = 128 << 20;

/// Set for a name in UTF-8.
const UTF8_FLAG: u16 = 0x800;
/// Extra field with the name in UTF-8, which the tools prefer.
const UNICODE_PATH: u16 = 0x7075;

pub fn are_cp866(path: &Path) -> bool {
    central_directory(path).is_some_and(|directory| look_like_cp866(&unmarked_names(&directory)))
}

fn central_directory(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let tail_start = length.saturating_sub((END_LENGTH + MAX_COMMENT) as u64);
    file.seek(SeekFrom::Start(tail_start)).ok()?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06")?;

    let size = number(&tail, end + 12, 4)? as u64;
    // The directory ends where this record starts. Its recorded offset is not
    // used: it is wrong if something was put in front of the archive.
    let start = (tail_start + end as u64).checked_sub(size)?;
    if size > MAX_DIRECTORY {
        return None; // or a ZIP64, where the real size is elsewhere
    }
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut directory = Vec::new();
    file.take(size).read_to_end(&mut directory).ok()?;
    Some(directory)
}

/// The little-endian number in `length` bytes of `data` at `at`.
fn number(data: &[u8], at: usize, length: usize) -> Option<usize> {
    let bytes = data.get(at..at + length)?;
    Some(bytes.iter().rev().fold(0, |n, &b| n << 8 | usize::from(b)))
}

/// The names nothing is said about the encoding of.
fn unmarked_names(mut directory: &[u8]) -> Vec<&[u8]> {
    let mut names = Vec::new();
    while directory.starts_with(b"PK\x01\x02") {
        let field = |at| number(directory, at, 2);
        let (Some(flags), Some(name), Some(extra), Some(comment)) =
            (field(8), field(28), field(30), field(32))
        else {
            break;
        };
        let (name_end, extra_end) = (HEADER_LENGTH + name, HEADER_LENGTH + name + extra);
        let (Some(name), Some(extra), Some(rest)) = (
            directory.get(HEADER_LENGTH..name_end),
            directory.get(name_end..extra_end),
            directory.get(extra_end + comment..),
        ) else {
            break;
        };
        if flags & usize::from(UTF8_FLAG) == 0 && !has_field(extra, UNICODE_PATH) {
            names.push(name);
        }
        directory = rest;
    }
    names
}

fn has_field(mut extra: &[u8], id: u16) -> bool {
    while let (Some(found), Some(length)) = (number(extra, 0, 2), number(extra, 2, 2)) {
        if found == usize::from(id) {
            return true;
        }
        extra = extra.get(4 + length..).unwrap_or(&[]);
    }
    false
}

/// Whether `names` make sense as Russian. Other encodings have letters at the
/// same codes: `é` of Western Europe is `В` here. What tells them apart is that
/// it stands among Latin letters, while a Russian word is Russian throughout.
fn look_like_cp866(names: &[&[u8]]) -> bool {
    if names.iter().all(|name| std::str::from_utf8(name).is_ok()) {
        return false; // plain ASCII, or UTF-8 that merely is not marked
    }
    // А–Я а–п, р–я Ё ё, №
    let is_russian = |b: u8| matches!(b, 0x80..=0xAF | 0xE0..=0xF1 | 0xFC);
    let (mut russian_pairs, mut mixed_pairs) = (0, 0);
    for name in names {
        if name.iter().any(|&b| !b.is_ascii() && !is_russian(b)) {
            return false;
        }
        for pair in name.windows(2) {
            match (is_russian(pair[0]), is_russian(pair[1])) {
                (true, true) => russian_pairs += 1,
                (true, false) if pair[1].is_ascii_alphabetic() => mixed_pairs += 1,
                (false, true) if pair[0].is_ascii_alphabetic() => mixed_pairs += 1,
                _ => {}
            }
        }
    }
    russian_pairs >= mixed_pairs
}

/// A ZIP file with stored (not compressed) members called `names`, each holding
/// `content`. No tool makes one with names in an old encoding.
#[cfg(test)]
pub fn test_zip(names: &[&[u8]], flags: u16, content: &[u8]) -> Vec<u8> {
    // CRC-32, bit by bit
    let crc = !content.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 * (crc & 1))
        })
    });
    let (mut zip, mut directory) = (Vec::new(), Vec::new());
    for name in names {
        let mut common = Vec::new(); // what both headers have
        for field in [20, flags, 0, 0, 0x21] {
            common.extend(field.to_le_bytes());
        }
        common.extend(crc.to_le_bytes());
        let size = (content.len() as u32).to_le_bytes();
        common.extend([size, size].concat());
        common.extend((name.len() as u16).to_le_bytes());
        common.extend([0; 2]);

        directory.extend(b"PK\x01\x02\x14\x00");
        directory.extend(&common);
        directory.extend([0; 10]);
        directory.extend((zip.len() as u32).to_le_bytes());
        directory.extend(*name);

        zip.extend(b"PK\x03\x04");
        zip.extend(common);
        zip.extend(*name);
        zip.extend(content);
    }
    let start = zip.len() as u32;
    let count = (names.len() as u16).to_le_bytes();
    zip.extend(&directory);
    zip.extend(b"PK\x05\x06\0\0\0\0");
    zip.extend([count, count].concat());
    zip.extend((directory.len() as u32).to_le_bytes());
    zip.extend(start.to_le_bytes());
    zip.extend([0; 2]);
    zip
}

#[cfg(test)]
mod tests;
