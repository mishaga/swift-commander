//! Reads an archive so a panel can browse it as though it were a directory.
//!
//! The archive is read-only. Listing and extraction are delegated to system
//! tools — `unzip` for ZIP, `tar` (or `bsdtar`) for the tar family and for the
//! formats the local libarchive build happens to read, `gzip` and its kin for a
//! single compressed file — which avoids both a third-party dependency and
//! in-process decompressors.
//!
//! Unlike ZIP, a tar has no central directory: every listing, every view and
//! every extraction reads the archive from the start, decompressing as it goes.
//! That is why the whole listing is parsed once, when the panel enters the
//! archive (see `Opening`), and every question about the tree is answered from memory
//! afterwards; only reading a file's bytes goes back to the tool.

mod extraction;
mod listing;
mod opening;
mod tar_dates;
mod tool;
mod zip_directory;
mod zip_names;

pub use extraction::Extraction;
pub use opening::{OpenFailure, Opened, Opening};

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

use crate::file_item::FileItem;
use crate::utils::removal::Stamp;
use crate::utils::tally::Tally;
use crate::utils::{executable, paths, search_text};

/// Suffixes browsed through `unzip`. The Java ones are ZIP files too.
const ZIP_SUFFIXES: &[&str] = &[".zip", ".jar", ".war", ".ear"];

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
    ".tar.zstd",
    ".tzst",
];

/// Suffixes only a libarchive-backed `tar` reads. macOS `tar` *is* libarchive,
/// so these work there out of the box; where `tar` is GNU tar the libarchive
/// front end is usually installed as `bsdtar`.
const LIBARCHIVE_SUFFIXES: &[&str] = &[
    ".rar", ".7z", ".tar.lz4", ".cab", ".ar", ".deb", ".rpm", ".cpio", ".xar",
];

/// Suffixes of a single compressed file, which is browsed as an archive with one
/// member, and the programs that unpack it. Looked at last: `.tar.gz` is a tar.
const FILTER_SUFFIXES: &[(&str, &[Backend])] = &[
    (".gz", &[Backend::Filter("gzip"), BSDCAT]),
    (".z", &[Backend::Filter("gzip"), BSDCAT]),
    (".bz2", &[Backend::Filter("bzip2"), BSDCAT]),
    (".xz", &[Backend::Filter("xz"), BSDCAT]),
    (".lzma", &[Backend::Filter("xz"), BSDCAT]),
    (".lz", &[Backend::Filter("lzip"), BSDCAT]),
    (".lz4", &[Backend::Filter("lz4"), BSDCAT]),
    (".zst", &[Backend::Filter("zstd"), BSDCAT]),
    (".zstd", &[Backend::Filter("zstd"), BSDCAT]),
];

/// The libarchive front end that unpacks whatever compression it recognises.
const BSDCAT: Backend = Backend::Filter("bsdcat");

/// The character set of names in ZIP files made by Russian versions of Windows.
const CP866: &str = "CP866";

/// What kind of archive a name says it is. The suffix decides, because sniffing
/// content would mean opening every file the cursor is pointed at.
#[derive(Clone, Copy)]
enum Kind {
    Zip,
    Tar,
    Libarchive,
    /// One compressed file, with the tools for its compression.
    Filter(&'static [Backend]),
}

impl Kind {
    fn of(name: &OsStr) -> Option<Kind> {
        let lower = name.as_bytes().to_ascii_lowercase();
        // `.zip` alone is a hidden file, not an archive without a name.
        let ends_with = |s: &str| lower.len() > s.len() && lower.ends_with(s.as_bytes());
        let matches = |suffixes: &[&str]| suffixes.iter().any(|s| ends_with(s));
        if matches(ZIP_SUFFIXES) {
            Some(Kind::Zip)
        } else if matches(TAR_SUFFIXES) {
            Some(Kind::Tar)
        } else if matches(LIBARCHIVE_SUFFIXES) {
            Some(Kind::Libarchive)
        } else {
            FILTER_SUFFIXES
                .iter()
                .find(|(suffix, _)| ends_with(suffix))
                .map(|(_, tools)| Kind::Filter(tools))
        }
    }

    /// The tools to try, best first. Trying more than one costs nothing when the
    /// first is absent, and the listing probe rejects a tool that cannot read
    /// the format anyway (GNU tar handed a `.rar` fails and the next candidate
    /// gets its turn).
    fn backends(self) -> &'static [Backend] {
        match self {
            Kind::Zip => &[Backend::Unzip(None), Backend::Tar("bsdtar", None)],
            Kind::Tar => &[Backend::Tar("tar", None), Backend::Tar("bsdtar", None)],
            Kind::Libarchive => &[Backend::Tar("bsdtar", None), Backend::Tar("tar", None)],
            Kind::Filter(tools) => tools,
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
            Kind::Filter(tools) => tools[0].program(),
        }
    }
}

/// The tools to try first for a ZIP whose names are in CP866. Not every `unzip`
/// has the option; one without it fails, and the next candidate gets its turn.
const CP866_BACKENDS: [Backend; 2] = [
    Backend::Tar("bsdtar", Some(CP866)),
    Backend::Unzip(Some(CP866)),
];

/// The tool an archive is read through. `Tar` carries the program name because
/// which binary is libarchive and which is GNU tar differs by system, and only
/// libarchive reads beyond the tar family. The character set is that of the
/// names in a ZIP, if it has to be told.
#[derive(Clone, Copy)]
enum Backend {
    Unzip(Option<&'static str>),
    Tar(&'static str, Option<&'static str>),
    /// Unpacks its standard input to its standard output.
    Filter(&'static str),
}

impl Backend {
    fn program(&self) -> &'static str {
        match self {
            Backend::Unzip(_) => "unzip",
            Backend::Tar(program, _) | Backend::Filter(program) => program,
        }
    }

    fn available(&self) -> bool {
        executable::find(self.program()).is_some()
    }

    /// The tool, with the options it needs whatever it is to do.
    fn command(&self) -> Command {
        let mut command = match self {
            Backend::Unzip(None) | Backend::Tar(_, None) => command(&[self.program()]),
            // The names come out in the encoding of the locale, so it has to be
            // one that has all the letters.
            Backend::Unzip(Some(charset)) => {
                command(&["LC_ALL=C.UTF-8", "unzip", "-O", charset, "-I", charset])
            }
            Backend::Tar(program, Some(charset)) => command(&[
                "LC_ALL=C.UTF-8",
                program,
                "--options",
                &format!("hdrcharset={charset}"),
            ]),
            Backend::Filter("bsdcat") => command(&["bsdcat"]),
            Backend::Filter(program) => command(&[program, "-dc"]),
        };
        speak_english(&mut command);
        command
    }

    /// The command that prints what is in the archive. Of a compressed file it unpacks
    /// the only member there is.
    fn list(&self, archive: &Path) -> Option<Command> {
        let mut command = self.command();
        match self {
            Backend::Unzip(_) => command.arg("-l").arg(unzip_archive(archive)),
            // The owner and the group are asked for as numbers: a name may contain
            // spaces (`domain users`), which would shift the fields after it.
            Backend::Tar(..) => command.args(["--numeric-owner", "-tvf"]).arg(archive),
            Backend::Filter(_) => return self.read(archive, OsStr::new("")),
        };
        Some(command)
    }

    /// The command that writes the member matching `pattern` to standard output.
    fn read(&self, archive: &Path, pattern: &OsStr) -> Option<Command> {
        let mut command = self.command();
        match self {
            Backend::Unzip(_) => command.arg("-p").arg(unzip_archive(archive)).arg(pattern),
            // `--`, because a member is free to be called `--to-command=…`, and
            // tar would take that for the option and run the command.
            Backend::Tar(..) => command.arg("-xOf").arg(archive).arg("--").arg(pattern),
            // Not by name: the tools have opinions about suffixes.
            Backend::Filter(_) => command.stdin(File::open(archive).ok()?),
        };
        Some(command)
    }

    /// The command that extracts the members matching `patterns` below `dir`,
    /// with their inner paths recreated. `None` for a filter, which can only
    /// `read`.
    fn extract_into(&self, archive: &Path, patterns: &[OsString], dir: &Path) -> Option<Command> {
        let mut command = self.command();
        match self {
            Backend::Unzip(_) => command
                .args(["-o", "-q"])
                .arg(unzip_archive(archive))
                .args(patterns)
                .arg("-d")
                .arg(dir),
            Backend::Tar(..) => command
                .arg("-xf")
                .arg(archive)
                .arg("-C")
                .arg(dir)
                .arg("--")
                .args(patterns),
            Backend::Filter(_) => return None,
        };
        Some(command)
    }

    /// Whether the tool did all it was asked to. unzip exits with 1 for mere
    /// warnings, such as bytes in front of the archive proper, and gzip with 2,
    /// such as bytes after it.
    fn succeeded(&self, code: Option<i32>) -> bool {
        matches!(
            (self, code),
            (_, Some(0)) | (Backend::Unzip(_), Some(1)) | (Backend::Filter("gzip"), Some(2))
        )
    }
}

/// One entry as the archive lists it.
struct Entry {
    /// The member name as the archive stores it — `./a/b` and `a/b/` are both
    /// possible — kept because this is the form that has to be handed back
    /// to the tool to extract it.
    stored: OsString,
    /// The same path normalised for browsing: no `./` prefix, no trailing `/`.
    /// Empty if there is nothing to browse, see `normalise`.
    inner: PathBuf,
    /// `None` if the archive does not tell.
    size: Option<u64>,
    is_dir: bool,
    /// For a hard link, the member holding the bytes (already normalised).
    link_to: Option<PathBuf>,
    details: Details,
}

/// What an archive may tell about a member besides its name and size.
#[derive(Clone, Default)]
struct Details {
    perm: Option<u32>,
    modified: Option<SystemTime>,
    /// Whether `modified` is only known to the day.
    day_only: bool,
    is_symlink: bool,
    /// See `FileItem::special`.
    special: Option<char>,
    link_target: Option<PathBuf>,
}

impl Details {
    fn apply(&self, item: FileItem) -> FileItem {
        FileItem {
            perm: self.perm.unwrap_or(item.perm),
            modified: self.modified,
            modified_day_only: self.day_only,
            is_symlink: self.is_symlink,
            special: self.special,
            link_target: self.link_target.clone(),
            ..item
        }
    }
}

struct Child {
    name: OsString,
    is_dir: bool,
}

pub struct ArchiveReader {
    /// Full filesystem path of the archive file.
    pub path: PathBuf,
    /// What the file was like when it was opened.
    stamp: Option<Stamp>,
    /// The tool this archive is read through, settled when it was opened.
    backend: Backend,
    /// Whether the tool is a libarchive tar, which takes member names for
    /// patterns when extracting; GNU tar takes them literally.
    libarchive: bool,
    /// Immediate children of each directory inside the archive ("" is the
    /// root). Directories are synthesised even when the archive stores no
    /// explicit entry for them.
    children: HashMap<PathBuf, Vec<Child>>,
    /// Uncompressed size of each file entry, keyed by its full inner path.
    sizes: HashMap<PathBuf, u64>,
    /// Permissions, dates and the like of each entry the archive lists.
    details: HashMap<PathBuf, Details>,
    /// Full inner paths of the files, in the order the archive has them.
    files: Vec<PathBuf>,
    /// Inner path → the member name as the archive stores it. GNU tar matches
    /// extraction patterns literally, so `sub/b.txt` finds nothing in an archive
    /// whose members are stored as `./sub/b.txt`; every call back into a tool
    /// therefore goes through the stored form.
    stored: HashMap<PathBuf, OsString>,
    /// Hard link → the member that holds the bytes. A tar stores the content once
    /// and lists every further name for it as an empty hard-link member, so both
    /// reading and extracting one has to go to the member it points at.
    links: HashMap<PathBuf, PathBuf>,
    /// The prefix stored names carry (`./`, or nothing) — used for directories
    /// an archive only implies and never lists.
    prefix: &'static str,
}

impl ArchiveReader {
    /// Whether a file called `name` is one `Opening` would try to read.
    pub fn is_archive_name(name: &OsStr) -> bool {
        Kind::of(name).is_some()
    }

    /// Whether the file has changed since it was opened. One that is gone has not.
    pub fn is_outdated(&self) -> bool {
        stamp_of(&self.path).is_some_and(|stamp| Some(stamp) != self.stamp)
    }

    // MARK: - Browsing

    /// Whether `inner` is a directory in the archive ("" is its root).
    pub fn has_directory(&self, inner: &Path) -> bool {
        let (Some(parent), Some(name)) = (inner.parent(), inner.file_name()) else {
            return true;
        };
        let siblings = self.children.get(parent).into_iter().flatten();
        siblings
            .into_iter()
            .any(|kid| kid.is_dir && kid.name == name)
    }

    /// Immediate children of `inner` ("" = archive root) as panel rows, in the
    /// order of the archive. A ".." entry always comes first so the user can step
    /// back out.
    pub fn list(&self, inner: impl AsRef<Path>) -> Vec<FileItem> {
        let inner = inner.as_ref();
        let directory = |name: OsString| FileItem {
            is_dir: true,
            perm: 0o755,
            ..FileItem::in_archive(name)
        };
        let kids = self.children.get(inner).into_iter().flatten();
        let items = kids.map(|kid| {
            let path = inner.join(&kid.name);
            let item = if kid.is_dir {
                directory(kid.name.clone())
            } else {
                FileItem {
                    size: self.sizes.get(&path).copied(),
                    ..FileItem::in_archive(&kid.name)
                }
            };
            match self.details.get(&path) {
                Some(details) => details.apply(item),
                None => item,
            }
        });
        std::iter::once(directory("..".into()))
            .chain(items)
            .collect()
    }

    /// Add up what `entries` of the directory `inner` hold.
    pub fn count(&self, inner: &Path, entries: &[FileItem]) -> Tally<&Path> {
        let mut tally = Tally::new();
        for entry in entries {
            let mut waiting = vec![inner.join(&entry.name)];
            while let Some(path) = waiting.pop() {
                if let Some((file, &size)) = self.sizes.get_key_value(&path) {
                    let content = self.links.get(file).unwrap_or(file);
                    tally.add(size, Some(content.as_path()));
                }
                let kids = self.children.get(&path).into_iter().flatten();
                waiting.extend(kids.map(|kid| path.join(&kid.name)));
            }
            tally.finish(entry.is_dir.then_some(&entry.name));
        }
        tally
    }

    /// The member that actually holds the bytes browsed as `inner`: itself,
    /// unless it is a hard link to another member.
    fn resolve(&self, inner: &Path) -> PathBuf {
        self.links.get(inner).map_or(inner, PathBuf::as_path).into()
    }

    /// Whether `inner` is a hard link whose bytes another member holds.
    pub fn is_hard_link(&self, inner: &Path) -> bool {
        self.links.contains_key(inner)
    }

    /// What to hand a tool so that it picks exactly the entry browsed as
    /// `inner`: the name the archive stores, without a trailing separator (tar
    /// matches a directory with one inconsistently), and with the characters
    /// special to the tool's pattern matching escaped.
    fn pattern(&self, inner: &Path) -> OsString {
        let name = match self.stored.get(inner) {
            Some(stored) => without_slashes(stored.as_bytes()).to_vec(),
            None => [self.prefix.as_bytes(), inner.as_os_str().as_bytes()].concat(),
        };
        let pattern = match self.backend {
            // unzip would also take a leading dash for an option.
            Backend::Unzip(_) if name.starts_with(b"-") => {
                [b"\\", &escape(&name, b"[*?\\")[..]].concat()
            }
            Backend::Unzip(_) => escape(&name, b"[*?\\"),
            Backend::Tar(..) if self.libarchive => escape(&name, b"[*?\\^$"),
            Backend::Tar(..) | Backend::Filter(_) => name,
        };
        OsString::from_vec(pattern)
    }

    /// Every pattern needed to extract `entries` (inner path, whether it is a
    /// directory) whole. A hard link can only be made next to the member holding its
    /// bytes, so those of a directory bring along the targets that lie outside it.
    ///
    /// No member is matched by two of them: GNU tar credits it to the first one and
    /// fails because of the other.
    fn patterns(&self, entries: &[(PathBuf, bool)]) -> Vec<OsString> {
        let directories: HashSet<&Path> = entries
            .iter()
            .filter(|(_, is_directory)| *is_directory)
            .map(|(inner, _)| inner.as_path())
            .collect();
        let comes_along = |path: &Path| {
            let mut above = path.ancestors().skip(1);
            above.any(|directory| directories.contains(directory))
        };
        let asked_for = entries.iter().map(|(inner, _)| self.resolve(inner));
        let targets = self
            .links
            .iter()
            .filter(|(link, _)| comes_along(link))
            .map(|(_, target)| target.clone());
        let paths: BTreeSet<PathBuf> = asked_for
            .chain(targets)
            .filter(|path| !comes_along(path))
            .collect();
        let is_unzip = matches!(self.backend, Backend::Unzip(_));
        let pattern = |path: &PathBuf| {
            let mut pattern = self.pattern(path);
            // Naming a directory makes tar extract everything under it; unzip has to
            // be asked for that.
            if is_unzip && directories.contains(path.as_path()) {
                pattern.push(if self.is_empty(path) { "/" } else { "/*" });
            }
            pattern
        };
        paths.iter().map(pattern).collect()
    }

    /// Whether there is nothing in the directory `inner`.
    fn is_empty(&self, inner: &Path) -> bool {
        self.children.get(inner).is_none_or(Vec::is_empty)
    }

    /// The files that are, or are in, one of `entries`, in the order of the archive,
    /// with their sizes as far as they are known.
    fn files_of<'a>(&self, entries: impl Iterator<Item = &'a Path>) -> Vec<(&Path, Option<u64>)> {
        let roots: HashSet<PathBuf> = entries.map(|inner| self.resolve(inner)).collect();
        self.files
            .iter()
            .filter(|file| file.ancestors().any(|path| roots.contains(path)))
            .map(|file| (file.as_path(), self.sizes.get(file).copied()))
            .collect()
    }

    /// Files in `entries` with the same path but for the case of the letters as another one before
    /// them: the last of them, with that other one, and how many there are. A disk that ignores
    /// case has room for one of each.
    fn clashes(&self, entries: &[(PathBuf, bool)]) -> Option<(&Path, &Path, usize)> {
        let files = self.files_of(entries.iter().map(|(inner, _)| inner.as_path()));
        let mut seen: HashMap<String, &Path> = HashMap::with_capacity(files.len());
        let mut last = None;
        let mut count = 0;
        for (file, _) in files {
            let key = search_text::folded(&file.to_string_lossy());
            if let Some(other) = seen.insert(key, file).filter(|&other| other != file) {
                last = Some((other, file));
                count += 1;
            }
        }
        last.map(|(other, file)| (other, file, count))
    }

    /// Bytes extracting all of `entries` will write, or `None` if the archive does
    /// not tell.
    pub fn size_of<'a>(&self, entries: impl Iterator<Item = &'a Path>) -> Option<u64> {
        let files = self.files_of(entries);
        files.into_iter().map(|(_, size)| size).sum()
    }
}

/// The stamp of the archive at `path`, or of what a link there leads to.
fn stamp_of(path: &Path) -> Option<Stamp> {
    std::fs::metadata(path).ok().map(|meta| Stamp::of(&meta))
}

/// True for the bookkeeping members tar leaves in a listing — a `git archive`
/// tarball starts with a `pax_global_header`, and extended headers surface as
/// `PaxHeaders.N/…` — which are metadata rather than content.
fn is_metadata(inner: &Path) -> bool {
    inner.starts_with("pax_global_header")
        || inner
            .iter()
            .any(|p| p == "PaxHeader" || p.as_bytes().starts_with(b"PaxHeaders"))
}

/// The browsing form of a member name: empty and current-directory components
/// dropped, and nothing at all if the path tries to climb out of the archive
/// (which would otherwise show up as a second ".." row).
fn normalise(stored: &OsStr) -> PathBuf {
    let mut inner = PathBuf::new();
    for component in Path::new(stored).components() {
        match component {
            Component::Normal(part) => inner.push(part),
            Component::ParentDir => return PathBuf::new(),
            _ => {}
        }
    }
    inner
}

fn without_slashes(mut name: &[u8]) -> &[u8] {
    while let Some(shorter) = name.strip_suffix(b"/") {
        name = shorter;
    }
    name
}

// MARK: - unzip

/// How to name the archive itself to unzip, which takes that for a pattern too:
/// `x[1].zip` would open a neighbouring `x1.zip`. Backslashes do not help here,
/// one-character sets do. Only the last component is matched.
fn unzip_archive(path: &Path) -> PathBuf {
    let mut name = Vec::new();
    for &byte in paths::last_component(path).as_bytes() {
        match byte {
            b'[' | b'*' | b'?' => name.extend([b'[', byte, b']']),
            _ => name.push(byte),
        }
    }
    path.with_file_name(OsString::from_vec(name))
}

/// What `unzip -l` prints before the name of a member, and the name, which may itself
/// start or end with spaces. There are three after the time; `name_start`, where the
/// header has its column, is not always the place, as a size of ten digits pushes the
/// rest of its line along.
fn split_zip_line(line: &[u8], name_start: usize) -> Option<(&[u8], &[u8])> {
    let is_clock = |field: &&[u8]| field.len() == 5 && field[2] == b':';
    let after_clock = fields(line)
        .nth(2)
        .filter(is_clock)
        .and_then(|_| fields_from(line, 3)?.strip_prefix(b"  "));
    let at = after_clock.map_or(name_start, |name| line.len() - name.len());
    let (head, name) = line.split_at_checked(at)?;
    (!name.is_empty()).then_some((head, name))
}

// MARK: - tar

/// Make a tool print months and complaints in English, without touching the encoding of
/// the names.
fn speak_english(command: &mut Command) {
    // It outranks the rest, so it has to go.
    if let Some(locale) = std::env::var_os("LC_ALL").filter(|locale| !locale.is_empty()) {
        command.env("LC_CTYPE", locale);
    }
    command.env_remove("LC_ALL");
    command.env("LC_TIME", "C").env("LC_MESSAGES", "C");
}

/// Whether `program` is the libarchive tar rather than the GNU one.
fn is_libarchive(program: &str) -> bool {
    command(&[program, "--version"])
        .output()
        .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).contains("libarchive"))
}

/// Parse one verbose tar listing line. Two layouts exist and both are matched:
///
/// ```text
/// -rw-r--r--  0 501    0          6 12 Aug 16:31 t/a.txt        (libarchive)
/// -rw-r--r-- 501/0                6 2026-08-12 16:31 t/a.txt    (GNU tar)
/// ```
///
/// They differ in how many fields precede the name (8 against 5) and where the
/// size sits (field 4 against 2). GNU tar joins owner and group with a `/` where
/// libarchive prints a link count, which is what tells the two apart. The name is
/// taken as the rest of the line rather than as a field, so spaces in it survive.
/// `now` is when the line was printed.
fn parse_tar_line(line: &[u8], now: SystemTime) -> Option<Entry> {
    let fields: Vec<&[u8]> = fields(line).collect();
    if fields.len() < 6 {
        return None;
    }
    let type_char = fields[0][0];
    if !b"-dlhbcps".contains(&type_char) {
        return None;
    }

    let gnu = fields[1].contains(&b'/');
    let (size_field, mut name_field) = if gnu { (2, 5) } else { (4, 8) };
    // A device node has "major, minor" where a file has its size, and libarchive
    // splits that across two fields — which pushes the name along by one.
    if fields[size_field].ends_with(b",") {
        name_field += 1;
    }
    let size = number(fields[size_field]).unwrap_or(0);
    let stored = fields_from(line, name_field)?;
    let modified = if gnu {
        let date = tar_dates::gnu(fields[name_field - 2], fields[name_field - 1]);
        date.map(|time| (time, false))
    } else {
        tar_dates::libarchive(&fields[name_field - 3..name_field], now)
    };

    // Only a link line carries a target suffix, so a file whose own name
    // contains " -> " is not mistaken for one.
    let (stored, target) = match type_char {
        b'l' => split_once(stored, b" -> "),
        b'h' => split_once(stored, b" link to "),
        _ => (stored, None),
    };
    let is_symlink = type_char == b'l';
    let details = Details {
        perm: parse_mode(fields[0]),
        modified: modified.map(|(time, _)| time),
        day_only: modified.is_some_and(|(_, day_only)| day_only),
        is_symlink,
        special: b"bcps"
            .contains(&type_char)
            .then_some(char::from(type_char)),
        link_target: target.filter(|_| is_symlink).map(|t| unescape(t).into()),
    };
    let link_to = target.filter(|_| !is_symlink).map(|t| {
        let quoted = t.strip_prefix(b"'").and_then(|t| t.strip_suffix(b"'"));
        normalise(&unescape(quoted.unwrap_or(t)))
    });
    let stored = unescape(stored);

    Some(Entry {
        inner: normalise(&stored),
        // Only tar's own members carry a trailing separator; libarchive lists a
        // directory in a `.rar` without one, so the mode decides as well.
        is_dir: type_char == b'd' || stored.as_bytes().ends_with(b"/"),
        stored,
        size: Some(size),
        link_to,
        details,
    })
}

/// The permission bits in a mode like `-rwsr-xr-t`.
fn parse_mode(mode: &[u8]) -> Option<u32> {
    let letters = mode.get(1..10)?;
    let mut perm = 0;
    for (i, letter) in letters.iter().enumerate() {
        // An execute bit shares its place with set-uid, set-gid or sticky; a capital
        // letter is one of those alone.
        if !matches!(letter, b'-' | b'S' | b'T') {
            perm |= 0o400 >> i;
        }
        if matches!(letter, b's' | b'S' | b't' | b'T') {
            perm |= 0o4000 >> (i / 3);
        }
    }
    Some(perm)
}

/// What is before the first `separator`, and what is after it if there is one.
fn split_once<'a>(text: &'a [u8], separator: &[u8]) -> (&'a [u8], Option<&'a [u8]>) {
    match text.windows(separator.len()).position(|w| w == separator) {
        Some(at) => (&text[..at], Some(&text[at + separator.len()..])),
        None => (text, None),
    }
}

/// A member name as stored, from the form both tars print: a backslash is
/// doubled, and a byte they consider unprintable (outside a UTF-8 locale, every
/// non-ASCII one) becomes `\n` or `\320`.
fn unescape(name: &[u8]) -> OsString {
    let mut out: Vec<u8> = Vec::with_capacity(name.len());
    let mut rest = name;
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
    OsString::from_vec(out)
}

/// The whitespace-separated fields of `line`.
fn fields(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(u8::is_ascii_whitespace)
        .filter(|f| !f.is_empty())
}

fn number(field: &[u8]) -> Option<u64> {
    std::str::from_utf8(field).ok()?.parse().ok()
}

/// The rest of `line` after its first `count` fields and the one space that ends them:
/// any more belong to what follows.
fn fields_from(line: &[u8], count: usize) -> Option<&[u8]> {
    let mut rest = line;
    for _ in 0..count {
        rest = rest.trim_ascii_start();
        rest = &rest[rest.iter().position(u8::is_ascii_whitespace)?..];
    }
    rest.get(1..).filter(|rest| !rest.is_empty())
}

// MARK: - Running the tools

/// A command run via `env`. Its output is always captured: tool chatter (tar
/// naming a member it could not read, unzip complaining about a glob) must never
/// reach the TUI.
///
/// An archive can be encrypted, and the tools ask for its password on
/// `/dev/tty`, not on standard input — behind the TUI, where nobody sees the
/// question and everything hangs. In a session of its own the child has no
/// `/dev/tty`, so it falls back to standard input, which is empty, and fails.
/// The session also makes a process group, by which a tool can be stopped
/// together with the decompressor it has started.
fn command(args: &[&str]) -> Command {
    let mut command = Command::new("/usr/bin/env");
    command.args(args).stdin(Stdio::null());
    // SAFETY: setsid is async-signal-safe and touches no memory of ours.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    command
}

/// What the tools say when it is not the archive that is to blame, in lower case, and what
/// to tell the user. They print it in the words of the C library, which vary a little.
const REASONS: &[(&str, &str)] = &[
    ("no space left on device", "No space left on device"),
    ("disk full", "No space left on device"), // unzip
    ("quota exceeded", "Disk quota exceeded"),
    ("read-only file system", "Read-only file system"),
    ("file name too long", "File name too long"),
    ("filename too long", "File name too long"),
    ("file too large", "File too large"),
    ("illegal byte sequence", "Illegal byte sequence"),
    ("input/output error", "Input/output error"),
    ("i/o error", "Input/output error"),
    ("permission denied", "Permission denied"),
    ("operation not permitted", "Operation not permitted"),
];

/// Why what is called `name` could not be processed, as far as the tool's `complaint`
/// tells.
fn failure(verb: &str, name: &str, complaint: &[u8]) -> String {
    let complaint = String::from_utf8_lossy(complaint).to_lowercase();
    if complaint.contains("password") || complaint.contains("passphrase") {
        return format!("{name} is password-protected");
    }
    let mut reasons = REASONS.iter();
    match reasons.find(|(words, _)| complaint.contains(words)) {
        Some((_, reason)) => format!("could not {verb} {name}: {reason}"),
        None => format!("could not {verb} {name}"),
    }
}

/// `name` with a backslash before each of the `special` characters.
fn escape(name: &[u8], special: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len());
    for &byte in name {
        if special.contains(&byte) {
            out.push(b'\\');
        }
        out.push(byte);
    }
    out
}

#[cfg(test)]
mod tests;
