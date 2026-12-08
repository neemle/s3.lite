use super::*;
use std::collections::HashMap;

fn context(key: &Key, entries: &[&str]) -> HashMap<String, Vec<String>> {
    HashMap::from([(key.name(), entries.iter().map(|entry| (*entry).into()).collect())])
}

#[test]
fn secure_transport_compares_the_first_request_value_and_rejects_invalid_operands() {
    let key = AWS_SECURE_TRANSPORT.to_key();
    let boolean = new_value_set([Value::Bool(true)]);
    let exact = new_boolean_func(key.clone(), &boolean, "").unwrap();
    assert!(exact.evaluate(&context(&key, &["true", "false"])));
    assert!(!exact.evaluate(&context(&key, &["false", "true"])));
    assert!(!exact.evaluate(&HashMap::new()));
    assert_eq!(exact.to_string(), "Bool:aws:SecureTransport:true");
    assert_eq!(exact.name().to_string(), "Bool");
    assert_eq!(exact.key(), key);
    assert_eq!(exact.to_map()[&key].to_slice(), [new_string_value("true")]);
    let legacy = new_boolean_func(key.clone(), &new_value_set([new_string_value("TRUE")]), "").unwrap();
    assert!(legacy.evaluate(&context(&key, &["TRUE"])));
    assert_eq!(
        new_boolean_func(AWS_USERNAME.to_key(), &boolean, "").unwrap_err(),
        "only aws:SecureTransport key is allowed for Bool condition"
    );
    assert_eq!(
        new_boolean_func(key.clone(), &ValueSet::default(), "").unwrap_err(),
        "only one value is allowed for boolean condition"
    );
    assert!(
        new_boolean_func(key.clone(), &new_value_set([new_string_value("yes")]), "")
            .unwrap_err()
            .contains("boolean string")
    );
    assert!(
        new_boolean_func(key, &new_value_set([Value::Int(1)]), "")
            .unwrap_err()
            .contains("must be a boolean")
    );
}

#[test]
fn null_conditions_distinguish_an_absent_key_from_an_empty_string_value() {
    let key = AWS_USERNAME.to_key();
    let missing = new_null_func(key.clone(), &new_value_set([Value::Bool(true)]), "").unwrap();
    let present = new_null_func(key.clone(), &new_value_set([new_string_value("false")]), "").unwrap();
    assert_eq!(missing.name().to_string(), "Null");
    assert_eq!(missing.key(), key);
    assert_eq!(missing.to_string(), "Null:aws:username:true");
    assert_eq!(present.to_map()[&key].to_slice(), [Value::Bool(false)]);
    assert!(missing.evaluate(&HashMap::new()));
    assert!(!present.evaluate(&HashMap::new()));
    assert!(!missing.evaluate(&context(&key, &[""])));
    assert!(present.evaluate(&context(&key, &[""])));
    assert!(
        new_null_func(key.clone(), &ValueSet::default(), "")
            .unwrap_err()
            .contains("only one value")
    );
    assert!(
        new_null_func(key.clone(), &new_value_set([new_string_value("missing")]), "")
            .unwrap_err()
            .contains("boolean string")
    );
    assert!(
        new_null_func(key, &new_value_set([Value::Int(0)]), "")
            .unwrap_err()
            .contains("must be a boolean")
    );
    let unknown = new_key(KeyName::from("aws:UnknownKey"), "");
    assert!(
        new_null_func(unknown, &new_value_set([Value::Bool(true)]), "")
            .unwrap()
            .to_map()
            .is_empty()
    );
}

#[test]
fn numeric_limits_apply_each_comparison_at_the_boundary() {
    let key = S3_MAX_KEYS.to_key();
    let limit = new_value_set([Value::Int(100)]);
    for (name, expected) in [
        (NUMERIC_EQUALS, [false, true, false]),
        (NUMERIC_NOT_EQUALS, [true, false, true]),
        (NUMERIC_GREATER_THAN, [false, false, true]),
        (NUMERIC_GREATER_THAN_EQUALS, [false, true, true]),
        (NUMERIC_LESS_THAN, [true, false, false]),
        (NUMERIC_LESS_THAN_EQUALS, [true, true, false]),
        (NUMERIC_GREATER_THAN_IF_EXISTS, [false, false, true]),
    ] {
        let function = new_function(&parse_name(name).unwrap(), key.clone(), &limit).unwrap();
        for (value, matches) in ["99", "100", "101"].into_iter().zip(expected) {
            assert_eq!(
                function.evaluate(&context(&key, &[value])),
                matches,
                "{name} with {value}"
            );
        }
        assert_eq!(
            function.evaluate(&HashMap::new()),
            name == NUMERIC_GREATER_THAN_IF_EXISTS
        );
        assert!(!function.evaluate(&context(&key, &["invalid", "101"])));
        assert_eq!(function.name().to_string(), name);
        assert_eq!(function.key(), key);
        assert_eq!(function.to_map()[&key], limit);
    }
    let from_string = new_numeric_equals_func(key.clone(), &new_value_set([new_string_value("+100")]), "").unwrap();
    assert_eq!(from_string.to_string(), "NumericEquals:false:s3:max-keys:100");
    assert_eq!(wire_atoi("-100"), Ok(-100));
    for (input, diagnostic) in [
        ("-", "invalid syntax"),
        ("1e2", "invalid syntax"),
        ("9223372036854775808", "value out of range"),
    ] {
        assert!(wire_atoi(input).unwrap_err().ends_with(diagnostic));
    }
    assert!(
        new_numeric_equals_func(key.clone(), &ValueSet::default(), "")
            .unwrap_err()
            .contains("only one value")
    );
    assert!(
        new_numeric_equals_func(key.clone(), &new_value_set([new_string_value("large")]), "")
            .unwrap_err()
            .contains("invalid syntax")
    );
    assert!(
        new_numeric_equals_func(key, &new_value_set([Value::Bool(true)]), "")
            .unwrap_err()
            .contains("must be a int")
    );
    let unknown = new_key(KeyName::from("aws:UnknownKey"), "");
    assert!(
        new_numeric_equals_func(unknown, &limit, "")
            .unwrap()
            .to_map()
            .is_empty()
    );
}

#[test]
fn date_limits_compare_instants_even_when_offsets_differ() {
    let key = AWS_CURRENT_TIME.to_key();
    let cutoff = new_value_set([new_string_value("2026-11-30T12:00:00Z")]);
    for (name, expected) in [
        (DATE_EQUALS, [false, true, false]),
        (DATE_NOT_EQUALS, [true, false, true]),
        (DATE_GREATER_THAN, [false, false, true]),
        (DATE_GREATER_THAN_EQUALS, [false, true, true]),
        (DATE_LESS_THAN, [true, false, false]),
        (DATE_LESS_THAN_EQUALS, [true, true, false]),
    ] {
        let function = new_function(&parse_name(name).unwrap(), key.clone(), &cutoff).unwrap();
        for (date, matches) in [
            "2026-11-30T11:59:59Z",
            "2026-11-30T13:00:00+01:00",
            "2026-11-30T12:00:01Z",
        ]
        .into_iter()
        .zip(expected)
        {
            assert_eq!(
                function.evaluate(&context(&key, &[date])),
                matches,
                "{name} with {date}"
            );
        }
        assert!(!function.evaluate(&HashMap::new()));
        assert!(!function.evaluate(&context(&key, &["tomorrow"])));
        assert_eq!(function.name().to_string(), name);
        assert_eq!(function.key(), key);
        assert_eq!(
            function.to_string(),
            format!("{name}:aws:CurrentTime:2026-11-30T12:00:00Z")
        );
        assert_eq!(function.to_map()[&key], cutoff);
    }
    assert!(
        new_date_equals_func(key.clone(), &ValueSet::default(), "")
            .unwrap_err()
            .contains("only one value")
    );
    assert!(
        new_date_equals_func(key.clone(), &new_value_set([new_string_value("tomorrow")]), "")
            .unwrap_err()
            .contains("time.Time string")
    );
    assert!(
        new_date_equals_func(key, &new_value_set([Value::Int(1)]), "")
            .unwrap_err()
            .contains("must be a time.Time")
    );
    let unknown = new_key(KeyName::from("aws:UnknownKey"), "");
    assert!(new_date_equals_func(unknown, &cutoff, "").unwrap().to_map().is_empty());
}
