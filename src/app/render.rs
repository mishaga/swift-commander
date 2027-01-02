//! Everything the app draws. Rendering is full-frame: the panels (or the viewer)
//! repaint every cell, then the open dialog is drawn on top.

mod dialogs;
mod overlay;
mod panel;
mod viewer;

use self::dialogs::*;
use self::panel::{Columns, input_border, render_panel};
use super::{App, NoticeKind};
use crate::terminal::move_cursor;
use crate::utils::{fs_util, style, text};

impl App {
    pub(super) fn render(&mut self) {
        self.term.update_size();
        let rows = self.term.rows;
        let cols = self.term.cols;

        self.too_small = rows < 6 || cols < 30;
        if self.too_small {
            self.term
                .present(&format!("{}Terminal too small", move_cursor(1, 1)));
            return;
        }

        let mut frame = if self.viewer.is_some() {
            self.render_viewer(rows, cols)
        } else {
            self.render_browser(rows, cols)
        };

        // Modal overlays draw on top of the panels.
        if let Some(dialog) = self.copy_dialog.as_ref() {
            frame += &render_copy_dialog(dialog, rows, cols);
        } else if let Some(dialog) = self.conflict_dialog.as_ref() {
            frame += &render_conflict_dialog(dialog, rows, cols);
        } else if let Some(dialog) = self.mkdir_dialog.as_ref() {
            frame += &render_mkdir_dialog(dialog, rows, cols);
        } else if let Some(dialog) = self.delete_dialog.as_ref() {
            frame += &render_delete_dialog(dialog, rows, cols);
        } else if let Some(dialog) = self.info_dialog.as_mut() {
            frame += &render_info_dialog(dialog, rows, cols);
            if let Some(picker) = dialog.picker_mut() {
                frame += &render_list_picker(picker, rows, cols);
            }
        } else if let Some(dialog) = self.make_file_dialog.as_mut() {
            frame += &render_make_file_dialog(dialog, rows, cols);
            if let Some(picker) = dialog.picker_mut() {
                frame += &render_list_picker(picker, rows, cols);
            }
        } else if let Some(dialog) = self.editor_dialog.as_ref() {
            frame += &render_editor_dialog(dialog, rows, cols);
        } else if let Some(dialog) = self.link_dialog.as_ref() {
            frame += &render_link_dialog(dialog, rows, cols);
        } else if let Some(dialog) = self.settings_dialog.as_mut() {
            frame += &render_settings_dialog(dialog, rows, cols);
            if let Some(picker) = dialog.picker.as_mut() {
                frame += &render_list_picker(picker, rows, cols);
            }
        } else if let Some(picker) = self.sort_picker.as_mut() {
            frame += &render_list_picker(picker, rows, cols);
        } else if let Some(dialog) = self.main_help_dialog.as_mut() {
            frame += &render_help_dialog(dialog, rows, cols);
        } else if let Some(dialog) = self.viewer_help_dialog.as_mut() {
            frame += &render_help_dialog(dialog, rows, cols);
        } else if let Some(task) = self.task.as_ref()
            && let Some(job) = task.job(self.viewer.as_ref())
        {
            frame += &render_progress(&job.progress(), rows, cols);
        }

        self.term.present(&frame);
    }

    fn render_browser(&mut self, rows: usize, cols: usize) -> String {
        let panel_top = 1;
        let panel_height = rows - 1; // rows above the status bar
        let left_width = cols / 2;
        let right_width = cols - left_width;
        let columns = Columns {
            shown: self.columns,
            human_sizes: self.human_sizes,
        };
        let active_is_left = self.active_is_left;

        let (mut left_lines, left_rows) = render_panel(
            &mut self.left,
            left_width,
            panel_height,
            active_is_left,
            columns,
        );
        let (mut right_lines, right_rows) = render_panel(
            &mut self.right,
            right_width,
            panel_height,
            !active_is_left,
            columns,
        );
        self.content_rows = if active_is_left {
            left_rows
        } else {
            right_rows
        };

        // An inline prompt (the search bar or the command prompt) replaces the
        // active panel's bottom border while open. At most one is open at a time.
        let active_width = if active_is_left {
            left_width
        } else {
            right_width
        };
        let inner_width = active_width.saturating_sub(2).max(1);
        let prompt = if let Some(field) = self.search_field.as_ref() {
            Some(input_border(
                " Search: ",
                field,
                inner_width,
                !self.search_matched,
            ))
        } else {
            self.command_dialog
                .as_ref()
                .map(|dialog| input_border(" Command: ", &dialog.field, inner_width, false))
        };
        if let Some(bar) = prompt {
            let lines = if active_is_left {
                &mut left_lines
            } else {
                &mut right_lines
            };
            if let Some(last) = lines.last_mut() {
                *last = bar;
            }
        }

        let mut frame = String::new();
        for r in 0..panel_height {
            let l = left_lines.get(r).map(String::as_str).unwrap_or("");
            let rr = right_lines.get(r).map(String::as_str).unwrap_or("");
            frame.push_str(&move_cursor(panel_top + r, 1));
            frame.push_str(l);
            // A terminal may disagree about the width of a rare character; this
            // keeps the harm inside the panel that has it.
            frame.push_str(&move_cursor(panel_top + r, left_width + 1));
            frame.push_str(rr);
        }

        frame.push_str(&move_cursor(rows, 1));
        frame.push_str(&self.status_bar(cols));
        frame
    }

    fn status_bar(&self, width: usize) -> String {
        const HINT: &str = " F1 Help  F10 Quit ";
        let info = if let Some((notice, _)) = self.notice.as_ref() {
            format!(" {notice}")
        } else {
            match self.active().selected_item() {
                // A ZIP does not tell where its links lead.
                Some(item) => item.link_target.as_deref().map_or(String::new(), |target| {
                    format!(" → {}", fs_util::to_string(target))
                }),
                None => String::new(),
            }
        };
        let avail = width.saturating_sub(text::width(HINT));
        let content = format!("{}{HINT}", text::fit(&info, avail));
        // A notice tints the whole bar to match its severity; under reverse the
        // colour shows as the bar's background, which reads as success / alert.
        let colour = self
            .notice
            .as_ref()
            .map(|(_, kind)| notice_colour(*kind))
            .unwrap_or("");
        format!(
            "{}{colour}{}{}",
            style::REVERSE,
            text::fit(&content, width),
            style::RESET
        )
    }
}

fn notice_colour(kind: NoticeKind) -> &'static str {
    match kind {
        NoticeKind::Success => style::GREEN,
        NoticeKind::Warning => style::AMBER,
        NoticeKind::Error => style::RED,
    }
}
