//! Finds out whether the names in a ZIP file are in CP866.
//!
//! The format says nothing about it: a name is either marked as UTF-8 or is in
//! whatever the system that made the archive used, which for Russian versions of
//! Windows is CP866. The tools have to be told, so the names are looked at here.

use super::zip_directory::ZipDirectory;

/// Set for a name in UTF-8.
const UTF8_FLAG: usize = 0x800;
/// Extra field with the name in UTF-8, which the tools prefer.
const UNICODE_PATH: usize = 0x7075;

pub fn are_cp866(directory: &ZipDirectory) -> bool {
    // Those nothing is said about the encoding of.
    let unmarked = directory
        .members()
        .filter(|member| !member.has_flag(UTF8_FLAG) && !member.has_field(UNICODE_PATH));
    let names: Vec<&[u8]> = unmarked.map(|member| member.name).collect();
    look_like_cp866(&names)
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
