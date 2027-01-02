//! The modal dialogs, drawn on top of the panels or the viewer. Free functions
//! rather than methods: the overlay chain in `render` needs `&mut` on one dialog
//! while reading other parts of `App`.

use std::fs::Metadata;

use super::overlay::{
    box_overlay, button_row, dialog_width, error_line, progress_bar, scrolled_to,
};
use crate::components::owner_group_selector::OwnerGroupSelector;
use crate::components::permissions_editor::PermissionsEditor;
use crate::dialogs::conflict_dialog::{ConflictChoice, ConflictDialog};
use crate::dialogs::copy_dialog::{CopyDialog, CopyFocus};
use crate::dialogs::delete_dialog::{DeleteDialog, DeleteFocus};
use crate::dialogs::editor_dialog::{self, EditorDialog, EditorFocus};
use crate::dialogs::help_dialogs::HelpDialog;
use crate::dialogs::info_dialog::{InfoDialog, InfoFocus};
use crate::dialogs::job::Progress;
use crate::dialogs::link_dialog::{LinkDialog, LinkFocus, LinkKind};
use crate::dialogs::list_picker::ListPicker;
use crate::dialogs::make_file_dialog::{MakeFileDialog, MakeFileFocus};
use crate::dialogs::mask_dialog::{MaskDialog, MaskFocus};
use crate::dialogs::mkdir_dialog::{MkdirDialog, MkdirFocus};
use crate::dialogs::settings_dialog::{SettingsDialog, SettingsFocus};
use crate::utils::{byte_size, date_format, fs_util, paths, style, text, trash};

pub(super) fn render_copy_dialog(d: &CopyDialog, rows: usize, cols: usize) -> String {
    let width = dialog_width(cols, 6, 44, 64);
    let inner_w = width - 2;

    let mut body: Vec<String> = Vec::new();
    if d.is_multi() {
        body.push(text::fit(
            &format!(" {} {} items", d.verb(), d.items.len()),
            inner_w,
        ));
    } else {
        let item = &d.items[0];
        let what = if item.is_dir { "directory" } else { "file" };
        body.push(text::fit(
            &format!(
                " {} {what} \"{}\"",
                d.verb(),
                fs_util::to_string(&item.name)
            ),
            inner_w,
        ));
    }
    body.push(text::fit_tail(
        &format!(" to {}", fs_util::to_string(&d.dest_dir)),
        inner_w,
    ));
    body.push(text::spaces(inner_w));
    // The name field only exists for a single entry — a marked set keeps its
    // own names.
    if !d.is_multi() {
        body.push(format!(
            " {} ",
            d.field.render(inner_w - 2, d.focus == CopyFocus::Field)
        ));
        body.push(text::spaces(inner_w));
    }
    body.push(error_line(d.error.as_deref(), inner_w));
    let focused = match d.focus {
        CopyFocus::Cancel => 0,
        CopyFocus::Copy => 1,
        CopyFocus::Field => -1,
    };
    body.push(button_row(&["Cancel", d.verb()], focused, inner_w));

    box_overlay(d.verb(), &body, width, rows, cols)
}

/// What to do about a name that is taken: both entries, and a row for each choice, the
/// focused one reversed (in the row with the name field, its caret is).
pub(super) fn render_conflict_dialog(d: &ConflictDialog, rows: usize, cols: usize) -> String {
    const RENAME: &str = "   Rename to ";
    let width = dialog_width(cols, 6, 44, 64);
    let inner_w = width - 2;
    let Some(conflict) = d.current() else {
        return String::new();
    };

    let dest = &conflict.request.dest;
    let name = fs_util::to_string(paths::last_component(dest));
    let place = fs_util::to_string(paths::deleting_last_component(dest));
    let mut body = vec![
        text::fit(&format!(" \"{name}\" already exists"), inner_w),
        text::fit_tail(&format!(" in {place}"), inner_w),
        text::spaces(inner_w),
        text::fit(
            &format!(" There: {}", description(&conflict.existing)),
            inner_w,
        ),
    ];
    if let Some(original) = &conflict.original {
        let line = format!(" New:   {}", description(original));
        body.push(text::fit(&line, inner_w));
    }
    if !conflict.can_replace {
        body.push(text::fit(" It cannot replace itself.", inner_w));
    } else if conflict.existing.is_dir() {
        body.push(text::fit(" Replacing removes all its contents.", inner_w));
    }
    body.push(error_line(d.error.as_deref(), inner_w));

    let count = d.pending_count();
    for choice in d.choices() {
        let is_focused = choice == d.focus;
        let label = match choice {
            ConflictChoice::Rename => {
                let field_w = inner_w.saturating_sub(text::width(RENAME) + 1);
                body.push(format!("{RENAME}{} ", d.field.render(field_w, is_focused)));
                continue;
            }
            ConflictChoice::Skip => "Skip".to_string(),
            ConflictChoice::Replace => "Replace".to_string(),
            ConflictChoice::SkipAll => format!("Skip all {count}"),
            ConflictChoice::ReplaceAll => match d.replaceable() {
                (all, 0) => format!("Replace all {all}"),
                (all, directories) => format!("Replace all {all} (directories: {directories})"),
            },
            ConflictChoice::RenameAll => format!("Rename all {count}"),
            ConflictChoice::Cancel => "Cancel".to_string(),
        };
        let row = text::fit(&format!("   {label}"), inner_w);
        body.push(if is_focused {
            format!("{}{row}{}", style::REVERSE, style::RESET)
        } else {
            row
        });
    }

    box_overlay(d.mode.verb(), &body, width, rows, cols)
}

/// An entry in a few words, to be compared with another one.
fn description(meta: &Metadata) -> String {
    let modified = date_format::compact(meta.modified().ok());
    if meta.is_dir() {
        format!("directory, {modified}")
    } else if meta.is_symlink() {
        format!("symlink, {modified}")
    } else {
        format!("{}, {modified}", byte_size::human(meta.len()))
    }
}

/// A help modal: a `key  description` table sized to its widest row, with a
/// single `[ OK ]` button. A table that does not fit scrolls, and the line under
/// it tells which part is shown.
pub(super) fn render_help_dialog(d: &mut HelpDialog, rows: usize, cols: usize) -> String {
    const CHROME: usize = 4; // the borders, the line under the table, the button
    let len = d.entries.len();
    let key_w = d
        .entries
        .iter()
        .map(|(k, _)| text::width(k))
        .max()
        .unwrap_or(0);
    let max_row = d
        .entries
        .iter()
        .map(|(_, d)| 1 + key_w + 2 + text::width(d))
        .max()
        .unwrap_or(20);
    let width = (max_row + 3).max(44).min(cols.saturating_sub(4));
    let inner_w = width.saturating_sub(2);

    let visible = len.min(rows.saturating_sub(CHROME).max(1));
    d.visible_rows = visible;
    d.scroll_offset = d.scroll_offset.min(len - visible);

    let first = d.scroll_offset;
    let mut body: Vec<String> = Vec::new();
    for (key, description) in &d.entries[first..first + visible] {
        body.push(text::fit(
            &format!(" {}  {description}", text::pad(key, key_w)),
            inner_w,
        ));
    }
    body.push(if visible < len {
        let shown = format!(" {}-{} of {len}, ↑ ↓ scroll", first + 1, first + visible);
        text::fit(&shown, inner_w)
    } else {
        text::spaces(inner_w)
    });
    body.push(button_row(&["OK"], 0, inner_w));

    box_overlay(d.title, &body, width, rows, cols)
}

pub(super) fn render_mkdir_dialog(d: &MkdirDialog, rows: usize, cols: usize) -> String {
    let width = dialog_width(cols, 6, 44, 64);
    let inner_w = width - 2;

    let mut body: Vec<String> = Vec::new();
    body.push(text::fit(" New directory in:", inner_w));
    body.push(text::fit_tail(
        &format!(" {}", fs_util::to_string(&d.parent_dir)),
        inner_w,
    ));
    body.push(text::spaces(inner_w));
    body.push(format!(
        " {} ",
        d.field.render(inner_w - 2, d.focus == MkdirFocus::Field)
    ));
    body.push(text::spaces(inner_w));
    body.push(error_line(d.error.as_deref(), inner_w));
    let focused = match d.focus {
        MkdirFocus::Cancel => 0,
        MkdirFocus::Create => 1,
        MkdirFocus::Field => -1,
    };
    body.push(button_row(&["Cancel", "Create"], focused, inner_w));

    box_overlay("New Directory", &body, width, rows, cols)
}

pub(super) fn render_mask_dialog(d: &MaskDialog, rows: usize, cols: usize) -> String {
    let width = dialog_width(cols, 6, 44, 64);
    let inner_w = width - 2;

    let mut body: Vec<String> = Vec::new();
    body.push(text::fit(" Names like (* any text, ? a letter):", inner_w));
    body.push(format!(
        " {} ",
        d.field.render(inner_w - 2, d.focus == MaskFocus::Field)
    ));
    body.push(text::spaces(inner_w));
    let check = if d.directories { 'x' } else { ' ' };
    let row = text::fit(&format!(" [{check}] Directories too"), inner_w);
    body.push(if d.focus == MaskFocus::Directories {
        format!("{}{row}{}", style::REVERSE, style::RESET)
    } else {
        row
    });
    body.push(error_line(d.error.as_deref(), inner_w));
    let focused = match d.focus {
        MaskFocus::Cancel => 0,
        MaskFocus::Select => 1,
        MaskFocus::Deselect => 2,
        MaskFocus::Field | MaskFocus::Directories => -1,
    };
    const BUTTONS: [&str; 3] = ["Cancel", "Select", "Deselect"];
    if inner_w >= 32 {
        body.push(button_row(&BUTTONS, focused, inner_w));
    } else {
        // On the narrowest screens the three do not fit side by side.
        body.push(button_row(&BUTTONS[..1], focused, inner_w));
        body.push(button_row(&BUTTONS[1..], focused - 1, inner_w));
    }

    box_overlay("Select by Mask", &body, width, rows, cols)
}

pub(super) fn render_delete_dialog(d: &DeleteDialog, rows: usize, cols: usize) -> String {
    let width = dialog_width(cols, 6, 44, 64);
    let inner_w = width - 2;
    let multi = d.targets.len() > 1;
    let (title, verb, place) = if d.to_trash {
        ("Move to the Trash", "Move", " to the Trash")
    } else {
        ("Delete", "Delete", "")
    };

    let mut body: Vec<String> = Vec::new();
    if multi {
        body.push(text::fit(
            &format!(" {verb} {} items{place}", d.targets.len()),
            inner_w,
        ));
    } else {
        let what = if d.is_directory { "directory" } else { "file" };
        body.push(text::fit(&format!(" {verb} {what}{place}:"), inner_w));
        body.push(text::fit_tail(
            &format!("   {}", fs_util::to_string(&d.targets[0].0)),
            inner_w,
        ));
    }
    body.push(text::spaces(inner_w));
    let warning = match (multi, d.is_directory) {
        _ if d.to_trash => " Finder can put back what is in the Trash.",
        (true, true) => " This removes them and all their contents.",
        (false, true) => " This removes it and all its contents.",
        (_, false) => " This cannot be undone.",
    };
    body.push(text::fit(warning, inner_w));
    body.push(text::spaces(inner_w));
    let focused = if d.focus == DeleteFocus::Cancel { 0 } else { 1 };
    body.push(button_row(&["Cancel", verb], focused, inner_w));

    box_overlay(title, &body, width, rows, cols)
}

pub(super) fn render_info_dialog(d: &InfoDialog, rows: usize, cols: usize) -> String {
    let width = dialog_width(cols, 6, 48, 72);
    let inner_w = width - 2;
    const LABEL_W: usize = 8; // widest label: "Modified"

    let label = |t: &str| format!(" {} ", text::pad(t, LABEL_W));

    let mut body: Vec<String> = Vec::new();

    // Containing directory (path may be long, so keep its tail).
    body.push(text::fit_tail(
        &format!("{}{}", label("Dir"), fs_util::to_string(&d.directory)),
        inner_w,
    ));

    // Name — editable text field, padded to the full inner width.
    let name_prefix = label("Name");
    let field_w = inner_w.saturating_sub(text::width(&name_prefix) + 1).max(1);
    body.push(format!(
        "{name_prefix}{} ",
        d.field.render(field_w, d.focus == InfoFocus::Name)
    ));

    // Owner and group — each a selectable segment; Space opens a chooser.
    body.push(owner_group_line(
        &d.owner_group,
        &label("Owner"),
        d.focus == InfoFocus::Owner,
        d.focus == InfoFocus::Group,
        inner_w,
    ));

    // Permissions — editable rwx strip plus the octal value. Space toggles the
    // bit under the caret.
    body.push(perms_line(
        &d.perms,
        &label("Mode"),
        d.focus == InfoFocus::Perms,
        inner_w,
    ));

    // Size, then the creation / modification timestamps ("-" when unknown, as the size
    // of a directory F3 has not counted).
    let size = d.size.map_or("-".to_string(), |size| {
        format!("{size} bytes ({})", byte_size::human(size))
    });
    body.push(text::fit(&format!("{}{size}", label("Size")), inner_w));
    body.push(text::fit(
        &format!("{}{}", label("Created"), date_format::compact(d.created)),
        inner_w,
    ));
    body.push(text::fit(
        &format!("{}{}", label("Modified"), date_format::compact(d.modified)),
        inner_w,
    ));

    body.push(text::spaces(inner_w));
    body.push(error_line(d.error.as_deref(), inner_w));
    let focused = match d.focus {
        InfoFocus::Cancel => 0,
        InfoFocus::Save => 1,
        _ => -1,
    };
    body.push(button_row(&["Cancel", "Save"], focused, inner_w));

    box_overlay(d.kind.title(), &body, width, rows, cols)
}

pub(super) fn render_make_file_dialog(d: &MakeFileDialog, rows: usize, cols: usize) -> String {
    let width = dialog_width(cols, 6, 48, 72);
    let inner_w = width - 2;
    const LABEL_W: usize = 5; // "Dir", "Name", "Owner", "Mode"

    let label = |t: &str| format!(" {} ", text::pad(t, LABEL_W));

    let mut body: Vec<String> = Vec::new();

    // Containing directory (path may be long, so keep its tail).
    body.push(text::fit_tail(
        &format!("{}{}", label("Dir"), fs_util::to_string(&d.parent_dir)),
        inner_w,
    ));

    // Name — editable text field, padded to the full inner width.
    let name_prefix = label("Name");
    let field_w = inner_w.saturating_sub(text::width(&name_prefix) + 1).max(1);
    body.push(format!(
        "{name_prefix}{} ",
        d.field.render(field_w, d.focus == MakeFileFocus::Name)
    ));

    // Owner and group — each a selectable segment; Space opens a chooser.
    body.push(owner_group_line(
        &d.owner_group,
        &label("Owner"),
        d.focus == MakeFileFocus::Owner,
        d.focus == MakeFileFocus::Group,
        inner_w,
    ));

    // Permissions — editable rwx strip plus the octal value.
    body.push(perms_line(
        &d.perms,
        &label("Mode"),
        d.focus == MakeFileFocus::Perms,
        inner_w,
    ));

    body.push(text::spaces(inner_w));
    body.push(error_line(d.error.as_deref(), inner_w));
    let focused = match d.focus {
        MakeFileFocus::Cancel => 0,
        MakeFileFocus::Create => 1,
        _ => -1,
    };
    body.push(button_row(&["Cancel", "Create"], focused, inner_w));

    box_overlay("New File", &body, width, rows, cols)
}

/// The Ctrl+L link dialog: what is linked and where, the name field, the
/// `Symlink` / `Hard link` radio row, and `[ Cancel ]` / `[ Create ]`.
pub(super) fn render_link_dialog(d: &LinkDialog, rows: usize, cols: usize) -> String {
    let width = dialog_width(cols, 6, 48, 72);
    let inner_w = width - 2;
    const LABEL_W: usize = 4; // "Name", "Type"

    let label = |t: &str| format!(" {} ", text::pad(t, LABEL_W));

    let mut body: Vec<String> = Vec::new();
    body.push(text::fit(
        &format!(" Link to \"{}\"", fs_util::to_string(&d.source_name)),
        inner_w,
    ));
    body.push(text::fit_tail(
        &format!(" in {}", fs_util::to_string(&d.dest_dir)),
        inner_w,
    ));
    body.push(text::spaces(inner_w));

    // Name — editable text field, padded to the full inner width.
    let name_prefix = label("Name");
    let field_w = inner_w.saturating_sub(text::width(&name_prefix) + 1).max(1);
    body.push(format!(
        "{name_prefix}{} ",
        d.field.render(field_w, d.focus == LinkFocus::Name)
    ));

    // Link type — a radio pair drawn as checkboxes; the chosen option is reversed while the row
    // has focus. Styling wraps already-sized text, so the line is padded by
    // hand to `inner_w` visible columns.
    let options = [LinkKind::Symlink, LinkKind::Hard].map(|kind| {
        let mark = if kind == d.kind { 'x' } else { ' ' };
        (kind, format!("[{mark}] {}", kind.label()))
    });
    let options_w: usize = options.iter().map(|(_, option)| text::width(option)).sum();
    let (mut type_prefix, mut gap) = (label("Type"), 3);
    if text::width(&type_prefix) + options_w + gap > inner_w {
        (type_prefix, gap) = (" ".to_string(), 1); // a narrow screen
    }
    let mut line = type_prefix.clone();
    let mut visible = text::width(&type_prefix);
    for (i, (kind, option)) in options.into_iter().enumerate() {
        if i > 0 {
            line.push_str(&text::spaces(gap));
            visible += gap;
        }
        visible += text::width(&option);
        if kind == d.kind && d.focus == LinkFocus::Kind {
            line.push_str(&format!("{}{option}{}", style::REVERSE, style::RESET));
        } else {
            line.push_str(&option);
        }
    }
    line.push_str(&text::spaces(inner_w.saturating_sub(visible)));
    body.push(line);

    body.push(text::spaces(inner_w));
    body.push(error_line(d.error.as_deref(), inner_w));
    let focused = match d.focus {
        LinkFocus::Cancel => 0,
        LinkFocus::Create => 1,
        _ => -1,
    };
    body.push(button_row(&["Cancel", "Create"], focused, inner_w));

    box_overlay("Link", &body, width, rows, cols)
}

pub(super) fn render_editor_dialog(d: &EditorDialog, rows: usize, cols: usize) -> String {
    let width = dialog_width(cols, 6, 44, 64);
    let inner_w = width - 2;

    let mut body: Vec<String> = Vec::new();
    body.push(text::fit(" Open in editor:", inner_w));
    body.push(text::fit_tail(&format!("   {}", d.file_name), inner_w));
    body.push(text::spaces(inner_w));

    // The editor list: the current row is reversed while the list has focus,
    // underlined when focus has moved to the buttons (so the choice stays
    // visible). Each row is fitted first, then styling wraps the sized text.
    for (i, editor) in editor_dialog::EDITORS.iter().enumerate() {
        let row = text::fit(&format!("   {}", editor.label), inner_w);
        if i == d.index {
            let attr = if d.focus == EditorFocus::List {
                style::REVERSE
            } else {
                style::UNDERLINE
            };
            body.push(format!("{attr}{row}{}", style::RESET));
        } else {
            body.push(row);
        }
    }

    body.push(text::spaces(inner_w));
    let focused = match d.focus {
        EditorFocus::Cancel => 0,
        EditorFocus::Edit => 1,
        EditorFocus::List => -1,
    };
    body.push(button_row(&["Cancel", "Edit"], focused, inner_w));

    box_overlay("Edit file", &body, width, rows, cols)
}

/// The F9 settings dialog: one row per setting, the focused one reversed, and
/// `[ Cancel ]` / `[ Save ]`.
pub(super) fn render_settings_dialog(d: &SettingsDialog, rows: usize, cols: usize) -> String {
    let width = dialog_width(cols, 6, 44, 64);
    let inner_w = width - 2;

    let checkbox = |on: bool, label: &str| format!(" [{}] {label}", if on { 'x' } else { ' ' });
    let settings = &d.settings;
    let settings_rows = [
        (
            SettingsFocus::SortBy,
            format!(" Sort entries by: {}", settings.panels.sorting().label()),
        ),
        (
            SettingsFocus::Editor,
            format!(" Default editor: {}", d.editor_label()),
        ),
        (
            SettingsFocus::ShowHidden,
            checkbox(
                settings.panels.show_hidden,
                "Show hidden files and directories",
            ),
        ),
        (
            SettingsFocus::HumanSizes,
            checkbox(settings.panels.human_sizes, "Human-readable file sizes"),
        ),
    ];
    let mut columns = settings.panels.columns;
    let column_rows = columns
        .switches()
        .into_iter()
        .enumerate()
        .map(|(index, (title, shown))| {
            let label = format!("Show the column {title}");
            (SettingsFocus::Column(index), checkbox(*shown, &label))
        });
    let viewer_rows = [(
        SettingsFocus::WrapLines,
        checkbox(
            settings.viewer.wrap_lines,
            "Wrap long lines in the file viewer",
        ),
    )];
    let deletion_rows = trash::IS_AVAILABLE.then(|| {
        (
            SettingsFocus::UseTrash,
            checkbox(settings.deletion.use_trash, "F8 moves to the Trash"),
        )
    });

    let mut body: Vec<String> = vec![text::spaces(inner_w)];
    for (focus, row) in settings_rows
        .into_iter()
        .chain(column_rows)
        .chain(viewer_rows)
        .chain(deletion_rows)
    {
        // A blank line sets each group of settings apart from the one above.
        if matches!(
            focus,
            SettingsFocus::ShowHidden
                | SettingsFocus::Column(0)
                | SettingsFocus::WrapLines
                | SettingsFocus::UseTrash
        ) {
            body.push(text::spaces(inner_w));
        }
        let row = text::fit(&row, inner_w);
        body.push(if focus == d.focus {
            format!("{}{row}{}", style::REVERSE, style::RESET)
        } else {
            row
        });
    }
    body.push(text::spaces(inner_w));
    body.push(error_line(d.error.as_deref(), inner_w));
    let focused = match d.focus {
        SettingsFocus::Cancel => 0,
        SettingsFocus::Save => 1,
        _ => -1,
    };
    body.push(button_row(&["Cancel", "Save"], focused, inner_w));

    box_overlay("Settings", &body, width, rows, cols)
}

/// One `owner : group` line, each side a focusable segment (reversed when
/// focused, underlined otherwise). `label` is the already-padded prefix and is
/// counted in the width math; the segments carry styling, so the line is padded
/// by hand to `inner_w` visible columns.
fn owner_group_line(
    sel: &OwnerGroupSelector,
    label: &str,
    owner_focused: bool,
    group_focused: bool,
    inner_w: usize,
) -> String {
    let segment = |s: &str, focused: bool| {
        format!(
            "{}{s}{}",
            if focused {
                style::REVERSE
            } else {
                style::UNDERLINE
            },
            style::RESET
        )
    };
    // Long names share what room there is; one leaves the other what it can spare.
    let room = inner_w.saturating_sub(text::width(label) + 3);
    let (owner_w, group_w) = (text::width(&sel.owner), text::width(&sel.group));
    let owner_w = owner_w.min((room / 2).max(room.saturating_sub(group_w)));
    let group_w = group_w.min(room - owner_w);
    let line = format!(
        "{label}{} : {}",
        segment(&text::fit(&sel.owner, owner_w), owner_focused),
        segment(&text::fit(&sel.group, group_w), group_focused)
    );
    let visible = text::width(label) + owner_w + 3 + group_w;
    format!("{line}{}", text::spaces(inner_w.saturating_sub(visible)))
}

/// One permissions line: the `rwxrwxrwx` strip plus the octal value. The strip
/// carries styling, so the line is padded by hand to `inner_w` columns.
fn perms_line(ed: &PermissionsEditor, label: &str, focused: bool, inner_w: usize) -> String {
    let tail = format!("  {}", ed.octal());
    let visible = text::width(label) + 9 + text::width(&tail);
    format!(
        "{label}{}{tail}{}",
        ed.render(focused),
        text::spaces(inner_w.saturating_sub(visible))
    )
}

pub(super) fn render_list_picker(p: &mut ListPicker, rows: usize, cols: usize) -> String {
    let width = dialog_width(cols, 10, 28, 44);
    let inner_w = width - 2;
    let visible = p.items.len().max(1).min(rows.saturating_sub(6).max(3));
    p.visible_rows = visible;

    // Keep the highlighted row in view.
    p.scroll_offset = scrolled_to(p.scroll_offset, p.index, p.items.len(), visible);

    let mut body: Vec<String> = Vec::new();
    for r in 0..visible {
        let idx = p.scroll_offset + r;
        match p.items.get(idx) {
            Some(item) => {
                let row = text::fit(&format!(" {item}"), inner_w);
                if idx == p.index {
                    body.push(format!("{}{row}{}", style::REVERSE, style::RESET));
                } else {
                    body.push(row);
                }
            }
            None => body.push(text::spaces(inner_w)),
        }
    }
    let title = p.title.clone();
    box_overlay(&title, &body, width, rows, cols)
}

/// A long operation in progress: what it is at, how far it got, and how to stop
/// it. Without a known total the bar is left out.
pub(super) fn render_progress(p: &Progress, rows: usize, cols: usize) -> String {
    let width = dialog_width(cols, 6, 44, 64);
    let inner_w = width - 2;

    let body = [
        text::fit_tail(&format!(" {}", p.name), inner_w),
        text::spaces(inner_w),
        match p.fraction {
            Some(fraction) => format!(" {} ", progress_bar(fraction, inner_w - 2)),
            None => text::spaces(inner_w),
        },
        text::fit(&format!(" {}", p.detail), inner_w),
        text::spaces(inner_w),
        if p.can_cancel {
            button_row(&["Cancel"], 0, inner_w)
        } else {
            text::spaces(inner_w)
        },
    ];

    box_overlay(p.title, &body, width, rows, cols)
}

#[cfg(test)]
mod tests;
