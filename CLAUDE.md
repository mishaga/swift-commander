# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

`sc` (Swift Commander) is a two-panel terminal file manager (à la Norton/Midnight
Commander) written in Rust with **three dependencies** (`libc`, the rust-lang
project's raw POSIX bindings, plus `toml` and `serde` for the settings file). It runs on
macOS and Linux from a single Cargo binary target (`sc`, sources under `src/`). The repository lives on GitHub;
releases are built by GitHub Actions (see *Releases* below).

## Commands

```sh
cargo build                 # debug build
cargo build --release       # optimized build (LTO, stripped)
cargo run                   # build & run
./target/debug/sc           # run the compiled debug binary directly
cargo fmt && cargo clippy --all-targets   # both are expected to stay clean
cargo test                  # unit + end-to-end tests
cargo test --test e2e viewer::   # one group of the end-to-end tests
```

- The app puts the terminal into **raw mode + alternate screen**, so it must run in
  a real interactive TTY: it refuses to start when stdin or stdout is anything else.
  `src/arguments.rs` reads the command line (`sc [DIRECTORY]`, `--help`, `--version`).
- Behavioural changes come with tests, see *Tests* below.

## Tests

Two layers, with no dev-dependencies:

- **Unit tests** sit next to the module they test (`src/panel.rs` → `src/panel/tests.rs`),
  so they reach private items. Shared helpers are in `src/test_support.rs`.
- **End-to-end tests** (`tests/e2e/`) run the real binary in a pseudo-terminal. `World`
  gives each test its own panel directories, `HOME`, config, `TMPDIR` and `PATH` (fake
  programs go into its `bin`); `Session` presses keys and waits; `Screen` is a small
  terminal emulator.

Things to know before changing them:

- The app gets the pseudo-terminal as its controlling terminal, so Ctrl+C and `/dev/tty`
  work as in real life.
- `Session::press` returns once the key's effect is fully drawn: it sends SIGWINCH and
  waits for the *next* frame to start. Never add sleeps; use `expect*` / `wait_until`.
- `Screen` fails a test when a whole frame leaves a cell unpainted, or one with changes only a
  part of a row, or when it prints past the edge, so
  every end-to-end test also checks the full-repaint and width rules below. The SIGWINCH of `press`
  has everything repainted, which must change nothing: otherwise the frames before it have left
  something out (`check_unchanged`). Hence `expect*` see the screen as the partial frames made it.
- Anything that depends on environment variables or the current directory belongs in the
  end-to-end tests: the unit tests share one process.
- `zip`, `unzip` and `tar` must be installed. Moves across filesystems use a temporary
  disk image on macOS and `/dev/shm` on Linux (skipped if there is no second filesystem).

## Architecture

### Single-threaded synchronous render loop

`App::run()` ([src/app.rs](src/app.rs)) is the whole event model — no async, no
threads. Each iteration: consume any pending resize → if a `Task` is in flight, work on
it for up to 50 ms (keeps the UI responsive and the task cancellable) → otherwise block on
`term.read_key()` → `handle(key)` → `render()`.

A `Task` is a copy, a deletion, a move to the Trash, an extraction, the opening of an archive, the unpacking of a file to
view, the counting of directories, or the viewer looking for the end of its file or a match; each implements `Job`
([src/dialogs/job.rs](src/dialogs/job.rs)). `App::start` gives a new one its first slice at
once, so that a short operation never flashes a progress box, and `App::work` looks for a
cancel key after every `advance()` — hence a step must stay small. Enter counts as one only after
`ENTER_PAUSE` without it: pressed twice or held down, the Enter that began the task would end it. Nothing that may take
long (removing a tree, walking one, waiting for a tool) belongs outside a job. That includes
cleaning up: after `cancel()` or a failure a job goes on until `is_finished()`, removing its
leftovers bit by bit (`Removal::of_leftovers`), without a Cancel button (`Progress::can_cancel`).

`Task::Seek` is different in two ways. The job is the `FileViewer` itself
([src/file_viewer/seek.rs](src/file_viewer/seek.rs)), as it has to be drawn meanwhile. And any key
ends it and then acts as usual (`App::next_key`), so that typing a query never waits for the
search; only the key that began it is ignored, since it repeats while held down.

SIGHUP, SIGINT, SIGQUIT and SIGTERM ([src/stop_signals.rs](src/stop_signals.rs)) only set a
flag; the loop then cancels the task, which removes what it left unfinished, and exits with
128+N. While the terminal is lent to a program there is nothing to clean up, so the handler
exits at once; it also does when the loop has not responded for two seconds (`alarm`), as
while a `mkdir` of the command prompt hangs.

Rendering is **full-frame every iteration**: `render_browser` draws every cell
(both panels' rows, status bar), then modal overlays are drawn on top with
`move_cursor`. `Terminal::present()` takes the frame apart by rows (`rows_of`) and sends only those
that differ from the last frame, each as a whole with the overlay on it. So every piece of a frame
must start with `move_cursor` and stay in its row. Everything is sent after `forget_screen`: on a
SIGWINCH, after `resume`, after a failed write and on `Ctrl+R`, which is how the user gets rid of the
output of other programs. The screen is *not* cleared — correctness relies on
every frame having every cell. This is why stacking overlays (e.g. the
`ListPicker` on top of `InfoDialog`) leaves no artifacts when the top one closes.

### Modal dialogs

Every dialog is a small type in `src/dialogs/` that owns its own state + keyboard
behaviour and returns an outcome enum from `handle()`; **`app` owns all rendering**
(in `src/app/render.rs` and its submodules) and applies the outcome.
`App::handle()` dispatches to whichever dialog is active in a fixed priority order.

To add a dialog, touch these six places: an `Option<XDialog>` field on `App`, a branch in
`handle()`, one in `paste_target()` (same order), a branch in the `render()` overlay chain
with its `render_x` in `render/dialogs.rs`, a `start_x`/`handle_x` pair, and a key binding
in `handle_browser`. `Tab` and `Shift+Tab` walk the focus in opposite orders. `InfoDialog` is the richest example — it nests a
`ListPicker` sub-modal (the owner/group choosers) and routes keys to it while open.

Below 30×6 only a notice is drawn, and every key but `F10` is ignored (`App::too_small`).
Dialogs must fit any terminal from there up: take the width from `overlay::dialog_width`.
`box_overlay` shows only the part of a too tall body around the focused line, which it finds
by `style::REVERSE`, so the focused control must be the first thing drawn reversed.

[src/app/render.rs](src/app/render.rs) assembles the frame; `render/panel.rs` draws one
panel, `render/viewer.rs` the F3 viewer, `render/dialogs.rs` the dialogs, and
`render/overlay.rs` holds what those share (the box, button rows, list scrolling).

In a narrow panel columns are left out until a name gets `MIN_NAME_WIDTH` (`Columns::fitting`); the
settings and `App::columns` do not change by that. The status bar shows a name that is cut.

The dialogs' render functions are **free functions, not methods**. That is deliberate: the
overlay chain needs `&mut` on one dialog while reading other parts of `App`, and
`move_cursor` is a free function for the same reason. Taking the dialog by
reference keeps those borrows disjoint.

### Panel: real filesystem vs. archive (the key duality)

A `Panel` ([src/panel.rs](src/panel.rs)) browses **either** the real filesystem
(`archive == None`) **or** the inside of an archive (`archive == Some`, with `inner_path`
tracking the location inside it while `path` stays on the containing directory). Entering
a recognised archive swaps the panel into archive mode (`Panel::enter` only returns the file;
`OpenJob` opens it, and `Panel::enter_opened` shows the result); `..` at the archive root swaps it
back.

Names and paths are `OsString` / `PathBuf` throughout, since a name need not be UTF-8; they
become text only to be shown (`fs_util::to_string`, `FileItem::display_name`) — never make a
path out of that text. `TextField` keeps such bytes too: `name()` is the exact content,
`text()` what it looks like.

`Panel::reload` is where entries are filtered and ordered (`Sorting`,
[src/sorting.rs](src/sorting.rs)); the listings themselves come in no particular order. It
also leaves a directory or an archive that is gone, and asks for the free space on the disk, which
`border_bottom` shows next to the marks (not every frame: a dead network disk would hang each). An archive that has changed is opened again by
`App::refresh_panels` (`Task::Reopen`), as its listing is only in memory.

Most mutating operations guard on `active().archive.is_none()` (you can't write into an
archive). The exception is **F5 copy**: when the source panel is inside an archive it
becomes an *extract/unarchive* into the other (real) panel — see `CopyMode::Extract`.
`ArchiveReader` ([src/archive_reader.rs](src/archive_reader.rs)) is read-only and
**shells out to system tools** (listing, single-member extraction to stdout, and subtree
extraction to a temp dir) instead of taking any decompression dependency.

Which tool is decided once, when the archive is opened (`Opening`, which reads the output of the
tool as it comes and adds each entry to the tree at once), by `Kind::of` on the *suffix*
(sniffing content would mean opening every file the cursor lands on) and then by probing:
the first candidate program that is installed **and** whose listing succeeds wins. `unzip`
handles `.zip` and the Java formats, with `bsdtar` taking over when the listing has garbled names (the `unzip`
of macOS destroys non-ASCII ones); `tar` handles the tar family; `.rar`, `.7z`, `.deb` and the like need a libarchive-backed tar,
which is what macOS ships as `tar` and Linux usually installs as `bsdtar` — hence the
candidate lists in `Kind::backends`, and `Kind::required` for the "install X" notice when
nothing can read the file. Failing to open reports through `OpenFailure`, which
`OpenJob` turns into a status-bar message (there is no job for an ordinary file: Enter on one is
not an open-the-archive gesture). `Kind::of` also decides what is coloured
as an archive, so the two cannot disagree.

A single compressed file (`Kind::Filter`: `.gz`, `.xz`, …) is an archive with one member of
unknown size (`FileItem::size` is `None`), read by its own tool from standard input.
`bsdcat` stands in only when that tool is missing: it passes garbage through as it is.

ZIP names in CP866 (old Russian Windows) are recognised by `zip_names` from the raw
names in the central directory, because the tools have to be told the character set. They then get
`--options hdrcharset=CP866` (or `unzip -O`, where supported) and a UTF-8 `LC_ALL`, without
which bsdtar on Linux fails.

Permissions, dates and link targets (`Details`) come from the verbose listing of tar, whose
dates `tar_dates` reads (hence `speak_english`: month names follow the locale), and for a ZIP
from its central directory (`zip_directory`), as `unzip -l` prints no permissions. libarchive
leaves out the time of day of old files: `FileItem::modified_day_only`.

`Extraction` runs the tool alongside the app, into a directory of its own, and guesses the
progress from the files that have appeared. For F5 it is a hidden one (`.sc-extract-*`) in the
destination, so that the result only has to be renamed, and all marked entries are unpacked in
one run, as tar reads the archive from the start every time. `ArchiveReader::patterns` must not
let two patterns match one member: GNU tar fails then. Hard links to one file share its
unpacked copy, so all but the last taker copy it. F3 unpacks into `$TMPDIR` (`ViewJob`), always
from the tool's standard output, so that a symlink in an archive shows no file outside it; the
file is removed as soon as it is open. Dropping it kills the whole process group (GNU
tar has a decompressor working for it) and removes the directory.

Archives are untrusted input, and six rules keep the tools in check:

- **Member names go to a tool only through `ArchiveReader::pattern`.** `unzip` and
  libarchive match them as globs (`a[1].txt` would find `a1.txt`), GNU tar literally, so
  the escaping depends on the tool. tar also gets `--` in front of them: a member may be
  called `--to-command=…`, which GNU tar would run.
- **Tools run in a session of their own** (`setsid` in `command`): they ask for passwords on
  `/dev/tty`, not on stdin, and would hang the UI waiting for an answer.
- **The exit status counts** as well as what materialised: a member with a bad checksum is
  written out all the same. `unzip` status 1 is only a warning. A failed extraction leaves
  nothing behind.
- **Complaints are read from a pipe as they come** (`Tool::try_wait`): a full pipe would stop
  the tool, and a file would stay empty on a full disk, just when the reason is needed. Only
  the known `REASONS` are shown, hence `speak_english` for every tool.
- **Names may differ only in case**, and then one file takes the place of the other on most disks of
  a Mac. `ExtractJob` refuses two such names for the entries asked for (`twins`), does not unpack
  such entries in one run, and reports what was lost in a directory (`Extraction::loss`).
- **Names are printed escaped** by both tars (`\\`, `\320`); `unescape` undoes that.

Three things about tar shape the code and are easy to regress:

- **No central directory.** Every listing, view and extraction re-reads the archive from
  the start. The listing is therefore parsed once, on entering, and the tree answered from
  memory; only reading bytes goes back to the tool.
- **Two verbose listing layouts.** GNU tar prints `mode owner/group size date time name`,
  libarchive prints `mode nlink owner group size d m t name`. `parse_tar_line` tells them
  apart by the `/` in field 1 and takes the name as the *rest of the line* so spaces
  survive. Owner and group are listed as numbers (`--numeric-owner`), since a space in
  `domain users` would shift the fields. Directory-ness comes from the mode character as well as a trailing `/`, because
  libarchive lists a directory inside a `.rar` without one.
- **Members must be named exactly as stored.** GNU tar matches extraction patterns
  literally, so `sub/b.txt` finds nothing in an archive that stores `./sub/b.txt`. The
  reader keeps `stored` (inner path → the name as printed) and always passes that form
  back; `prefix` covers directories an archive only implies. Hard links (listed with size
  0, bytes accounted to their target) are followed through `links` for both size and
  content.

### Styling: attributes-first, with the width-accounting gotcha

`style` ([src/utils/style.rs](src/utils/style.rs)) is mostly **terminal attributes**
(reverse/bold/underline) so the user's own colour scheme shows through; only a few
sparse foreground colours carry meaning (green = executable, purple = archive, blue =
symlink / red = broken symlink; a notice turns the status bar green, yellow or red, see
`NoticeKind`). Entry colour is decided in
`colour_for()`, driven by `FileItem` flags (`is_executable()`, `is_archive()`,
`is_symlink`/`link_broken`).

**Critical layout rule:** all width math counts terminal columns (`text::width`, never
`chars().count()`: CJK and emoji take two, combining marks none; the tables are in
`utils/char_width.rs`) and assumes the string contains *no* ANSI escape sequences. `text` ([src/utils/text.rs](src/utils/text.rs))
helpers (`fit`, `fit_tail`, `pad`, `rjust`) operate on visible text only. Always fit/pad
**first** and wrap colour/attribute escapes **around** the already-sized string — never
inject escapes before measuring. Dialog body lines must each be exactly `inner_w` visible
columns; lines that contain styling (text fields, the perms strip, owner/group segments)
are padded by hand to compensate. These helpers also replace control characters and drop
the ones that only affect their neighbours (joiners, direction overrides), because a
file name may contain an escape sequence: never print a name that has not gone through one
of them (or `text::printable`).

### Lazy file handling

- `FileViewer` ([src/file_viewer.rs](src/file_viewer.rs)) reads through a `ByteSource`
  (`FileByteSource` = lazy file handle, never fully loaded; the tests have others) and scans lines on demand, only as far as the current
  viewport needs. `Lines` ([src/file_viewer/lines.rs](src/file_viewer/lines.rs)) remembers only
  where each block of about 64 KB starts, and reads the text again when it is needed, keeping the
  last `KEPT_BLOCKS` decoded; so memory does not grow with the file, and a block must come out
  with the lines it was scanned with even if the file has changed. Scanning and decoding find the
  lines with the same `Splitter`. A line over `MAX_LINE` bytes is cut into several `Line`s, so that a
  file without line breaks is not read whole: an index into `Lines` is not a line number
  (`Line::number` is). Bytes that are not UTF-8 are shown as Latin-1 one by one.
- `CopyJob` ([src/dialogs/copy_job.rs](src/dialogs/copy_job.rs)) first scans the source
  tree into a flat op list (so total bytes are known), then copies, then, for a move, removes
  the sources — all in bounded slices, in which every op costs something, so that a
  million empty files do not count as no work. It never skips,
  and overwrites only what a request names in `replaces`: an entry that cannot be read (or is a pipe or a device) fails the
  job before anything is written, since a move would then delete it, and destinations are
  created exclusively. Paths inside it are `PathBuf`s, as names need not be UTF-8.
  Directory modes and timestamps are applied last (`Op::StampDir`). A move flushes every
  copy, and fails if that does, before the first source is removed. A move is always this job
  too: with `renaming_first` it renames what stays within the filesystem, one root per step,
  and such a root is not in `roots`, so that a cancel does not remove it. Only what was
  scanned and is still the same (`Stamp`: kind, size, mtime) is removed from the sources, never
  a whole tree blindly. A directory is not moved into itself (`check_places`): with a disk mounted
  in it the system does not prevent that.
- `FileCopy` ([src/utils/file_copy.rs](src/utils/file_copy.rs)) copies the content of each file for
  it: as a clone (`fclonefileat`, `FICLONE`), which is one step of any size, else by `copy_file_range`
  on Linux, else through a buffer, to which every failure falls back. On macOS the clone needs
  `CLONE_NOFOLLOW`, or it writes through a broken link at the destination, and a file with flags
  such as "locked" is not cloned, as the clone would have them. Holes are found by the zeros read,
  deliberately not by `SEEK_HOLE`. A test of what happens in the middle of a file has to call
  `TempDir::forbid_cloning`. Further names of a file (`Op::HardLink`) are linked to its first copy
  in the same job, and copied if that fails.
- `ConflictDialog` ([src/dialogs/conflict_dialog.rs](src/dialogs/conflict_dialog.rs)) opens after
  the copy dialog if destinations are taken, and turns the answers into `CopyRequest`s before
  anything is touched. `replaces` holds the identity (`EntryId`) of the entry the user was asked
  about: `fs_util::replace` refuses any other. The copy is staged in `.sc-copy-*` beside it
  and flushed; a replaced directory is set aside as `.sc-old-*` and then removed bit by bit.
  Replacing is not offered where it would destroy the source (`fs_util::is_or_holds`), such as
  a directory that holds it or the archive being read.
- `TrashJob` ([src/dialogs/trash_job.rs](src/dialogs/trash_job.rs)) is F8 with the setting
  `use_trash`, on macOS only (`trash::IS_AVAILABLE`); Shift+F8 always deletes. It runs
  `/usr/bin/trash` by its full path, as `-s` tells another program of that name to empty the
  Trash, and never falls back to deleting. That tool reports success for an entry that is in the
  Trash already, so the job checks that the entries are gone. It ignores `$HOME`: a test that
  lets it succeed must work on a disk image (`tests/e2e/trash.rs`), or it fills the real Trash.
- `SizeJob` ([src/dialogs/size_job.rs](src/dialogs/size_job.rs)) is F3 on a directory or on several
  marked entries; an archive answers at once (`ArchiveReader::count`). Both add up in a `Tally`, which
  counts hard links once. `FileItem::size` of a directory is `None` until then. `Panel::counted` keeps
  the sizes by name across reloads, so whatever may change the content of a listed directory has to
  call `Panel::forget_sizes`. An incomplete size goes only to the status bar.
- `Removal` ([src/utils/removal.rs](src/utils/removal.rs)) deletes a tree entry by entry,
  relative to open directories, so that a directory swapped for a symlink meanwhile is not
  followed. Only the last `OPEN_LEVELS` of them stay open; the way back up is `..`, checked by device
  and inode number.

Whether a name is free is a question for `fs_util::entry_exists`, not `Path::exists`: the
latter follows symlinks, so a broken one looks like a free name and gets written through.
Even so the name may be taken a moment later, so entries are renamed with
`fs_util::rename_new`, never with `fs::rename`, which replaces what is there.

`metadata::copy` ([src/utils/metadata.rs](src/utils/metadata.rs)) gives a copy the mode,
timestamps, extended attributes and ACL of its original, and the owner if it is a move. The
order matters: `chown` clears set-id bits, so the mode comes after it (F2 too). A file whose
copy has another owner or group loses those bits. On macOS the time of creation and the hidden
flag are copied too. A symlink gets its times and owner from `metadata::copy_to_link`.

### Cross-platform & terminal

`Terminal` ([src/terminal.rs](src/terminal.rs)) owns raw mode, the alt screen,
key decoding (including multi-byte UTF-8 and CSI/SS3 function keys), and resize handling.
`libc` smooths over the platform differences, so there are no `cfg` splits.
SIGWINCH is installed **without `SA_RESTART`** on purpose so a resize interrupts the
blocking `read()` (`read_key()` then returns `Key::Resize` and the frame repaints)
instead of being deferred to the next keypress.

ESC followed by anything but a sequence is Alt with a key and decodes to `Key::Unknown`, never
to `Key::Escape`, which would close a dialog with what is typed in it. The exception is
`ESC CR`, which is `Key::Enter`: macOS Terminal.app sends it for Shift+Enter.

**Bracketed paste** is on: the terminal wraps pasted text in `CSI 200 ~` … `CSI 201 ~`,
which `read_key()` returns as one `Key::Paste` (the text itself comes from `take_paste`, as
`Key` is `Copy`). `App::paste` types it into the focused field, or into a command prompt
it opens, and never lets it act as keys: otherwise each line break would run a command.

`Executable::run` uses `std::process::Command`, which keeps the child in *our*
process group — the terminal's foreground group — so a full-screen editor can drive
the terminal directly. (Do not add `process_group()`: the child would be stopped by
SIGTTIN/SIGTTOU the instant it touched the terminal, and we would hang in the wait.)
Sharing the group means Ctrl+C in the child signals us too, so until `resume`
`Terminal::suspend` installs an empty SIGINT/SIGQUIT handler — not `SIG_IGN`, which the child would inherit.

### Settings

`Settings` ([src/settings.rs](src/settings.rs)) is the persistent configuration edited by
F9 (`SettingsDialog`) and stored in `~/.config/swift-commander/config.toml`
(`$XDG_CONFIG_HOME` is honoured). Only the dialog's Save writes the file: `Ctrl+H`, `Ctrl+O`, `Ctrl+1` … `Ctrl+6` and the
viewer's `W` change the session state (`App::human_sizes`, the order of each `Panel`,
`App::columns`, `FileViewer::wrap`), which
merely *starts* from the setting. Save applies every setting, changed in the dialog or not, so it
also resets the order of both panels, the columns and the format of sizes chosen for the session: this is
intended, not a bug (`App::handle_settings_dialog`). The struct mirrors the file through serde derive: one
nested struct per section (`PanelSettings`, `EditorSettings`, `ViewerSettings`, `DeletionSettings`), one field
per key, so renaming a field renames the key in users' files. `#[serde(default)]` covers
missing keys; unknown ones are ignored on load, and a save rewrites the whole file, so
they and any comments are dropped. Hidden entries are filtered in `Panel::reload`, so archives obey the
setting too. To add a setting: a field + default in its section's struct in `settings.rs`, a
focus (and its place in `ORDER`) in `SettingsDialog`, a row in `render_settings_dialog`, and the README section.

### Path handling

`paths::standardizing` ([src/utils/paths.rs](src/utils/paths.rs)) normalises paths
with two deliberate surprises: `..` in an **absolute** path is resolved *through
symlinks*, while in a relative path it is left alone; and a leading `/private` is
dropped when the shortened path leads to the same place (which is what makes the panel show `/tmp/x`,
not `/private/tmp/x`, on macOS). Both behaviours are user-visible in the panel title —
keep them when touching this function.

## Conventions

- Match the existing house style: heavy use of doc comments explaining the *why*, small
  focused types, plain module-level functions for stateless helpers (`text`, `paths`,
  `style`, `byte_size`, `system_accounts`, `file_name`).
- Keep the **near-zero-dependency** posture; reach for system tools via
  `std::process::Command` (as `ArchiveReader` does with `unzip` and `tar`) before adding a
  crate.
- Keys are bound in `App::handle_browser`; the F-key map, the in-app help list
  (`dialogs::help_dialogs::MAIN_ENTRIES`) and the README key table should stay in sync
  when bindings change. The keys of text fields and dialogs are only in the README.
- `usize` arithmetic on layout values uses `saturating_sub`, so a terminal too small
  for a layout clamps to zero instead of underflowing.

## PR checks (GitHub Actions)

[.github/workflows/check.yml](.github/workflows/check.yml) runs on every pull request, and before every release:
`lint` (`cargo fmt` and `clippy`, warnings are errors), `test-linux` and `test-macos`. Its Rust version is
pinned to the one release.yml builds with, and `rust-version` in `Cargo.toml` names the same
one, as no older compiler is tested; bump all three together.

## Releases (GitHub Actions)

[.github/workflows/release.yml](.github/workflows/release.yml) is started by hand
(`workflow_dispatch`: the *Run workflow* button, or `gh workflow run release.yml`), always
from `main` — semantic-release releases from no other branch. Merging to `main` releases
nothing by itself, so several PRs can go out in one release. Seven jobs; nothing is
tagged before everything is tested and built:

1. **`version`** is a dry run of semantic-release ([.releaserc.json](.releaserc.json)),
   which picks the next version
   from the Conventional Commits since the last tag, the most significant one winning —
   breaking change or type `release` → major, `feat` → minor, anything else → patch.
   Commits with scope `no-release` do not count towards the version; if there are no
   others, there is no release (and so no build). Tags are bare `X.Y.Z`, no `v` prefix.
   The version reaches the other jobs as the step output `version`, written to
   `$GITHUB_OUTPUT` by `@semantic-release/exec` (`verifyReleaseCmd`, the last step a dry
   run still executes a command for).
2. **`check`** runs check.yml.
3. **`build`** — a matrix of four targets (`{aarch64,x86_64}-unknown-linux-musl`,
   `{aarch64,x86_64}-apple-darwin`) cross-compiled on one Linux runner in
   `rust:1.101-trixie` with `cargo-zigbuild`. Before building it stamps the release
   version into `src/version.rs` and `Cargo.toml`, so the committed values are
   placeholders and need no manual bump. The two Linux targets are also packed into
   `swift-commander_<version>_<arch>.deb` by
   [.github/debian/build-deb.sh](.github/debian/build-deb.sh) from the
   [control template](.github/debian/control).
4. **`semantic-release`** pushes the tag and creates the GitHub release. It fails if the
   version would not be the one that was built (`EXPECTED_VERSION`), or if `main` has
   moved on meanwhile: then start the workflow again.
5. **`publish`** attaches all four `sc-<os>-<arch>.tar.gz` and both `.deb` to the GitHub
   release in one go, so a release never carries only some platforms.
6. **`homebrew`** renders [.github/homebrew/sc.rb](.github/homebrew/sc.rb) (version +
   the sha256 of each tarball, hashed from the release itself) and pushes it to
   `Formula/sc.rb` in the `mishaga/homebrew-tap` repository, so users install with
   `brew install mishaga/tap/sc`. Pushing to another repository needs the
   `HOMEBREW_TAP_TOKEN` secret (a fine-grained PAT, Contents read & write on the tap
   only). Change the formula in the template here, never in the tap — every release
   overwrites it. Renaming or adding a release asset means updating the template too.
7. **`apt`** downloads the release's `.deb` files, turns them into a signed APT repository
   with [.github/debian/build-repo.sh](.github/debian/build-repo.sh) (`apt-ftparchive`,
   one suite `stable`, component `main`) and deploys it to GitHub Pages at
   `https://mishaga.github.io/swift-commander`. The site is rebuilt from scratch every release and
   holds only the newest packages. Signing needs the `APT_SIGNING_KEY` secret (an
   armored secret key with no passphrase); its public half is published as
   `swift-commander.gpg`. Users trust that key once when adding the repository, so
   rotating it breaks every existing install until its user re-downloads the key.
   Pages must be set to deploy from GitHub Actions.

Traps the workflow comments explain, easy to break when editing it:

- **Darwin is not stripped** (`CARGO_PROFILE_RELEASE_STRIP=false`): the post-link GNU
  `strip` invalidates zig's ad-hoc signature and arm64 macOS kills the binary
  ("Killed: 9").
- **Never put `-C linker=…` in `RUSTFLAGS`**: cargo-zigbuild then silently skips zig and
  the Apple targets stop linking.
- **Assets stay `.tar.gz`**: tar does not carry `com.apple.quarantine` onto the extracted
  binary (Archive Utility does for `.zip`), and it keeps the executable bit.
- **The apt package is `swift-commander`, not `sc`**: Debian/Ubuntu already ship an
  unrelated `sc` (a spreadsheet, version 7.x, also `/usr/bin/sc`) that would outrank a
  package of ours with the same name, hence `Conflicts: sc`.
- `CARGO_ZIGBUILD_VERSION` and `ZIG_VERSION` are pinned together — cargo-zigbuild has to
  understand the zig it drives. zig also sets the minimum macOS of the binaries (now 15),
  which README.md and the formula's `depends_on macos:` repeat.

## Behaviour worth knowing

**Archive formats.** `sc` enters everything `Kind::of` knows (see the
archive section above), all through one code path:

- Member names are normalised for browsing — a leading `./` is stripped and `..`
  components reject the entry — so an archive built with `tar -cf x.tar .` shows no `.`
  row.
- tar's own bookkeeping members (`pax_global_header`, `PaxHeaders.N/…`) are hidden.
- A hard-link member shows and reads its target's bytes instead of appearing empty.
- Extraction checks the result with `symlink_metadata`, so extracting a symlink member
  whose target was not extracted alongside it succeeds as a symlink rather than reporting
  "could not extract".
- Enter on an archive that cannot be opened shows a notice ("Cannot read x.tgz", or
  "Cannot open x.rar: bsdtar is not installed") rather than looking ignored.

**Multi-selection.** `Space` / `Insert` / `Shift+↓` toggles a mark on the entry under
the cursor (drawn in yellow) and steps down, `Shift+↑` toggles and steps up, `*` inverts
the marks (select all when nothing is marked; `..` stays unmarkable), `Ctrl+G` marks or unmarks by
`Mask` ([src/utils/mask.rs](src/utils/mask.rs)), files only unless told otherwise; while any entries
are marked, F5 / F6 / F8 act on the marked set instead of the cursor, each entry keeping
its own name (the copy/move dialog shows a count and no rename field). Marks live per
panel (`Panel::marked`, a set of names valid only for the current location — cleared on
any navigation, pruned on reload, which also keeps the cursor on its entry by name) and `CopyJob` carries multiple top-level roots,
cancel/failure removing only the partially-written destination.

**Searching.** Both searches, and the masks, compare text folded by `search_text`: without case, and with a letter and
its combining mark as one character, as names on macOS often have `й` as two. A match may therefore
be longer than the query, so its length comes from `occurrences`, never from the query.

**Viewer line wrapping and sideways scrolling.** By default the viewer cuts lines at the
right edge; `←` / `→` scroll sideways one column at a time (never past the end of the
longest visible line; the status bar shows `col N` while scrolled) and `W` toggles
wrapping onto continuation rows with a blank gutter. `FileViewer` tracks a sub-row inside
the top line so a line longer than the whole screen still scrolls through, hands the app
pre-cut `Row`s, and a search hit scrolls sideways (or down through a wrapped line) to
bring the matched text itself on screen.

**`modifyOtherKeys` level 2.** `Terminal::enable_enhanced_keys` requests
`CSI > 4 ; 2 m`. Level 1 would only report combos that have *no* legacy encoding, so
`Ctrl+3` would keep its legacy byte `0x1B` — indistinguishable from `Esc` — and the
Group-column toggle would be unreachable on terminals that implement `modifyOtherKeys`
rather than the kitty protocol. Level 2 reports modified keys as escape sequences even
when a legacy code exists, so `Ctrl`+letter and `Ctrl+2/4/5/6` arrive as
`CSI 27;5;<code> ~` instead of raw control bytes; `read_key()` decodes both, and
`plain_key()` covers the unmodified reports (notably `Esc`) that a terminal may also
route through the escape format at this level. Every binding has to work in all three
encodings — escape-sequence, kitty CSI-u, and legacy control byte. kitty also reports Caps
Lock and Num Lock as modifiers, so compare modifiers only after `without_locks`.

**Shortcuts in non-Latin layouts.** The kitty flags are 1 + 4: "report alternate keys" adds the
key's place in the US layout (`CSI 1099::115;5u` is Ctrl+ы). `map_csi_u` uses it only for a
key with a modifier whose own code is not ASCII, so typed text and Dvorak keep their letters.

**OS error wording.** Error notices that come from the OS show the `strerror` text
("Permission denied"), not a localized message. This affects the `Create failed` /
`Update failed` / `Delete failed` / `Move failed` / `Owner/group not changed` /
`copied, but source not removed` notices.
