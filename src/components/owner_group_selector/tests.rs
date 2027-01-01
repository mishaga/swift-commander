use super::*;
use crate::test_support::lock_accounts;

#[test]
fn nothing_is_changed_at_first() {
    let mut selector = OwnerGroupSelector::new("root", "wheel");
    assert_eq!(selector.changed_owner(), None);
    assert_eq!(selector.changed_group(), None);
    assert!(!selector.handle_picker_key(Key::Enter));
}

#[test]
fn chosen_owner_and_group_are_reported_as_changes() {
    let _accounts = lock_accounts();
    let mut selector = OwnerGroupSelector::new("sc-nobody", "sc-nogroup");

    selector.choose_owner();
    assert_eq!(selector.picker.as_ref().unwrap().title, "Select user");
    assert!(selector.handle_picker_key(Key::Down));
    assert!(selector.handle_picker_key(Key::Enter));
    assert!(selector.picker.is_none());
    assert_eq!(
        selector.changed_owner(),
        Some(system_accounts::users()[1].clone())
    );
    assert_eq!(selector.changed_group(), None);

    selector.choose_group();
    assert_eq!(selector.picker.as_ref().unwrap().title, "Select group");
    assert!(selector.handle_picker_key(Key::Enter));
    assert_eq!(
        selector.changed_group(),
        Some(system_accounts::groups()[0].clone())
    );
}

#[test]
fn chooser_opens_on_the_current_value_and_escape_keeps_it() {
    let _accounts = lock_accounts();
    let mut selector = OwnerGroupSelector::new("root", "wheel");
    selector.choose_owner();
    let picker = selector.picker.as_ref().unwrap();
    assert_eq!(picker.items[picker.index], "root");
    assert!(selector.handle_picker_key(Key::Escape));
    assert!(selector.picker.is_none());
    assert_eq!(selector.changed_owner(), None);
}
