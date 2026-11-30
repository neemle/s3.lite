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

#[test]
fn an_unsupported_string_qualifier_names_both_valid_choices() {
    use crate::domain::policy::condition::{FOR_ALL_VALUES, FOR_ANY_VALUE, parse_string_equals_func};

    let values = new_value_set([new_string_value("reader")]);
    let key = AWS_USERNAME.to_key();
    let error = parse_string_equals_func(key.clone(), &values, "ForNoneValues").unwrap_err();
    assert_eq!(error, "set qualifier must be ForAllValues or ForAnyValue");
    assert!(parse_string_equals_func(key.clone(), &values, FOR_ALL_VALUES).is_ok());
    assert!(parse_string_equals_func(key, &values, FOR_ANY_VALUE).is_ok());
}

#[test]
fn empty_containers_count_toward_the_json_nesting_limit() {
    use crate::domain::policy::unmarshal_node;

    let nested = |ancestors: usize, innermost: &str| {
        format!("{}{}{}", "[".repeat(ancestors), innermost, "]".repeat(ancestors))
    };
    for innermost in ["[]", "{}", "[null]", "{\"key\": null}"] {
        assert!(unmarshal_node(nested(999, innermost).as_bytes()).is_ok(), "{innermost} at the limit");
        let result = unmarshal_node(nested(1_000, innermost).as_bytes());
        assert!(matches!(result, Err(ref error) if error == "exceeded max depth"), "{innermost} above the limit");
    }
}
