//! The application: owns the terminal, the two panels, and the render/input
//! loop.
//!
//! The whole event model is a single-threaded synchronous loop — no async, no
//! threads. Each iteration: consume any pending resize → if a `Task` (a copy, a
//! deletion, an extraction) is in flight, work on it for a moment (keeps the UI
//! responsive and the task cancellable) → otherwise block on `read_key()` →
//! `handle(key)` → `render()`.
//!
//! Rendering is full-frame every iteration: `render_browser` draws every cell
//! (both panels' rows, the status bar), then modal overlays are drawn on top
//! with `move_cursor`. `Terminal::present()` sends only the rows that have changed, and
//! does *not* clear the screen — correctness relies on every frame having every cell.
//! This is why stacking overlays (e.g. the `ListPicker` on top of `InfoDialog`) leaves no
//! artifacts when the top one closes.

mod render;

use std::ffi::{CString, OsStr, OsString};
use std::fs::{self, OpenOptions, Permissions};
use std::io::BufRead;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use self::render::panel::Columns;
use crate::dialogs::command_dialog::{CommandDialog, CommandOutcome};
use crate::dialogs::conflict_dialog::{ConflictChoice, ConflictDialog, ConflictOutcome};
use crate::dialogs::copy_dialog::{
    CopyDialog, CopyFocus, CopyItem, CopyMode, CopyOutcome, CopyRequest,
};
use crate::dialogs::copy_job::CopyJob;
use crate::dialogs::delete_dialog::{DeleteDialog, DeleteOutcome};
use crate::dialogs::delete_job::DeleteJob;
use crate::dialogs::editor_dialog::{self, EditorDialog, EditorOutcome};
use crate::dialogs::extract_job::ExtractJob;
use crate::dialogs::help_dialogs::{HelpDialog, HelpOutcome};
use crate::dialogs::info_dialog::{InfoDialog, InfoFocus, InfoKind, InfoOutcome};
use crate::dialogs::job::{Job, Pace};
use crate::dialogs::link_dialog::{LinkDialog, LinkFocus, LinkKind, LinkOutcome};
use crate::dialogs::list_picker::{ListPicker, PickerOutcome};
use crate::dialogs::make_file_dialog::{MakeFileDialog, MakeFileFocus, MakeFileOutcome};
use crate::dialogs::mask_dialog::{MaskDialog, MaskFocus, MaskOutcome};
use crate::dialogs::mkdir_dialog::{MkdirDialog, MkdirFocus, MkdirOutcome};
use crate::dialogs::open_job::OpenJob;
use crate::dialogs::settings_dialog::{SettingsDialog, SettingsOutcome};
use crate::dialogs::size_job::SizeJob;
use crate::dialogs::text_field::TextField;
use crate::dialogs::trash_job::TrashJob;
use crate::dialogs::view_job::ViewJob;
use crate::file_item::FileItem;
use crate::file_viewer::{FileByteSource, FileViewer, Target};
use crate::panel::{Entered, Panel, Viewable};
use crate::settings::{ColumnSettings, Settings};
use crate::sorting::Sorting;
use crate::stop_signals;
use crate::terminal::{self, Key, Terminal};
use crate::utils::executable::{self, Output};
use crate::utils::mask::Mask;
use crate::utils::tally::Tally;
use crate::utils::{byte_size, fs_util, paths, system_accounts, text, trash};

/// Severity of a status-bar notice; picks the bar's colour (green / amber / red)
/// so the message reads as a confirmation, a refusal, or a failure.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NoticeKind {
    Success,
    Warning,
    Error,
}

/// How long a task is worked on between two frames.
const TASK_SLICE: Duration = Duration::from_millis(50);
/// How long a task that waits for another program sleeps before it asks again,
/// unless a key is pressed.
const TASK_WAIT_MS: i32 = 10;
/// How long Enter has to be let go of before it can cancel a task.
const ENTER_PAUSE: Duration = Duration::from_millis(500);

/// An operation in progress. It takes entries of the active panel and, if it writes any,
/// puts them into the other one; neither can change meanwhile, as all keys go to the
/// task.
enum Task {
    Copy(Box<CopyJob>),
    Delete(Box<DeleteJob>),
    Trash(Box<TrashJob>),
    Extract(Box<ExtractJob>),
    /// Opens an archive for the active panel.
    Open(Box<OpenJob>),
    /// Opens the archive of a panel again, of the left one if so, as it has changed.
    Reopen(Box<OpenJob>, bool),
    /// Unpacks a file for the viewer.
    View(Box<ViewJob>),
    /// Counts what directories of the active panel hold.
    Size(Box<SizeJob>),
    /// The viewer looks for a place in its file. It does that itself, as it is on the
    /// screen meanwhile. Any key ends it, but this one: held down, it would only
    /// have the same begun again and again.
    Seek(Option<Key>),
}

impl Task {
    /// `None` only if the viewer a `Seek` needs is not open.
    fn job<'a>(&'a self, viewer: Option<&'a FileViewer>) -> Option<&'a dyn Job> {
        Some(match self {
            Task::Copy(job) => job.as_ref(),
            Task::Delete(job) => job.as_ref(),
            Task::Trash(job) => job.as_ref(),
            Task::Extract(job) => job.as_ref(),
            Task::Open(job) | Task::Reopen(job, _) => job.as_ref(),
            Task::View(job) => job.as_ref(),
            Task::Size(job) => job.as_ref(),
            Task::Seek(_) => viewer?,
        })
    }

    fn job_mut<'a>(&'a mut self, viewer: Option<&'a mut FileViewer>) -> Option<&'a mut dyn Job> {
        Some(match self {
            Task::Copy(job) => job.as_mut(),
            Task::Delete(job) => job.as_mut(),
            Task::Trash(job) => job.as_mut(),
            Task::Extract(job) => job.as_mut(),
            Task::Open(job) | Task::Reopen(job, _) => job.as_mut(),
            Task::View(job) => job.as_mut(),
            Task::Size(job) => job.as_mut(),
            Task::Seek(_) => viewer?,
        })
    }
}

/// What pasted text is typed into.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PasteTarget {
    /// The command prompt, opened if it is not yet.
    Command,
    /// The focused single-line field of a dialog or the search bar.
    Field,
    Nothing,
}

/// Commands the prompt runs in place, each creating an entry the cursor should
/// land on.
const CREATE_COMMANDS: [&str; 2] = ["touch", "mkdir"];

/// Characters of variables and patterns, whose meaning only the shell knows.
const EXPANDED_BY_SHELL: [char; 5] = ['$', '*', '?', '[', '{'];

pub struct App {
    term: Terminal,
    left: Panel,
    right: Panel,
    active_is_left: bool,
    running: bool,

    /// Whether the last frame was only a notice that the terminal is too small.
    too_small: bool,
    /// Number of file rows currently visible in a panel — kept in sync during
    /// rendering so Page Up / Page Down can move by a screenful.
    content_rows: usize,

    /// `Some` while the F3 text viewer is open.
    viewer: Option<FileViewer>,
    /// Number of text lines visible in the viewer, kept in sync during rendering.
    viewer_rows: usize,
    /// Terminal width the viewer was last laid out for, kept in sync during
    /// rendering; it decides where lines wrap and how far → may go.
    viewer_cols: usize,
    /// `Some` while the F1 help dialog is open over the file viewer.
    viewer_help_dialog: Option<HelpDialog>,
    /// `Some` while the search bar is open above the status bar of the file viewer.
    viewer_search_field: Option<TextField>,
    /// Whether what is typed there has been found (tints the bar's label red if not).
    viewer_search_matched: bool,

    /// `Some` while the F1 help dialog is open.
    main_help_dialog: Option<HelpDialog>,
    /// `Some` while the F7 "new directory" dialog is open.
    mkdir_dialog: Option<MkdirDialog>,
    /// `Some` while the F8 delete confirmation is open.
    delete_dialog: Option<DeleteDialog>,
    /// `Some` while the F2 file-info / rename dialog is open.
    info_dialog: Option<InfoDialog>,
    /// `Some` while the Ctrl+T "new file" dialog is open.
    make_file_dialog: Option<MakeFileDialog>,
    /// `Some` while the F4 editor chooser is open.
    editor_dialog: Option<EditorDialog>,
    /// `Some` while the Ctrl+L "create link" dialog is open.
    link_dialog: Option<LinkDialog>,
    /// `Some` while the F9 settings dialog is open.
    settings_dialog: Option<SettingsDialog>,
    /// `Some` while the Ctrl+O chooser of the active panel's order is open.
    sort_picker: Option<ListPicker>,
    /// `Some` while the Ctrl+G "select by mask" dialog is open.
    mask_dialog: Option<MaskDialog>,
    /// The mask used last in this session, and whether it was for directories too.
    last_mask: (String, bool),
    /// `Some` while the F5 copy / F6 move dialog is asking for a target name.
    copy_dialog: Option<CopyDialog>,
    /// `Some` while it is asked what to do about names that are taken there.
    conflict_dialog: Option<ConflictDialog>,
    /// `Some` while a long operation is in progress, driven cooperatively by the
    /// run loop.
    task: Option<Task>,
    /// When Enter begins to cancel the task. Before that it is the Enter that began the task,
    /// pressed twice or held down. `None` until the progress box is about to be shown.
    enter_cancels_from: Option<Instant>,
    /// A key that ended a `Task::Seek` and is still to be handled.
    next_key: Option<Key>,
    /// `Some` while the "run command" input dialog is open (opened by typing any
    /// printable character in the browser, or empty with Ctrl+C).
    command_dialog: Option<CommandDialog>,
    /// `Some` while the incremental search bar is open on the active panel; the
    /// query types into this field and the cursor jumps to the first match.
    search_field: Option<TextField>,
    /// Whether the current search query matched an entry (tints the bar's label
    /// red when it does not).
    search_matched: bool,

    /// The persistent settings, as last loaded or saved.
    settings: Settings,
    /// When true, both panels show human-readable file sizes (e.g. `370K`)
    /// instead of the raw byte count. Starts from the setting of the same name;
    /// Ctrl+H toggles it for this session only.
    human_sizes: bool,
    /// Which optional columns are shown in both panels (the Name column always
    /// is). Starts from the settings; Ctrl+1 … Ctrl+6 toggle them for this
    /// session only.
    columns: ColumnSettings,

    /// Transient one-line message shown in the status bar (cleared on next key),
    /// paired with the severity that tints the bar.
    notice: Option<(String, NoticeKind)>,
}

impl App {
    pub fn new() -> App {
        let cwd = std::env::current_dir().unwrap_or_else(|_| "/".into());
        let cwd = paths::standardizing(cwd);
        let (settings, problem) = Settings::load();
        let panel = || {
            let panels = &settings.panels;
            Panel::new(&cwd, panels.show_hidden, panels.sorting())
        };
        App {
            term: Terminal::new(),
            left: panel(),
            right: panel(),
            active_is_left: true,
            running: true,
            too_small: false,
            content_rows: 1,
            viewer: None,
            viewer_rows: 1,
            viewer_cols: 1,
            viewer_help_dialog: None,
            viewer_search_field: None,
            viewer_search_matched: true,
            main_help_dialog: None,
            mkdir_dialog: None,
            delete_dialog: None,
            info_dialog: None,
            make_file_dialog: None,
            editor_dialog: None,
            link_dialog: None,
            settings_dialog: None,
            sort_picker: None,
            mask_dialog: None,
            last_mask: (String::new(), false),
            copy_dialog: None,
            conflict_dialog: None,
            task: None,
            enter_cancels_from: None,
            next_key: None,
            command_dialog: None,
            search_field: None,
            search_matched: true,
            human_sizes: settings.panels.human_sizes,
            columns: settings.panels.columns,
            settings,
            notice: problem.map(|message| (message, NoticeKind::Warning)),
        }
    }

    /// Show `directory` in the left panel, which starts as the active one.
    pub fn open_directory(&mut self, directory: &Path) {
        self.left.change_directory(directory);
    }

    fn active(&self) -> &Panel {
        if self.active_is_left {
            &self.left
        } else {
            &self.right
        }
    }

    fn active_mut(&mut self) -> &mut Panel {
        if self.active_is_left {
            &mut self.left
        } else {
            &mut self.right
        }
    }

    fn other(&self) -> &Panel {
        if self.active_is_left {
            &self.right
        } else {
            &self.left
        }
    }

    fn other_mut(&mut self) -> &mut Panel {
        if self.active_is_left {
            &mut self.right
        } else {
            &mut self.left
        }
    }

    // MARK: - Run loop

    /// Returns the signal that ended the app, if it was not the user.
    pub fn run(&mut self) -> Option<libc::c_int> {
        self.term.enable_raw_mode();
        self.term.enter_alt_screen();
        self.term.hide_cursor();
        self.term.enable_enhanced_keys();
        self.term.enable_bracketed_paste();
        self.term.observe_resize();

        self.render();
        loop {
            // Before the rest: losing the terminal also ends the input.
            if let Some(signal) = stop_signals::take() {
                self.abandon_task();
                terminal::emergency_restore();
                return Some(signal);
            }
            if !self.running {
                break;
            }
            // A resize that landed between reads: just redraw at the new size. A key that
            // has been read already goes first.
            if self.next_key.is_none() && self.term.consume_resize() {
                self.render();
                continue;
            }
            if self.task.is_some() {
                self.work();
            } else {
                let key = self.next_key.take();
                let key = key.unwrap_or_else(|| self.term.read_key());
                if key != Key::Resize {
                    self.handle(key); // Resize only triggers the redraw below
                }
            }
            if self.running {
                self.render();
            }
        }

        self.term.stop_observing_resize();
        self.term.disable_bracketed_paste();
        self.term.disable_enhanced_keys();
        self.term.show_cursor();
        self.term.leave_alt_screen();
        self.term.disable_raw_mode();
        None
    }

    // MARK: - Long operations

    /// Begin an operation. It gets its first slice at once: most are over by then
    /// and should not flash a progress box.
    fn start(&mut self, task: Task) {
        self.task = Some(task);
        self.enter_cancels_from = None;
        self.work();
    }

    /// Work on the task in progress for a moment. Esc or Enter cancels it, unless
    /// there is no room to show what would be cancelled; Enter only after a pause, as it
    /// is also what began the task.
    fn work(&mut self) {
        let Some(task) = self.task.as_mut() else {
            return;
        };
        if let Task::Seek(repeated) = task {
            let repeated = *repeated;
            return self.work_on_seek(repeated);
        }
        let Some(job) = task.job_mut(None) else {
            return;
        };
        let started = Instant::now();
        while !job.is_finished() && started.elapsed() < TASK_SLICE {
            let pace = job.advance();
            if job.is_finished() {
                break; // a key pressed by now is meant for the panels
            }
            let wait = match pace {
                Pace::Busy => 0,
                Pace::Waiting => TASK_WAIT_MS,
            };
            match self.term.read_key_if_ready(wait) {
                Some(Key::Escape) if !self.too_small => job.cancel(),
                Some(Key::Enter) if !self.too_small => {
                    let now = Instant::now();
                    if self.enter_cancels_from.is_some_and(|from| from <= now) {
                        job.cancel();
                    } else if self.enter_cancels_from.is_some() {
                        self.enter_cancels_from = Some(now + ENTER_PAUSE);
                    }
                }
                Some(_) => break, // it may have been a resize
                None => {}
            }
        }
        if job.is_finished() {
            self.finish_task();
        } else if self.enter_cancels_from.is_none() {
            self.enter_cancels_from = Some(Instant::now() + ENTER_PAUSE);
        }
    }

    /// The same for what the viewer looks for. Unlike other tasks that changes nothing, so
    /// any key may end it and then do what it always does: the next letter of a query
    /// must not wait until the previous ones are found.
    fn work_on_seek(&mut self, repeated: Option<Key>) {
        let Some(viewer) = self.viewer.as_mut() else {
            self.task = None;
            return;
        };
        let started = Instant::now();
        while !viewer.is_finished() && started.elapsed() < TASK_SLICE {
            viewer.advance();
        }
        // Not before: keys typed ahead must not end what takes no time.
        while !viewer.is_finished()
            && let Some(key) = self.term.read_key_if_ready(0)
        {
            match key {
                Key::Resize => break,
                Key::Unknown => {}
                _ if Some(key) == repeated => {}
                // The keys that work even then.
                _ if self.too_small && !matches!(key, Key::Eof | Key::Function(10)) => {}
                Key::Escape | Key::Enter => viewer.cancel(),
                _ => {
                    viewer.cancel();
                    self.next_key = Some(key);
                }
            }
        }
        if viewer.is_finished() {
            self.finish_task();
        }
    }

    /// Stop the task for good, and let it clean up.
    fn abandon_task(&mut self) {
        if let Some(mut task) = self.task.take()
            && let Some(job) = task.job_mut(self.viewer.as_mut())
        {
            job.cancel();
            while !job.is_finished() {
                job.advance();
            }
        }
    }

    /// Report how the task ended, and show what it did in both panels: one that
    /// stopped halfway has done something too.
    fn finish_task(&mut self) {
        let task = match self.task.take() {
            Some(Task::View(job)) => return self.finish_unpacking(*job),
            Some(Task::Open(job)) => return self.finish_opening(*job),
            Some(Task::Reopen(job, is_left)) => return self.finish_reopening(*job, is_left),
            Some(Task::Size(job)) => return self.finish_counting(*job),
            Some(Task::Seek(_)) => return self.finish_seek(),
            Some(task) => task,
            None => return,
        };
        let (verb, done, error, was_cancelled, count, name) = match &task {
            Task::Copy(job) => (
                if job.is_move { "Move" } else { "Copy" },
                if job.is_move { "Moved" } else { "Copied" },
                &job.error,
                job.was_cancelled,
                job.root_count(),
                job.dest_name(),
            ),
            Task::Delete(job) => (
                "Delete",
                "Deleted",
                &job.error,
                job.was_cancelled,
                job.root_count,
                job.name.clone(),
            ),
            Task::Trash(job) => (
                "Move to the Trash",
                "Moved",
                &job.error,
                job.was_cancelled,
                job.root_count,
                job.name.clone(),
            ),
            Task::Extract(job) => (
                "Extract",
                "Extracted",
                &job.error,
                job.was_cancelled,
                job.root_count,
                job.dest_name.clone(),
            ),
            // Dealt with above.
            Task::View(_) | Task::Open(_) | Task::Reopen(..) | Task::Size(_) | Task::Seek(_) => {
                return;
            }
        };
        self.notice = Some(if let Some(error) = error {
            (format!("{verb} failed: {error}"), NoticeKind::Error)
        } else if was_cancelled {
            (format!("{verb} cancelled"), NoticeKind::Warning)
        } else {
            // The operation consumed the selection it was started from.
            self.active_mut().marked.clear();
            let shown_name = fs_util::to_string(&name);
            let message = match &task {
                Task::Trash(_) if count == 1 => format!("{done} {shown_name} to the Trash"),
                Task::Trash(_) => format!("{done} {count} items to the Trash"),
                _ if count != 1 => format!("{done} {count} items"),
                Task::Delete(_) => format!("{done} {shown_name}"),
                _ => format!("{done} to {shown_name}"),
            };
            match &task {
                Task::Extract(job) if let Some(loss) = &job.loss => {
                    (format!("{message}, but {loss}"), NoticeKind::Warning)
                }
                _ => (message, NoticeKind::Success),
            }
        });
        let succeeded = error.is_none() && !was_cancelled;
        // Sizes stay in the active panel if its directories are either gone or as they were,
        // so that one can go on deleting the largest.
        let writes = matches!(task, Task::Copy(_) | Task::Extract(_));
        if !succeeded || writes && self.other().path.starts_with(&self.active().path) {
            self.active_mut().forget_sizes();
        }
        self.other_mut().forget_sizes();
        if succeeded && count == 1 && !matches!(task, Task::Delete(_) | Task::Trash(_)) {
            self.other_mut().reload_selecting(&name);
        } else {
            self.other_mut().reload();
        }
        self.active_mut().reload();
    }

    // MARK: - Copy

    /// The entries a copy / move / delete applies to: every marked entry in the
    /// active panel, or the one under the cursor when nothing is marked. ".."
    /// never qualifies.
    fn operands(&self) -> Vec<FileItem> {
        let panel = self.active();
        let marked: Vec<FileItem> = panel
            .items
            .iter()
            .filter(|item| item.name != ".." && panel.marked.contains(&item.name))
            .cloned()
            .collect();
        if !marked.is_empty() {
            return marked;
        }
        match panel.selected_item() {
            Some(item) if item.name != ".." => vec![item.clone()],
            _ => Vec::new(),
        }
    }

    /// Open the copy dialog for the marked entries (or the one under the
    /// cursor). Copying into an archive is not allowed (archives are
    /// read-only); copying *from* an archive unarchives the entries onto the
    /// real filesystem instead.
    fn start_copy_dialog(&mut self) {
        if self.other().archive.is_some() {
            self.notice = Some((
                "Cannot copy into an archive".to_string(),
                NoticeKind::Warning,
            ));
            return;
        }
        let operands = self.operands();
        if operands.is_empty() {
            return;
        }
        let dest_dir = self.other().path.clone();
        let panel = self.active();
        let in_archive = panel.archive.is_some();
        let mode = if in_archive {
            CopyMode::Extract
        } else {
            CopyMode::Copy
        };
        let items = operands
            .iter()
            .map(|item| CopyItem {
                name: item.name.clone(),
                source: if in_archive {
                    panel.child_inner(&item.name)
                } else {
                    panel.path.join(&item.name)
                },
                is_dir: item.is_dir,
            })
            .collect();
        self.copy_dialog = Some(CopyDialog::new(items, dest_dir, mode));
    }

    /// Open the move dialog for the marked entries (or the one under the
    /// cursor). Both panels must be on the real filesystem: an archive is
    /// read-only, so we can neither move into one nor remove the source from
    /// one.
    fn start_move_dialog(&mut self) {
        if self.active().archive.is_some() {
            self.notice = Some((
                "Cannot move from an archive".to_string(),
                NoticeKind::Warning,
            ));
            return;
        }
        if self.other().archive.is_some() {
            self.notice = Some((
                "Cannot move into an archive".to_string(),
                NoticeKind::Warning,
            ));
            return;
        }
        let operands = self.operands();
        if operands.is_empty() {
            return;
        }
        let dest_dir = self.other().path.clone();
        let dir = &self.active().path;
        let items = operands
            .iter()
            .map(|item| CopyItem {
                name: item.name.clone(),
                source: dir.join(&item.name),
                is_dir: item.is_dir,
            })
            .collect();
        self.copy_dialog = Some(CopyDialog::new(items, dest_dir, CopyMode::Move));
    }

    fn handle_copy_dialog(&mut self, key: Key) {
        let (outcome, mode) = match self.copy_dialog.as_mut() {
            Some(dialog) => (dialog.handle(key), dialog.mode),
            None => return,
        };
        match outcome {
            CopyOutcome::Stay => {}
            CopyOutcome::Cancel => self.copy_dialog = None,
            CopyOutcome::Confirm(requests) => {
                self.copy_dialog = None;
                let archive = self.active().archive.as_ref().map(|a| a.path.as_path());
                let mut dialog = ConflictDialog::new(requests, mode, archive);
                let outcome = dialog.proceed();
                self.conflict_dialog = Some(dialog);
                self.apply_conflict_outcome(outcome, mode);
            }
        }
    }

    fn handle_conflict_dialog(&mut self, key: Key) {
        if let Some(dialog) = self.conflict_dialog.as_mut() {
            let (outcome, mode) = (dialog.handle(key), dialog.mode);
            self.apply_conflict_outcome(outcome, mode);
        }
    }

    /// Begin the operation once it is settled what to do about the names that are taken.
    fn apply_conflict_outcome(&mut self, outcome: ConflictOutcome, mode: CopyMode) {
        let requests = match outcome {
            ConflictOutcome::Stay => return,
            ConflictOutcome::Cancel => {
                self.conflict_dialog = None;
                return;
            }
            ConflictOutcome::Confirm(requests) => requests,
        };
        self.conflict_dialog = None;
        if requests.is_empty() {
            let notice = format!("{}: everything was skipped", mode.verb());
            self.notice = Some((notice, NoticeKind::Warning));
            return;
        }
        match mode {
            CopyMode::Extract => self.perform_extract(requests),
            CopyMode::Copy => {
                self.start(Task::Copy(Box::new(CopyJob::of_requests(requests, false))));
            }
            CopyMode::Move => {
                let job = CopyJob::of_requests(requests, true).renaming_first();
                self.start(Task::Copy(Box::new(job)));
            }
        }
    }

    /// Unarchive the requested archive entries onto the real filesystem.
    fn perform_extract(&mut self, requests: Vec<CopyRequest>) {
        if let Some(reader) = &self.active().archive {
            let job = ExtractJob::new(Rc::clone(reader), requests);
            self.start(Task::Extract(Box::new(job)));
        }
    }

    // MARK: - Help

    fn handle_main_help_dialog(&mut self, key: Key) {
        if let Some(dialog) = self.main_help_dialog.as_mut()
            && matches!(dialog.handle(key), HelpOutcome::Close)
        {
            self.main_help_dialog = None;
        }
    }

    // MARK: - New directory

    /// Open the "new directory" dialog for the active panel (real filesystem
    /// only).
    fn start_mkdir_dialog(&mut self) {
        if self.active().archive.is_some() {
            self.notice = Some((
                "Cannot create inside an archive".to_string(),
                NoticeKind::Warning,
            ));
            return;
        }
        let dir = self.active().path.clone();
        self.mkdir_dialog = Some(MkdirDialog::new(dir));
    }

    fn handle_mkdir_dialog(&mut self, key: Key) {
        let outcome = match self.mkdir_dialog.as_mut() {
            Some(dialog) => dialog.handle(key),
            None => return,
        };
        match outcome {
            MkdirOutcome::Stay => {}
            MkdirOutcome::Cancel => self.mkdir_dialog = None,
            MkdirOutcome::Confirm(path) => {
                self.mkdir_dialog = None;
                self.create_directory(&path);
            }
        }
    }

    fn create_directory(&mut self, path: &Path) {
        let name = paths::last_component(path);
        match fs::create_dir(path) {
            Ok(()) => {
                let shown_name = fs_util::to_string(&name);
                self.notice = Some((format!("Created {shown_name}"), NoticeKind::Success));
                self.active_mut().reload_selecting(&name);
            }
            Err(e) => {
                self.notice = Some((
                    format!("Create failed: {}", fs_util::message(&e)),
                    NoticeKind::Error,
                ));
                self.active_mut().reload();
            }
        }
        self.other_mut().reload();
    }

    // MARK: - Delete

    /// Open the delete confirmation for the marked entries (or the one under
    /// the cursor), `for_good` or the way the settings say. Real filesystem only.
    fn start_delete_dialog(&mut self, for_good: bool) {
        if self.active().archive.is_some() {
            self.notice = Some((
                "Cannot delete inside an archive".to_string(),
                NoticeKind::Warning,
            ));
            return;
        }
        let operands = self.operands();
        if operands.is_empty() {
            return;
        }
        let dir = &self.active().path;
        let any_dir = operands.iter().any(|item| item.is_dir);
        let targets = operands
            .iter()
            .map(|item| (item.name.clone(), dir.join(&item.name)))
            .collect();
        let to_trash = trash::IS_AVAILABLE && self.settings.deletion.use_trash && !for_good;
        self.delete_dialog = Some(DeleteDialog::new(targets, any_dir, to_trash));
    }

    fn handle_delete_dialog(&mut self, key: Key) {
        let (outcome, to_trash) = match self.delete_dialog.as_mut() {
            Some(dialog) => (dialog.handle(key), dialog.to_trash),
            None => return,
        };
        match outcome {
            DeleteOutcome::Stay => {}
            DeleteOutcome::Cancel => self.delete_dialog = None,
            DeleteOutcome::Confirm(paths) => {
                self.delete_dialog = None;
                self.start(if to_trash {
                    Task::Trash(Box::new(TrashJob::new(paths)))
                } else {
                    Task::Delete(Box::new(DeleteJob::new(paths)))
                });
            }
        }
    }

    // MARK: - File info / rename

    /// Open the F2 info dialog for the selected entry (real filesystem only).
    fn start_info_dialog(&mut self) {
        if self.active().archive.is_some() {
            self.notice = Some((
                "Cannot edit inside an archive".to_string(),
                NoticeKind::Warning,
            ));
            return;
        }
        let Some(item) = self.active().selected_item().cloned() else {
            return;
        };
        if item.name == ".." {
            return;
        }
        let directory = self.active().path.clone();
        self.info_dialog = Some(InfoDialog::new(
            directory,
            &item.name,
            InfoKind::of(&item),
            item.size,
            item.created,
            item.modified,
            item.perm,
            &item.owner,
            &item.group,
        ));
    }

    fn handle_info_dialog(&mut self, key: Key) {
        let outcome = match self.info_dialog.as_mut() {
            Some(dialog) => dialog.handle(key),
            None => return,
        };
        match outcome {
            InfoOutcome::Stay => {}
            InfoOutcome::Cancel => self.info_dialog = None,
            InfoOutcome::Confirm {
                old_path,
                new_name,
                perm,
                owner,
                group,
            } => {
                self.info_dialog = None;
                self.apply_info(&old_path, &new_name, perm, owner, group);
            }
        }
    }

    /// Apply the rename, the new permission bits and the owner / group change —
    /// each only if it was asked for — then refresh both panels onto the updated
    /// entry. A symlink is changed itself, never the file it points to.
    fn apply_info(
        &mut self,
        old_path: &Path,
        new_name: &OsStr,
        perm: Option<u32>,
        owner: Option<String>,
        group: Option<String>,
    ) {
        let dir = paths::deleting_last_component(old_path);
        let old_name = paths::last_component(old_path);
        let mut final_path = old_path.to_path_buf();

        if new_name != old_name {
            final_path = dir.join(new_name);
            if let Err(problem) = rename(old_path, &final_path) {
                self.fail_update(&problem);
                self.active_mut().reload();
                return;
            }
        }
        // A change of the owner or the group takes the set-id bits away, so the
        // mode comes after it, and those bits are put back even if the mode was
        // not touched: the dialog showed them.
        let set_id_mode = fs::symlink_metadata(&final_path)
            .ok()
            .filter(|meta| !meta.is_symlink() && (owner.is_some() || group.is_some()))
            .map(|meta| meta.permissions().mode() & 0o7777)
            .filter(|mode| mode & 0o6000 != 0);
        // Changing them usually needs elevated privileges, so it may fail on its
        // own. That is reported as an error even though the rest of the update
        // goes through.
        let refusal = change_ownership(owner.as_deref(), group.as_deref(), &final_path);
        if let Some(mode) = perm.or(set_id_mode)
            && let Err(e) = fs_util::set_mode(&final_path, mode)
        {
            self.fail_update(&fs_util::message(&e));
            self.active_mut().reload_selecting(new_name);
            return;
        }
        match refusal {
            Some(failure) => self.notice = Some((failure, NoticeKind::Error)),
            None => {
                let name = fs_util::to_string(new_name);
                self.notice = Some((format!("Updated {name}"), NoticeKind::Success));
            }
        }
        self.active_mut().reload_selecting(new_name);
        self.other_mut().reload();
    }

    fn fail_update(&mut self, problem: &str) {
        self.notice = Some((format!("Update failed: {problem}"), NoticeKind::Error));
        self.other_mut().reload();
    }

    // MARK: - New file

    /// Open the Ctrl+T "new file" dialog for the active panel (real filesystem
    /// only). Owner / group default to the current user and primary group.
    fn start_make_file_dialog(&mut self) {
        if self.active().archive.is_some() {
            self.notice = Some((
                "Cannot create inside an archive".to_string(),
                NoticeKind::Warning,
            ));
            return;
        }
        let owner = system_accounts::current_user().unwrap_or_else(|| "?".to_string());
        let group = system_accounts::current_group().unwrap_or_else(|| "?".to_string());
        let dir = self.active().path.clone();
        self.make_file_dialog = Some(MakeFileDialog::new(dir, &owner, &group));
    }

    fn handle_make_file_dialog(&mut self, key: Key) {
        let outcome = match self.make_file_dialog.as_mut() {
            Some(dialog) => dialog.handle(key),
            None => return,
        };
        match outcome {
            MakeFileOutcome::Stay => {}
            MakeFileOutcome::Cancel => self.make_file_dialog = None,
            MakeFileOutcome::Confirm {
                path,
                perm,
                owner,
                group,
            } => {
                self.make_file_dialog = None;
                self.create_file(&path, perm, owner, group);
            }
        }
    }

    /// Create an empty file with the chosen permissions, then apply any owner /
    /// group change and refresh both panels onto the new entry.
    fn create_file(
        &mut self,
        path: &Path,
        perm: u32,
        owner: Option<String>,
        group: Option<String>,
    ) {
        let name = paths::last_component(path);
        // Owner / group usually need elevated privileges, so they may fail on
        // their own — that is reported as an error even though the file was
        // created. The mode comes last: such a change takes the set-id bits away.
        let mut refusal = None;
        let created = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|_| {
                refusal = change_ownership(owner.as_deref(), group.as_deref(), path);
                fs::set_permissions(path, Permissions::from_mode(perm))
            });
        if let Err(e) = created {
            self.notice = Some((
                format!("Create failed: {}", fs_util::message(&e)),
                NoticeKind::Error,
            ));
            self.active_mut().reload();
            self.other_mut().reload();
            return;
        }
        match refusal {
            Some(failure) => self.notice = Some((failure, NoticeKind::Error)),
            None => {
                let shown_name = fs_util::to_string(&name);
                self.notice = Some((format!("Created {shown_name}"), NoticeKind::Success));
            }
        }
        self.active_mut().reload_selecting(&name);
        self.other_mut().reload();
    }

    // MARK: - Link

    /// Open the Ctrl+L "create link" dialog for the entry under the cursor; the
    /// link goes into the other panel's directory. Both panels must be on the
    /// real filesystem — an archive member has no path to point at, and an
    /// archive cannot be written into.
    fn start_link_dialog(&mut self) {
        if self.active().archive.is_some() {
            self.notice = Some((
                "Cannot link to a file inside an archive".to_string(),
                NoticeKind::Warning,
            ));
            return;
        }
        if self.other().archive.is_some() {
            self.notice = Some((
                "Cannot create a link inside an archive".to_string(),
                NoticeKind::Warning,
            ));
            return;
        }
        let Some(item) = self.active().selected_item().cloned() else {
            return;
        };
        if item.name == ".." {
            return;
        }
        self.link_dialog = Some(LinkDialog::new(
            &self.active().path,
            &item.name,
            item.is_dir && !item.is_symlink,
            self.other().path.clone(),
        ));
    }

    fn handle_link_dialog(&mut self, key: Key) {
        let outcome = match self.link_dialog.as_mut() {
            Some(dialog) => dialog.handle(key),
            None => return,
        };
        match outcome {
            LinkOutcome::Stay => {}
            LinkOutcome::Cancel => self.link_dialog = None,
            LinkOutcome::Confirm {
                source_path,
                link_path,
                kind,
            } => {
                self.link_dialog = None;
                self.create_link(&source_path, &link_path, kind);
            }
        }
    }

    /// Create the link, then refresh both panels — the other one onto the new
    /// entry. A symlink stores the source's absolute path, so it keeps working
    /// wherever the link lives; a hard link fails with the OS's own message
    /// across filesystems.
    fn create_link(&mut self, source_path: &Path, link_path: &Path, kind: LinkKind) {
        let name = paths::last_component(link_path);
        let result = match kind {
            LinkKind::Symlink => std::os::unix::fs::symlink(source_path, link_path),
            LinkKind::Hard => fs::hard_link(source_path, link_path),
        };
        match result {
            Ok(()) => {
                let shown_name = fs_util::to_string(&name);
                self.notice = Some((format!("Linked {shown_name}"), NoticeKind::Success));
                self.other_mut().reload_selecting(&name);
            }
            Err(e) => {
                self.notice = Some((
                    format!("Link failed: {}", fs_util::message(&e)),
                    NoticeKind::Error,
                ));
                self.other_mut().reload();
            }
        }
        self.active_mut().reload();
    }

    // MARK: - Edit in external editor

    /// F4: edit the selected entry in the default editor, else in the one of
    /// `$VISUAL` or `$EDITOR`, or ask which one to use when none is set or the
    /// chosen one is not available. Files inside an
    /// archive have no path on disk to edit, and directories can't be opened in
    /// a text editor — both are refused with a notice.
    fn start_edit(&mut self) {
        if self.active().archive.is_some() {
            self.notice = Some((
                "Cannot edit inside an archive".to_string(),
                NoticeKind::Warning,
            ));
            return;
        }
        let Some(item) = self.active().selected_item().cloned() else {
            return;
        };
        let Some(path) = self.active().selected_path() else {
            return;
        };
        // `is_directory` follows symlinks, so a link pointing at a directory is
        // refused too.
        if fs_util::is_directory(&path) {
            self.notice = Some((
                "Could not open dir in file editor".to_string(),
                NoticeKind::Warning,
            ));
            return;
        }
        let command = &self.settings.editor.default_editor;
        if !command.is_empty() {
            let problem = match editor_dialog::index_of(command) {
                Some(index) if executable::find(command).is_some() => {
                    self.open_editor(index);
                    return;
                }
                Some(_) => "editor not found",
                None => "unknown editor",
            };
            self.notice = Some((
                format!("{}: {problem}", command.escape_debug()),
                NoticeKind::Error,
            ));
        } else if let Some((variable, command)) = editor_dialog::from_environment() {
            let Some(problem) = self.open_environment_editor(&command) else {
                return;
            };
            let shown = command.to_string_lossy();
            self.notice = Some((
                format!("${variable}: {}: {problem}", shown.escape_debug()),
                NoticeKind::Error,
            ));
        }
        self.editor_dialog = Some(EditorDialog::new(item.display_name()));
    }

    fn handle_editor_dialog(&mut self, key: Key) {
        let outcome = match self.editor_dialog.as_mut() {
            Some(dialog) => dialog.handle(key),
            None => return,
        };
        match outcome {
            EditorOutcome::Stay => {}
            EditorOutcome::Cancel => self.editor_dialog = None,
            EditorOutcome::Confirm(index) => {
                self.editor_dialog = None;
                // Drop a "default editor not found" left from opening the
                // chooser: another editor has been picked.
                self.notice = None;
                self.open_editor(index);
            }
        }
    }

    /// Launch the chosen editor on the selected file. A missing editor is reported
    /// without disturbing the screen.
    fn open_editor(&mut self, index: usize) {
        let editor = &editor_dialog::EDITORS[index];
        let Some(program) = executable::find(editor.command) else {
            self.notice = Some((
                format!("{}: editor not found", editor.command),
                NoticeKind::Error,
            ));
            return;
        };
        let arguments: Vec<&OsStr> = editor.args.iter().map(OsStr::new).collect();
        if self.edit_selected(&program, &arguments).is_none() {
            self.notice = Some((
                format!("Could not launch {}", editor.command),
                NoticeKind::Error,
            ));
        }
    }

    /// Launch the editor of `$VISUAL` or `$EDITOR` on the selected file; returns
    /// what went wrong, if anything. The shell takes the command apart, as git does
    /// it: there may be arguments, quotes and `~` in it. The file is an argument of
    /// the shell, so nothing in its name is expanded.
    fn open_environment_editor(&mut self, command: &OsStr) -> Option<&'static str> {
        let mut script = command.to_os_string();
        script.push(" \"$@\"");
        let arguments = [OsStr::new("-c"), &script, OsStr::new("sh")];
        // Only the shell knows which program it is, so it has to be the one to tell
        // that there is none.
        match self.edit_selected(Path::new("/bin/sh"), &arguments) {
            Some(127) => Some("editor not found"),
            Some(126) | None => Some("could not launch"),
            Some(_) => None,
        }
    }

    /// Run `program` with `arguments` and the selected file, attached to the real
    /// terminal and in the panel's directory, so that relative names and commands
    /// typed in the editor mean what the panel shows. The TUI is suspended while it
    /// runs; on return both panels refresh in case the file's size / mtime changed.
    /// Returns the exit status, or `None` if the program could not be launched.
    fn edit_selected(&mut self, program: &Path, arguments: &[&OsStr]) -> Option<i32> {
        let path = self.active().selected_path()?;
        let directory = self.active().path.clone();
        // A relative directory in PATH is relative to ours, not to the panel's.
        let program = std::path::absolute(program).unwrap_or_else(|_| program.to_path_buf());
        let mut arguments = arguments.to_vec();
        arguments.push(path.as_os_str());
        self.term.suspend();
        let status = executable::run(program, &arguments, Some(&directory));
        self.term.resume();
        self.active_mut()
            .reload_selecting(paths::last_component(&path));
        self.other_mut().reload();
        status
    }

    // MARK: - Settings

    fn start_settings_dialog(&mut self) {
        self.settings_dialog = Some(SettingsDialog::new(&self.settings));
    }

    /// Apply the settings only once they are on disk; if writing fails the
    /// dialog stays open with the reason.
    fn handle_settings_dialog(&mut self, key: Key) {
        let Some(dialog) = self.settings_dialog.as_mut() else {
            return;
        };
        match dialog.handle(key) {
            SettingsOutcome::Stay => {}
            SettingsOutcome::Cancel => self.settings_dialog = None,
            SettingsOutcome::Save(settings) => {
                if let Err(reason) = settings.save() {
                    dialog.error = Some(format!("Save failed: {reason}"));
                    return;
                }
                self.settings_dialog = None;
                self.human_sizes = settings.panels.human_sizes;
                self.columns = settings.panels.columns;
                for panel in [&mut self.left, &mut self.right] {
                    panel.set_show_hidden(settings.panels.show_hidden);
                    panel.set_sorting(settings.panels.sorting());
                }
                self.settings = settings;
                self.notice = Some(("Settings saved".to_string(), NoticeKind::Success));
            }
        }
    }

    // MARK: - Order

    /// Open the Ctrl+O chooser of the order the active panel lists its entries in,
    /// for this session.
    fn start_sort_picker(&mut self) {
        let current = self.active().sorting().label();
        self.sort_picker = Some(ListPicker::new("Sort by", Sorting::labels(), Some(current)));
    }

    fn handle_sort_picker(&mut self, key: Key) {
        let Some(picker) = self.sort_picker.as_mut() else {
            return;
        };
        match picker.handle(key) {
            PickerOutcome::Stay => {}
            PickerOutcome::Cancel => self.sort_picker = None,
            PickerOutcome::Select(label) => {
                self.sort_picker = None;
                if let Some(sorting) = Sorting::from_label(&label) {
                    self.active_mut().set_sorting(sorting);
                }
            }
        }
    }

    // MARK: - Marks

    fn start_mask_dialog(&mut self) {
        let (mask, directories) = &self.last_mask;
        self.mask_dialog = Some(MaskDialog::new(mask, *directories));
    }

    fn handle_mask_dialog(&mut self, key: Key) {
        let Some(dialog) = self.mask_dialog.as_mut() else {
            return;
        };
        match dialog.handle(key) {
            MaskOutcome::Stay => {}
            MaskOutcome::Cancel => self.mask_dialog = None,
            MaskOutcome::Confirm { mask, select } => {
                self.last_mask = (dialog.field.text(), dialog.directories);
                self.mask_dialog = None;
                self.mark_by_mask(&mask, select);
            }
        }
    }

    /// Mark or unmark what matches `mask`, which `last_mask` has as text, and tell how many.
    fn mark_by_mask(&mut self, mask: &Mask, select: bool) {
        let directories = self.last_mask.1;
        let changed = self.active_mut().mark_matching(mask, directories, select);
        let text = &self.last_mask.0;
        let verb = if select { "Selected" } else { "Deselected" };
        self.notice = Some(match changed {
            None => {
                // The directories left out may be just what was looked for.
                let what = if directories { "Nothing" } else { "No file" };
                (format!("{what} matches {text}"), NoticeKind::Warning)
            }
            Some(0) => {
                let state = if select { "already" } else { "not" };
                let notice = format!("What matches {text} is {state} selected");
                (notice, NoticeKind::Warning)
            }
            Some(1) => (format!("{verb} 1 entry"), NoticeKind::Success),
            Some(count) => (format!("{verb} {count} entries"), NoticeKind::Success),
        });
    }

    // MARK: - Run command

    /// Open the little "Command:" prompt for the active panel — empty (Ctrl+C)
    /// or pre-filled with the character whose typing opened it. The command runs
    /// in the panel's directory (always a real path, even when browsing inside
    /// an archive), so this works in either mode.
    fn start_command_dialog(&mut self, initial: &str) {
        self.command_dialog = Some(CommandDialog::new(initial));
    }

    fn handle_command_dialog(&mut self, key: Key) {
        let outcome = match self.command_dialog.as_mut() {
            Some(dialog) => dialog.handle(key),
            None => return,
        };
        match outcome {
            CommandOutcome::Stay => {}
            CommandOutcome::Cancel => self.command_dialog = None,
            CommandOutcome::Confirm(command) => {
                self.command_dialog = None;
                // Some commands skip the suspend / press-Enter round-trip:
                // `touch` and `mkdir` need no terminal interaction, so they run
                // in place with the cursor put on the entry they created; `cd`
                // would change nothing in a subshell, so it becomes panel
                // navigation instead.
                if let Some(target) = create_target(&command) {
                    self.run_create(&command, &target);
                } else if let Some(dir) = self.cd_target(&command) {
                    match dir {
                        Some(dir) => self.perform_cd(&dir),
                        None => {
                            let problem = "cd: no previous directory".to_string();
                            self.notice = Some((problem, NoticeKind::Error));
                        }
                    }
                } else {
                    self.run_interactive(&command);
                }
            }
        }
    }

    /// If `command` is a `cd` invocation, the absolute directory it targets:
    /// resolved against the active panel's directory, with `~` expanded and `..`
    /// collapsed, a bare `cd` going home, and `cd -` to where the panel was before
    /// — `Some(None)` if it was nowhere else yet. `None` for anything else, which
    /// includes `cd dir && make`: there `cd` is only the start of a command for
    /// the shell.
    fn cd_target(&self, command: &str) -> Option<Option<PathBuf>> {
        if has_operators(command) {
            return None;
        }
        let words = shell_words(command);
        if words.first().map(String::as_str) != Some("cd") {
            return None;
        }
        let panel = self.active();
        let plain_argument = || {
            let mut arguments = words[1..].iter();
            arguments.find(|word| *word != "--").map(OsString::from)
        };
        let argument = if command.contains(EXPANDED_BY_SHELL) {
            expanded_cd_argument(command, &panel.path).or_else(plain_argument)
        } else {
            plain_argument()
        };
        let Some(argument) = argument.filter(|argument| !argument.is_empty()) else {
            return Some(Some(paths::home_dir()));
        };
        if argument == "-" {
            return Some(panel.previous_path.clone());
        }
        // An absolute target replaces the panel's directory.
        let dir = panel.path.join(paths::expanding_tilde(argument));
        Some(Some(paths::standardizing(dir)))
    }

    /// Apply a `cd` from the command prompt: point the active panel at `dir`,
    /// stepping out of an archive if it was inside one. A missing or
    /// non-directory target is refused with a notice, like the shell's own error.
    fn perform_cd(&mut self, dir: &Path) {
        let shown = fs_util::to_string(dir);
        // `is_directory` follows symlinks, so a link to a directory works too.
        if !fs_util::is_directory(dir) {
            self.notice = Some((format!("cd: no such directory: {shown}"), NoticeKind::Error));
            return;
        }
        if let Err(e) = fs::read_dir(dir) {
            self.notice = Some((
                format!("cd: {shown}: {}", fs_util::message(&e)),
                NoticeKind::Error,
            ));
            return;
        }
        self.active_mut().change_directory(dir);
    }

    /// Run a `touch` / `mkdir` command without leaving the TUI (its output is
    /// captured), then refresh both panels and land the cursor on the created
    /// entry. A failure surfaces the command's own stderr in the status bar.
    fn run_create(&mut self, command: &str, target: &str) {
        let directory = self.active().path.clone();
        let Some(Output { status, stderr, .. }) =
            executable::capture("/bin/sh", &["-c", command], Some(&directory))
        else {
            self.notice = Some(("Could not run command".to_string(), NoticeKind::Error));
            return;
        };
        if status == 0 {
            self.notice = Some((format!("Created {target}"), NoticeKind::Success));
            let selectable = selectable_name(target);
            self.active_mut().reload_selecting(&selectable);
            self.other_mut().reload();
        } else {
            let reason = stderr
                .split('\n')
                .find(|line| !line.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Command failed (exit {status})"));
            self.notice = Some((reason, NoticeKind::Error));
            self.refresh_panels();
        }
    }

    /// Run `command` interactively: suspend the TUI and hand the real terminal
    /// to a shell so the command can read input (a password, a `y/n` prompt) and
    /// draw freely. After it exits we wait for a keypress so its output can be
    /// read before the panels repaint over it, then restore the TUI and refresh
    /// both panels in case the command changed the filesystem.
    fn run_interactive(&mut self, command: &str) {
        self.term.suspend();
        self.term.write(&format!("\x1b[1msc$\x1b[0m {command}\n\n"));
        let directory = self.active().path.clone();
        let launched = executable::run("/bin/sh", &["-c", command], Some(&directory)).is_some();
        let footer = if launched {
            "\n\x1b[7m Press Enter to return to sc \x1b[0m"
        } else {
            "\n\x1b[7m Could not run command — press Enter \x1b[0m"
        };
        // Enter might not end the line in the mode the command has left behind.
        self.term.restore_modes();
        self.term.write(footer);
        // Cooked mode is restored by suspend(); this waits for Enter.
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        self.term.resume();
        self.refresh_panels(); // the command may have changed either panel's directory
        if !launched {
            self.notice = Some(("Could not run command".to_string(), NoticeKind::Error));
        }
    }

    // MARK: - Key dispatch

    fn handle(&mut self, key: Key) {
        // Whatever is open: the output of a program in the background may be all over it.
        if key == Key::Ctrl('r') {
            self.term.forget_screen();
        }
        // The terminal is gone, whatever is open: no dialog could ever be closed.
        if key == Key::Eof {
            self.running = false;
        } else if self.too_small {
            // Nobody sees what the other keys would do.
            if key == Key::Function(10) {
                self.running = false;
            }
        } else if key == Key::Paste {
            let text = self.term.take_paste();
            self.paste(&text);
        } else if self.copy_dialog.is_some() {
            self.handle_copy_dialog(key);
        } else if self.conflict_dialog.is_some() {
            self.handle_conflict_dialog(key);
        } else if self.mkdir_dialog.is_some() {
            self.handle_mkdir_dialog(key);
        } else if self.delete_dialog.is_some() {
            self.handle_delete_dialog(key);
        } else if self.info_dialog.is_some() {
            self.handle_info_dialog(key);
        } else if self.make_file_dialog.is_some() {
            self.handle_make_file_dialog(key);
        } else if self.editor_dialog.is_some() {
            self.handle_editor_dialog(key);
        } else if self.link_dialog.is_some() {
            self.handle_link_dialog(key);
        } else if self.settings_dialog.is_some() {
            self.handle_settings_dialog(key);
        } else if self.sort_picker.is_some() {
            self.handle_sort_picker(key);
        } else if self.mask_dialog.is_some() {
            self.handle_mask_dialog(key);
        } else if self.main_help_dialog.is_some() {
            self.handle_main_help_dialog(key);
        } else if self.viewer_help_dialog.is_some() {
            self.handle_viewer_help_dialog(key);
        } else if self.viewer_search_field.is_some() {
            self.handle_viewer_search(key);
        } else if self.viewer.is_some() {
            self.handle_viewer(key);
        } else if self.command_dialog.is_some() {
            self.handle_command_dialog(key);
        } else if self.search_field.is_some() {
            self.handle_search(key);
        } else {
            self.handle_browser(key);
        }
    }

    /// Type pasted `text` into the focused text field, or into a new command
    /// prompt when only the panels are open. It never acts as keys: a line break
    /// in it must not run a command, nor a space mark a file.
    fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        // A copied line usually brings its line break along.
        let text = text.trim_end_matches('\n');
        let target = self.paste_target();
        if text.is_empty() || target == PasteTarget::Nothing {
            return;
        }
        if target == PasteTarget::Command && self.command_dialog.is_none() {
            self.notice = None;
            self.start_command_dialog("");
        }
        let keys = text.chars().map(|ch| {
            // The shell takes several lines as they are, and Enter runs them
            // all. Names and search queries are a single line.
            let keep = target == PasteTarget::Command || !ch.is_control();
            Key::Char(if keep { ch } else { ' ' })
        });
        if self.viewer_search_field.is_some() {
            self.notice = None;
            self.edit_viewer_query(keys); // not one search for each letter
            return;
        }
        for key in keys {
            self.handle(key);
        }
    }

    /// Where pasted text goes. Asks the dialogs in the same order as `handle`.
    fn paste_target(&self) -> PasteTarget {
        let in_field = if let Some(d) = &self.copy_dialog {
            d.focus == CopyFocus::Field
        } else if let Some(d) = &self.conflict_dialog {
            d.focus == ConflictChoice::Rename
        } else if let Some(d) = &self.mkdir_dialog {
            d.focus == MkdirFocus::Field
        } else if self.delete_dialog.is_some() {
            false
        } else if let Some(d) = &self.info_dialog {
            d.focus == InfoFocus::Name
        } else if let Some(d) = &self.make_file_dialog {
            d.focus == MakeFileFocus::Name
        } else if self.editor_dialog.is_some() {
            false
        } else if let Some(d) = &self.link_dialog {
            d.focus == LinkFocus::Name
        } else if self.settings_dialog.is_some() || self.sort_picker.is_some() {
            false
        } else if let Some(d) = &self.mask_dialog {
            d.focus == MaskFocus::Field
        } else if self.main_help_dialog.is_some() || self.viewer_help_dialog.is_some() {
            false
        } else if self.viewer_search_field.is_some() {
            true
        } else if self.viewer.is_some() {
            false
        } else if self.command_dialog.is_none() && self.search_field.is_some() {
            true
        } else {
            return PasteTarget::Command;
        };
        if in_field {
            PasteTarget::Field
        } else {
            PasteTarget::Nothing
        }
    }

    fn handle_browser(&mut self, key: Key) {
        self.notice = None; // any action clears a lingering status message
        // Commands that act on the entry under the cursor ignore the marks, so
        // with several entries marked it would be unclear what they act on —
        // refuse instead of silently picking the cursor.
        let marked = self.active().marked.len();
        if marked > 1
            && let Some(name) = single_entry_command(key)
        {
            self.notice = Some((
                format!("{name} works on one entry only, {marked} are selected"),
                NoticeKind::Warning,
            ));
            return;
        }
        let rows = self.content_rows;
        match key {
            Key::Tab => self.active_is_left = !self.active_is_left,
            Key::Up => self.active_mut().move_up(),
            Key::Down => self.active_mut().move_down(),
            Key::PageUp => self.active_mut().page_up(rows),
            Key::PageDown => self.active_mut().page_down(rows),
            Key::Home => self.active_mut().move_to_top(),
            Key::End => self.active_mut().move_to_bottom(),
            Key::Enter => self.enter(),
            Key::Backspace => self.active_mut().go_up(),
            // Space (and Insert, where the keyboard has one) marks entries for
            // a multi-file F5 / F6 / F8. Space therefore can't start a command
            // prompt the way other printable characters do — a command never
            // begins with a space anyway. Shift+↓ marks the same way, and
            // Shift+↑ marks while moving up so a range can be swept upwards.
            Key::Insert | Key::Char(' ') | Key::ShiftDown => self.active_mut().toggle_mark(),
            Key::ShiftUp => self.active_mut().toggle_mark_up(),
            // `*` inverts the marks (select all when nothing is marked) and `/`
            // searches, as in `less` and vim, so they do not start a command
            // either: one with an absolute path is typed after Ctrl+C. Both must
            // stay above the Key::Char catch-all.
            Key::Char('*') => self.active_mut().invert_marks(),
            Key::Char('/') | Key::Ctrl('s') => self.start_search(),
            Key::Function(1) => self.main_help_dialog = Some(HelpDialog::main()),
            Key::Function(2) => self.start_info_dialog(),
            Key::Function(3) if marked > 1 => self.count_sizes(),
            Key::Function(3) => self.view_or_count(),
            Key::Function(4) => self.start_edit(),
            Key::Ctrl('t') => self.start_make_file_dialog(),
            // Not F11: macOS (Show Desktop) and most Linux terminals (full
            // screen) keep that key for themselves, so it never reaches us.
            Key::Ctrl('l') => self.start_link_dialog(),
            Key::Ctrl('r') => self.refresh_panels(),
            Key::Ctrl('c') => self.start_command_dialog(""),
            Key::Ctrl('h') => self.human_sizes = !self.human_sizes,
            Key::Ctrl('o') => self.start_sort_picker(),
            Key::Ctrl('g') => self.start_mask_dialog(),
            Key::Ctrl(digit @ '1'..='6') => self.toggle_column(digit as usize - '1' as usize),
            Key::Function(5) => self.start_copy_dialog(),
            Key::Function(6) => self.start_move_dialog(),
            Key::Function(7) => self.start_mkdir_dialog(),
            Key::Function(8) => self.start_delete_dialog(false),
            Key::ShiftF8 => self.start_delete_dialog(true),
            Key::Function(9) => self.start_settings_dialog(),
            Key::Function(10) => self.running = false,
            // Typing goes straight into the command prompt, pre-filled with the
            // character that opened it.
            Key::Char(ch) => self.start_command_dialog(&ch.to_string()),
            _ => {}
        }
    }

    /// Show or hide a column, and tell if there is no room for it.
    fn toggle_column(&mut self, index: usize) {
        self.columns.toggle(index);
        let columns = Columns {
            shown: self.columns,
            human_sizes: self.human_sizes,
        };
        let left = self.term.cols / 2;
        let width = if self.active_is_left {
            left
        } else {
            self.term.cols - left
        };
        let mut fitting = columns.fitting(self.active(), width).shown;
        let [wanted, shown] = [&mut self.columns, &mut fitting].map(|columns| {
            let column = columns.switches().into_iter().nth(index);
            column.map(|(title, is_shown)| (title, *is_shown))
        });
        if let (Some((title, true)), Some((_, false))) = (wanted, shown) {
            let notice = format!("No room for the column {title}");
            self.notice = Some((notice, NoticeKind::Warning));
        }
    }

    /// Enter the selected entry. On a file that is not an archive that does nothing.
    fn enter(&mut self) {
        match self.active_mut().enter() {
            Entered::Done => {}
            Entered::File(path) => {
                if let Some(job) = OpenJob::new(&path) {
                    self.start(Task::Open(Box::new(job)));
                }
            }
            Entered::Failed(problem) => self.notice = Some((problem, NoticeKind::Warning)),
        }
    }

    /// Show the archive `enter` had to open.
    fn finish_opening(&mut self, job: OpenJob) {
        if job.was_cancelled {
            self.notice = Some(("Opening cancelled".to_string(), NoticeKind::Warning));
        } else if let Some(problem) = job.error {
            self.notice = Some((problem, NoticeKind::Warning));
        } else if let Some(reader) = job.reader {
            self.active_mut().enter_opened(reader);
        }
    }

    fn handle_viewer(&mut self, key: Key) {
        if self.viewer.is_none() {
            return;
        }
        self.notice = None; // any action clears a lingering message
        let (rows, cols) = (self.viewer_rows, self.viewer_cols);
        match key {
            Key::Function(10) | Key::Escape => self.viewer = None, // back to the panels
            Key::Function(1) => self.viewer_help_dialog = Some(HelpDialog::viewer()),
            Key::Char('/') | Key::Function(7) | Key::Ctrl('s') => self.start_viewer_search(),
            Key::End => self.seek(Some(key), FileViewer::seek_end),
            _ => {
                let Some(viewer) = self.viewer.as_mut() else {
                    return;
                };
                match key {
                    Key::Up => viewer.move_up(cols),
                    Key::Down => viewer.move_down(cols),
                    Key::PageUp => viewer.page_up(rows, cols),
                    Key::PageDown => viewer.page_down(rows, cols),
                    Key::Home => viewer.scroll_to_top(),
                    // Sideways through the overflow of long lines; a no-op
                    // while lines wrap, since nothing is hidden then.
                    Key::Left => viewer.scroll_left(),
                    Key::Right => viewer.scroll_right(rows, cols),
                    Key::Char('w' | 'W') => viewer.toggle_wrap(),
                    _ => {}
                }
            }
        }
    }

    /// Have the viewer look for a place in its file, which `begin` tells it. Pressing
    /// `repeated` again meanwhile asks for nothing new.
    fn seek(&mut self, repeated: Option<Key>, begin: impl FnOnce(&mut FileViewer)) {
        if let Some(viewer) = self.viewer.as_mut() {
            begin(viewer);
            self.start(Task::Seek(repeated));
        }
    }

    /// The viewer has scrolled to what it looked for, if that is there. Tell if not.
    fn finish_seek(&mut self) {
        let Some(seek) = self.viewer.as_mut().and_then(|viewer| viewer.seek.take()) else {
            return;
        };
        if seek.was_cancelled {
            // Unless it just gave way to another key.
            if self.next_key.is_none() {
                let what = match seek.target {
                    Target::End => "Reading",
                    _ => "Search",
                };
                let notice = format!("{what} cancelled");
                self.notice = Some((notice, NoticeKind::Warning));
            }
            return;
        }
        match seek.target {
            Target::End => {}
            Target::FirstMatch => self.viewer_search_matched = seek.is_found,
            Target::NextMatch | Target::PreviousMatch if seek.is_found => {
                self.viewer_search_matched = true;
            }
            Target::NextMatch | Target::PreviousMatch => {
                let is_next = seek.target == Target::NextMatch;
                let side = if is_next { "below" } else { "above" };
                let notice = format!("No more matches {side}");
                self.notice = Some((notice, NoticeKind::Warning));
            }
        }
    }

    fn handle_viewer_help_dialog(&mut self, key: Key) {
        if let Some(dialog) = self.viewer_help_dialog.as_mut()
            && matches!(dialog.handle(key), HelpOutcome::Close)
        {
            self.viewer_help_dialog = None;
        }
    }

    // MARK: - Viewer search

    /// Open the search bar of the file viewer. It works like the one of the panels, but
    /// stops at the ends of the file.
    fn start_viewer_search(&mut self) {
        let Some(viewer) = self.viewer.as_mut() else {
            return;
        };
        viewer.start_search();
        self.viewer_search_field = Some(TextField::new(""));
        self.viewer_search_matched = true;
    }

    /// Drive the search bar of the viewer: ↑ / ↓ go to another match, Esc / Enter
    /// close it, other scrolling keys close it and act on the viewer, and any editing
    /// key updates the query and searches again.
    fn handle_viewer_search(&mut self, key: Key) {
        let (Some(_), Some(field)) = (&self.viewer, &self.viewer_search_field) else {
            return;
        };
        self.notice = None;
        match key {
            Key::Escape => self.viewer_search_field = None,
            // With nothing to look for yet they just scroll, below.
            Key::Up | Key::Down if !field.is_empty() => {
                let query = viewer_query(field);
                self.seek(Some(key), |viewer| {
                    viewer.seek_another_match(&query, key == Key::Down);
                });
            }
            Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Tab | Key::Enter => {
                self.viewer_search_field = None;
                self.handle_viewer(key);
            }
            _ => self.edit_viewer_query([key]),
        }
    }

    /// Edit the query with `keys`, and search again if that has changed it.
    fn edit_viewer_query(&mut self, keys: impl IntoIterator<Item = Key>) {
        let Some(field) = self.viewer_search_field.as_mut() else {
            return;
        };
        let before = viewer_query(field);
        for key in keys {
            field.handle(key);
        }
        let query = viewer_query(field);
        // Moving the caret is no reason to go back to the first match.
        if query != before {
            self.seek(None, |viewer| viewer.seek_match(&query));
        }
    }

    /// F3 on a single entry: count a directory, view anything else.
    fn view_or_count(&mut self) {
        match self.active().selected_item() {
            Some(item) if item.is_dir && item.name != ".." => self.count_sizes(),
            _ => self.open_viewer(),
        }
    }

    /// Count what the marked entries hold, or the one under the cursor. An archive has the
    /// sizes in memory.
    fn count_sizes(&mut self) {
        let operands = self.operands();
        let Some(first) = operands.first() else {
            return;
        };
        let panel = self.active();
        if let Some(archive) = &panel.archive {
            let archive = Rc::clone(archive);
            let tally = archive.count(&panel.inner_path, &operands);
            self.show_sizes(tally, &first.name, operands.len(), 0);
        } else {
            let paths = operands.iter().map(|item| panel.path.join(&item.name));
            let job = SizeJob::new(paths.collect());
            self.start(Task::Size(Box::new(job)));
        }
    }

    fn finish_counting(&mut self, job: SizeJob) {
        if job.was_cancelled {
            self.active_mut().show_sizes(job.tally.sizes);
            self.notice = Some(("Counting cancelled".to_string(), NoticeKind::Warning));
        } else {
            self.show_sizes(job.tally, &job.name, job.root_count, job.unreadable);
        }
    }

    /// Show what was counted in the panel, and the total in the status bar. `name` is that
    /// of the only entry, if `count` is 1.
    fn show_sizes<Id>(&mut self, tally: Tally<Id>, name: &OsStr, count: usize, unreadable: usize) {
        let what = match count {
            1 => fs_util::to_string(name),
            _ => format!("{count} items"),
        };
        let size = byte_size::human(tally.total);
        let files = match tally.files {
            1 => "1 file".to_string(),
            files => format!("{files} files"),
        };
        self.notice = Some(match unreadable {
            0 => (format!("{what}: {size} in {files}"), NoticeKind::Success),
            _ => {
                let entries = if unreadable == 1 { "entry" } else { "entries" };
                let problem = format!("{unreadable} {entries} cannot be read");
                let message = format!("{what}: at least {size} in {files}, {problem}");
                (message, NoticeKind::Warning)
            }
        });
        self.active_mut().show_sizes(tally.sizes);
    }

    /// Open the selected entry in the text viewer, but only if it is a file.
    /// Real files are read lazily from disk; files inside an archive are unpacked
    /// into a temporary one first. Directories and symlinks pointing to
    /// directories are refused with a notice; a file that cannot be read is
    /// reported.
    fn open_viewer(&mut self) {
        match self.active().open_selected() {
            Ok(Viewable::File(source)) => self.show_in_viewer(source),
            Ok(Viewable::Member(inner)) => {
                if let Some(reader) = &self.active().archive {
                    let job = ViewJob::new(reader, &inner);
                    self.start(Task::View(Box::new(job)));
                }
            }
            Ok(Viewable::Nothing) => {
                self.notice = self.active().selected_item().map(|item| {
                    let name = item.display_name();
                    let problem = format!("Cannot view {name}: it is a directory");
                    (problem, NoticeKind::Warning)
                });
            }
            Err(problem) => self.notice = Some((problem, NoticeKind::Error)),
        }
    }

    /// View what `open_viewer` had to unpack.
    fn finish_unpacking(&mut self, job: ViewJob) {
        if job.was_cancelled {
            self.notice = Some(("View cancelled".to_string(), NoticeKind::Warning));
        } else if let Some(problem) = job.error {
            self.notice = Some((problem, NoticeKind::Error));
        } else if let Some(source) = job.source {
            self.show_in_viewer(source);
        }
    }

    /// Open the viewer on the content of the selected entry.
    fn show_in_viewer(&mut self, source: FileByteSource) {
        self.viewer = Some(FileViewer::new(
            self.active().selected_display_path(),
            Box::new(source),
            self.settings.viewer.wrap_lines,
        ));
    }

    /// Re-read both panels from disk (or their archive), picking up changes made
    /// outside `sc`. Each cursor stays on its entry, see `Panel::reload`.
    fn refresh_panels(&mut self) {
        for panel in [&mut self.left, &mut self.right] {
            panel.forget_sizes();
            panel.reload();
        }
        self.reopen_changed(&[true, false]);
    }

    /// Open the archive of a panel again if it is not what it was: the listing is only in
    /// memory. `sides` are the panels to look at, true for the left one. There is one task
    /// at a time, so the next panel gets its turn when that is over.
    fn reopen_changed(&mut self, sides: &[bool]) {
        for &is_left in sides {
            let panel = if is_left { &self.left } else { &self.right };
            if let Some(archive) = &panel.archive
                && archive.is_outdated()
                && let Some(job) = OpenJob::new(&archive.path)
            {
                self.start(Task::Reopen(Box::new(job), is_left));
                return;
            }
        }
    }

    /// Show what the archive has now; if it cannot be read any more, leave it. After a
    /// cancel the old listing stays.
    fn finish_reopening(&mut self, job: OpenJob, is_left: bool) {
        if job.was_cancelled {
            self.notice = Some(("Opening cancelled".to_string(), NoticeKind::Warning));
            return;
        }
        let panel = if is_left {
            &mut self.left
        } else {
            &mut self.right
        };
        match job.reader {
            Some(reader) => panel.replace_archive(reader),
            None => panel.exit_archive(),
        }
        if let Some(problem) = job.error {
            self.notice = Some((problem, NoticeKind::Warning));
        }
        if is_left {
            // Not the left one again: an archive being written would never let us go.
            self.reopen_changed(&[false]);
        }
    }

    // MARK: - Incremental search

    /// Open the little "Search:" bar on the active panel. Typing jumps the
    /// cursor to the first entry whose name starts with the query, or at least has
    /// it; ↑ / ↓ go to the other ones, Esc closes the bar. Works on both
    /// real-filesystem and archive panels.
    fn start_search(&mut self) {
        self.search_field = Some(TextField::new(""));
        self.search_matched = true;
    }

    /// Drive the search bar: ↑ / ↓ go to another match, Esc / Enter close it, other
    /// list-navigation keys close it and act on the panel, and any editing key
    /// updates the query and re-jumps.
    fn handle_search(&mut self, key: Key) {
        if self.search_field.is_none() {
            return;
        }
        match key {
            Key::Escape => self.search_field = None,
            // With nothing to look for yet they just move through the list, below.
            Key::Up | Key::Down if self.search_field.as_ref().is_some_and(|f| !f.is_empty()) => {
                let query = self.search_field.as_ref().unwrap().text();
                let forward = key == Key::Down;
                self.search_matched = self.active_mut().jump_to_another_match(&query, forward);
            }
            // Moving through the list (or switching panels) ends the search.
            Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Tab | Key::Enter => {
                self.search_field = None;
                self.handle_browser(key);
            }
            _ => {
                let (consumed, query, empty) = {
                    let field = self.search_field.as_mut().unwrap();
                    let consumed = field.handle(key);
                    (consumed, field.text(), field.is_empty())
                };
                if consumed {
                    self.search_matched = if empty {
                        true
                    } else {
                        self.active_mut().jump_to_match(&query)
                    };
                }
            }
        }
    }
}

/// What the search of the viewer looks for. The viewer leaves out what does not show, so
/// that must not be looked for.
fn viewer_query(field: &TextField) -> String {
    field.text().chars().filter_map(text::printable).collect()
}

// MARK: - Renaming and ownership

/// Rename an entry. In one directory that is always instant, except that a layered
/// filesystem (of a container) may treat a directory from a lower layer like one
/// on another disk; then it is copied.
fn rename(old: &Path, new: &Path) -> Result<(), String> {
    match fs_util::rename_new(old, new) {
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            let mut job = CopyJob::new(vec![(old.to_path_buf(), new.to_path_buf())], true);
            while !job.is_finished {
                job.advance();
            }
            job.error.map_or(Ok(()), Err)
        }
        result => result.map_err(|e| fs_util::message(&e)),
    }
}

/// Apply an owner / group change to `path`, resolving names to ids. Returns
/// `None` on success (or when nothing changed), or a message describing why it
/// could not be applied.
fn change_ownership(owner: Option<&str>, group: Option<&str>, path: &Path) -> Option<String> {
    let uid = owner.and_then(system_accounts::uid_for_user);
    let gid = group.and_then(system_accounts::gid_for_group);
    if uid.is_none() && gid.is_none() {
        return None;
    }
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // -1 leaves that half of the ownership untouched.
    let result = unsafe {
        libc::lchown(
            c_path.as_ptr(),
            uid.unwrap_or(libc::uid_t::MAX),
            gid.unwrap_or(libc::gid_t::MAX),
        )
    };
    if result == 0 {
        return None;
    }
    Some(format!(
        "Owner/group not changed: {}",
        fs_util::message(&std::io::Error::last_os_error())
    ))
}

// MARK: - Command-line parsing

/// Split a command line into words roughly the way `sh` would: whitespace
/// separates words, single/double quotes group them, and backslash escapes the
/// next character. Good enough to recognise `touch "my file"` — not a full shell
/// parser (no expansions).
fn shell_words(command: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in command.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            continue;
        }
        if ch == ' ' || ch == '\t' {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            continue;
        }
        current.push(ch);
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// What `cd` is given in `command` once the shell has expanded variables and
/// patterns: nothing if that is empty, and `None` if the shell refuses. The command
/// runs as it is, but with a `cd` that only prints its argument.
fn expanded_cd_argument(command: &str, directory: &Path) -> Option<OsString> {
    const PRINTING_CD: &str = r#"cd() { [ "$1" = -- ] && shift; printf %s "$1"; }"#;
    let script = format!("{PRINTING_CD}\n{command}");
    let output = executable::capture("/bin/sh", &["-c", &script], Some(directory))?;
    (output.status == 0).then(|| OsString::from_vec(output.stdout))
}

/// Whether the shell would see more than one plain command in `command`: an
/// unquoted separator, pipe, redirection, subshell or substitution.
fn has_operators(command: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut chars = command.chars();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), _) => {}
            (_, '\\') => {
                chars.next(); // escaped, whatever it is
            }
            (Some(q), _) if ch == q => quote = None,
            // Double quotes do not stop a substitution.
            (Some(_), '`') => return true,
            (Some(_), '$') if chars.as_str().starts_with('(') => return true,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(ch),
            (None, '\n' | ';' | '&' | '|' | '<' | '>' | '(' | ')' | '`') => return true,
            _ => {}
        }
    }
    false
}

/// The display name of a browser key whose command acts on a single entry
/// (info, edit, link), or `None` for every other key. `handle_browser`
/// refuses these while several entries are marked.
fn single_entry_command(key: Key) -> Option<&'static str> {
    match key {
        Key::Function(2) => Some("F2"),
        Key::Function(4) => Some("F4"),
        Key::Ctrl('l') => Some("Ctrl+L"),
        _ => None,
    }
}

/// If `command` is a `touch` or `mkdir` invocation, the path it creates (the
/// last non-flag argument, so `touch -t STAMP file` and `mkdir -m 700 dir` still
/// resolve) — used to run it in place and select the result. `None` for anything
/// else, which includes `mkdir x && make`: the rest may take long, print, or ask
/// something, so it needs the terminal.
fn create_target(command: &str) -> Option<String> {
    if has_operators(command) {
        return None;
    }
    let words = shell_words(command);
    let first = words.first()?;
    if !CREATE_COMMANDS.contains(&first.as_str()) {
        return None;
    }
    words
        .iter()
        .skip(1)
        .rev()
        .find(|word| !word.starts_with('-'))
        .cloned()
}

/// The panel entry the cursor lands on after creating `target`: the first
/// component of a relative path (`mkdir -p a/b/c` shows up in the panel as `a`),
/// or the last component of an absolute or upward-escaping one — that entry may
/// not be visible in the panel at all, in which case the selection is a no-op
/// and the cursor stays put.
fn selectable_name(target: &str) -> OsString {
    let clean = paths::standardizing(target); // `~` and `./` resolved
    match clean.components().next() {
        Some(Component::Normal(first)) => first.to_os_string(),
        _ => paths::last_component(&clean),
    }
}

#[cfg(test)]
mod tests;
