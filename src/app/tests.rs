//! Pure helpers and layout rules. What the app does with keys is covered by the
//! end-to-end tests, which run the real binary in a pseudo-terminal.

use super::*;
use crate::test_support::TempDir;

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
    let file = Path::new(&file);
    let group = system_accounts::current_group();
    assert_eq!(change_ownership(None, None, file), None);
    assert_eq!(change_ownership(Some("sc-no-such-user"), None, file), None);
    assert_eq!(change_ownership(None, group.as_deref(), file), None);
    assert_eq!(
        change_ownership(None, group.as_deref(), Path::new(&dir.join("none"))).as_deref(),
        Some("Owner/group not changed: No such file or directory")
    );
}

#[test]
fn handlers_ignore_keys_when_their_dialog_is_closed() {
    let mut app = App::new();
    app.notice = None;
    app.handle_copy_dialog(Key::Enter);
    app.handle_conflict_dialog(Key::Enter);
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
    app.perform_extract(Vec::new());
    app.handle_sort_picker(Key::Enter);
    app.handle_mask_dialog(Key::Enter);
    app.work();
    app.finish_task();
    assert!(app.notice.is_none() && app.viewer_search_field.is_none());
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
        "cd a\nmake",
    ] {
        assert!(has_operators(command), "{command}");
    }
}

#[test]
fn paste_goes_only_where_text_is_typed() {
    let mut app = App::new();
    assert_eq!(app.paste_target(), PasteTarget::Command);
    app.paste("\r\n"); // nothing but a line break
    assert!(app.command_dialog.is_none());

    app.search_field = Some(TextField::new(""));
    assert_eq!(app.paste_target(), PasteTarget::Field);
    app.search_field = None;

    app.viewer_search_field = Some(TextField::new(""));
    assert_eq!(app.paste_target(), PasteTarget::Field);
    app.viewer_search_field = None;

    app.settings_dialog = Some(SettingsDialog::new(&Settings::default()));
    assert_eq!(app.paste_target(), PasteTarget::Nothing);
    app.settings_dialog = None;

    app.mask_dialog = Some(MaskDialog::new("", false));
    assert_eq!(app.paste_target(), PasteTarget::Field);
    app.handle(Key::Tab);
    assert_eq!(app.paste_target(), PasteTarget::Nothing);
    app.mask_dialog = None;

    app.delete_dialog = Some(DeleteDialog::new(Vec::new(), false, false));
    app.paste("x\n");
    assert!(app.delete_dialog.is_some() && app.command_dialog.is_none());
    app.delete_dialog = None;

    let mut dialog = MkdirDialog::new("/");
    dialog.error = Some("a problem".to_string());
    app.mkdir_dialog = Some(dialog);
    app.paste("a\r\nb\n");
    let dialog = app.mkdir_dialog.as_mut().unwrap();
    assert_eq!(
        (dialog.name().to_str(), &dialog.error),
        (Some("a b"), &None)
    );
    dialog.focus = MkdirFocus::Create;
    assert_eq!(app.paste_target(), PasteTarget::Nothing);
}

#[test]
fn nothing_but_quitting_works_on_a_screen_too_small() {
    let mut app = App::new();
    app.too_small = true;
    app.handle(Key::Char('x'));
    app.handle(Key::Function(8));
    assert!(app.command_dialog.is_none() && app.delete_dialog.is_none() && app.running);
    app.handle(Key::Function(10));
    assert!(!app.running);
}

#[test]
fn rename_explains_its_failure() {
    let dir = TempDir::new();
    let (a, b) = (dir.file("a", ""), dir.file("b", ""));
    let (a, b) = (Path::new(&a), Path::new(&b));
    assert_eq!(rename(a, b), Err("File exists".to_string()));
    assert_eq!(rename(a, &b.with_file_name("c")), Ok(()));
}
