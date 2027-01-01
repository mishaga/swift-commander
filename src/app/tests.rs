//! Pure helpers and layout rules. What the app does with keys is covered by the
//! end-to-end tests, which run the real binary in a pseudo-terminal.

use super::*;
use crate::test_support::{TempDir, visible};

fn words(command: &str) -> Vec<String> {
    shell_words(command)
}

#[test]
fn shell_words_honours_quotes_and_escapes() {
    assert_eq!(words("touch  a\tb "), ["touch", "a", "b"]);
    assert_eq!(
        words("touch \"my file\" 'x y'"),
        ["touch", "my file", "x y"]
    );
    assert_eq!(words(r"a\ b 'c\d' "), ["a b", r"c\d"]);
    assert!(words("   ").is_empty());
}

#[test]
fn create_target_is_the_last_plain_argument() {
    for (command, target) in [
        ("touch a", Some("a")),
        ("mkdir -m 700 dir", Some("dir")),
        ("mkdir -p", None),
        ("rm a", None),
        ("mkdir a && make", None),
        ("touch \"$(date)\"", None),
        ("", None),
    ] {
        assert_eq!(create_target(command).as_deref(), target, "{command}");
    }
}

#[test]
fn selectable_name_is_what_the_panel_would_list() {
    for (target, name) in [
        ("a", "a"),
        ("./a/b/c", "a"),
        ("../x", "x"),
        ("/no-such/y", "y"),
    ] {
        assert_eq!(selectable_name(target), name);
    }
}

#[test]
fn ownership_change_is_applied_or_explained() {
    let dir = TempDir::new();
    let file = dir.file("a", "");
    let group = system_accounts::current_group();
    assert_eq!(change_ownership(None, None, &file), None);
    assert_eq!(change_ownership(Some("sc-no-such-user"), None, &file), None);
    assert_eq!(change_ownership(None, group.as_deref(), &file), None);
    assert_eq!(
        change_ownership(None, group.as_deref(), &dir.join("none")).as_deref(),
        Some("Owner/group not changed: No such file or directory")
    );
}

#[test]
fn highlight_keeps_the_width() {
    let line = highlighted_line("0123456789", 6, 2, 2);
    assert_eq!(line, "01\x1b[7m23\x1b[0m4~");
    assert_eq!(highlighted_line("0123456789", 6, 8, 2), "01234~"); // off screen
}

#[test]
fn borders_survive_any_width() {
    for width in 1..40 {
        let top = border_top("/some/long/path/to/show", width);
        assert_eq!(text::width(&top), width + 2);
        let field = TextField::new("query");
        for alert in [true, false] {
            let bar = input_border(" Search: ", &field, width, alert);
            assert_eq!(text::width(&visible(&bar)), width + 2);
        }
        assert_eq!(text::width(&title_dashes("Title", width)), width);
    }
}

#[test]
fn progress_bar_fills_up() {
    assert_eq!(progress_bar(0.0, 17), "[----------]   0%");
    assert_eq!(progress_bar(0.5, 17), "[#####-----]  50%");
    assert_eq!(progress_bar(1.0, 17), "[##########] 100%");
}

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

#[test]
fn handlers_ignore_keys_when_their_dialog_is_closed() {
    let mut app = App::new();
    app.notice = None;
    app.handle_copy_dialog(Key::Enter);
    app.handle_mkdir_dialog(Key::Enter);
    app.handle_delete_dialog(Key::Enter);
    app.handle_info_dialog(Key::Enter);
    app.handle_make_file_dialog(Key::Enter);
    app.handle_link_dialog(Key::Enter);
    app.handle_editor_dialog(Key::Enter);
    app.handle_settings_dialog(Key::Enter);
    app.handle_command_dialog(Key::Enter);
    app.handle_main_help_dialog(Key::Enter);
    app.handle_viewer_help_dialog(Key::Enter);
    app.handle_viewer_search(Key::Enter);
    app.handle_viewer(Key::Enter);
    app.handle_search(Key::Enter);
    app.start_viewer_search();
    app.perform_viewer_search(Direction::Next, "x");
    app.perform_extract(&[]);
    app.finish_copy();
    assert!(app.notice.is_none() && app.viewer_search_dialog.is_none());
    assert_eq!(app.render_viewer(24, 80), "");
}

#[test]
fn commands_do_nothing_in_an_empty_panel() {
    let mut app = App::new();
    app.notice = None;
    app.left.items.clear();
    app.right.items.clear();
    for key in [
        Key::Function(2),
        Key::Function(3),
        Key::Function(4),
        Key::Function(5),
        Key::Function(6),
        Key::Function(8),
        Key::Ctrl('l'),
        Key::Enter,
    ] {
        app.handle(key);
        assert!(app.notice.is_none(), "{key:?}");
    }
    app.open_editor(0);
    assert!(app.copy_dialog.is_none() && app.delete_dialog.is_none());
    assert!(app.info_dialog.is_none() && app.link_dialog.is_none());
    assert!(app.editor_dialog.is_none() && app.viewer.is_none());
}

#[test]
fn only_a_plain_command_has_no_operators() {
    for command in [
        "cd a",
        "cd 'a & b'",
        r"cd a\;b",
        "cd \"(x)\"",
        "cd $HOME",
        "cd '$(x)'",
    ] {
        assert!(!has_operators(command), "{command}");
    }
    for command in [
        "cd a && b",
        "cd a;b",
        "cd a | b",
        "cd `x`",
        "(cd a)",
        "cd 'a'>b",
        "cd \"$(x)\"",
    ] {
        assert!(has_operators(command), "{command}");
    }
}
