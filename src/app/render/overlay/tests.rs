use super::*;

#[test]
fn progress_bar_fills_up() {
    assert_eq!(progress_bar(0.0, 17), "[----------]   0%");
    assert_eq!(progress_bar(0.5, 17), "[#####-----]  50%");
    assert_eq!(progress_bar(1.0, 17), "[##########] 100%");
}

#[test]
fn title_survives_any_width() {
    for width in 1..40 {
        assert_eq!(text::width(&title_dashes("Title", width)), width);
    }
}

#[test]
fn list_scrolls_only_as_far_as_needed() {
    for (offset, index, len, visible, expected) in [
        (0, 5, 20, 10, 0),
        (0, 12, 20, 10, 3),   // down to the cursor
        (8, 5, 20, 10, 5),    // up to it
        (15, 19, 20, 10, 10), // the window has grown
        (15, 19, 20, 30, 0),
        (4, 0, 0, 10, 0),
    ] {
        assert_eq!(scrolled_to(offset, index, len, visible), expected);
    }
}
