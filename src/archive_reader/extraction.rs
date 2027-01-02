//! Unpacking of entries of an archive, running alongside the app.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::tool::Tool;
use super::{ArchiveReader, Backend, failure};
use crate::utils::removal::Removal;
use crate::utils::{fs_util, paths};

/// A tool at work, unpacking into a directory of our own. Dropping it stops the
/// tool and removes the directory with everything in it, so that a failed or
/// cancelled extraction leaves nothing behind. Where that may be a lot, use `stop`.
pub struct Extraction {
    /// `None` once it has ended.
    tool: Option<Tool>,
    backend: Backend,
    /// Empty once somebody else has to remove it.
    scratch: PathBuf,
    /// What is being done, for the messages.
    verb: &'static str,
    /// What was asked for, and where each of it appears inside `scratch`. Two hard
    /// links to one file appear at the same place.
    entries: Vec<(PathBuf, PathBuf)>,

    /// Files the tool is going to write, in this order, and how many of them it
    /// is known to be done with.
    expected: Vec<(PathBuf, Option<u64>)>,
    complete: usize,
    complete_bytes: u64,

    /// Files written over by others because the disk ignores case, in words.
    pub loss: Option<String>,
}

impl Extraction {
    /// Start extracting `entries`, each an inner path and whether that is a directory
    /// (which comes with its whole subtree), all in one run of the tool: it reads most
    /// archives from the start every time. The directory of our own is made in
    /// `place`, which the entries can then be renamed out of.
    pub fn start(
        reader: &ArchiveReader,
        entries: &[(PathBuf, bool)],
        place: &Path,
    ) -> Result<Extraction, String> {
        // Hidden, as the user may be looking at that directory.
        let scratch = fs_util::create_temp_dir(place, ".sc-extract-")
            .map_err(|e| format!("cannot write into {}", fs_util::explain(place, &e)))?;
        let root = scratch.join("files");
        // The tools recreate the full inner path of a member, so the result lands at
        // the path of the one actually pulled, which for a hard link is its target:
        // that is where the bytes are.
        let places = entries
            .iter()
            .map(|(inner, _)| (inner.clone(), root.join(reader.resolve(inner))))
            .collect();
        let expected = reader
            .files_of(entries.iter().map(|(inner, _)| inner.as_path()))
            .into_iter()
            .map(|(file, size)| (root.join(file), size))
            .collect();
        let mut extraction = Extraction::new(reader, scratch, "extract", places, expected);
        let started = extraction.extract(reader, entries, &root);
        started.ok_or_else(|| extraction.failure(b""))?;
        if fs_util::is_found_in_capitals(&root) {
            extraction.loss = reader.clashes(entries).map(loss);
        }
        Ok(extraction)
    }

    /// Start writing the content of the file at `inner` into a temporary file. Unlike
    /// with `start` that is always a regular one: a symbolic link in an archive must
    /// not lead to a file outside it.
    pub fn read(reader: &ArchiveReader, inner: &Path) -> Result<Extraction, String> {
        let place = std::env::temp_dir();
        let scratch = fs::create_dir_all(&place)
            .and_then(|()| fs_util::create_temp_dir(&place, "sc-view-"))
            .map_err(|_| "cannot create a temporary directory")?;
        let content = scratch.join("content");
        let size = reader.sizes.get(&reader.resolve(inner)).copied();
        let places = vec![(inner.to_path_buf(), content.clone())];
        let expected = vec![(content.clone(), size)];
        let mut extraction = Extraction::new(reader, scratch, "read", places, expected);
        let started = extraction.write_content(reader, inner, &content);
        started.ok_or_else(|| extraction.failure(b""))?;
        Ok(extraction)
    }

    fn new(
        reader: &ArchiveReader,
        scratch: PathBuf,
        verb: &'static str,
        entries: Vec<(PathBuf, PathBuf)>,
        expected: Vec<(PathBuf, Option<u64>)>,
    ) -> Extraction {
        Extraction {
            tool: None,
            backend: reader.backend,
            scratch,
            verb,
            entries,
            expected,
            complete: 0,
            complete_bytes: 0,
            loss: None,
        }
    }

    fn extract(
        &mut self,
        reader: &ArchiveReader,
        entries: &[(PathBuf, bool)],
        root: &Path,
    ) -> Option<()> {
        fs::create_dir(root).ok()?;
        // A directory the archive has nothing at all about cannot be asked for.
        let (unknown, known): (Vec<_>, Vec<_>) =
            entries.iter().cloned().partition(|(inner, is_directory)| {
                *is_directory && reader.is_empty(inner) && !reader.stored.contains_key(inner)
            });
        for (inner, _) in &unknown {
            fs::create_dir_all(root.join(inner)).ok()?;
        }
        let patterns = reader.patterns(&known);
        if patterns.is_empty() {
            return Some(()); // without any the tool would extract everything
        }
        match reader.backend.extract_into(&reader.path, &patterns, root) {
            Some(mut command) => {
                command.stdout(Stdio::null());
                self.spawn(command)
            }
            // There is only one member then, and it has no directories.
            None => self.write_content(reader, &known[0].0, &root.join(&known[0].0)),
        }
    }

    fn write_content(&mut self, reader: &ArchiveReader, inner: &Path, file: &Path) -> Option<()> {
        let pattern = reader.pattern(&reader.resolve(inner));
        let mut command = reader.backend.read(&reader.path, &pattern)?;
        command.stdout(File::create(file).ok()?);
        self.spawn(command)
    }

    fn spawn(&mut self, mut command: Command) -> Option<()> {
        command.stderr(Stdio::piped()); // `Tool` reads it
        self.tool = Some(Tool::start(&mut command)?);
        Some(())
    }

    /// `None` while the tool is running; then where the entries are, in the order they
    /// were asked for, to be taken away before this is dropped, or a human-readable
    /// error. A damaged file must not pass for a good one, so the tool's verdict
    /// counts as well.
    pub fn poll(&mut self) -> Option<Result<Vec<PathBuf>, String>> {
        let succeeded = match self.tool.as_mut().map(Tool::try_wait) {
            Some(Ok(None)) => return None,
            Some(Ok(Some(status))) => self.backend.succeeded(status.code()),
            Some(Err(_)) => false,
            None => true, // there was nothing to do for a tool
        };
        let tool = self.tool.take();
        Some(if succeeded && self.missing().is_none() {
            Ok(self.entries.iter().map(|(_, file)| file.clone()).collect())
        } else {
            Err(self.failure(tool.as_ref().map_or(b"", Tool::complaint)))
        })
    }

    /// The first entry that is not there.
    fn missing(&self) -> Option<&Path> {
        // Not `Path::exists`: a member that is a symbolic link usually points
        // at something that was not extracted alongside it, and following the
        // link here would read that as "nothing came out".
        let mut entries = self.entries.iter();
        let (inner, _) = entries.find(|(_, file)| !fs_util::entry_exists(file))?;
        Some(inner)
    }

    fn failure(&self, complaint: &[u8]) -> String {
        let culprit = match &self.entries[..] {
            [(inner, _)] => Some(inner.as_path()),
            _ => self.missing(),
        };
        let name = match culprit {
            Some(inner) => fs_util::to_string(paths::last_component(inner)),
            None => format!("one of {} items", self.entries.len()),
        };
        failure(self.verb, &name, complaint)
    }

    /// Stop the tool, and leave it to the caller to remove the directory bit by bit.
    pub fn stop(mut self) -> Removal {
        self.tool = None;
        Removal::of_leftovers(std::mem::take(&mut self.scratch))
    }

    /// Bytes written so far, judging by the files that have appeared.
    pub fn written(&mut self) -> u64 {
        while let Some((file, size)) = self.expected.get(self.complete) {
            let Ok(meta) = fs::symlink_metadata(file) else {
                break;
            };
            if size.is_none_or(|size| meta.len() < size) {
                return self.complete_bytes + meta.len();
            }
            self.complete_bytes += meta.len();
            self.complete += 1;
        }
        self.complete_bytes
    }

    /// Name of the file being written.
    pub fn current(&self) -> String {
        let file = self.expected.get(self.complete).or(self.expected.last());
        fs_util::to_string(
            file.map_or_else(Default::default, |(file, _)| paths::last_component(file)),
        )
    }
}

/// What `ArchiveReader::clashes` means for the user.
fn loss((one, other, count): (&Path, &Path, usize)) -> String {
    let name = |path| fs_util::to_string(paths::last_component(path));
    let (one, other) = (name(one), name(other));
    let others = match count {
        1 => String::new(),
        _ => format!(" (and {} more)", count - 1),
    };
    format!("{one} was lost to {other}, the disk ignores case{others}")
}

impl Drop for Extraction {
    fn drop(&mut self) {
        self.tool = None; // or it would go on writing there
        if !self.scratch.as_os_str().is_empty() {
            let mut leftovers = Removal::of_leftovers(std::mem::take(&mut self.scratch));
            while leftovers.clean() {}
        }
    }
}
