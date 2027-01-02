//! One file panel: its borders, column header and file rows, plus the inline
//! prompt that replaces the bottom border while it is open.

use super::overlay::scrolled_to;
use crate::dialogs::text_field::TextField;
use crate::file_item::FileItem;
use crate::panel::Panel;
use crate::settings::ColumnSettings;
use crate::utils::{byte_size, date_format, style, text};

/// Columns a size gets at most.
const MAX_SIZE_WIDTH: usize = 12;

/// Which optional columns a panel row shows, and whether sizes are compacted.
/// Passed to the panel renderer so it needs nothing else from `App`.
#[derive(Clone, Copy)]
pub(super) struct Columns {
    pub shown: ColumnSettings,
    pub human_sizes: bool,
}

/// Widths of the variable columns, measured once per panel per frame.
struct RowWidths {
    owner: usize,
    group: usize,
    size: usize,
    created: usize,
    modified: usize,
    inner: usize,
}

/// Render one panel into `height` lines, each exactly `width` columns wide.
/// Returns the lines and the number of file rows shown (which the caller uses to
/// keep Page Up / Page Down in sync).
pub(super) fn render_panel(
    panel: &mut Panel,
    width: usize,
    height: usize,
    active: bool,
    columns: Columns,
) -> (Vec<String>, usize) {
    let inner_width = width.saturating_sub(2).max(1);
    let inner_height = height.saturating_sub(2).max(1);
    let file_rows = inner_height.saturating_sub(1).max(1); // one row is the column header

    // Keep the cursor visible by adjusting the scroll offset.
    panel.scroll_offset = scrolled_to(
        panel.scroll_offset,
        panel.selected_index,
        panel.items.len(),
        file_rows,
    );

    let size_text = |bytes| size_text(bytes, columns.human_sizes);

    // Column widths adapt to the content (capped so the name still fits); the
    // date columns are a fixed width (timestamps and their headers fit).
    let widths = RowWidths {
        owner: panel
            .items
            .iter()
            .map(|i| text::width(&i.owner))
            .max()
            .unwrap_or(5)
            .clamp(5, 10),
        group: panel
            .items
            .iter()
            .map(|i| text::width(&i.group))
            .max()
            .unwrap_or(5)
            .clamp(5, 10),
        size: panel
            .items
            .iter()
            .map(|i| text::width(&size_text(i.size)))
            .max()
            .unwrap_or(4)
            .clamp(4, MAX_SIZE_WIDTH),
        created: "Created".len().max(date_format::WIDTH),
        modified: "Modified".len().max(date_format::WIDTH),
        inner: inner_width,
    };

    let mut lines: Vec<String> = Vec::with_capacity(height);

    // Top border, with the path embedded as a title.
    lines.push(style_border(
        &border_top(&panel.display_path(), inner_width),
        active,
    ));

    // Column header.
    let header = compose_row(
        "T",
        "Permission",
        "Owner",
        "Group",
        "Size",
        "Created",
        "Modified",
        "Name",
        &widths,
        columns,
    );
    lines.push(format!("│{}{header}{}│", style::BOLD, style::RESET));

    // File rows.
    for row in 0..file_rows {
        let index = panel.scroll_offset + row;
        match panel.items.get(index) {
            Some(item) => {
                let modified = if item.modified_day_only {
                    date_format::day(item.modified)
                } else {
                    date_format::compact(item.modified)
                };
                let content = compose_row(
                    item.indicator(),
                    &item.permissions(),
                    &item.owner,
                    &item.group,
                    &size_text(item.size),
                    &date_format::compact(item.created),
                    &modified,
                    &item.display_name(),
                    &widths,
                    columns,
                );
                // Selection attribute and entry colour stack; on a selected
                // (reversed) row the colour becomes the highlight background.
                let attr = if index == panel.selected_index {
                    if active {
                        style::REVERSE
                    } else {
                        style::UNDERLINE
                    }
                } else {
                    ""
                };
                // A marked entry is yellow, which outranks the kind colour (on
                // the cursor row, reverse turns it into a yellow highlight).
                let colour = if panel.marked.contains(&item.name) {
                    style::AMBER
                } else {
                    colour_for(item)
                };
                let styled = if attr.is_empty() && colour.is_empty() {
                    content
                } else {
                    format!("{attr}{colour}{content}{}", style::RESET)
                };
                lines.push(format!("│{styled}│"));
            }
            None => lines.push(format!("│{}│", text::spaces(inner_width))),
        }
    }

    // Bottom border.
    lines.push(style_border(
        &format!("└{}┘", "─".repeat(inner_width)),
        active,
    ));
    (lines, file_rows)
}

fn border_top(path: &str, inner_width: usize) -> String {
    let label = format!(" {} ", text::fit_tail(path, inner_width.saturating_sub(4)));
    let label_w = text::width(&label);
    if inner_width <= label_w + 1 {
        return format!("┌{}┐", "─".repeat(inner_width));
    }
    format!("┌─{label}{}┐", "─".repeat(inner_width - 1 - label_w))
}

fn style_border(s: &str, active: bool) -> String {
    if active {
        format!("{}{s}{}", style::BOLD, style::RESET)
    } else {
        s.to_string()
    }
}

/// Bottom-border replacement for the active panel while an inline prompt (the
/// search bar or the command prompt) is open: `label` plus the editable strip,
/// sitting on the panel's bottom edge between the corners. The label turns red
/// when `alert` is set (a search query that matched nothing). The result is
/// exactly `inner_width + 2` visible columns (corners included).
pub(super) fn input_border(
    label: &str,
    field: &TextField,
    inner_width: usize,
    alert: bool,
) -> String {
    let label_w = text::width(label);
    if inner_width <= label_w {
        // Too narrow for a field — fall back to a plain (bold) border.
        return style_border(&format!("└{}┘", "─".repeat(inner_width)), true);
    }
    let input = input_strip(label, field, inner_width, alert);
    format!(
        "{}└{}{input}{}┘{}",
        style::BOLD,
        style::RESET,
        style::BOLD,
        style::RESET
    )
}

/// `label` and the editable line after it, exactly `width` columns together, which must
/// be more than the label takes. `alert` turns the label red.
pub(super) fn input_strip(label: &str, field: &TextField, width: usize, alert: bool) -> String {
    // The strip is fitted/styled by TextField (underlined cells read as the
    // "______" input line); the label is sized first, then coloured.
    let colour = if alert { style::RED } else { style::BOLD };
    let strip = field.render(width - text::width(label), true);
    format!("{colour}{label}{}{strip}", style::RESET)
}

/// Foreground colour for an entry, or "" for the terminal's default: blue for a
/// symlink (red when broken), purple for an archive, green for an executable.
fn colour_for(item: &FileItem) -> &'static str {
    if item.is_symlink {
        return if item.link_broken {
            style::RED
        } else {
            style::BLUE
        };
    }
    if item.is_archive() {
        return style::PURPLE;
    }
    if item.is_executable() {
        return style::GREEN;
    }
    ""
}

/// Build one columnar row (indicator · permissions · owner · group · size ·
/// created · modified · name) and clamp it to exactly `widths.inner` display
/// columns. The Permission, Owner, Group, Size, Created and Modified columns are
/// each dropped when their toggle is off.
#[allow(clippy::too_many_arguments)]
fn compose_row(
    indicator: &str,
    perms: &str,
    owner: &str,
    group: &str,
    size: &str,
    created: &str,
    modified: &str,
    name: &str,
    widths: &RowWidths,
    columns: Columns,
) -> String {
    let mut raw = format!("{indicator} ");
    if columns.shown.permissions {
        raw.push_str(perms);
        raw.push(' ');
    }
    if columns.shown.owner {
        raw.push_str(&text::pad(owner, widths.owner));
        raw.push(' ');
    }
    if columns.shown.group {
        raw.push_str(&text::pad(group, widths.group));
        raw.push(' ');
    }
    if columns.shown.size {
        raw.push_str(&text::rjust(size, widths.size));
        raw.push(' ');
    }
    if columns.shown.created {
        raw.push_str(&text::pad(created, widths.created));
        raw.push(' ');
    }
    if columns.shown.modified {
        raw.push_str(&text::pad(modified, widths.modified));
        raw.push(' ');
    }
    raw.push_str(name);
    text::fit(&raw, widths.inner)
}

/// The size column shows raw bytes, or compact human-readable values when the Ctrl+H
/// toggle is on. A number too long for the column is compact in any case: cut, it
/// would look like a smaller one.
fn size_text(bytes: Option<u64>, human: bool) -> String {
    let Some(bytes) = bytes else {
        return "?".to_string();
    };
    let exact = bytes.to_string();
    if human || exact.len() > MAX_SIZE_WIDTH {
        return byte_size::compact(bytes);
    }
    exact
}

#[cfg(test)]
mod tests;
