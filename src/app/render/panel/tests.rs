use super::*;
use crate::test_support::visible;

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
    }
}

#[test]
fn size_is_never_cut() {
    for (bytes, human, shown) in [
        (None, false, "?"),
        (Some(1_500_000), false, "1500000"),
        (Some(1_500_000), true, "1.4M"),
        (Some(999_999_999_999), false, "999999999999"),
        (Some(1_500_000_000_001), false, "1.4T"),
    ] {
        assert_eq!(size_text(bytes, human), shown);
    }
    assert!(size_text(Some(u64::MAX), false).len() <= MAX_SIZE_WIDTH);
}
