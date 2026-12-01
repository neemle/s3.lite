//! Unit tests of the userinfo text: the username alone and the username with a password, each escaped for the
//! userinfo component.

use super::Userinfo;

#[test]
fn a_userinfo_prints_its_name_and_maybe_its_password() {
    assert_eq!(Userinfo { username: "u".to_string(), password: None }.to_string(), "u");
    assert_eq!(Userinfo { username: "u".to_string(), password: Some("p q".to_string()) }.to_string(), "u:p%20q");
    assert_eq!(Userinfo { username: "a/b".to_string(), password: Some(":".to_string()) }.to_string(), "a%2Fb:%3A");
    assert_eq!(Userinfo { username: "u@x".to_string(), password: Some("a,b".to_string()) }.to_string(), "u%40x:a,b");
    assert_eq!(Userinfo::default().to_string(), "");
}

#[test]
fn a_userinfo_is_a_plain_value() {
    let user = Userinfo { username: "u".to_string(), password: None };
    assert_eq!(user.clone(), user);
    assert_ne!(user, Userinfo { username: "u".to_string(), password: Some(String::new()) });
    assert!(format!("{user:?}").contains("username"));
    assert_eq!(std::collections::HashSet::from([user.clone(), user.clone()]).len(), 1);
}
