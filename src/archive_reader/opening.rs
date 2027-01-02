//! Opening of an archive: finding a tool that can list it, and making a tree of what it
//! lists. Done in small steps, as most archives have to be read whole for that.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use super::listing::{Listing, Progress};
use super::zip_directory::ZipDirectory;
use super::{
    ArchiveReader, Backend, CP866_BACKENDS, Child, Entry, Kind, is_libarchive, is_metadata,
    stamp_of, zip_names,
};
use crate::dialogs::job::Pace;
use crate::utils::removal::Stamp;
use crate::utils::{fs_util, paths};

/// Why an archive could not be opened.
#[derive(Debug)]
pub enum OpenFailure {
    /// No tool that reads this format is installed; the one to reach for.
    NoTool(&'static str),
    /// A tool ran but could not read the file: corrupt, truncated, or encrypted
    /// (a password prompt fails rather than hanging the UI, see `command`).
    Unreadable,
}

/// How far an opening has got.
pub enum Opened {
    NotYet(Pace),
    Done(Box<Result<ArchiveReader, OpenFailure>>),
}

/// An archive being opened. Dropping it stops the tool.
pub struct Opening {
    path: PathBuf,
    kind: Kind,
    /// Taken before anything is read, so that a change meanwhile is noticed later.
    stamp: Option<Stamp>,
    zip_directory: Option<ZipDirectory>,
    /// The tools still to be tried, best first. `None` until the first step.
    candidates: Option<VecDeque<Backend>>,
    attempt: Option<Attempt>,
    /// Whether the tool worth naming is not installed.
    required_missing: bool,
    /// What can be shown if no tool gets the names right.
    garbled: Option<ArchiveReader>,
}

/// One tool at work.
struct Attempt {
    backend: Backend,
    listing: Listing,
    builder: Builder,
    is_garbled: bool,
}

impl Opening {
    /// `None` if the name of the file is not that of an archive.
    pub fn new(path: &Path) -> Option<Opening> {
        Some(Opening {
            path: path.to_path_buf(),
            kind: Kind::of(&paths::last_component(path))?,
            stamp: stamp_of(path),
            zip_directory: None,
            candidates: None,
            attempt: None,
            required_missing: false,
            garbled: None,
        })
    }

    /// Entries found so far.
    pub fn found(&self) -> usize {
        self.attempt.as_ref().map_or(0, |a| a.builder.count)
    }

    /// Do a small piece of the work. Nothing is left to do once the result is there.
    pub fn advance(&mut self) -> Opened {
        if let Some(mut attempt) = self.attempt.take() {
            let pace = match attempt.listing.poll() {
                Progress::Entries(entries) => {
                    self.add(&mut attempt, entries);
                    Pace::Busy
                }
                Progress::Waiting => Pace::Waiting,
                Progress::Ended(succeeded) => return self.conclude(attempt, succeeded),
            };
            self.attempt = Some(attempt);
            return Opened::NotYet(pace);
        }
        let Some(candidates) = &mut self.candidates else {
            // Opening a pipe called `x.tar` would wait for a writer forever.
            if !fs_util::is_regular_file(&self.path) {
                return Opened::Done(Box::new(Err(OpenFailure::Unreadable)));
            }
            self.prepare();
            return Opened::NotYet(Pace::Busy);
        };
        let Some(backend) = candidates.pop_front() else {
            return Opened::Done(Box::new(self.give_up()));
        };
        if !backend.available() {
            self.required_missing |= backend.program() == self.kind.required();
            return Opened::NotYet(Pace::Busy);
        }
        match Listing::start(backend, &self.path) {
            Some(listing) => {
                self.attempt = Some(Attempt {
                    backend,
                    listing,
                    builder: Builder::new(&self.path, backend),
                    is_garbled: false,
                });
            }
            None => self.reject(),
        }
        Opened::NotYet(Pace::Busy)
    }

    /// Choose the tools to try.
    fn prepare(&mut self) {
        if matches!(self.kind, Kind::Zip) {
            self.zip_directory = ZipDirectory::read(&self.path);
        }
        let is_cp866 = self
            .zip_directory
            .as_ref()
            .is_some_and(zip_names::are_cp866);
        let special = CP866_BACKENDS.iter().filter(|_| is_cp866);
        self.candidates = Some(special.chain(self.kind.backends()).copied().collect());
    }

    fn add(&self, attempt: &mut Attempt, mut entries: Vec<Entry>) {
        if let Some(directory) = &self.zip_directory {
            directory.describe(&mut entries);
        }
        // The unzip of macOS destroys the non-ASCII names it prints, and a member whose
        // name is lost cannot be extracted either.
        attempt.is_garbled |= matches!(attempt.backend, Backend::Unzip(None))
            && entries.iter().any(|e| e.stored.to_str().is_none());
        for entry in entries {
            attempt.builder.add(entry);
        }
    }

    /// The tool of `attempt` is done. See what came of it.
    fn conclude(&mut self, attempt: Attempt, succeeded: bool) -> Opened {
        // One that was told a character set may have ignored the archive instead.
        let is_told = matches!(
            attempt.backend,
            Backend::Unzip(Some(_)) | Backend::Tar(_, Some(_))
        );
        if !succeeded || (is_told && attempt.builder.count == 0) {
            self.reject();
            return Opened::NotYet(Pace::Busy);
        }
        let mut reader = attempt.builder.finish();
        reader.stamp = self.stamp;
        if attempt.is_garbled {
            // bsdtar reads the names right; without it a garbled listing is still
            // better than none.
            self.garbled = Some(reader);
            return Opened::NotYet(Pace::Busy);
        }
        Opened::Done(Box::new(Ok(reader)))
    }

    /// A tool could not read the archive; the next one gets its turn.
    fn reject(&mut self) {
        if matches!(self.kind, Kind::Filter(_)) {
            self.candidates = Some(VecDeque::new()); // bsdcat would hand garbage over as it is
        }
    }

    fn give_up(&mut self) -> Result<ArchiveReader, OpenFailure> {
        if let Some(reader) = self.garbled.take() {
            return Ok(reader);
        }
        Err(if self.required_missing {
            OpenFailure::NoTool(self.kind.required())
        } else {
            OpenFailure::Unreadable
        })
    }
}

/// Makes the tree of an archive out of its entries, one after another.
pub struct Builder {
    reader: ArchiveReader,
    /// Every path in the tree so far.
    seen: HashSet<PathBuf>,
    /// Hard links with what they point at.
    links: Vec<(PathBuf, PathBuf)>,
    /// Entries added.
    count: usize,
}

impl Builder {
    pub fn new(path: &Path, backend: Backend) -> Builder {
        Builder {
            reader: ArchiveReader {
                path: path.to_path_buf(),
                stamp: None,
                backend,
                libarchive: false,
                children: HashMap::new(),
                sizes: HashMap::new(),
                details: HashMap::new(),
                files: Vec::new(),
                stored: HashMap::new(),
                links: HashMap::new(),
                prefix: "",
            },
            seen: HashSet::new(),
            links: Vec::new(),
            count: 0,
        }
    }

    pub fn add(&mut self, entry: Entry) {
        self.count += 1;
        let reader = &mut self.reader;
        if entry.stored.as_encoded_bytes().starts_with(b"./") {
            reader.prefix = "./";
        }
        if entry.inner.as_os_str().is_empty() || is_metadata(&entry.inner) {
            return;
        }

        // Walk the path so every intermediate directory is registered too.
        let mut full = PathBuf::new();
        let mut parts = entry.inner.iter().peekable();
        while let Some(part) = parts.next() {
            let parent = full.clone();
            full.push(part);
            if self.seen.insert(full.clone()) {
                reader.children.entry(parent).or_default().push(Child {
                    name: part.to_os_string(),
                    is_dir: parts.peek().is_some() || entry.is_dir,
                });
            }
        }
        if !entry.is_dir {
            reader.files.push(full.clone());
            if let Some(size) = entry.size {
                reader.sizes.insert(full.clone(), size);
            }
        }
        if let Some(target) = entry.link_to {
            self.links.push((full.clone(), target));
        }
        reader.details.insert(full.clone(), entry.details);
        reader.stored.insert(full, entry.stored);
    }

    pub fn finish(self) -> ArchiveReader {
        let mut reader = self.reader;
        // A hard link is listed with size 0 and holds no bytes of its own: both are the
        // target member's. That one need not come first, so it is only known now.
        for (link, target) in self.links {
            if !reader.stored.contains_key(&target) {
                continue; // points outside the archive; nothing to borrow
            }
            if let Some(size) = reader.sizes.get(&target).copied() {
                reader.sizes.insert(link.clone(), size);
            }
            reader.links.insert(link, target);
        }
        reader.libarchive =
            matches!(reader.backend, Backend::Tar(program, _) if is_libarchive(program));
        reader
    }
}
