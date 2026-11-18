//! Unit tests of crate-private items (everything reachable from the public contract is tested in tests/it).
use crate::domain::policy::condition::{kn, new_function, KeyName, Name, new_key, new_string_value, new_value_set, AWS_USERNAME};

#[test]
fn an_operator_without_a_constructor_is_reported() {
    // every name of `Names` has a constructor, so only a hand-built Name can reach this arm
    let values = new_value_set([new_string_value("a")]);
    let error = new_function(&Name::plain("Bogus"), new_key(AWS_USERNAME, ""), &values).unwrap_err();
    assert_eq!(error, "condition Bogus is not handled");
    assert!(new_function(&Name::plain("StringEquals"), new_key(AWS_USERNAME, ""), &values).is_ok());
}

#[test]
fn kn_builds_a_key_name_at_run_time_as_well_as_in_constants() {
    // the key name constants are evaluated at compile time; this runs the same function at run time
    assert_eq!(kn("aws:username"), KeyName::from("aws:username"));
    assert_eq!(kn("aws:username"), AWS_USERNAME);
}
