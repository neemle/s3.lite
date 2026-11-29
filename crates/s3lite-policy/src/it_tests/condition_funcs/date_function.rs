use crate::domain::policy::condition::*;
use crate::it_tests::common::{bool_func, cv};
use std::collections::HashMap;
use crate::it_tests::condition_funcs::string_ip::{ev, func, ip_key, owned, rejected, strs, user};

// ---- numeric functions -----------------------------------------------------------------------------------

fn max_keys() -> Key {
    new_key(S3_MAX_KEYS, "")
}

#[test]
fn numeric_values_from_value_sets() {
    assert_eq!(func(new_numeric_equals_func(max_keys(), &new_value_set([Value::Int(7)]), "")).string(), "NumericEquals:false:s3:max-keys:7");
    assert_eq!(func(new_numeric_not_equals_func(max_keys(), &strs(&["-7"]), "")).string(), "NumericNotEquals:false:s3:max-keys:-7");
    assert!(new_numeric_less_than_func(max_keys(), &strs(&["1"]), "").is_ok());
    assert!(new_numeric_less_than_equals_func(max_keys(), &strs(&["1"]), "").is_ok());
    assert!(new_numeric_greater_than_func(max_keys(), &strs(&["1"]), "").is_ok());
    assert!(new_numeric_greater_than_equals_func(max_keys(), &strs(&["1"]), "").is_ok());
    assert_eq!(
        rejected(new_numeric_equals_func(max_keys(), &strs(&["x"]), "")),
        r#"value x must be a int for NumericEquals condition: strconv.Atoi: parsing "x": invalid syntax"#
    );
    assert_eq!(
        rejected(new_numeric_equals_func(max_keys(), &new_value_set([Value::Bool(true)]), "")),
        "value true must be a int for NumericEquals condition"
    );
    assert_eq!(
        rejected(new_numeric_equals_func(max_keys(), &new_value_set([Value::Int(1), Value::Int(2)]), "")),
        "only one value is allowed for NumericEquals condition"
    );
    assert_eq!(
        rejected(new_numeric_equals_func(max_keys(), &ValueSet::default(), "")),
        "only one value is allowed for NumericEquals condition"
    );
}

#[test]
fn strict_unit_numeric_evaluation_covers_comparisons_and_if_exists() {
    let constructors: [fn(Key, &ValueSet, &str) -> std::result::Result<Function, String>; 6] = [
        new_numeric_equals_func,
        new_numeric_not_equals_func,
        new_numeric_less_than_func,
        new_numeric_less_than_equals_func,
        new_numeric_greater_than_func,
        new_numeric_greater_than_equals_func,
    ];
    for (request_value, expected) in [
        ("6", [false, true, true, true, false, false]),
        ("7", [true, false, false, true, false, true]),
        ("8", [false, true, false, false, true, true]),
    ] {
        for (constructor, matches) in constructors.iter().zip(expected) {
            let function = func(constructor(max_keys(), &strs(&["7"]), ""));
            assert_eq!(ev(&function, &[("max-keys", &[request_value])]), matches);
            assert!(!ev(&function, &[]), "missing request value is false unless IfExists");
            assert!(!ev(&function, &[("max-keys", &["invalid"])]), "an invalid integer does not match");
        }
    }
    let if_exists = func(new_numeric_greater_than_if_exists_func(max_keys(), &strs(&["7"]), ""));
    assert!(ev(&if_exists, &[]));
    assert!(ev(&if_exists, &[("max-keys", &["8"])]));
    assert!(!ev(&if_exists, &[("max-keys", &["7"])]));
    assert!(!ev(&if_exists, &[("max-keys", &["invalid"])]));
}

// ---- date functions --------------------------------------------------------------------------------------

fn now_key() -> Key {
    new_key(AWS_CURRENT_TIME, "")
}

fn date(ctor: fn(Key, &ValueSet, &str) -> Result<Function, String>, text: &str) -> Function {
    func(ctor(now_key(), &strs(&[text]), ""))
}

#[test]
fn date_comparisons() {
    let base = "2020-01-01T00:00:00Z";
    let before = [("CurrentTime", &["2019-12-31T23:59:59Z"][..])];
    let same = [("CurrentTime", &["2020-01-01T00:00:00Z"][..])];
    let after = [("CurrentTime", &["2020-01-01T00:00:01Z"][..])];
    let cases: Vec<(&str, fn(Key, &ValueSet, &str) -> Result<Function, String>, [bool; 3])> = vec![
        ("DateEquals", new_date_equals_func, [false, true, false]),
        ("DateNotEquals", new_date_not_equals_func, [true, false, true]),
        ("DateLessThan", new_date_less_than_func, [true, false, false]),
        ("DateLessThanEquals", new_date_less_than_equals_func, [true, true, false]),
        ("DateGreaterThan", new_date_greater_than_func, [false, false, true]),
        ("DateGreaterThanEquals", new_date_greater_than_equals_func, [false, true, true]),
    ];
    for (name, ctor, [lt, eq, gt]) in cases {
        let f = date(ctor, base);
        assert_eq!(f.name().string(), name);
        assert_eq!(ev(&f, &before), lt, "{name} before");
        assert_eq!(ev(&f, &same), eq, "{name} same");
        assert_eq!(ev(&f, &after), gt, "{name} after");
        assert!(!ev(&f, &[("CurrentTime", &["not a time"])]), "{name} garbage");
        assert!(!ev(&f, &[]), "{name} absent");
        assert_eq!(f.string(), format!("{name}:aws:CurrentTime:{base}"));
        assert_eq!(f.to_map()[&now_key()], strs(&[base]));
    }
}

#[test]
fn date_zones_and_fractions() {
    let f = date(new_date_equals_func, "2020-01-01T00:00:00Z");
    assert!(ev(&f, &[("CurrentTime", &["2020-01-01T01:00:00+01:00"])]), "the same instant in another zone");
    assert!(ev(&f, &[("CurrentTime", &["2019-12-31T16:30:00-07:30"])]));
    assert!(!ev(&f, &[("CurrentTime", &["2020-01-01T00:00:00.5Z"])]));
    let gt = date(new_date_greater_than_func, "2020-01-01T00:00:00Z");
    assert!(ev(&gt, &[("CurrentTime", &["2020-01-01T00:00:00.000000001Z"])]));
    assert!(ev(&gt, &[("CurrentTime", &["2020-01-01T00:00:00,5Z"])]), "a comma is accepted as the decimal sign");
    assert!(ev(&gt, &[("CurrentTime", &["2020-01-01T00:00:00.123456789012Z"])]), "digits beyond nanoseconds are cut");
    assert!(ev(&gt, &[("CurrentTime", &["2020-01-01T1:02:03Z"])]), "the hour may have one digit");
    // the stored zone is kept in the text form
    let offset = date(new_date_equals_func, "2020-01-01T02:00:00+02:00");
    assert_eq!(offset.string(), "DateEquals:aws:CurrentTime:2020-01-01T02:00:00+02:00");
    assert!(ev(&offset, &[("CurrentTime", &["2020-01-01T00:00:00Z"])]));
    let negative = date(new_date_equals_func, "2019-12-31T16:30:00-07:30");
    assert_eq!(negative.string(), "DateEquals:aws:CurrentTime:2019-12-31T16:30:00-07:30");
    // leap years
    assert!(new_date_equals_func(now_key(), &strs(&["2020-02-29T00:00:00Z"]), "").is_ok());
    assert!(new_date_equals_func(now_key(), &strs(&["2000-02-29T00:00:00Z"]), "").is_ok());
    assert!(new_date_equals_func(now_key(), &strs(&["2021-02-29T00:00:00Z"]), "").is_err());
    assert!(new_date_equals_func(now_key(), &strs(&["1900-02-29T00:00:00Z"]), "").is_err());
    assert!(new_date_equals_func(now_key(), &strs(&["2021-04-31T00:00:00Z"]), "").is_err());
    // dates before 1970 and years far apart order correctly
    let old = date(new_date_less_than_func, "1969-12-31T23:59:59Z");
    assert!(ev(&old, &[("CurrentTime", &["1960-06-15T12:00:00Z"])]));
    assert!(!ev(&old, &[("CurrentTime", &["1970-01-01T00:00:00Z"])]));
}

#[test]
fn date_parse_errors_use_go_wording() {
    let error = |text: &str| rejected(new_date_equals_func(now_key(), &strs(&[text]), ""));
    let prefix = |text: &str| format!("value {text} must be a time.Time string for DateEquals condition: parsing time ");
    for (input, needle) in [
        ("2020-13-01T00:00:00Z", "month out of range"),
        ("2020-00-01T00:00:00Z", "month out of range"),
        ("2020-02-30T00:00:00Z", "day out of range"),
        ("2020-01-00T00:00:00Z", "day out of range"),
        ("2020-01-01T24:00:00Z", "hour out of range"),
        ("2020-01-01T00:60:00Z", "minute out of range"),
        ("2020-01-01T00:00:60Z", "second out of range"),
        ("2020-01-01T00:00:00+25:00", "time zone offset hour out of range"),
        ("2020-01-01T00:00:00+01:61", "time zone offset minute out of range"),
        ("2020-01-01T00:00:00Zjunk", "extra text"),
        ("2020-01-01T00:00:00", "cannot parse \"\" as \"Z07:00\""),
        ("2020-01-01T00:00:00+0100", "cannot parse \"+0100\" as \"Z07:00\""),
        ("2020-01-01T00:00:00+01:0x", "cannot parse \"+01:0x\" as \"Z07:00\""),
        ("2020-01-01T00:00:00*01:00", "cannot parse \"*01:00\" as \"Z07:00\""),
        ("20-01-01T00:00:00Z", "cannot parse \"20-01-01T00:00:00Z\" as \"2006\""),
        ("2020/01/01T00:00:00Z", "cannot parse \"/01/01T00:00:00Z\" as \"-\""),
        ("2020-1-01T00:00:00Z", "cannot parse \"1-01T00:00:00Z\" as \"01\""),
        ("2020-01-01 00:00:00Z", "cannot parse \" 00:00:00Z\" as \"T\""),
        ("2020-01-01Tx0:00:00Z", "cannot parse \"x0:00:00Z\" as \"15\""),
        ("2020-01-01T00-00-00Z", "as \":\""),
        ("2020-01-01T00:0:00Z", "as \"04\""),
        ("2020-01-01T00:00:0Z", "as \"05\""),
        ("", "cannot parse \"\" as \"2006\""),
        ("2020-01-01T", "cannot parse \"\" as \"15\""),
        ("2020-01-01T1", "cannot parse \"\" as \":\""),
        ("2020-01-01T00:00:00Z\"", "extra text: \"\\\"\""),
        ("2020-01-01T00:00:00Z\\", "extra text: \"\\\\\""),
    ] {
        let test_error = error(input);
        assert!(test_error.starts_with(&prefix(input)), "{input}: {test_error}");
        assert!(test_error.contains(needle), "{input}: {test_error} lacks {needle}");
    }
    // non ASCII bytes are shown as \x escapes in the quoted text
    let test_error = error("2020-01-01T00:00:00\u{e9}");
    assert!(test_error.contains("\\xc3\\xa9"), "{test_error}");
}

#[test]
fn date_construction_errors() {
    assert_eq!(
        rejected(new_date_equals_func(now_key(), &new_value_set([Value::Int(5)]), "")),
        "value 5 must be a time.Time for DateEquals condition"
    );
    assert_eq!(
        rejected(new_date_equals_func(now_key(), &strs(&["2020-01-01T00:00:00Z", "2021-01-01T00:00:00Z"]), "")),
        "only one value is allowed for DateEquals condition"
    );
    assert!(new_date_not_equals_func(now_key(), &strs(&["2020-01-01T00:00:00Z"]), "").is_ok());
}

#[test]
fn functions_serialise_as_a_condition_block() {
    let prefix = func(new_string_equals_func("", new_key(S3_PREFIX, ""), &owned(&["a"])));
    let nets = func(parse_ip_address_func(ip_key(), &strs(&["10.0.0.0/8"]), ""));
    let functions = new_functions(vec![prefix, nets]);
    assert_eq!(serde_json::to_string(&functions).unwrap(), r#"{"IpAddress":{"aws:SourceIp":["10.0.0.0/8"]},"StringEquals":{"s3:prefix":["a"]}}"#);
    assert_eq!(serde_json::to_string(&Functions::default()).unwrap(), "{}");
    // a function without any value cannot be written
    let empty = new_functions(func(new_ip_address_func(ip_key(), Vec::new())));
    assert_eq!(serde_json::to_string(&empty).unwrap_err().to_string(), "invalid value set map[]");
}

#[test]
fn strict_unit_same_condition_serialises_multiple_keys() {
    let source = r#"{"Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],"Condition":{"StringEquals":{"aws:username":["al"],"s3:prefix":["home"]}}}]}"#;
    let decoded: crate::domain::policy::Policy = serde_json::from_str(source).unwrap();
    assert_eq!(
        serde_json::to_string(&decoded.statements[0].conditions).unwrap(),
        r#"{"StringEquals":{"aws:username":["al"],"s3:prefix":["home"]}}"#
    );
}

#[test]
fn a_function_over_an_unsupported_key_maps_to_nothing() {
    let key = new_key(KeyName::from("aws:bogus"), "");
    let one = |value: Value| new_value_set([value]);
    let functions = [
        func(new_null_func(key.clone(), &one(Value::Bool(true)), "")),
        func(new_numeric_equals_func(key.clone(), &one(Value::Int(1)), "")),
        func(new_date_equals_func(key.clone(), &strs(&["2020-01-01T00:00:00Z"]), "")),
        func(new_string_equals_func("", key.clone(), &owned(&["a"]))),
    ];
    for function in functions {
        assert!(function.to_map().is_empty(), "{function}");
        assert_eq!(function.to_string(), function.string());
    }
}

// ---- Bool and Null ---------------------------------------------------------------------------------------

pub(super) fn secure() -> Key {
    new_key(AWS_SECURE_TRANSPORT, "")
}

#[test]
fn bool_function_compares_the_first_request_value_textually() {
    let f = func(bool_func(secure(), true));
    assert!(ev(&f, &[("SecureTransport", &["true"])]));
    assert!(!ev(&f, &[("SecureTransport", &["false"])]));
    assert!(!ev(&f, &[("SecureTransport", &["TRUE"])]), "the text has to be identical");
    assert!(!ev(&f, &[]));
    assert_eq!(f.string(), "Bool:aws:SecureTransport:true");
    assert_eq!(f.name().string(), "Bool");
    assert_eq!(f.to_map()[&secure()], strs(&["true"]));
    let from_text = func(new_boolean_func(secure(), &strs(&["T"]), ""));
    assert!(ev(&from_text, &[("SecureTransport", &["T"])]));
    assert!(!ev(&from_text, &[("SecureTransport", &["true"])]));
    let bogus = func(new_boolean_func(new_key(KeyName::from("aws:SecureTransport"), ""), &strs(&["false"]), ""));
    assert!(ev(&bogus, &[("SecureTransport", &["false"])]));
}

#[test]
fn bool_function_construction_errors() {
    assert_eq!(rejected(new_boolean_func(user(), &strs(&["true"]), "")), "only aws:SecureTransport key is allowed for Bool condition");
    assert_eq!(rejected(new_boolean_func(secure(), &strs(&["true", "false"]), "")), "only one value is allowed for boolean condition");
    assert_eq!(rejected(new_boolean_func(secure(), &ValueSet::default(), "")), "only one value is allowed for boolean condition");
    assert_eq!(rejected(new_boolean_func(secure(), &strs(&["yes"]), "")), "value must be a boolean string for boolean condition");
    assert_eq!(rejected(new_boolean_func(secure(), &new_value_set([Value::Int(1)]), "")), "value must be a boolean for boolean condition");
    assert!(new_boolean_func(secure(), &new_value_set([Value::Bool(false)]), "").is_ok());
    assert!(bool_func(user(), true).is_err());
}

#[test]
fn null_function_checks_the_presence_of_the_key() {
    let must_be_absent = func(new_null_func(user(), &new_value_set([Value::Bool(true)]), ""));
    assert!(ev(&must_be_absent, &[]));
    assert!(!ev(&must_be_absent, &[("username", &["a"])]));
    let must_be_present = func(new_null_func(user(), &strs(&["false"]), ""));
    assert!(!ev(&must_be_present, &[]));
    assert!(ev(&must_be_present, &[("username", &["a"])]));
    assert_eq!(must_be_absent.string(), "Null:aws:username:true");
    assert_eq!(must_be_absent.name().string(), "Null");
    assert_eq!(must_be_absent.to_map()[&user()], new_value_set([Value::Bool(true)]));
}

#[test]
fn null_function_construction_errors() {
    assert_eq!(rejected(new_null_func(user(), &strs(&["true", "false"]), "")), "only one value is allowed for Null condition");
    assert_eq!(rejected(new_null_func(user(), &strs(&["maybe"]), "")), "value must be a boolean string for Null condition");
    assert_eq!(rejected(new_null_func(user(), &new_value_set([Value::Int(1)]), "")), "value must be a boolean for Null condition");
}

// ---- Functions -------------------------------------------------------------------------------------------

#[test]
fn functions_are_a_conjunction() {
    let function = func(new_string_equals_func("", user(), &owned(&["alice"])));
    let other_function = func(bool_func(secure(), true));
    let all = new_functions([function, other_function]);
    assert!(all.evaluate(&cv(&[("username", &["alice"]), ("SecureTransport", &["true"])])));
    assert!(!all.evaluate(&cv(&[("username", &["alice"]), ("SecureTransport", &["false"])])));
    assert!(!all.evaluate(&cv(&[("SecureTransport", &["true"])])));
    assert!(new_functions(()).evaluate(&HashMap::new()), "no function, no restriction");
    assert!(new_functions(()).is_blank() && new_functions(()).is_empty());
    assert_eq!(all.key_list(), new_key_set([user(), secure()]));
}
