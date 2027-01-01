use super::*;
use crate::test_support::lock_accounts;

const NO_SUCH_ID: u32 = 3_999_999_999;

#[test]
fn listings_are_sorted_and_contain_root() {
    let _accounts = lock_accounts();
    let users = users();
    assert!(users.contains(&"root".to_string()));
    assert!(users.is_sorted());
    let groups = groups();
    assert!(groups.contains(&group_for_gid(0).unwrap()));
    assert!(groups.is_sorted());
}

#[test]
fn names_resolve_to_ids_and_back() {
    let _accounts = lock_accounts();
    assert_eq!(uid_for_user("root"), Some(0));
    assert_eq!(user_for_uid(0).as_deref(), Some("root"));
    assert_eq!(gid_for_group(&group_for_gid(0).unwrap()), Some(0));
}

#[test]
fn unknown_accounts_resolve_to_nothing() {
    let _accounts = lock_accounts();
    assert_eq!(uid_for_user("sc-no-such-user"), None);
    assert_eq!(gid_for_group("sc-no-such-group"), None);
    assert_eq!(uid_for_user("nul\0"), None);
    assert_eq!(gid_for_group("nul\0"), None);
    assert_eq!(user_for_uid(NO_SUCH_ID), None);
    assert_eq!(group_for_gid(NO_SUCH_ID), None);
}

#[test]
fn current_account_is_the_effective_one() {
    let _accounts = lock_accounts();
    assert_eq!(current_user(), user_for_uid(unsafe { libc::geteuid() }));
    assert_eq!(current_group(), group_for_gid(unsafe { libc::getegid() }));
}
