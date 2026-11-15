//! Unit tests of crate-private items (everything reachable from the public contract is tested in tests/it).
use crate::domain::policy::condition::{kn, newFunction, KeyName, Name, NewKey, NewStringValue, NewValueSet, AWSUsername};

#[test]
fn an_operator_without_a_constructor_is_reported() {
    // every name of `Names` has a constructor, so only a hand-built Name can reach this arm
    let values = NewValueSet([NewStringValue("a")]);
    let e = newFunction(&Name::plain("Bogus"), NewKey(AWSUsername, ""), &values).unwrap_err();
    assert_eq!(e, "condition Bogus is not handled");
    assert!(newFunction(&Name::plain("StringEquals"), NewKey(AWSUsername, ""), &values).is_ok());
}

#[test]
fn kn_builds_a_key_name_at_run_time_as_well_as_in_constants() {
    // the key name constants are evaluated at compile time; this runs the same function at run time
    assert_eq!(kn("aws:username"), KeyName::from("aws:username"));
    assert_eq!(kn("aws:username"), AWSUsername);
}
