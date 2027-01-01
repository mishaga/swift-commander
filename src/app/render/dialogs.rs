//! The modal dialogs, drawn on top of the panels or the viewer. Free functions
//! rather than methods: the overlay chain in `render` needs `&mut` on one dialog
//! while reading other parts of `App`.

use super::overlay::{box_overlay, button_row, error_line, progress_bar, scrolled_to};
use crate::components::owner_group_selector::OwnerGroupSelector;
use crate::components::permissions_editor::PermissionsEditor;
use crate::dialogs::copy_dialog::{CopyDialog, CopyFocus};
use crate::dialogs::copy_job::CopyJob;
use crate::dialogs::delete_dialog::{DeleteDialog, DeleteFocus};
use crate::dialogs::editor_dialog::{self, EditorDialog, EditorFocus};
use crate::dialogs::info_dialog::{InfoDialog, InfoFocus};
use crate::dialogs::link_dialog::{LinkDialog, LinkFocus, LinkKind};
use crate::dialogs::list_picker::ListPicker;
use crate::dialogs::make_file_dialog::{MakeFileDialog, MakeFileFocus};
use crate::dialogs::mkdir_dialog::{MkdirDialog, MkdirFocus};
use crate::dialogs::settings_dialog::{SettingsDialog, SettingsFocus};
use crate::dialogs::viewer_search_dialog::{SearchFocus, ViewerSearchDialog};
use crate::utils::{byte_size, date_format, style, text};

pub(super) fn render_copy_dialog(d: &CopyDialog, rows: usize, cols: usize) -> String {
    let width = cols.saturating_sub(6).clamp(44, 64);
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
            &format!(" {} {what} \"{}\"", d.verb(), item.name),
            inner_w,
        ));
    }
    body.push(text::fit_tail(&format!(" to {}", d.dest_dir), inner_w));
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

/// Shared body for the help modals: a `key  description` table sized to its
/// widest row, with a single `[ OK ]` button. Used by the browser (F1) and the
/// file viewer (F1) help dialogs.
pub(super) fn render_help_box(
    title: &str,
    entries: &[(&str, &str)],
    rows: usize,
    cols: usize,
) -> String {
    let key_w = entries
        .iter()
        .map(|(k, _)| text::width(k))
        .max()
        .unwrap_or(0);
    let max_row = entries
        .iter()
        .map(|(_, d)| 1 + key_w + 2 + text::width(d))
        .max()
        .unwrap_or(20);
    let width = (max_row + 3).max(44).min(cols.saturating_sub(4));
    let inner_w = width.saturating_sub(2);

    let mut body: Vec<String> = Vec::new();
    for (key, description) in entries {
        body.push(text::fit(
            &format!(" {}  {description}", text::pad(key, key_w)),
            inner_w,
        ));
    }
    body.push(text::spaces(inner_w));
    body.push(button_row(&["OK"], 0, inner_w));

    box_overlay(title, &body, width, rows, cols)
}

pub(super) fn render_mkdir_dialog(d: &MkdirDialog, rows: usize, cols: usize) -> String {
    let width = cols.saturating_sub(6).clamp(44, 64);
    let inner_w = width - 2;

    let mut body: Vec<String> = Vec::new();
    body.push(text::fit(" New directory in:", inner_w));
    body.push(text::fit_tail(&format!(" {}", d.parent_dir), inner_w));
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

pub(super) fn render_delete_dialog(d: &DeleteDialog, rows: usize, cols: usize) -> String {
    let width = cols.saturating_sub(6).clamp(44, 64);
    let inner_w = width - 2;
    let multi = d.targets.len() > 1;

    let mut body: Vec<String> = Vec::new();
    if multi {
        body.push(text::fit(
            &format!(" Delete {} items", d.targets.len()),
            inner_w,
        ));
    } else {
        let what = if d.is_directory { "directory" } else { "file" };
        body.push(text::fit(&format!(" Delete {what}:"), inner_w));
        body.push(text::fit_tail(&format!("   {}", d.targets[0].0), inner_w));
    }
    body.push(text::spaces(inner_w));
    let warning = match (multi, d.is_directory) {
        (true, true) => " This removes them and all their contents.",
        (false, true) => " This removes it and all its contents.",
        (_, false) => " This cannot be undone.",
    };
    body.push(text::fit(warning, inner_w));
    body.push(text::spaces(inner_w));
    let focused = if d.focus == DeleteFocus::Cancel { 0 } else { 1 };
    body.push(button_row(&["Cancel", "Delete"], focused, inner_w));

    box_overlay("Delete", &body, width, rows, cols)
}

pub(super) fn render_info_dialog(d: &InfoDialog, rows: usize, cols: usize) -> String {
    let width = cols.saturating_sub(6).clamp(48, 72);
    let inner_w = width - 2;
    const LABEL_W: usize = 8; // widest label: "Modified"

    let label = |t: &str| format!(" {} ", text::pad(t, LABEL_W));

    let mut body: Vec<String> = Vec::new();

    // Containing directory (path may be long, so keep its tail).
    body.push(text::fit_tail(
        &format!("{}{}", label("Dir"), d.directory),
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

    // Size, then the creation / modification timestamps ("-" when unknown).
    body.push(text::fit(
        &format!(
            "{}{} bytes ({})",
            label("Size"),
            d.size,
            byte_size::human(d.size)
        ),
        inner_w,
    ));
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

    box_overlay("File info", &body, width, rows, cols)
}

pub(super) fn render_make_file_dialog(d: &MakeFileDialog, rows: usize, cols: usize) -> String {
    let width = cols.saturating_sub(6).clamp(48, 72);
    let inner_w = width - 2;
    const LABEL_W: usize = 5; // "Dir", "Name", "Owner", "Mode"

    let label = |t: &str| format!(" {} ", text::pad(t, LABEL_W));

    let mut body: Vec<String> = Vec::new();

    // Containing directory (path may be long, so keep its tail).
    body.push(text::fit_tail(
        &format!("{}{}", label("Dir"), d.parent_dir),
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
    let width = cols.saturating_sub(6).clamp(48, 72);
    let inner_w = width - 2;
    const LABEL_W: usize = 4; // "Name", "Type"

    let label = |t: &str| format!(" {} ", text::pad(t, LABEL_W));

    let mut body: Vec<String> = Vec::new();
    body.push(text::fit(
        &format!(" Link to \"{}\"", d.source_name),
        inner_w,
    ));
    body.push(text::fit_tail(&format!(" in {}", d.dest_dir), inner_w));
    body.push(text::spaces(inner_w));

    // Name — editable text field, padded to the full inner width.
    let name_prefix = label("Name");
    let field_w = inner_w.saturating_sub(text::width(&name_prefix) + 1).max(1);
    body.push(format!(
        "{name_prefix}{} ",
        d.field.render(field_w, d.focus == LinkFocus::Name)
    ));

    // Link type — a radio pair; the chosen option is reversed while the row
    // has focus. Styling wraps already-sized text, so the line is padded by
    // hand to `inner_w` visible columns.
    let type_prefix = label("Type");
    let mut line = type_prefix.clone();
    let mut visible = text::width(&type_prefix);
    for (i, kind) in [LinkKind::Symlink, LinkKind::Hard].into_iter().enumerate() {
        if i > 0 {
            line.push_str("   ");
            visible += 3;
        }
        let option = format!(
            "({}) {}",
            if kind == d.kind { '•' } else { ' ' },
            kind.label()
        );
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
    let width = cols.saturating_sub(6).clamp(44, 64);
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
    let width = cols.saturating_sub(6).clamp(44, 64);
    let inner_w = width - 2;

    let checkbox = |on: bool, label: &str| format!(" [{}] {label}", if on { 'x' } else { ' ' });
    let settings = &d.settings;
    let settings_rows = [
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
        (
            SettingsFocus::WrapLines,
            checkbox(
                settings.viewer.wrap_lines,
                "Wrap long lines in the file viewer",
            ),
        ),
    ];

    let mut body: Vec<String> = vec![text::spaces(inner_w)];
    for (focus, row) in settings_rows {
        // A blank line sets the panel and the viewer settings apart.
        if matches!(focus, SettingsFocus::ShowHidden | SettingsFocus::WrapLines) {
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
    let line = format!(
        "{label}{} : {}",
        segment(&sel.owner, owner_focused),
        segment(&sel.group, group_focused)
    );
    let visible = text::width(label) + text::width(&sel.owner) + 3 + text::width(&sel.group);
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
    let width = cols.saturating_sub(10).clamp(28, 44);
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

pub(super) fn render_copy_progress(j: &CopyJob, rows: usize, cols: usize) -> String {
    let width = cols.saturating_sub(6).clamp(44, 64);
    let inner_w = width - 2;

    let mut body: Vec<String> = Vec::new();
    body.push(text::fit_tail(&format!(" {}", j.current_name), inner_w));
    body.push(text::spaces(inner_w));
    body.push(format!(" {} ", progress_bar(j.fraction(), inner_w - 2)));
    body.push(text::fit(
        &format!(
            " {} of {}",
            byte_size::human(j.copied_bytes),
            byte_size::human(j.total_bytes)
        ),
        inner_w,
    ));
    body.push(text::spaces(inner_w));
    body.push(button_row(&["Cancel"], 0, inner_w));

    box_overlay("Copying", &body, width, rows, cols)
}

/// The file-viewer search modal (F7): an editable line plus `[ Prev ]`,
/// `[ Next ]` and `[ Close ]`. Enter runs Next, Esc closes.
pub(super) fn render_viewer_search_dialog(
    d: &ViewerSearchDialog,
    rows: usize,
    cols: usize,
) -> String {
    let width = cols.saturating_sub(6).clamp(44, 64);
    let inner_w = width - 2;
    const LABEL: &str = " Find: ";

    let mut body: Vec<String> = Vec::new();
    let field_w = inner_w.saturating_sub(text::width(LABEL) + 1).max(1);
    body.push(format!(
        "{LABEL}{} ",
        d.field.render(field_w, d.focus == SearchFocus::Field)
    ));
    body.push(text::spaces(inner_w));
    let focused = match d.focus {
        SearchFocus::Prev => 0,
        SearchFocus::Next => 1,
        SearchFocus::Close => 2,
        SearchFocus::Field => -1,
    };
    body.push(button_row(&["Prev", "Next", "Close"], focused, inner_w));

    box_overlay("Search", &body, width, rows, cols)
}

#[cfg(test)]
mod tests;
