use super::*;

fn matches(mask: &str, name: &str) -> bool {
    Mask::new(mask).unwrap().matches(name)
}

#[test]
fn whole_names_are_matched() {
    for (mask, name) in [
        ("*", "anything"),
        ("*.jpg", "a.jpg"),
        ("*.jpg", ".jpg"),
        ("*.jpg", "a.jpg.jpg"),
        ("a*b*c", "a-b-b-c"),
        ("a**", "a"),
        ("?.txt", "я.txt"),
        ("plain", "plain"),
        ("a[1].*", "a[1].txt"),
        ("*?", "a"),
    ] {
        assert!(matches(mask, name), "{mask} {name}");
    }
    for (mask, name) in [
        ("*.jpg", "a.jpg.txt"),
        ("*.jpg", "ajpg"),
        ("?.txt", ".txt"),
        ("?.txt", "ab.txt"),
        ("plain", "plainer"),
        ("plain", "plai"),
        ("a[1].*", "a1.txt"),
        ("a*b*c", "a-c-b"),
    ] {
        assert!(!matches(mask, name), "{mask} {name}");
    }
}

#[test]
fn case_and_the_form_of_letters_do_not_matter() {
    assert!(matches("*.JPG", "a.jpg") && matches("*.jpg", "a.JPG"));
    assert!(matches("*й.txt", "мои\u{306}.txt"));
    assert!(matches("мо?.txt", "мои\u{306}.txt")); // one letter, though two characters
}

#[test]
fn any_of_several_masks_will_do() {
    for name in ["a.jpg", "b.png"] {
        assert!(matches("*.jpg; *.png;", name));
    }
    assert!(!matches("*.jpg; *.png;", "c.gif"));
    for empty in ["", "  ", " ; ;"] {
        assert!(Mask::new(empty).is_none());
    }
}

#[test]
fn many_stars_are_not_slow() {
    assert!(!matches(&format!("{}b", "*a".repeat(60)), &"a".repeat(250)));
}
