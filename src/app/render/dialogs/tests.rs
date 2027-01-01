use super::*;
use crate::dialogs::copy_dialog::{CopyItem, CopyMode};
use crate::dialogs::help_dialogs::MainHelpDialog;
use crate::settings::Settings;
use crate::test_support::{TempDir, visible};

/// Every row of a box must be exactly as wide as the box itself, whatever
/// styling it carries: a wrong count would shear the frame.
fn assert_rectangular(overlay: &str) {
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
    assert!(widths.len() > 2);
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
        name: name.to_string(),
        source: name.to_string(),
        is_dir: true,
    };
    for (rows, cols) in [(6, 30), (24, 80), (60, 200)] {
        for items in [vec![item(name)], vec![item(name), item("b")]] {
            let mut d = CopyDialog::new(items, &dir.path(), CopyMode::Move);
            d.error = Some("a problem".to_string());
            assert_rectangular(&render_copy_dialog(&d, rows, cols));
        }
        for (count, is_dir) in [(1, true), (1, false), (2, true), (2, false)] {
            let targets = vec![(name.to_string(), name.to_string()); count];
            let d = DeleteDialog::new(targets, is_dir);
            assert_rectangular(&render_delete_dialog(&d, rows, cols));
        }
        let d = MkdirDialog::new(&dir.path());
        assert_rectangular(&render_mkdir_dialog(&d, rows, cols));
        let d = InfoDialog::new("/", name, false, 1, None, None, 0o644, "root", "wheel");
        assert_rectangular(&render_info_dialog(&d, rows, cols));
        let d = MakeFileDialog::new("/", "root", "wheel");
        assert_rectangular(&render_make_file_dialog(&d, rows, cols));
        let d = LinkDialog::new("/", name, false, "/");
        assert_rectangular(&render_link_dialog(&d, rows, cols));
        assert_rectangular(&render_editor_dialog(&EditorDialog::new(name), rows, cols));
        let d = SettingsDialog::new(&Settings::default());
        assert_rectangular(&render_settings_dialog(&d, rows, cols));
        let d = ViewerSearchDialog::new("query");
        assert_rectangular(&render_viewer_search_dialog(&d, rows, cols));
        assert_rectangular(&render_help_box(
            "Help",
            MainHelpDialog.entries(),
            rows,
            cols,
        ));
        let job = CopyJob::new(&[], false);
        assert_rectangular(&render_copy_progress(&job, rows, cols));
        let mut p = ListPicker::new("Pick", vec!["x".to_string(); 99], None);
        p.index = 98;
        assert_rectangular(&render_list_picker(&mut p, rows, cols));
        assert!(p.scroll_offset > 0);
        p.index = 0;
        assert_rectangular(&render_list_picker(&mut p, rows, cols));
        assert_eq!(p.scroll_offset, 0);
        let mut empty = ListPicker::new("Pick", Vec::new(), None);
        assert_rectangular(&render_list_picker(&mut empty, rows, cols));
    }
}
