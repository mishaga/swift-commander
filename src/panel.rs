//! State for one of the two file panels: its directory, the entries it shows,
//! the cursor position, the vertical scroll offset, and the set of marked
//! (multi-selected) entries.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::archive_reader::ArchiveReader;
use crate::file_item::FileItem;
use crate::file_viewer::FileByteSource;
use crate::sorting::Sorting;
use crate::utils::mask::Mask;
use crate::utils::{fs_util, paths, search_text};

/// What F3 finds under the cursor.
pub enum Viewable {
    File(FileByteSource),
    /// A file at this inner path of the archive, which has to be unpacked first.
    Member(PathBuf),
    /// A directory, a symlink to one, or "..".
    Nothing,
}

/// What came of Enter.
pub enum Entered {
    /// All is done, if there was anything to do.
    Done,
    /// The entry is this file. If it is an archive, it has to be opened first, and then
    /// goes to `Panel::enter_opened`.
    File(PathBuf),
    /// A message for the status bar.
    Failed(String),
}

pub struct Panel {
    pub path: PathBuf,
    /// The directory shown before this one, for `cd -`.
    pub previous_path: Option<PathBuf>,
    pub items: Vec<FileItem>,
    pub selected_index: usize,
    pub scroll_offset: usize,

    /// When `Some`, the panel is browsing inside this archive rather than the
    /// real filesystem; `inner_path` is the location within it ("" = its root),
    /// while `path` keeps pointing at the directory that contains the archive.
    /// Shared with the job that extracts from it.
    pub archive: Option<Rc<ArchiveReader>>,
    pub inner_path: PathBuf,

    /// Names of the marked entries (Space / Insert) in the current location.
    /// F5 / F6 / F8 act on this set instead of the cursor when it is not empty.
    /// Only meaningful for the location currently shown: navigating anywhere
    /// clears it, and a reload drops names that no longer exist.
    pub marked: HashSet<OsString>,
    /// Sizes of the directories F3 has counted here, by name. They live as long as the
    /// marks, and are forgotten when something may have changed in the directories.
    counted: HashMap<OsString, u64>,

    /// Bytes free on the disk of the directory, as of the last `reload`. `None` if unknown,
    /// and in an archive, where nothing can be written.
    pub free_space: Option<u64>,

    /// Whether entries whose name starts with a dot are listed.
    show_hidden: bool,
    sorting: Sorting,
}

impl Panel {
    pub fn new(path: impl Into<PathBuf>, show_hidden: bool, sorting: Sorting) -> Panel {
        let mut panel = Panel {
            path: path.into(),
            previous_path: None,
            items: Vec::new(),
            selected_index: 0,
            scroll_offset: 0,
            archive: None,
            inner_path: PathBuf::new(),
            marked: HashSet::new(),
            counted: HashMap::new(),
            free_space: None,
            show_hidden,
            sorting,
        };
        panel.reload();
        panel
    }

    pub fn selected_item(&self) -> Option<&FileItem> {
        self.items.get(self.selected_index)
    }

    /// Full path of the selected entry (`None` if the panel is empty).
    pub fn selected_path(&self) -> Option<PathBuf> {
        let item = self.selected_item()?;
        if item.name == ".." {
            return Some(paths::deleting_last_component(&self.path));
        }
        Some(self.path.join(&item.name))
    }

    /// Path shown to the user: a real filesystem path, or the archive's own path
    /// extended with the current location inside it.
    pub fn display_path(&self) -> String {
        let path = match &self.archive {
            None => &self.path,
            // Joining nothing would leave a trailing slash.
            Some(archive) if self.inner_path.as_os_str().is_empty() => &archive.path,
            Some(archive) => &archive.path.join(&self.inner_path),
        };
        fs_util::to_string(path)
    }

    /// List the current location again. The cursor stays on its entry, wherever
    /// that is now: F8 must not meet another file just because the list shifted.
    /// If the entry is gone, the cursor goes to the next one that is still
    /// there, or else to the nearest one above. If the directory itself is gone,
    /// the panel moves up to what is left of its path.
    pub fn reload(&mut self) {
        self.leave_what_is_gone();
        let before = std::mem::take(&mut self.items);
        self.items = match &self.archive {
            Some(archive) => archive.list(&self.inner_path),
            None => FileItem::list(&self.path),
        };
        self.free_space = match &self.archive {
            Some(_) => None,
            None => fs_util::free_space(&self.path),
        };
        if !self.show_hidden {
            self.items
                .retain(|item| item.name == ".." || !item.name.as_bytes().starts_with(b"."));
        }
        for item in self.items.iter_mut().filter(|item| item.is_dir) {
            item.size = self.counted.get(&item.name).copied();
        }
        self.sorting.sort(&mut self.items);
        let listed: HashMap<&OsStr, usize> = self
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| (item.name.as_os_str(), index))
            .collect();
        let (above, below) = before.split_at(self.selected_index.min(before.len()));
        self.selected_index = below
            .iter()
            .chain(above.iter().rev())
            .find_map(|item| listed.get(item.name.as_os_str()).copied())
            .unwrap_or(0);
        // Drop marks whose entry is no longer listed (deleted, moved away —
        // possibly by an external command — or just hidden), so F5 / F6 / F8
        // never act on something the user cannot see.
        self.marked
            .retain(|name| listed.contains_key(name.as_os_str()));
        // Another directory may get the name of a deleted one.
        self.counted
            .retain(|name, _| listed.contains_key(name.as_os_str()));
    }

    /// Show these sizes of directories listed here.
    pub fn show_sizes(&mut self, sizes: HashMap<OsString, u64>) {
        self.counted.extend(sizes);
        self.reload();
    }

    /// Show no sizes of directories from the next `reload` on, as they may be outdated.
    pub fn forget_sizes(&mut self) {
        self.counted.clear();
    }

    /// Forget all that is known of the entries by their names, on the way to another place.
    fn forget_entries(&mut self) {
        self.marked.clear();
        self.counted.clear();
    }

    /// Step out of an archive that was deleted, and up from a deleted directory
    /// to the nearest one still there. A directory that merely cannot be read
    /// stays.
    fn leave_what_is_gone(&mut self) {
        let is_gone = |path: &Path| match fs::metadata(path) {
            Ok(meta) => !meta.is_dir(),
            Err(e) => matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ),
        };
        let archive_gone = |a: &Rc<ArchiveReader>| !fs_util::entry_exists(&a.path);
        let mut moved = self.archive.take_if(|a| archive_gone(a)).is_some();
        if self.archive.is_none() {
            while is_gone(&self.path) && self.path.pop() {
                moved = true;
            }
        }
        if moved {
            self.inner_path = PathBuf::new();
            self.scroll_offset = 0;
            self.forget_entries();
            // No entry of the old place may pass for one of the new.
            self.items.clear();
            self.selected_index = 0;
        }
    }

    /// Reload and put the cursor on the entry called `name`. If it is not
    /// listed (e.g. a dotfile while those are hidden) the cursor stays on its
    /// entry.
    pub fn reload_selecting(&mut self, name: impl AsRef<OsStr>) {
        self.reload();
        if let Some(index) = self
            .items
            .iter()
            .position(|item| item.name == name.as_ref())
        {
            self.selected_index = index;
        }
    }

    /// Show or hide dotfiles, keeping the cursor on its entry when that is
    /// still listed.
    pub fn set_show_hidden(&mut self, show_hidden: bool) {
        self.show_hidden = show_hidden;
        self.reload();
    }

    pub fn sorting(&self) -> Sorting {
        self.sorting
    }

    /// List in another order; the cursor stays on its entry.
    pub fn set_sorting(&mut self, sorting: Sorting) {
        self.sorting = sorting;
        self.reload();
    }

    // MARK: - Navigation

    pub fn move_up(&mut self) {
        if self.selected_index > 0 {
            self.selected_index -= 1;
        }
    }

    pub fn move_down(&mut self) {
        if self.selected_index + 1 < self.items.len() {
            self.selected_index += 1;
        }
    }

    pub fn move_to_top(&mut self) {
        self.selected_index = 0;
    }

    pub fn move_to_bottom(&mut self) {
        self.selected_index = self.items.len().saturating_sub(1);
    }

    pub fn page_up(&mut self, n: usize) {
        self.selected_index = self.selected_index.saturating_sub(n);
    }

    pub fn page_down(&mut self, n: usize) {
        self.selected_index = (self.selected_index + n).min(self.items.len().saturating_sub(1));
    }

    /// Toggle the mark on the entry under the cursor (".." is never markable)
    /// and step down one row, so repeated presses sweep a range — the classic
    /// commander gesture. Space, Insert and Shift+↓ all do this.
    pub fn toggle_mark(&mut self) {
        self.toggle_mark_in_place();
        self.move_down();
    }

    /// Shift+↑'s variant: toggle the mark, then step up, so a range can be
    /// swept upwards too.
    pub fn toggle_mark_up(&mut self) {
        self.toggle_mark_in_place();
        self.move_up();
    }

    fn toggle_mark_in_place(&mut self) {
        let Some(item) = self.selected_item() else {
            return;
        };
        if item.name != ".." {
            let name = item.name.clone();
            if !self.marked.remove(&name) {
                self.marked.insert(name);
            }
        }
    }

    /// `*`'s gesture: invert every mark, so the marked entries become unmarked
    /// and everything else becomes marked — with nothing marked it selects the
    /// whole listing. ".." is never markable, here as everywhere else.
    pub fn invert_marks(&mut self) {
        self.marked = self
            .items
            .iter()
            .filter(|item| item.name != ".." && !self.marked.contains(&item.name))
            .map(|item| item.name.clone())
            .collect();
    }

    /// Mark the entries `mask` matches, or unmark them if not `select`; the other marks stay.
    /// Directories count only with `directories`, a symlink to one being none. Returns how many
    /// marks have changed, or `None` if nothing matches.
    pub fn mark_matching(&mut self, mask: &Mask, directories: bool, select: bool) -> Option<usize> {
        let mut changed = None;
        for item in &self.items {
            if item.name == ".."
                || (item.is_dir && !directories)
                || !mask.matches(&item.display_name())
            {
                continue;
            }
            let is_new = if select {
                self.marked.insert(item.name.clone())
            } else {
                self.marked.remove(&item.name)
            };
            *changed.get_or_insert(0) += usize::from(is_new);
        }
        changed
    }

    /// Move the cursor to the first entry whose name starts with `query`, or else
    /// to the first one that has it anywhere (see `search_text`), used by the
    /// incremental search bar. Returns true if a match was found; on no match the
    /// cursor is left where it was.
    pub fn jump_to_match(&mut self, query: &str) -> bool {
        if query.is_empty() {
            return false;
        }
        let q = search_text::folded(query);
        let mut inside = None;
        for (index, item) in self.items.iter().enumerate() {
            match search_text::folded(&item.display_name()).find(&q) {
                Some(0) => {
                    self.selected_index = index;
                    return true;
                }
                Some(_) => inside = inside.or(Some(index)),
                None => {}
            }
        }
        self.selected_index = inside.unwrap_or(self.selected_index);
        inside.is_some()
    }

    /// Move the cursor to the nearest entry below it (above it unless `forward`)
    /// that has `query` anywhere in its name, going on from the other end of the
    /// list. Returns false if there is none at all.
    pub fn jump_to_another_match(&mut self, query: &str, forward: bool) -> bool {
        if query.is_empty() {
            return false;
        }
        let q = search_text::folded(query);
        let count = self.items.len();
        // The current entry comes last: it may be the only match.
        let found = (1..=count)
            .map(|step| if forward { step } else { count - step })
            .map(|offset| (self.selected_index + offset) % count)
            .find(|&index| search_text::folded(&self.items[index].display_name()).contains(&q));
        self.selected_index = found.unwrap_or(self.selected_index);
        found.is_some()
    }

    /// Enter the selected entry. On the real filesystem this steps into a directory or
    /// up via "..", and leaves it to the caller to open an archive as if it were a folder.
    /// Inside an archive it walks the archive's virtual tree, stepping back out
    /// to the real filesystem when ".." is used at the archive's root.
    ///
    /// A directory that cannot be read is reported, so that the keypress does not just
    /// look ignored.
    pub fn enter(&mut self) -> Entered {
        let Some(item) = self.selected_item() else {
            return Entered::Done;
        };
        let name = item.name.clone();
        let is_dir = item.is_dir;
        if self.archive.is_none() {
            self.enter_real(&name)
        } else if item.is_archive() {
            // It looks like one that can be entered.
            let shown = item.display_name();
            Entered::Failed(format!(
                "Cannot open {shown} inside an archive, extract it first"
            ))
        } else {
            self.enter_archive(&name, is_dir);
            Entered::Done
        }
    }

    /// Treat an archive in this directory as a directory and drop into it at its root.
    /// `path` stays on the containing directory so we can step back out later.
    pub fn enter_opened(&mut self, reader: ArchiveReader) {
        self.archive = Some(Rc::new(reader));
        self.inner_path = PathBuf::new();
        self.scroll_offset = 0;
        self.forget_entries();
        self.reload();
        self.selected_index = 0;
    }

    /// Show what the archive has after it was changed: the same directory in it, or the
    /// nearest one above that is still there.
    pub fn replace_archive(&mut self, reader: ArchiveReader) {
        let before = self.inner_path.clone();
        while !reader.has_directory(&self.inner_path) {
            self.inner_path.pop();
        }
        if self.inner_path != before {
            self.scroll_offset = 0;
            self.forget_entries();
            self.items.clear();
            self.selected_index = 0;
        }
        self.archive = Some(Rc::new(reader));
        self.forget_sizes();
        self.reload();
    }

    /// Step up one level regardless of the current selection: to the parent
    /// directory on the real filesystem, up the archive's tree, or out of the
    /// archive entirely when at its root. The cursor lands on the directory
    /// (or archive) just left.
    pub fn go_up(&mut self) {
        if self.archive.is_none() {
            let leaving = paths::last_component(&self.path);
            let parent = paths::deleting_last_component(&self.path);
            self.navigate(&parent, Some(&leaving));
        } else if self.inner_path.as_os_str().is_empty() {
            self.exit_archive();
        } else {
            let leaving = paths::last_component(&self.inner_path);
            self.inner_path = paths::deleting_last_component(&self.inner_path);
            self.scroll_offset = 0;
            self.forget_entries();
            self.reload();
            self.select_entry(Some(&leaving));
        }
    }

    fn enter_real(&mut self, name: &OsStr) -> Entered {
        if name == ".." {
            self.go_up();
            return Entered::Done;
        }

        let resolved = paths::standardizing(self.path.join(name));

        // `is_directory` follows symlinks, so a link to a directory works too.
        if !fs_util::is_directory(&resolved) {
            return Entered::File(resolved);
        }
        // Without this a directory we may not read would look empty.
        if let Err(e) = fs::read_dir(&resolved) {
            return Entered::Failed(format!("Cannot open {}", fs_util::explain(name, &e)));
        }
        self.navigate(&resolved, None);
        Entered::Done
    }

    fn navigate(&mut self, dir: &Path, select: Option<&OsStr>) {
        let path = if dir.as_os_str().is_empty() {
            "/".into()
        } else {
            dir.to_path_buf()
        };
        if path != self.path {
            self.previous_path = Some(std::mem::replace(&mut self.path, path));
        }
        self.scroll_offset = 0;
        self.forget_entries();
        self.reload();
        self.select_entry(select);
    }

    /// Jump to an arbitrary real-filesystem directory (the command prompt's
    /// `cd`), stepping out of an archive first if the panel was inside one.
    pub fn change_directory(&mut self, dir: impl AsRef<Path>) {
        self.archive = None;
        self.inner_path = PathBuf::new();
        self.navigate(dir.as_ref(), None);
    }

    fn enter_archive(&mut self, name: &OsStr, is_dir: bool) {
        if name == ".." {
            self.go_up();
        } else if is_dir {
            self.inner_path = self.child_inner(name);
            self.scroll_offset = 0;
            self.forget_entries();
            self.reload();
            self.selected_index = 0;
        }
        // Files inside the archive are opened with F3, not Enter.
    }

    /// Step out of the archive, onto its file.
    pub fn exit_archive(&mut self) {
        let Some(reader) = &self.archive else {
            return;
        };
        let archive_name = paths::last_component(&reader.path);
        self.archive = None;
        self.inner_path = PathBuf::new();
        self.scroll_offset = 0;
        self.forget_entries();
        self.reload();
        self.select_entry(Some(&archive_name)); // land back on the archive we came out of
    }

    /// Move the cursor onto the entry called `name`, or to the top if there is
    /// none (or `name` is `None`).
    fn select_entry(&mut self, name: Option<&OsStr>) {
        self.selected_index = name
            .and_then(|n| self.items.iter().position(|item| item.name == n))
            .unwrap_or(0);
    }

    /// Inner path of a child of the current archive directory.
    pub fn child_inner(&self, name: &OsStr) -> PathBuf {
        self.inner_path.join(name)
    }

    // MARK: - Viewing

    /// Open the selected entry for the viewer. Fails with a message for the status
    /// bar if it is a file that cannot be read.
    pub fn open_selected(&self) -> Result<Viewable, String> {
        let Some(item) = self.selected_item() else {
            return Ok(Viewable::Nothing);
        };
        if item.name == ".." || item.is_dir {
            return Ok(Viewable::Nothing);
        }
        if self.archive.is_some() {
            return Ok(Viewable::Member(self.child_inner(&item.name)));
        }

        let path = self.path.join(&item.name);
        let name = item.display_name();
        let problem = |e: &io::Error| format!("Cannot view {name}: {}", fs_util::message(e));
        let meta = fs::metadata(&path).map_err(|e| problem(&e))?;
        if meta.is_dir() {
            return Ok(Viewable::Nothing);
        }
        if !meta.is_file() {
            // Merely opening a pipe blocks until somebody writes to it.
            return Err(format!("Cannot view {name}: not a regular file"));
        }
        let source = FileByteSource::new(&path).map_err(|e| problem(&e))?;
        Ok(Viewable::File(source))
    }

    /// Path shown in the viewer header for the selected entry.
    pub fn selected_display_path(&self) -> String {
        let Some(item) = self.selected_item() else {
            return self.display_path();
        };
        if let Some(archive) = &self.archive {
            return fs_util::to_string(archive.path.join(self.child_inner(&item.name)));
        }
        self.selected_path()
            .map_or_else(|| self.display_path(), fs_util::to_string)
    }
}

#[cfg(test)]
mod tests;
