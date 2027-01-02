//! A tool listing the content of an archive, running alongside the app.

use std::ffi::OsString;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;
use std::process::{ChildStdout, Stdio};
use std::time::SystemTime;

use super::tool::Tool;
use super::{Backend, Details, Entry, fields, normalise, number, parse_tar_line, split_zip_line};
use crate::utils::{fs_util, paths};

/// Most bytes taken from the tool at a time. A pipe holds no more.
const CHUNK_SIZE: usize = 64 * 1024;
/// How long to wait for some. A pipe is soon full, so a longer rest would hold up a fast
/// tool.
const WAIT_MS: libc::c_int = 10;

/// What there is to tell about the listing.
pub enum Progress {
    /// What has been listed since the last time, which may be nothing.
    Entries(Vec<Entry>),
    /// All is listed, but the tool has not ended yet.
    Waiting,
    /// Whether the tool could read the archive.
    Ended(bool),
}

/// Where in the output of `unzip -l` the next line is. The header fixes the column the
/// names begin at; everything in front of them is ASCII, so columns are bytes.
#[derive(Clone, Copy)]
enum ZipPart {
    Header,
    /// The dashed line under it.
    Separator(usize),
    Members(usize),
    /// The totals, after another dashed line.
    Footer,
}

enum Format {
    Zip(ZipPart),
    /// With the time the tool was started.
    Tar(SystemTime),
    /// Nothing is listed: the content comes out. Only its start is waited for, to see
    /// whether the tool can unpack it. Holds the name of the only member.
    Filter(OsString),
}

pub struct Listing {
    backend: Backend,
    format: Format,
    tool: Tool,
    /// `None` once there is nothing more to read.
    output: Option<ChildStdout>,
    /// The start of a line whose end has not come yet.
    rest: Vec<u8>,
    /// Whether the start of a compressed file could be unpacked.
    has_content: bool,
}

impl Listing {
    /// `None` if the tool could not be started.
    pub fn start(backend: Backend, archive: &Path) -> Option<Listing> {
        let format = match backend {
            Backend::Unzip(_) => Format::Zip(ZipPart::Header),
            Backend::Tar(..) => Format::Tar(SystemTime::now()),
            Backend::Filter(_) => {
                let name = paths::last_component(archive);
                Format::Filter(Path::new(&name).file_stem()?.to_os_string())
            }
        };
        let mut command = backend.list(archive)?;
        let mut tool = Tool::start(command.stdout(Stdio::piped()).stderr(Stdio::null()))?;
        Some(Listing {
            backend,
            format,
            output: tool.take_output(),
            tool,
            rest: Vec::new(),
            has_content: false,
        })
    }

    /// Take what the tool has printed meanwhile, waiting a moment for it.
    pub fn poll(&mut self) -> Progress {
        let Some(output) = &mut self.output else {
            return self.verdict();
        };
        if !is_ready(output) {
            return Progress::Entries(Vec::new());
        }
        let mut buffer = vec![0; CHUNK_SIZE];
        let count = fs_util::read(output, &mut buffer).unwrap_or(0);
        let is_over = count == 0;
        if let Format::Filter(name) = &self.format {
            self.output = None;
            self.has_content = !is_over;
            return Progress::Entries(vec![only_member(name.clone())]);
        }
        let mut text = std::mem::take(&mut self.rest);
        text.extend(&buffer[..count]);
        if is_over {
            self.output = None;
        } else {
            let end = text.iter().rposition(|&byte| byte == b'\n');
            self.rest = text.split_off(end.map_or(0, |end| end + 1));
        }
        let lines = text.split(|&byte| byte == b'\n');
        let entries = lines.filter_map(|line| self.format.parse(line));
        Progress::Entries(entries.collect())
    }

    fn verdict(&mut self) -> Progress {
        if self.has_content {
            return Progress::Ended(true); // it need not go on
        }
        let succeeded = match self.tool.try_wait() {
            Ok(None) => return Progress::Waiting,
            Ok(Some(status)) => self.backend.succeeded(status.code()),
            Err(_) => false,
        };
        // Whatever unzip may have said, it was no listing.
        let is_listing = !matches!(self.format, Format::Zip(ZipPart::Header));
        Progress::Ended(succeeded && is_listing)
    }
}

impl Format {
    fn parse(&mut self, line: &[u8]) -> Option<Entry> {
        match self {
            Format::Zip(part) => part.parse(line),
            Format::Tar(started) => parse_tar_line(line, *started),
            Format::Filter(_) => None,
        }
    }
}

impl ZipPart {
    fn parse(&mut self, line: &[u8]) -> Option<Entry> {
        match *self {
            ZipPart::Header => {
                let header = std::str::from_utf8(line).ok()?;
                let name_start = header.contains("Length").then(|| header.find("Name"))??;
                *self = ZipPart::Separator(name_start);
                None
            }
            ZipPart::Separator(name_start) => {
                *self = ZipPart::Members(name_start);
                None
            }
            ZipPart::Members(_) if line.trim_ascii_start().starts_with(b"---") => {
                *self = ZipPart::Footer;
                None
            }
            ZipPart::Members(name_start) => {
                let (head, name) = split_zip_line(line, name_start)?;
                let stored = OsString::from_vec(name.to_vec());
                Some(Entry {
                    inner: normalise(&stored),
                    is_dir: name.ends_with(b"/"),
                    stored,
                    size: Some(fields(head).next().and_then(number).unwrap_or(0)),
                    link_to: None,
                    details: Details::default(), // see `ZipDirectory::describe`
                })
            }
            ZipPart::Footer => None,
        }
    }
}

/// The member of a compressed file, called like it without the suffix. Its size is not
/// known: finding out would take unpacking it all.
fn only_member(stored: OsString) -> Entry {
    Entry {
        inner: normalise(&stored),
        stored,
        size: None,
        is_dir: false,
        link_to: None,
        details: Details::default(),
    }
}

/// Whether reading from `output` would not block, be it because that is at its end.
fn is_ready(output: &ChildStdout) -> bool {
    let mut poll = libc::pollfd {
        fd: output.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: `poll` is one valid entry, and the descriptor is open.
    unsafe { libc::poll(&mut poll, 1, WAIT_MS) > 0 }
}
