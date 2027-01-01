//! Loading and saving depend on the environment, which threads share, so they
//! are covered by the end-to-end tests, each with an environment of its own.

use super::*;

#[test]
fn missing_keys_get_the_defaults() {
    let settings: Settings = toml::from_str("[panels]\nhuman_sizes = false\nnew = 1").unwrap();
    assert!(settings.panels.show_hidden && !settings.panels.human_sizes);
    assert_eq!(settings.editor.default_editor, "");
    assert!(!settings.viewer.wrap_lines);
}

#[test]
fn settings_survive_a_round_trip() {
    let mut settings = Settings::default();
    settings.panels.show_hidden = false;
    settings.editor.default_editor = "nano".to_string();
    settings.viewer.wrap_lines = true;
    let read: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
    assert!(!read.panels.show_hidden && read.panels.human_sizes && read.viewer.wrap_lines);
    assert_eq!(read.editor.default_editor, "nano");
}

#[test]
fn parse_problem_is_one_line_naming_the_place() {
    let content = "[panels]\nshow_hidden = 5\n";
    let error = toml::from_str::<Settings>(content).err().unwrap();
    let problem = parse_problem(content, &error);
    assert!(problem.starts_with("line 2: "), "{problem}");
    assert!(!problem.contains('\n'));
}

#[test]
fn parse_problem_without_a_place_is_just_the_message() {
    let error = <toml::de::Error as serde::de::Error>::custom("one\ntwo");
    assert_eq!(parse_problem("", &error), "one, two");
}
