//! ID, Effect, Action / AdminAction newtypes, the typed Error and string interning.
use crate::domain::policy::*;
use crate::domain::policy::condition::{get_values_by_key, new_key, KeyName};
use std::collections::HashMap;

#[test]
fn intern_returns_one_allocation_per_distinct_string() {
    let test_intern = intern("types-intern-a");
    let interned_again = intern(&String::from("types-intern-a"));
    assert_eq!(test_intern, "types-intern-a");
    assert!(std::ptr::eq(test_intern.as_ptr(), interned_again.as_ptr()), "equal strings must share the leaked allocation");
    let interned_other = intern("types-intern-c");
    assert!(!std::ptr::eq(test_intern.as_ptr(), interned_other.as_ptr()));
}

#[test]
fn errorf_is_a_typed_policy_error() {
    let test_errorf = errorf("something is wrong");
    assert_eq!(test_errorf.to_string(), "something is wrong");
    let typed = test_errorf.downcast_ref::<Error>().expect("downcast to policy::Error");
    assert_eq!(typed.error(), "something is wrong");
    assert_eq!(typed.unwrap(), "something is wrong");
    assert_eq!(format!("{typed}"), "something is wrong");
    let boxed: Box<dyn std::error::Error> = Box::new(typed.clone());
    assert_eq!(boxed.to_string(), "something is wrong");
}

#[test]
fn id_accessors_and_comparisons() {
    let id = ID::from("my-id");
    assert!(!id.is_empty());
    assert!(!id.is_blank());
    assert!(id.is_valid());
    assert_eq!(id.string(), "my-id");
    assert_eq!(id.to_string(), "my-id");
    assert!(id == *"my-id");
    assert!(id == "my-id");
    assert!(id == String::from("my-id"));
    assert!(id != "other");
    assert_eq!(ID::from(String::from("x")), ID("x".to_string()));
    let empty = ID::default();
    assert!(empty.is_empty() && empty.is_blank());
    assert_eq!(serde_json::to_string(&id).unwrap(), "\"my-id\"");
    assert_eq!(serde_json::from_str::<ID>("\"abc\"").unwrap(), ID("abc".to_string()));
}

#[test]
fn an_admin_action_converts_to_an_action() {
    let action: Action = HEAL_ADMIN_ACTION.into();
    assert_eq!(action, Action("admin:Heal"));
    assert_eq!(Action::from(KMS_STATUS_ACTION), Action("kms:Status"));
}

#[test]
fn effect_decides_allow_and_deny() {
    assert!(ALLOW.is_allowed(true));
    assert!(!ALLOW.is_allowed(false));
    assert!(!DENY.is_allowed(true));
    assert!(DENY.is_allowed(false));
    assert!(ALLOW.is_valid() && DENY.is_valid());
    assert!(!Effect::default().is_valid());
    assert!(!Effect::from("allow").is_valid(), "effects are case sensitive");
    assert_eq!(ALLOW.string(), "Allow");
    assert_eq!(DENY.to_string(), "Deny");
    assert_eq!(Effect::from("Allow"), ALLOW);
    assert_eq!(serde_json::to_string(&DENY).unwrap(), "\"Deny\"");
    assert_eq!(serde_json::from_str::<Effect>("\"Allow\"").unwrap(), ALLOW);
}

#[test]
fn strict_unit_invalid_header_tokens_keep_the_original_lookup_name() {
    let key = new_key(KeyName::from("aws:request header"), "");
    let values = HashMap::from([("Request Header".to_string(), vec!["canonical".to_string()])]);
    assert!(get_values_by_key(&values, &key).is_empty());
}
