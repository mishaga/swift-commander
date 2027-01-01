//! Reads an archive so a panel can browse it as though it were a directory.
//!
//! The archive is read-only. Listing and extraction are delegated to system
//! tools — `unzip` for ZIP, `tar` (or `bsdtar`) for the tar family and for the
//! formats the local libarchive build happens to read — which avoids both a
//! third-party dependency and in-process decompressors.
//!
//! Unlike ZIP, a tar has no central directory: every listing, every view and
//! every extraction reads the archive from the start, decompressing as it goes.
//! That is why the whole listing is parsed once, when the panel enters the
//! archive, and every question about the tree is answered from memory
//! afterwards; only reading a file's bytes goes back to the tool.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::os::unix::process::CommandExt;
use std::process::{Command, Output};

use crate::file_item::FileItem;
use crate::utils::{executable, fs_util, paths};

/// Suffixes browsed through `unzip`.
const ZIP_SUFFIXES: &[&str] = &[".zip"];

/// Suffixes browsed through `tar`. Both GNU tar and libarchive detect the
/// compression from the file itself on read, so the whole family needs no
/// per-format flags — only the compressor binary being installed, which is what
/// the listing probe ends up checking.
const TAR_SUFFIXES: &[&str] = &[
    ".tar",
    ".tar.gz",
    ".tgz",
    ".taz",
    ".tar.z",
    ".tar.bz2",
    ".tbz",
    ".tbz2",
    ".tar.xz",
    ".txz",
    ".tar.lzma",
    ".tlz",
    ".tar.lz",
    ".tar.zst",
    ".tzst",
];

/// Suffixes only a libarchive-backed `tar` reads. macOS `tar` *is* libarchive,
/// so these work there out of the box; where `tar` is GNU tar the libarchive
/// front end is usually installed as `bsdtar`.
const LIBARCHIVE_SUFFIXES: &[&str] = &[".rar", ".7z"];

/// Why an entry could not be opened as an archive.
pub enum OpenFailure {
    /// The name is not one of the browsable archive suffixes — Enter on it is
    /// simply not an "open the archive" gesture, so there is nothing to report.
    NotArchive,
    /// No tool that reads this format is installed; the one to reach for.
    NoTool(&'static str),
    /// A tool ran but could not read the file: corrupt, truncated, or encrypted
    /// (a password prompt fails rather than hanging the UI, see `run`).
    Unreadable,
}

/// What kind of archive a name says it is. The suffix decides, because sniffing
/// content would mean opening every file the cursor is pointed at.
#[derive(Clone, Copy)]
enum Kind {
    Zip,
    Tar,
    Libarchive,
}

impl Kind {
    fn of(name: &str) -> Option<Kind> {
        let lower = name.to_lowercase();
        let matches = |suffixes: &[&str]| suffixes.iter().any(|s| lower.ends_with(s));
        if matches(ZIP_SUFFIXES) {
            Some(Kind::Zip)
        } else if matches(TAR_SUFFIXES) {
            Some(Kind::Tar)
        } else if matches(LIBARCHIVE_SUFFIXES) {
            Some(Kind::Libarchive)
        } else {
            None
        }
    }

    /// The tools to try, best first. Trying more than one costs nothing when the
    /// first is absent, and the listing probe rejects a tool that cannot read
    /// the format anyway (GNU tar handed a `.rar` fails and the next candidate
    /// gets its turn).
    fn backends(self) -> &'static [Backend] {
        match self {
            Kind::Zip => &[Backend::Unzip, Backend::Tar("bsdtar")],
            Kind::Tar => &[Backend::Tar("tar"), Backend::Tar("bsdtar")],
            Kind::Libarchive => &[Backend::Tar("bsdtar"), Backend::Tar("tar")],
        }
    }

    /// The tool this kind really needs — the one worth naming when nothing could
    /// read the file. It is not simply the first candidate: a `.rar` lists
    /// `bsdtar` first but also tries plain `tar`, which succeeds only where that
    /// is libarchive, so on a GNU tar system the honest report is that `bsdtar`
    /// is missing rather than that the archive is broken.
    fn required(self) -> &'static str {
        match self {
            Kind::Zip => "unzip",
            Kind::Tar => "tar",
            Kind::Libarchive => "bsdtar",
        }
    }
}

/// The tool an archive is read through. `Tar` carries the program name because
/// which binary is libarchive and which is GNU tar differs by system, and only
/// libarchive reads beyond the tar family.
#[derive(Clone, Copy)]
enum Backend {
    Unzip,
    Tar(&'static str),
}

impl Backend {
    fn program(&self) -> &'static str {
        match self {
            Backend::Unzip => "unzip",
            Backend::Tar(program) => program,
        }
    }

    fn available(&self) -> bool {
        executable::find(self.program()).is_some()
    }

    fn listing(&self, archive: &str) -> Option<Vec<Entry>> {
        match self {
            Backend::Unzip => zip_listing(archive),
            Backend::Tar(program) => tar_listing(program, archive),
        }
    }

    /// Write the member matching `pattern` to standard output.
    fn read(&self, archive: &str, pattern: &str) -> Option<Output> {
        match self {
            Backend::Unzip => run(&["unzip", "-p", &unzip_archive(archive), pattern]),
            // `--`, because a member is free to be called `--to-command=…`, and
            // tar would take that for the option and run the command.
            Backend::Tar(program) => run(&[program, "-xOf", archive, "--", pattern]),
        }
    }

    /// Extract the members matching `patterns` below `dir`, with their inner
    /// paths recreated.
    fn extract_into(&self, archive: &str, patterns: &[String], dir: &str) -> Option<Output> {
        let archive = match self {
            Backend::Unzip => unzip_archive(archive),
            Backend::Tar(_) => archive.to_string(),
        };
        let mut args = match self {
            Backend::Unzip => vec!["unzip", "-o", "-q", &archive],
            Backend::Tar(program) => vec![program, "-xf", &archive, "-C", dir, "--"],
        };
        args.extend(patterns.iter().map(String::as_str));
        if matches!(self, Backend::Unzip) {
            args.extend(["-d", dir]);
        }
        run(&args)
    }

    /// Whether the tool did all it was asked to. unzip exits with 1 for mere
    /// warnings, such as bytes in front of the archive proper.
    fn succeeded(&self, output: &Output) -> bool {
        matches!(
            (self, output.status.code()),
            (_, Some(0)) | (Backend::Unzip, Some(1))
        )
    }
}

/// One entry as the archive lists it.
struct Entry {
    /// The member name as the archive stores it — `./a/b` and `a/b/` are both
    /// possible — kept because this is the form that has to be handed back
    /// to the tool to extract it.
    stored: String,
    /// The same path normalised for browsing: no `./` prefix, no trailing `/`.
    inner: String,
    size: u64,
    is_dir: bool,
    /// For a hard link, the member holding the bytes (already normalised).
    link_to: Option<String>,
}

struct Child {
    name: String,
    is_dir: bool,
}

pub struct ArchiveReader {
    /// Full filesystem path of the archive file.
    pub path: String,
    /// The tool this archive is read through, settled when it was opened.
    backend: Backend,
    /// Whether the tool is a libarchive tar, which takes member names for
    /// patterns when extracting; GNU tar takes them literally.
    libarchive: bool,
    /// Immediate children of each directory inside the archive ("" is the
    /// root). Directories are synthesised even when the archive stores no
    /// explicit entry for them.
    children: HashMap<String, Vec<Child>>,
    /// Uncompressed size of each file entry, keyed by its full inner path.
    sizes: HashMap<String, u64>,
    /// Inner path → the member name as the archive stores it. GNU tar matches
    /// extraction patterns literally, so `sub/b.txt` finds nothing in an archive
    /// whose members are stored as `./sub/b.txt`; every call back into a tool
    /// therefore goes through the stored form.
    stored: HashMap<String, String>,
    /// Hard link → the member that holds the bytes. A tar stores the content once
    /// and lists every further name for it as an empty hard-link member, so both
    /// reading and extracting one has to go to the member it points at.
    links: HashMap<String, String>,
    /// The prefix stored names carry (`./`, or nothing) — used for directories
    /// an archive only implies and never lists.
    prefix: String,
}

impl ArchiveReader {
    /// Open `path` for browsing, choosing the first installed tool that can read
    /// it, or explain why that was not possible.
    pub fn open(path: &str) -> Result<ArchiveReader, OpenFailure> {
        let Some(kind) = Kind::of(&paths::last_component(path)) else {
            return Err(OpenFailure::NotArchive);
        };

        // Opening a pipe called `x.tar` would wait for a writer forever.
        if !fs_util::is_regular_file(path) {
            return Err(OpenFailure::Unreadable);
        }

        let mut required_missing = false;
        let mut garbled = None;
        for backend in kind.backends() {
            if !backend.available() {
                required_missing |= backend.program() == kind.required();
                continue;
            }
            let Some(entries) = backend.listing(path) else {
                continue;
            };
            // The unzip of macOS destroys the non-ASCII names it prints, and a
            // member whose name is lost cannot be extracted either. bsdtar reads
            // them right; without it a garbled listing is still better than none.
            if matches!(backend, Backend::Unzip)
                && entries
                    .iter()
                    .any(|e| e.stored.contains(char::REPLACEMENT_CHARACTER))
            {
                garbled = Some((*backend, entries));
                continue;
            }
            return Ok(ArchiveReader::new(path, *backend, &entries));
        }

        if let Some((backend, entries)) = garbled {
            return Ok(ArchiveReader::new(path, backend, &entries));
        }
        if required_missing {
            Err(OpenFailure::NoTool(kind.required()))
        } else {
            Err(OpenFailure::Unreadable)
        }
    }

    fn new(path: &str, backend: Backend, entries: &[Entry]) -> ArchiveReader {
        let mut reader = ArchiveReader {
            path: path.to_string(),
            backend,
            libarchive: matches!(backend, Backend::Tar(program) if is_libarchive(program)),
            children: HashMap::new(),
            sizes: HashMap::new(),
            stored: HashMap::new(),
            links: HashMap::new(),
            prefix: if entries.iter().any(|e| e.stored.starts_with("./")) {
                "./".to_string()
            } else {
                String::new()
            },
        };
        reader.build(entries);
        reader
    }

    // MARK: - Browsing

    /// Immediate children of `inner` ("" = archive root) as panel rows. A ".."
    /// entry always comes first so the user can step back out.
    pub fn list(&self, inner: &str) -> Vec<FileItem> {
        let mut items = vec![FileItem {
            name: "..".to_string(),
            is_dir: true,
            is_symlink: false,
            perm: 0o755,
            size: 0,
            owner: String::new(),
            group: String::new(),
            created: None,
            modified: None,
            link_target: None,
            link_broken: false,
        }];

        let mut kids: Vec<&Child> = self
            .children
            .get(inner)
            .map(|c| c.iter().collect())
            .unwrap_or_default();
        kids.sort_by(|a, b| {
            if a.is_dir != b.is_dir {
                return b.is_dir.cmp(&a.is_dir); // directories first
            }
            a.name.to_lowercase().cmp(&b.name.to_lowercase())
        });

        for kid in kids {
            let full = if inner.is_empty() {
                kid.name.clone()
            } else {
                format!("{inner}/{}", kid.name)
            };
            items.push(FileItem {
                name: kid.name.clone(),
                is_dir: kid.is_dir,
                is_symlink: false,
                perm: if kid.is_dir { 0o755 } else { 0o644 },
                size: if kid.is_dir {
                    0
                } else {
                    self.sizes.get(&full).copied().unwrap_or(0)
                },
                owner: String::new(),
                group: String::new(),
                created: None,
                modified: None,
                link_target: None,
                link_broken: false,
            });
        }
        items
    }

    /// Raw bytes of the file at `inner`, or why they cannot be had.
    pub fn read(&self, inner: &str) -> Result<Vec<u8>, String> {
        let pattern = self.pattern(&self.resolve(inner));
        match self.backend.read(&self.path, &pattern) {
            Some(output) if self.backend.succeeded(&output) => Ok(output.stdout),
            output => Err(failure("read", inner, output.as_ref())),
        }
    }

    /// Extract the entry at `inner` (a single file, or a directory and its whole
    /// subtree) onto the real filesystem at `dest`. `dest` must not yet exist;
    /// its parent must. Returns `None` on success, or a human-readable error, in
    /// which case nothing was written: a damaged file must not pass for a good
    /// one.
    pub fn extract(&self, inner: &str, dest: &str, is_directory: bool) -> Option<String> {
        let Ok(tmp_dir) = fs_util::create_temp_dir("sc-extract-") else {
            return Some("cannot create a temporary directory".to_string());
        };

        // The tools recreate the member's full inner path under tmp_dir, so the
        // result lands at tmp_dir/<the member actually pulled> — which is the
        // hard link's target when `inner` names one, since that is where the
        // bytes are.
        let source = self.resolve(inner);
        let patterns = self.patterns(&source, is_directory);
        let output = self.backend.extract_into(&self.path, &patterns, &tmp_dir);

        let extracted = paths::join(&tmp_dir, &source);
        // Not `fs_util::exists`: a member that is a symbolic link usually points
        // at something that was not extracted alongside it, and following the
        // link here would read that as "nothing came out". `move_item` carries a
        // link across as a link.
        let came_out = fs_util::entry_exists(&extracted);
        let is_empty = self.children.get(inner).is_none_or(Vec::is_empty);
        let outcome = if is_directory && is_empty && !came_out {
            // unzip matches no files in an empty directory and calls that a
            // failure, so it is recreated here.
            match fs::create_dir(dest) {
                Ok(()) => None,
                Err(_) => Some(format!("cannot create {}", paths::last_component(dest))),
            }
        } else if came_out && output.as_ref().is_some_and(|o| self.backend.succeeded(o)) {
            match fs_util::move_item(&extracted, dest) {
                Ok(()) => None,
                Err(_) => Some(format!("cannot write {}", paths::last_component(dest))),
            }
        } else {
            Some(failure("extract", inner, output.as_ref()))
        };

        let _ = fs_util::remove_item(&tmp_dir);
        outcome
    }

    /// The member that actually holds the bytes browsed as `inner`: itself,
    /// unless it is a hard link to another member.
    fn resolve(&self, inner: &str) -> String {
        match self.links.get(inner) {
            Some(target) => target.clone(),
            None => inner.to_string(),
        }
    }

    /// What to hand a tool so that it picks exactly the entry browsed as
    /// `inner`: the name the archive stores, without a trailing separator (tar
    /// matches a directory with one inconsistently), and with the characters
    /// special to the tool's pattern matching escaped.
    fn pattern(&self, inner: &str) -> String {
        let name = match self.stored.get(inner) {
            Some(stored) => stored.trim_end_matches('/').to_string(),
            None => format!("{}{inner}", self.prefix),
        };
        match self.backend {
            // unzip would also take a leading dash for an option.
            Backend::Unzip if name.starts_with('-') => format!("\\{}", escape(&name, "[*?\\")),
            Backend::Unzip => escape(&name, "[*?\\"),
            Backend::Tar(_) if self.libarchive => escape(&name, "[*?\\^$"),
            Backend::Tar(_) => name,
        }
    }

    /// Every pattern needed to extract `inner` whole. A hard link can only be
    /// made next to the member holding its bytes, so those of a directory bring
    /// along the targets that lie outside it.
    fn patterns(&self, inner: &str, is_directory: bool) -> Vec<String> {
        let mut patterns = vec![self.pattern(inner)];
        if !is_directory {
            return patterns;
        }
        // Naming a directory makes tar extract everything under it; unzip has to
        // be asked for that.
        if matches!(self.backend, Backend::Unzip) {
            patterns[0].push_str("/*");
        }
        let prefix = format!("{inner}/");
        let targets: BTreeSet<&String> = self
            .links
            .iter()
            .filter(|(link, target)| link.starts_with(&prefix) && !target.starts_with(&prefix))
            .map(|(_, target)| target)
            .collect();
        patterns.extend(targets.into_iter().map(|target| self.pattern(target)));
        patterns
    }

    // MARK: - Building the tree

    fn build(&mut self, entries: &[Entry]) {
        let mut seen: HashMap<String, HashSet<String>> = HashMap::new();

        for entry in entries {
            let parts = components(&entry.inner);
            if parts.is_empty() || is_metadata(&parts) {
                continue;
            }

            // Walk the path so every intermediate directory is registered too.
            let mut prefix = String::new();
            for (i, part) in parts.iter().enumerate() {
                let is_last = i == parts.len() - 1;
                let is_dir = !is_last || entry.is_dir;

                let already = seen.entry(prefix.clone()).or_default();
                if already.insert(part.to_string()) {
                    self.children
                        .entry(prefix.clone())
                        .or_default()
                        .push(Child {
                            name: part.to_string(),
                            is_dir,
                        });
                }

                let full = if prefix.is_empty() {
                    part.to_string()
                } else {
                    format!("{prefix}/{part}")
                };
                if is_last {
                    self.stored.insert(full.clone(), entry.stored.clone());
                    if !entry.is_dir {
                        self.sizes.insert(full.clone(), entry.size);
                    }
                }
                prefix = full;
            }
        }

        // A hard link is listed with size 0 and holds no bytes of its own: both
        // are the target member's. Recorded once the walk above has seen every
        // member, since a link can precede the member it points at.
        for entry in entries {
            let Some(target) = &entry.link_to else {
                continue;
            };
            if !self.stored.contains_key(target) {
                continue; // points outside the archive; nothing to borrow
            }
            let key = components(&entry.inner).join("/");
            if let Some(size) = self.sizes.get(target).copied() {
                self.sizes.insert(key.clone(), size);
            }
            self.links.insert(key, target.clone());
        }
    }
}

/// The usable components of an inner path: empty and current-directory
/// components dropped, and nothing at all if the path tries to climb out of the
/// archive (which would otherwise show up as a second ".." row).
fn components(inner: &str) -> Vec<&str> {
    let parts: Vec<&str> = inner
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.contains(&"..") {
        return Vec::new();
    }
    parts
}

/// True for the bookkeeping members tar leaves in a listing — a `git archive`
/// tarball starts with a `pax_global_header`, and extended headers surface as
/// `PaxHeaders.N/…` — which are metadata rather than content.
fn is_metadata(parts: &[&str]) -> bool {
    parts[0] == "pax_global_header"
        || parts
            .iter()
            .any(|p| *p == "PaxHeader" || p.starts_with("PaxHeaders"))
}

/// The browsing form of a member name: no `./` prefix, no trailing separator.
fn normalise(stored: &str) -> String {
    let mut name = stored.trim_end_matches('/');
    while let Some(rest) = name.strip_prefix("./") {
        name = rest;
    }
    name.to_string()
}

// MARK: - unzip

/// How to name the archive itself to unzip, which takes that for a pattern too:
/// `x[1].zip` would open a neighbouring `x1.zip`. Backslashes do not help here,
/// one-character sets do. Only the last component is matched.
fn unzip_archive(path: &str) -> String {
    let name: String = paths::last_component(path)
        .chars()
        .map(|ch| match ch {
            '[' | '*' | '?' => format!("[{ch}]"),
            _ => ch.to_string(),
        })
        .collect();
    paths::join(&paths::deleting_last_component(path), &name)
}

/// Parse `unzip -l` output into entries.
fn zip_listing(zip: &str) -> Option<Vec<Entry>> {
    let output = run(&["unzip", "-l", &unzip_archive(zip)])?;
    if !Backend::Unzip.succeeded(&output) {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).into_owned();

    let lines: Vec<&str> = text.split('\n').collect();
    // The header row fixes where the variable-width Name column begins.
    let header = lines
        .iter()
        .position(|l| l.contains("Length") && l.contains("Name"))?;
    let byte_offset = lines[header].find("Name")?;
    let name_start = lines[header][..byte_offset].chars().count();

    let mut entries: Vec<Entry> = Vec::new();
    // Skip the header and the dashed separator directly beneath it.
    for line in lines.iter().skip(header + 2) {
        // A dashed line marks the footer separator before the totals row.
        if line.trim_start().starts_with("---") {
            break;
        }
        let chars: Vec<char> = line.chars().collect();
        if chars.len() <= name_start {
            continue;
        }
        let name: String = chars[name_start..].iter().collect();
        let name = name.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let head: String = chars[..name_start].iter().collect();
        let size = head
            .split(' ')
            .find(|f| !f.is_empty())
            .and_then(|f| f.parse::<u64>().ok())
            .unwrap_or(0);
        entries.push(Entry {
            inner: normalise(&name),
            is_dir: name.ends_with('/'),
            stored: name,
            size,
            link_to: None,
        });
    }
    Some(entries)
}

// MARK: - tar

/// Parse `tar -tvf` output into entries.
fn tar_listing(program: &str, archive: &str) -> Option<Vec<Entry>> {
    let output = run(&[program, "-tvf", archive])?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    Some(text.split('\n').filter_map(parse_tar_line).collect())
}

/// Whether `program` is the libarchive tar rather than the GNU one.
fn is_libarchive(program: &str) -> bool {
    run(&[program, "--version"])
        .is_some_and(|output| String::from_utf8_lossy(&output.stdout).contains("libarchive"))
}

/// Parse one verbose tar listing line. Two layouts exist and both are matched:
///
/// ```text
/// -rw-r--r--  0 mishaga wheel     6 12 Aug 16:31 t/a.txt        (libarchive)
/// -rw-r--r-- mishaga/wheel        6 2026-08-12 16:31 t/a.txt    (GNU tar)
/// ```
///
/// They differ in how many fields precede the name (8 against 5) and where the
/// size sits (field 4 against 2). GNU tar joins owner and group with a `/` where
/// libarchive prints a link count, which is what tells the two apart. The name is
/// taken as the rest of the line rather than as a field, so spaces in it survive.
fn parse_tar_line(line: &str) -> Option<Entry> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 6 {
        return None;
    }
    let type_char = fields[0].chars().next()?;
    if !matches!(type_char, '-' | 'd' | 'l' | 'h' | 'b' | 'c' | 'p' | 's') {
        return None;
    }

    let gnu = fields[1].contains('/');
    let (size_field, mut name_field) = if gnu { (2, 5) } else { (4, 8) };
    // A device node has "major, minor" where a file has its size, and libarchive
    // splits that across two fields — which pushes the name along by one.
    if fields[size_field].ends_with(',') {
        name_field += 1;
    }
    let size = fields[size_field].parse::<u64>().unwrap_or(0);
    let stored = fields_from(line, name_field)?;

    // Only a link line carries a target suffix, so a file whose own name
    // contains " -> " is not mistaken for one.
    let (stored, link_to) = match type_char {
        'l' => (stored.split(" -> ").next().unwrap_or(stored), None),
        'h' => {
            let mut halves = stored.splitn(2, " link to ");
            let name = halves.next().unwrap_or(stored);
            let target = halves
                .next()
                .map(|t| normalise(&unescape(t.trim_matches('\''))));
            (name, target)
        }
        _ => (stored, None),
    };

    let stored = unescape(stored);

    Some(Entry {
        inner: normalise(&stored),
        // Only tar's own members carry a trailing separator; libarchive lists a
        // directory in a `.rar` without one, so the mode decides as well.
        is_dir: type_char == 'd' || stored.ends_with('/'),
        stored,
        size,
        link_to,
    })
}

/// A member name as stored, from the form both tars print: a backslash is
/// doubled, and a byte they consider unprintable (outside a UTF-8 locale, every
/// non-ASCII one) becomes `\n` or `\320`.
fn unescape(name: &str) -> String {
    let mut out: Vec<u8> = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        let simple = match tail.first() {
            Some(b'\\') => Some(b'\\'),
            Some(b'a') => Some(0x07),
            Some(b'b') => Some(0x08),
            Some(b't') => Some(b'\t'),
            Some(b'n') => Some(b'\n'),
            Some(b'v') => Some(0x0B),
            Some(b'f') => Some(0x0C),
            Some(b'r') => Some(b'\r'),
            _ => None,
        };
        let octal = tail
            .get(..3)
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        if let Some(value) = simple {
            out.push(value);
            rest = &tail[1..];
        } else if let Some(value) = octal {
            out.push(value);
            rest = &tail[3..];
        } else {
            out.push(byte);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The rest of `line` from its `index`-th whitespace-separated field onwards,
/// with that field's leading whitespace removed but its own text untouched.
fn fields_from(line: &str, index: usize) -> Option<&str> {
    let mut rest = line;
    for _ in 0..index {
        let start = rest.find(|c: char| !c.is_whitespace())?;
        rest = &rest[start..];
        let end = rest.find(char::is_whitespace)?;
        rest = &rest[end..];
    }
    let start = rest.find(|c: char| !c.is_whitespace())?;
    Some(&rest[start..])
}

// MARK: - Running the tools

/// Run a command via `env`, capturing its output: tool chatter (tar naming a
/// member it could not read, unzip complaining about a glob) must never reach
/// the TUI.
///
/// An archive can be encrypted, and the tools ask for its password on
/// `/dev/tty`, not on standard input — behind the TUI, where nobody sees the
/// question and everything hangs. In a session of its own the child has no
/// `/dev/tty`, so it falls back to standard input, which is empty, and fails.
fn run(args: &[&str]) -> Option<Output> {
    let mut command = Command::new("/usr/bin/env");
    command.args(args);
    // SAFETY: setsid is async-signal-safe and touches no memory of ours.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    command.output().ok()
}

/// Why `inner` could not be processed, as far as the tool's output tells.
fn failure(verb: &str, inner: &str, output: Option<&Output>) -> String {
    let name = paths::last_component(inner);
    let complaint = output
        .map(|o| String::from_utf8_lossy(&o.stderr).to_lowercase())
        .unwrap_or_default();
    if complaint.contains("password") || complaint.contains("passphrase") {
        format!("{name} is password-protected")
    } else {
        format!("could not {verb} {name}")
    }
}

/// `name` with a backslash before each of the `special` characters.
fn escape(name: &str, special: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if special.contains(ch) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests;
