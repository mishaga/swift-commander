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
