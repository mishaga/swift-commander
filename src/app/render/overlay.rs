//! Building blocks of the modal dialogs: the box itself and the rows they share,
//! plus the scrolling of lists, which the panels share too.

use crate::terminal::move_cursor;
use crate::utils::{style, text};

/// The dialogs' error row: the message in bold, or a blank line when there is
/// none. Either way exactly `inner_w` visible columns.
pub(super) fn error_line(error: Option<&str>, inner_w: usize) -> String {
    match error {
        Some(error) => format!(
            "{}{}{}",
            style::BOLD,
            text::fit(&format!(" ! {error}"), inner_w),
            style::RESET
        ),
        None => text::spaces(inner_w),
    }
}

/// Draw a titled, centred box whose `body` lines are already exactly
/// `width - 2` visible columns wide (they may contain styling escapes).
pub(super) fn box_overlay(
    title: &str,
    body: &[String],
    width: usize,
    rows: usize,
    cols: usize,
) -> String {
    let inner_w = width.saturating_sub(2);
    let box_h = body.len() + 2;
    let top = rows.saturating_sub(box_h) / 2 + 1;
    let left = cols.saturating_sub(width) / 2 + 1;

    let mut out = style::RESET.to_string();
    out.push_str(&move_cursor(top, left));
    out.push_str(style::BOLD);
    out.push('┌');
    out.push_str(&title_dashes(title, inner_w));
    out.push('┐');
    out.push_str(style::RESET);
    for (i, line) in body.iter().enumerate() {
        out.push_str(&move_cursor(top + 1 + i, left));
        out.push_str(style::BOLD);
        out.push('│');
        out.push_str(style::RESET);
        out.push_str(line);
        out.push_str(style::BOLD);
        out.push('│');
        out.push_str(style::RESET);
    }
    out.push_str(&move_cursor(top + 1 + body.len(), left));
    out.push_str(style::BOLD);
    out.push('└');
    out.push_str(&"─".repeat(inner_w));
    out.push('┘');
    out.push_str(style::RESET);
    out
}

fn title_dashes(title: &str, inner_w: usize) -> String {
    let label = format!(" {title} ");
    let label_w = text::width(&label);
    if label_w >= inner_w {
        return "─".repeat(inner_w);
    }
    format!("{label}{}", "─".repeat(inner_w - label_w))
}

/// A centred row of `[ label ]` buttons, the one at `focused` reversed (pass -1
/// for none). Result is exactly `inner_w` visible columns.
pub(super) fn button_row(labels: &[&str], focused: i32, inner_w: usize) -> String {
    const GAP: usize = 4;
    let plain_w: usize = labels.iter().map(|l| text::width(l) + 4).sum(); // "[ " + label + " ]"
    let total_w = plain_w + GAP * labels.len().saturating_sub(1);
    let left_pad = inner_w.saturating_sub(total_w) / 2;
    let right_pad = inner_w.saturating_sub(left_pad + total_w);
    let rendered: Vec<String> = labels
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let button = format!("[ {label} ]");
            if i as i32 == focused {
                format!("{}{button}{}", style::REVERSE, style::RESET)
            } else {
                button
            }
        })
        .collect();
    format!(
        "{}{}{}",
        text::spaces(left_pad),
        rendered.join(&text::spaces(GAP)),
        text::spaces(right_pad)
    )
}

pub(super) fn progress_bar(fraction: f64, width: usize) -> String {
    let bar_w = width.saturating_sub(7).max(1); // leave room for "[", "]" and " 100%"
    let filled = ((fraction * bar_w as f64).round() as usize).min(bar_w);
    let bar = format!("[{}{}]", "#".repeat(filled), "-".repeat(bar_w - filled));
    let pct = text::rjust(&format!("{}%", (fraction * 100.0).round() as i64), 4);
    text::fit(&format!("{bar} {pct}"), width)
}

/// The scroll offset for a list of `len` rows, `visible` of which fit, that keeps
/// row `index` in view while moving as little as possible from `offset` — and
/// leaves no room unused below the end, e.g. after the window has grown.
pub(super) fn scrolled_to(offset: usize, index: usize, len: usize, visible: usize) -> usize {
    offset
        .min(len.saturating_sub(visible))
        .max((index + 1).saturating_sub(visible))
        .min(index)
}

#[cfg(test)]
mod tests;
