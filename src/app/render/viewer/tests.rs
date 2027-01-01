use super::*;

#[test]
fn highlight_keeps_the_width() {
    let line = highlighted_line("0123456789", 6, 2, 2);
    assert_eq!(line, "01\x1b[7m23\x1b[0m4~");
    assert_eq!(highlighted_line("0123456789", 6, 8, 2), "01234~"); // off screen
}
