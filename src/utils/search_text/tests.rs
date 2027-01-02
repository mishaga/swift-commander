use super::*;

#[test]
fn both_forms_of_a_letter_are_the_same() {
    for (one, other) in [
        ("й", "и\u{306}"),
        ("Ё", "е\u{308}"),
        ("Ї", "І\u{308}"),
        ("É", "e\u{301}"),
        ("ộ", "O\u{323}\u{302}"), // two marks
        ("ά", "Α\u{301}"),
        ("README", "readme"),
    ] {
        assert_eq!(folded(one), folded(other), "{one}");
    }
    for (one, other) in [("и", "й"), ("е", "ё"), ("e", "é")] {
        assert_ne!(folded(one), folded(other));
    }
}

#[test]
fn places_are_those_in_the_text() {
    // A mark without a letter to go onto, and one that makes no letter with it.
    let text = "\u{306}и\u{306}а\u{301}б";
    let expected = [('\u{306}', 0), ('й', 1), ('а', 3), ('\u{301}', 4), ('б', 5)];
    assert_eq!(places(text), expected);
    assert!(places("").is_empty());
}

#[test]
fn table_has_pairs_only() {
    for (mark, pairs) in COMPOSED {
        assert_eq!(pairs.chars().count() % 2, 0, "{mark:?}");
    }
}
