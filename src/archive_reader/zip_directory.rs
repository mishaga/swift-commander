//! Reads the central directory of a ZIP file: what it says about its members and the
//! tools do not pass on.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::SystemTime;

use super::{Details, Entry};
use crate::file_item;
use crate::utils::date_format;

/// Length of the record at the very end of the file, without its comment.
const END_LENGTH: usize = 22;
/// The comment after it may be this long.
const MAX_COMMENT: usize = 0xFFFF;
/// Length of a central directory header, without the name and what follows.
const HEADER_LENGTH: usize = 46;
/// Length of the two records a ZIP64 has in front of that at the end: the real sizes,
/// and where to find them.
const END64_LENGTH: usize = 56;
const LOCATOR64_LENGTH: usize = 20;
/// Enough for a million names; a bigger directory is not worth the wait.
const MAX_DIRECTORY: u64 = 128 << 20;

/// Extra field with Unix timestamps.
const UNIX_TIMES: usize = 0x5455;

/// Systems a member can come from that have Unix permissions: Unix and macOS.
const UNIX_SYSTEMS: [usize; 2] = [3, 19];
const TYPE_MASK: u32 = 0o170000;
const SYMLINK: u32 = 0o120000;

/// The central directory as it is in the file.
pub struct ZipDirectory {
    bytes: Vec<u8>,
    /// Where the header of each member starts, by its name.
    places: HashMap<Vec<u8>, usize>,
}

/// What it has about one member.
pub struct Member<'a> {
    header: &'a [u8],
    /// In whatever encoding, see `zip_names`.
    pub name: &'a [u8],
    extra: &'a [u8],
}

impl ZipDirectory {
    pub fn read(path: &Path) -> Option<ZipDirectory> {
        let mut file = File::open(path).ok()?;
        let length = file.metadata().ok()?.len();
        let tail_start = length.saturating_sub((END_LENGTH + MAX_COMMENT) as u64);
        file.seek(SeekFrom::Start(tail_start)).ok()?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail).ok()?;
        let mut end = tail.windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let mut size = number(&tail, end + 12, 4)? as u64;
        let end64 = end.checked_sub(END64_LENGTH + LOCATOR64_LENGTH);
        if let Some(end64) = end64.filter(|&at| tail[at..].starts_with(b"PK\x06\x06")) {
            end = end64;
            size = number(&tail, end + 40, 8)? as u64;
        }
        // The directory ends where this record starts. Its recorded offset is not
        // used: it is wrong if something was put in front of the archive.
        let start = (tail_start + end as u64).checked_sub(size)?;
        if size > MAX_DIRECTORY {
            return None;
        }
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut directory = Vec::new();
        file.take(size).read_to_end(&mut directory).ok()?;
        Some(ZipDirectory::new(directory))
    }

    fn new(bytes: Vec<u8>) -> ZipDirectory {
        let places = members_of(&bytes).map(|(at, member)| (member.name.to_vec(), at));
        ZipDirectory {
            places: places.collect(),
            bytes,
        }
    }

    pub fn members(&self) -> impl Iterator<Item = Member<'_>> {
        members_of(&self.bytes).map(|(_, member)| member)
    }

    /// Complete what a tool has listed. A member is found by its name, which fails
    /// only for one the tool had to convert; it keeps what the listing says.
    pub fn describe(&self, entries: &mut [Entry]) {
        for entry in entries {
            let place = self.places.get(entry.stored.as_encoded_bytes());
            if let Some((member, _)) = place.and_then(|&at| member_at(&self.bytes, at)) {
                member.describe(&mut entry.details);
            }
        }
    }
}

/// The members in the directory `bytes`, each with the place of its header.
fn members_of(bytes: &[u8]) -> impl Iterator<Item = (usize, Member<'_>)> {
    let mut next = 0;
    std::iter::from_fn(move || {
        let at = next;
        let (member, end) = member_at(bytes, at)?;
        next = end;
        Some((at, member))
    })
}

/// The member whose header starts at `at`, and where the next one does.
fn member_at(bytes: &[u8], at: usize) -> Option<(Member<'_>, usize)> {
    let header = bytes.get(at..)?;
    if !header.starts_with(b"PK\x01\x02") {
        return None;
    }
    let name_end = HEADER_LENGTH + number(header, 28, 2)?;
    let extra_end = name_end + number(header, 30, 2)?;
    let end = extra_end + number(header, 32, 2)?;
    let member = Member {
        name: header.get(HEADER_LENGTH..name_end)?,
        extra: header.get(name_end..extra_end)?,
        header: header.get(..HEADER_LENGTH)?,
    };
    (end <= header.len()).then_some((member, at + end))
}

impl Member<'_> {
    pub fn has_flag(&self, flag: usize) -> bool {
        self.number(8) & flag != 0
    }

    pub fn has_field(&self, id: usize) -> bool {
        field(self.extra, id).is_some()
    }

    /// The two-byte number at `at` of the header, which is long enough.
    fn number(&self, at: usize) -> usize {
        number(self.header, at, 2).unwrap_or(0)
    }

    fn describe(&self, details: &mut Details) {
        let mode = self.number(40) as u32;
        if mode != 0 && UNIX_SYSTEMS.contains(&usize::from(self.header[5])) {
            details.perm = Some(mode & 0o7777);
            details.is_symlink = mode & TYPE_MASK == SYMLINK;
            details.special = file_item::special_letter(mode);
        }
        if let Some(time) = self.unix_time().or_else(|| self.dos_time()) {
            details.modified = Some(time);
            details.day_only = false;
        }
    }

    fn unix_time(&self) -> Option<SystemTime> {
        let times = field(self.extra, UNIX_TIMES)?;
        let (flags, times) = times.split_first()?;
        if flags & 1 == 0 {
            return None; // it has other times, but not this one
        }
        let seconds = i32::from_le_bytes(times.get(..4)?.try_into().ok()?);
        date_format::from_unix(seconds.into())
    }

    /// The local time every member has, to two seconds.
    fn dos_time(&self) -> Option<SystemTime> {
        let (time, date) = (self.number(12) as i32, self.number(14) as i32);
        date_format::from_local(
            (1980 + (date >> 9), date >> 5 & 15, date & 31),
            (time >> 11, time >> 5 & 63, (time & 31) * 2),
        )
    }
}

/// The little-endian number in `length` bytes of `data` at `at`.
fn number(data: &[u8], at: usize, length: usize) -> Option<usize> {
    let bytes = data.get(at..at + length)?;
    Some(bytes.iter().rev().fold(0, |n, &b| n << 8 | usize::from(b)))
}

/// The content of the extra field called `id`.
fn field(mut extra: &[u8], id: usize) -> Option<&[u8]> {
    loop {
        let (found, length) = (number(extra, 0, 2)?, number(extra, 2, 2)?);
        let content = extra.get(4..4 + length);
        if found == id {
            return content;
        }
        content?;
        extra = &extra[4 + length..];
    }
}

#[cfg(test)]
mod tests;
