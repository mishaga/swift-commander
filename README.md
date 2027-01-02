# Swift Commander (sc)

A small two-panel terminal file manager (à la Norton Commander), written in Rust.
Runs on **macOS** (15 Sequoia or later) and **Linux**.

![sc with two panels](docs/screenshot.png)

## Install

With [Homebrew](https://brew.sh), on macOS or Linux:

```sh
brew install mishaga/tap/sc
```

`brew upgrade sc` picks up new releases. The formula installs the same prebuilt
binaries as the releases page, so no Rust toolchain is needed.

### Debian / Ubuntu (apt)

Add the repository once:

```sh
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://mishaga.github.io/swift-commander/swift-commander.gpg | sudo tee /etc/apt/keyrings/swift-commander.gpg > /dev/null
echo "deb [arch=amd64,arm64 signed-by=/etc/apt/keyrings/swift-commander.gpg] https://mishaga.github.io/swift-commander stable main" | sudo tee /etc/apt/sources.list.d/swift-commander.list
sudo apt update
```

then install it, and get new releases with `apt upgrade` from then on:

```sh
sudo apt install swift-commander
```

The package is called `swift-commander`, while the command it installs is still
`sc`: Debian and Ubuntu already have an unrelated package named `sc` (a text-mode
spreadsheet), which also installs `/usr/bin/sc`. The two cannot be installed
together, so installing `swift-commander` removes that one. The binary is
static, so the same package works on every Debian and Ubuntu release, on amd64
and arm64. The `.deb` files are also attached to each release.

### Manual download

Each release publishes a `.tar.gz` per platform — `sc-macos-arm64`,
`sc-macos-amd64`, `sc-linux-arm64`, `sc-linux-amd64`. Download the one for your
machine from the releases page and unpack it with `tar`:

```sh
tar xzf sc-macos-arm64.tar.gz
./sc
```

Extracting with `tar` matters on macOS: the browser marks the downloaded file
with `com.apple.quarantine`, and `tar` does not carry that flag onto the binary
it unpacks. Unpacking the archive by double-clicking it in Finder, or fetching a
bare binary instead, leaves the flag in place and Gatekeeper refuses to run it
("Apple could not verify …"). If you hit that dialog anyway, clear the flag by
hand:

```sh
xattr -d com.apple.quarantine ./sc
```

The binaries are ad-hoc signed, not notarized with an Apple Developer ID.

## Features

- Two side-by-side panels listing files with columns you can show or hide:
  - **indicator** — `/` directory, `@` symbolic link, `|` pipe, `=` socket, `-` character
    device, `+` block device, ` ` (blank) regular file
  - **permissions** — Unix style, e.g. `drwxr-xr-x`, with `s` and `t` for the set-uid,
    set-gid and sticky bits
  - **owner** / **group** — the file owner's and group's account names
  - **size** — in bytes (or human-readable); `-` for a directory until `F3` counts it
  - **created** / **modified** — timestamps (hidden by default); where Linux does not
    know when a file was created, the time of its last change is shown
  - **filename** — in a narrow terminal the other columns give way to it, group and owner
    first; a name that still does not fit is shown in the status bar
- A `..` entry for stepping up one directory (the current `.` is hidden).
- Archives browse like directories: press `Enter` on a `.zip` (or `.jar`, `.war`,
  `.ear`), on the tar family (`.tar`, `.tar.gz` / `.tgz`, `.tar.bz2` / `.tbz2`,
  `.tar.xz` / `.txz`, `.tar.zst`, …), on a `.rar`, `.7z`, `.deb`, `.rpm`, `.cab`,
  `.cpio`, `.ar` or `.xar`, and the panel steps inside it. A single compressed file
  (`.gz`, `.bz2`, `.xz`, `.zst`, `.lz4`, `.lz`, `.lzma`, `.Z`) opens as an archive
  with one file in it, whose size is not known until it is unpacked. `F3`
  views a file within, `F5` extracts an entry to the other panel, and `..` at the
  archive root steps back out. `Ctrl+R` reads an archive again if it has changed. An
  archive inside another one has to be extracted first. Archives are read-only. Permissions and modification
  dates are those the archive has; of files older than half a year `bsdtar` (the `tar`
  of macOS) tells only the day.
  Reading is delegated to system tools rather than to a bundled decompressor:
  `unzip` for ZIP, `tar` for most others, and `gzip`, `xz` and so on for a single
  compressed file. `.rar`, `.7z` and the rest outside the tar family need a
  libarchive-backed `tar` — which is what macOS ships; on Linux install
  `bsdtar` (Debian/Ubuntu: `libarchive-tools`). It also reads the Russian names in
  old ZIP files made on Windows (CP866). Password-protected files are refused. When no tool can read a format,
  `Enter` says so in the status bar instead of doing nothing.
- Directories (and symlinks to them) are listed before files. Both are sorted by
  name, or, after `Ctrl+O`, by extension, size or date, in either direction; each
  panel has its own order. Numbers in names go by their value: `file2` comes before
  `file10`.
- `F3` on a directory counts what it holds, and with several entries marked, all of
  them: `*` and `F3` show what takes the space here. It adds up the lengths of the files,
  a file with several hard links once; symlinks are not followed, and other disks mounted
  inside are left out. If something cannot be read, the status bar says so, and the
  column stays empty (`-`). The sizes are forgotten when you leave the directory, press
  `Ctrl+R` or run a command.
- Of files in an archive whose names differ only in case (`README` and `readme`), most disks of
  a Mac can hold just one. `sc` refuses to extract both at once, so that you can give one of them
  another name, and tells if one was lost inside an extracted directory.
- Copying, moving to another disk, deleting, counting, opening an archive, extracting from it and
  unpacking a file to view it show their progress when they take long, and `Esc` cancels
  them. So does `Enter`, but only after half a second without it, as the one that began the
  operation may be pressed twice. Closing
  the window cancels them too: nothing half-done is left behind.
- Only the rows of the screen that change are sent to the terminal, which helps over a slow
  SSH connection. If another program has written over the screen, `Ctrl+R` repaints it.
- A panel whose directory is deleted moves to the nearest one above it.
- File names may be in any script, and need not even be valid UTF-8.
- Multi-selection: `Space` (or `Insert`, or `Shift+↓`) marks the entry under
  the cursor — shown in yellow — and steps down, so holding it sweeps a range;
  `Shift+↑` marks while stepping up; `*` inverts the marks (so with nothing
  marked it selects everything — never `..`). `Ctrl+G` marks or unmarks by mask:
  `*` is any text, `?` one letter, `;` separates several masks (`*.jpg;*.png`), and
  case does not matter; directories are left out unless you ask for them. While anything is marked, `F5`
  copy, `F6` move and `F8` delete act on the whole marked set (each entry keeps
  its own name); with nothing marked they act on the cursor entry as usual.
  Marks are cleared by navigating away.
- The bottom edge of each panel shows how many entries are marked and their size
  (`+ 2 dirs` are directories not in it, as `F3` has not counted them), and the free space
  on the disk.
- Copying keeps permissions, timestamps, extended attributes (Finder tags among them)
  and access control lists, as far as the target disk supports them. Only the set-uid and
  set-gid bits are dropped if the copy of a file gets another owner or group. Moving to another
  disk also keeps the owner, where that is permitted, and deletes the original only
  once the copy is safely stored; files that appear or change in it meanwhile are kept,
  and `sc` says so. If some entry cannot be read, or is a pipe, socket
  or device, nothing is copied.
- On APFS, btrfs and XFS a copy within one disk is a clone: it is made at once, whatever the
  size, and takes no room until it or the original changes. Sparse files stay sparse, and
  files that are hard links to each other are still that in the copy if they are copied together.
- Nothing is overwritten without asking. If a name is taken where an entry is copied,
  moved or extracted to, you choose whether to skip the entry, to replace the existing
  one or to give the new one another name — for each, or for all at once. A directory is
  replaced as a whole, not merged. The existing entry stays until its replacement is
  complete, so a cancelled or failed copy does not cost you the old one.
- A status bar at the bottom.
- Mostly relies on the terminal's own colour scheme — layout uses only
  reverse/bold/underline attributes, so it inherits your background and text
  colour (e.g. black background, grey text). A few foreground colours are added
  for meaning: green for executable files, purple for archives, blue for
  symlinks (red when the link is broken), yellow for marked entries. A message
  colours the status bar: green for success, yellow for a refusal, red for an
  error.

## Usage

```sh
sc               # both panels in the current directory
sc ~/Downloads   # the left panel in ~/Downloads
sc --help
sc --version
```

## Keys

### Panels

| Key                 | Action                                        |
|---------------------|-----------------------------------------------|
| `Tab`               | Switch the active panel                       |
| `Enter`             | Enter the selected directory / archive / `..` |
| `↑` / `↓`           | Move the cursor                               |
| `PgUp` / `PgDn`     | Move by a screenful                           |
| `Home` / `End`      | Jump to the first / last entry                |
| `Space` / `Insert`  | Select / deselect the entry (shown yellow)    |
| `Shift+↑` / `Shift+↓` | Select / deselect and move up / down        |
| `*`                 | Invert the selection (select all when none)   |
| `Ctrl+G`            | Select / deselect by mask (`*.jpg;*.png`)     |
| `/`, `Ctrl+S`       | Search by name; `↑` / `↓`: previous / next match |
| `Ctrl+R`            | Reload both panels and repaint the screen     |
| `Ctrl+C`            | Open an empty command prompt (see below)      |
| `Ctrl+H`            | Toggle human-readable file sizes              |
| `Ctrl+O`            | Choose the order of the entries               |
| `Ctrl+1` … `Ctrl+6` | Toggle Perm/Owner/Group/Size/Created/Modified |
| `Ctrl+T`            | Create a file (name, mode, owner)             |
| `Ctrl+L`            | Symlink / hard link into the other panel      |
| `F1`                | Show the help (all keys)                      |
| `F2`                | File info: rename, permissions, owner / group |
| `F3`                | View the selected file as text; count the size of a directory or of all marked entries |
| `F4`                | Edit the file in a console editor (see *Settings*) |
| `F5`                | Copy / unarchive to the other panel           |
| `F6`                | Move / rename to the other panel              |
| `F7`                | Create a directory                            |
| `F8`                | Delete (asks for confirmation)                |
| `Shift+F8`          | Delete for good, even if `F8` uses the Trash (macOS) |
| `F9`                | Settings (see below)                          |
| `F10`               | Quit                                          |
| any text            | Start typing a shell command (see below)      |

Note: `Ctrl+1` … `Ctrl+6` have no classic terminal encoding for every digit, so
`sc` enables the kitty keyboard protocol and xterm's `modifyOtherKeys` on
startup. In terminals supporting either (iTerm2, kitty, Ghostty, WezTerm,
xterm, …) all six combos work; in terminals with neither (e.g. macOS
Terminal.app) only `Ctrl+2` / `Ctrl+4` / `Ctrl+5` / `Ctrl+6` arrive as classic
control codes — `Ctrl+1` sends nothing and `Ctrl+3` is indistinguishable from
`Esc`.

`modifyOtherKeys` is requested at **level 2** specifically so that `Ctrl+3`
works. Level 1 reports only combos that have no legacy encoding: `Ctrl+1` comes
through as an escape sequence, but `Ctrl+3` keeps its legacy byte `0x1B` — the
exact byte the `Esc` key sends, leaving the two impossible to tell apart. Level
2 reports modified keys as escape sequences even when a legacy code exists.

`Ctrl` + letter also works in a layout without Latin letters (`Ctrl+Ы` is `Ctrl+S`
in the Russian one) in terminals with the kitty protocol, which tells `sc` where
the key is on a US keyboard. Latin layouts such as Dvorak keep their own letters.

### Dialogs and text fields

| Key                   | Action                                      |
|-----------------------|---------------------------------------------|
| `Tab` / `Shift+Tab`   | Go to the next / previous control           |
| `←` / `→`             | Move by a letter                            |
| `Ctrl+←` / `Ctrl+→`   | Move by a word                              |
| `Home` / `Ctrl+A`     | Jump to the start                           |
| `End` / `Ctrl+E`      | Jump to the end                             |
| `Backspace`           | Erase the letter before the cursor          |
| `Delete`              | Erase the letter under the cursor           |

The editing keys work in the command prompt and the search bar too.

### Run command

Typing any printable character (except `Space` and `*`, which select, and `/`,
which searches) opens a small prompt (pre-filled with that character) to run a
shell command in the active panel's directory; `Ctrl+C` opens the same prompt
empty, which is the way to type a command starting with `/`. Press Enter to run it. The command is given the
whole terminal, so it can read input and draw freely — this handles anything
that prompts, such as `sudo apt upgrade` or `docker system prune`, as well as
full-screen tools. `sc` suspends while the command runs and waits for Enter
afterwards so you can read the output, then refreshes both panels.

Pasted text goes into the prompt too and waits for Enter, even if it has several
lines (shown with `↵` between them); Enter then runs them all. This needs a
terminal with bracketed paste, which nearly all have.

A few commands are special-cased: `touch` and `mkdir` need no terminal, so
they run in place (no suspend, no extra Enter) and the cursor moves to the
created entry; `cd` would change nothing in a subshell, so instead the active
panel navigates to the directory (`~` is expanded, relative paths resolve
against the panel, variables and patterns work as in the shell, a bare `cd` goes
home and `cd -` returns to the previous directory). `cd dir && make` and the like go
to the shell as a whole and leave the panel where it is; so do `mkdir dir && …`
and `touch file; …`, which get the terminal like any other command.

### File viewer (F3)

`F3` opens the selected file in a read-only, scrollable text view with line
numbers. It only opens files, not directories or symlinks pointing to a
directory. Tabs are expanded and control characters are replaced so
binary files don't corrupt the display. Long lines are cut at the right edge
(marked with `~`) and read with `←` / `→`; `W` wraps them onto further rows
instead. A line longer than 16 KB is shown in pieces, one under another, with the
number only on the first. Bytes that are not valid UTF-8 are shown as Latin-1.

The search looks from the top of the screen to the end of the file; `↑` also finds what is
above. It ignores case, finds `й` and `é` also where they are stored as two characters (as
is usual on macOS), and its label turns red when there is no match. `Enter` or `Esc` closes
it and leaves the match on the screen.

Going to the end of a huge file, or searching it, shows the progress. `Esc` cancels that, and
any other key ends it too and does what it always does, so you can go on typing.

| Key             | Action                                              |
|-----------------|-----------------------------------------------------|
| `↑` / `↓`       | Scroll one line                                     |
| `PgUp` / `PgDn` | Scroll one screenful                                |
| `Home` / `End`  | Jump to the start / end of the file                 |
| `←` / `→`       | Scroll sideways through long lines (when not wrapped) |
| `W`             | Toggle line wrapping                                |
| `/`, `F7`, `Ctrl+S` | Search as you type; `↑` / `↓`: previous / next match |
| `F1`            | Show the file-viewer help                           |
| `F10` / `Esc`   | Close the viewer and return to the panels           |

### Settings (F9)

`F9` opens the settings dialog. `Tab` or `↑` / `↓` move between the rows,
`Space` or `Enter` changes the focused one, and nothing applies until `Save`.

- **Sort entries by** — the order both panels start in; `Ctrl+O` picks another for one
  panel and the current session.
- **Default editor** — what `F4` opens files in. With `Not set`, it is the editor of
  `$VISUAL` or else `$EDITOR`, which may be any command, with arguments too
  (`code --wait`); if neither is set, `F4` asks each time. It also asks when the
  editor is not installed. The editor runs in the directory of the panel.
- **Show hidden files and directories** — entries whose name starts with a dot.
- **Human-readable file sizes** — otherwise in bytes, unless that takes more than 12
  digits; `Ctrl+H` still flips this, for the current session only.
- **Show the column …** — the columns shown at the start; `Ctrl+1` … `Ctrl+6` still
  flip them for the session.
- **Wrap long lines in the file viewer** — how files open; `W` still flips it for
  the file being viewed.
- **F8 moves to the Trash** (macOS only) — instead of deleting; Finder can put the
  entries back. `Shift+F8` still deletes them for good. What cannot go to the Trash, as
  on a disk that has none, stays where it is, and `sc` says why.

They are stored in `$XDG_CONFIG_HOME/swift-commander/config.toml`, or
`~/.config/swift-commander/config.toml` when that variable is not set. The file
is created by the first `Save`; these are the defaults:

```toml
[panels]
show_hidden = true
human_sizes = true
sort_by = "name"
sort_reversed = false

[panels.columns]
permissions = true
owner = true
group = true
size = true
created = false
modified = false

[editor]
default_editor = ""

[viewer]
wrap_lines = false

[deletion]
use_trash = false
```

`sort_by` is `name`, `extension`, `size`, `modified` or `created`. Names go from A to
Z, sizes and dates from the largest and the newest, unless `sort_reversed` is set.
`default_editor` is the editor's command: `vim`, `nano`, `nvim`, `micro`,
`emacs`, `hx`, `mcedit`, `vi`, `joe` or `kak`. `use_trash` means nothing on Linux. Keys left out keep their defaults.
If the file cannot be read or parsed, `sc` says so in the status bar and starts
with the defaults; saving from the dialog then replaces it. Saving rewrites the
whole file, so comments and unknown keys are not kept.

## Build & run

```sh
# build debug version
cargo build
# build debug version and run it
cargo run
```

Or run the compiled binary directly:

```sh
./target/debug/sc
```

For an optimized build:

```sh
cargo build --release
./target/release/sc
```

The release profile already enables LTO and strips symbols.

The app must be run in an interactive terminal (it puts the terminal into raw
mode and uses the alternate screen buffer, restoring everything on exit).

## Tests

```sh
cargo test   # needs zip, unzip and tar
```

## Build a static Linux binary

`musl` targets link statically by default, and `sc` needs no C toolchain
(`libc` is FFI declarations only), so a self-contained binary is one command:

```sh
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
```

Or in Docker, without touching the host toolchain:

```sh
docker run --rm -v "$PWD:/app" -w /app rust:1-alpine cargo build --release
# specify `--platform` if needed:
# docker run --rm -v "$PWD:/app" -w /app --platform linux/amd64 rust:1-alpine cargo build --release
```

## Dependencies

Three direct ones:

- [`libc`](https://crates.io/crates/libc), the rust-lang project's raw POSIX
  bindings. It is needed for `termios` (raw mode), `poll`, `sigaction`
  (SIGWINCH), `chown`, and the `passwd`/`group` databases, none of which the
  standard library exposes.
- [`toml`](https://crates.io/crates/toml), which reads and writes the settings
  file.
- [`serde`](https://crates.io/crates/serde), whose derive macros map that file
  onto the settings struct.

Everything else — the terminal driver, key decoding, layout, archive browsing,
the copy engine — is written by hand.

## License

[MIT](LICENSE)
