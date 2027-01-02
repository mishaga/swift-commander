use super::*;
use crate::dialogs::copy_dialog::{CopyItem, CopyMode, CopyRequest};
use crate::dialogs::copy_job::CopyJob;
use crate::dialogs::info_dialog::InfoKind;
use crate::dialogs::job::Job;
use crate::settings::Settings;
use crate::terminal::Key;
use crate::test_support::{TempDir, visible};

/// Every row of a box must be exactly as wide as the box itself, whatever
/// styling it carries: a wrong count would shear the frame. And the box has to fit
/// on the screen.
fn assert_fits(overlay: &str, rows: usize, cols: usize) {
    let (screen_rows, screen_cols) = (rows, cols);
    let rows: Vec<String> = overlay
        .split("\x1b[")
        .map(|part| format!("\x1b[{part}"))
        .skip(1)
        .fold(Vec::new(), |mut rows, part| {
            let is_move = part
                .find(|c: char| c.is_ascii_alphabetic())
                .map(|i| &part[i..=i]);
            if is_move == Some("H") {
                rows.push(String::new());
            }
            if let Some(row) = rows.last_mut() {
                row.push_str(&part);
            }
            rows
        });
    let widths: Vec<usize> = rows.iter().map(|r| text::width(&visible(r))).collect();
    assert!(widths.len() > 2 && widths.len() <= screen_rows);
    assert!(widths[0] <= screen_cols, "{widths:?}");
    assert!(
        widths.iter().all(|w| *w == widths[0]),
        "{widths:?}\n{overlay}"
    );
}

#[test]
fn dialogs_are_rectangular_at_any_size() {
    let name = "a-rather-long-file-name-that-does-not-fit-anywhere-in-the-dialog.txt";
    let dir = TempDir::new();
    let item = |name: &str| CopyItem {
        name: name.into(),
        source: name.into(),
        is_dir: true,
    };
    for (rows, cols) in [(6, 30), (10, 36), (24, 80), (60, 200)] {
        for items in [vec![item(name)], vec![item(name), item("b")]] {
            let mut d = CopyDialog::new(items, dir.path(), CopyMode::Move);
            d.error = Some("a problem".to_string());
            assert_fits(&render_copy_dialog(&d, rows, cols), rows, cols);
        }
        for names in [vec![name], vec![name, "b"]] {
            let request = |name: &&str| CopyRequest {
                source: dir.file(&format!("from/{name}"), "").into(),
                dest: dir.dir(&format!("to/{name}")).into(),
                is_dir: false,
                replaces: None,
            };
            let requests = names.iter().map(request).collect();
            let mut d = ConflictDialog::new(requests, CopyMode::Move, None);
            d.proceed();
            d.error = Some("a problem".to_string());
            for _ in d.choices() {
                let overlay = render_conflict_dialog(&d, rows, cols);
                assert_fits(&overlay, rows, cols);
                assert!(overlay.contains(style::REVERSE), "the focus is out of view");
                d.handle(Key::Down);
            }
        }
        for (count, is_dir) in [(1, true), (1, false), (2, true), (2, false)] {
            let targets = vec![(name.into(), name.into()); count];
            for to_trash in [false, true] {
                let d = DeleteDialog::new(targets.clone(), is_dir, to_trash);
                assert_fits(&render_delete_dialog(&d, rows, cols), rows, cols);
            }
        }
        let mut d = MaskDialog::new(name, true);
        d.error = Some("a problem".to_string());
        for _ in 0..5 {
            let overlay = render_mask_dialog(&d, rows, cols);
            assert_fits(&overlay, rows, cols);
            assert_eq!(overlay.matches(style::REVERSE).count(), 1, "{:?}", d.focus);
            d.handle(Key::Tab);
        }
        let d = MkdirDialog::new(dir.path());
        assert_fits(&render_mkdir_dialog(&d, rows, cols), rows, cols);
        let d = InfoDialog::new(
            "/",
            name,
            InfoKind::Directory, // the longest title
            Some(1),
            None,
            None,
            0o644,
            "a-long-owner-name",
            "a-long-group-name",
        );
        assert_fits(&render_info_dialog(&d, rows, cols), rows, cols);
        let d = MakeFileDialog::new("/", "a-long-owner-name", "a-long-group-name");
        assert_fits(&render_make_file_dialog(&d, rows, cols), rows, cols);
        let d = LinkDialog::new("/", name, false, "/");
        assert_fits(&render_link_dialog(&d, rows, cols), rows, cols);
        assert_fits(
            &render_editor_dialog(&EditorDialog::new(name), rows, cols),
            rows,
            cols,
        );
        let d = SettingsDialog::new(&Settings::default());
        assert_fits(&render_settings_dialog(&d, rows, cols), rows, cols);
        for mut d in [HelpDialog::main(), HelpDialog::viewer()] {
            assert_fits(&render_help_dialog(&mut d, rows, cols), rows, cols);
        }
        let job = CopyJob::new(Vec::new(), false);
        assert_fits(&render_progress(&job.progress(), rows, cols), rows, cols);
        let mut p = ListPicker::new("Pick", vec!["x".to_string(); 99], None);
        p.index = 98;
        assert_fits(&render_list_picker(&mut p, rows, cols), rows, cols);
        assert!(p.scroll_offset > 0);
        p.index = 0;
        assert_fits(&render_list_picker(&mut p, rows, cols), rows, cols);
        assert_eq!(p.scroll_offset, 0);
        let mut empty = ListPicker::new("Pick", Vec::new(), None);
        assert_fits(&render_list_picker(&mut empty, rows, cols), rows, cols);
    }
}

#[test]
fn long_help_scrolls() {
    let mut d = HelpDialog::main();
    let last = d.entries[d.entries.len() - 1].1;
    let first = d.entries[0].1;
    let top = visible(&render_help_dialog(&mut d, 24, 80));
    assert!(top.contains(first) && top.contains("[ OK ]") && !top.contains(last));
    assert!(top.contains(&format!("1-20 of {}", d.entries.len())));

    d.handle(Key::End);
    let bottom = visible(&render_help_dialog(&mut d, 24, 80));
    assert!(bottom.contains(last) && bottom.contains("[ OK ]") && !bottom.contains(first));

    // All of it fits now, so there is nowhere to scroll.
    let all = visible(&render_help_dialog(&mut d, 60, 80));
    assert!(all.contains(first) && all.contains(last) && !all.contains("scroll"));
}

#[test]
fn focused_row_is_shown_on_a_low_screen() {
    let mut d = SettingsDialog::new(&Settings::default());
    for row in [
        "Sort entries by",
        "Default editor",
        "Show hidden",
        "Human",
        "Permission",
    ] {
        let shown = visible(&render_settings_dialog(&d, 8, 80));
        assert!(shown.contains(row), "{row}");
        d.handle(Key::Down);
    }
}
