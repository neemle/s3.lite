//! Condition functions: construction, validation, evaluation, text and JSON forms.
use crate::common::{bool_func, cv};
use s3lite_policy::domain::policy::condition::{
    AWS_CURRENT_TIME, AWS_SECURE_TRANSPORT, AWS_SOURCE_IP, AWS_USERNAME, FOR_ALL_VALUES,
    FOR_ANY_VALUE, Function, Functions, Key, KeyName, S3_MAX_KEYS, S3_PREFIX,
    S3_X_AMZ_CONTENT_SHA256, S3_X_AMZ_COPY_SOURCE, S3_X_AMZ_METADATA_DIRECTIVE,
    S3_X_AMZ_SERVER_SIDE_ENCRYPTION, S3_X_AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, Value,
    ValueSet, key, name, new_binary_equals_func, new_boolean_func, new_date_equals_func,
    new_date_greater_than_equals_func, new_date_greater_than_func, new_date_less_than_equals_func,
    new_date_less_than_func, new_date_not_equals_func, new_functions, new_ip_address_func, new_key,
    new_key_set, new_not_ip_address_func, new_null_func, new_numeric_equals_func,
    new_numeric_greater_than_equals_func, new_numeric_greater_than_func,
    new_numeric_less_than_equals_func, new_numeric_less_than_func, new_numeric_not_equals_func,
    new_string_value, new_value_set, parse_binary_equals_func, parse_cidr, parse_ip,
    parse_ip_address_func, parse_not_ip_address_func, parse_string_equals_func,
    parse_string_equals_ignore_case_func, parse_string_like_func, parse_string_not_equals_func,
    parse_string_not_equals_ignore_case_func, parse_string_not_like_func, value,
};
use s3lite_policy::prelude::Result;
use base64::Engine as _;
use std::fmt::Write as _;
use std::collections::HashMap;

fn strs(values: &[&str]) -> ValueSet {
    new_value_set(values.iter().map(|value_set| new_string_value(value_set)))
}

fn owned(values: &[&str]) -> Vec<String> {
    values.iter().map(std::string::ToString::to_string).collect()
}

fn func(value: Result<Function, String>) -> Function {
    value.unwrap_or_else(|error| panic!("function rejected: {error}"))
}

fn rejected(value: Result<Function, String>) -> String {
    match value {
        Ok(f) => panic!("function accepted: {f}"),
        Err(error) => error,
    }
}

fn user() -> Key {
    new_key(AWS_USERNAME, "")
}

fn ev(f: &Function, pairs: &[(&str, &[&str])]) -> bool {
    f.evaluate(&cv(pairs))
}

// ---- string functions ------------------------------------------------------------------------------------

#[test]
fn string_equals_matches_any_value() {
    let f = func(new_string_equals_func("", user(), &owned(&["alice", "bob"])));
    assert!(ev(&f, &[("username", &["alice"])]));
    assert!(ev(&f, &[("username", &["carol", "bob"])]), "one matching request value is enough");
    assert!(!ev(&f, &[("username", &["carol"])]));
    assert!(!ev(&f, &[]), "no request value, no match");
    assert!(!ev(&f, &[("username", &["ALICE"])]), "case sensitive");
    assert_eq!(f.name().string(), "StringEquals");
    assert_eq!(f.key(), user());
}

#[test]
fn string_qualifiers() {
    let all = func(new_string_equals_func(FOR_ALL_VALUES, user(), &owned(&["alice", "bob"])));
    assert!(ev(&all, &[("username", &["alice", "bob"])]));
    assert!(ev(&all, &[("username", &["alice"])]));
    assert!(!ev(&all, &[("username", &["alice", "carol"])]), "every request value has to be listed");
    assert!(ev(&all, &[]), "ForAllValues holds for an empty request set");
    assert_eq!(all.name().string(), "ForAllValues:StringEquals");
    let any = func(new_string_equals_func(FOR_ANY_VALUE, user(), &owned(&["alice"])));
    assert!(ev(&any, &[("username", &["alice", "carol"])]));
    assert!(!ev(&any, &[]));
    assert!(rejected(new_string_equals_func("ForSome", user(), &owned(&["a"]))).contains("set qualifier"));
}

#[test]
fn string_not_equals_and_ignore_case() {
    let ne = func(new_string_not_equals_func("", user(), &owned(&["alice"])));
    assert!(!ev(&ne, &[("username", &["alice"])]));
    assert!(ev(&ne, &[("username", &["bob"])]));
    assert!(ev(&ne, &[]), "a missing value is not equal");
    let ic = func(new_string_equals_ignore_case_func("", user(), &owned(&["Alice"])));
    assert!(ev(&ic, &[("username", &["aLICE"])]));
    assert!(!ev(&ic, &[("username", &["bob"])]));
    let nic = func(new_string_not_equals_ignore_case_func("", user(), &owned(&["Alice"])));
    assert!(!ev(&nic, &[("username", &["ALICE"])]));
    assert!(ev(&nic, &[("username", &["bob"])]));
    // Go's simple lower casing: U+0130 maps to a plain 'i'
    let dotted = func(new_string_equals_ignore_case_func("", user(), &owned(&["\u{130}"])));
    assert!(ev(&dotted, &[("username", &["i"])]));
}

#[test]
fn string_values_may_use_policy_variables() {
    let f = func(new_string_equals_func("", new_key(S3_PREFIX, ""), &owned(&["home/${aws:username}/"])));
    assert!(ev(&f, &[("prefix", &["home/alice/"]), ("username", &["alice"])]));
    assert!(!ev(&f, &[("prefix", &["home/bob/"]), ("username", &["alice"])]));
    // an empty first value and an empty list leave the variable text alone
    assert!(ev(&f, &[("prefix", &["home/${aws:username}/"]), ("username", &[""])]));
    assert!(ev(&f, &[("prefix", &["home/${aws:username}/"]), ("username", &[])]));
}

#[test]
fn string_like_uses_wildcards() {
    let like = func(new_string_like_func("", new_key(S3_PREFIX, ""), &owned(&["home/*", "pub?ic"])));
    assert!(ev(&like, &[("prefix", &["home/alice"])]));
    assert!(ev(&like, &[("prefix", &["public"])]));
    assert!(!ev(&like, &[("prefix", &["other"])]));
    assert!(!ev(&like, &[]));
    let all = func(new_string_like_func(FOR_ALL_VALUES, new_key(S3_PREFIX, ""), &owned(&["home/*"])));
    assert!(ev(&all, &[("prefix", &["home/a", "home/b"])]));
    assert!(!ev(&all, &[("prefix", &["home/a", "elsewhere"])]));
    assert!(ev(&all, &[]));
    let not_like = func(new_string_not_like_func("", new_key(S3_PREFIX, ""), &owned(&["home/*"])));
    assert!(!ev(&not_like, &[("prefix", &["home/a"])]));
    assert!(ev(&not_like, &[("prefix", &["x"])]));
    let any = func(new_string_like_func(FOR_ANY_VALUE, new_key(S3_PREFIX, ""), &owned(&["home/*"])));
    assert!(ev(&any, &[("prefix", &["x", "home/a"])]));
}

#[test]
fn string_constructors_from_value_sets() {
    assert!(parse_string_equals_func(user(), &strs(&["a"]), "").is_ok());
    assert!(parse_string_not_equals_func(user(), &strs(&["a"]), "").is_ok());
    assert!(parse_string_equals_ignore_case_func(user(), &strs(&["a"]), "").is_ok());
    assert!(parse_string_not_equals_ignore_case_func(user(), &strs(&["a"]), "").is_ok());
    assert!(parse_string_like_func(user(), &strs(&["a"]), "").is_ok());
    assert!(parse_string_not_like_func(user(), &strs(&["a"]), "").is_ok());
    let ints = new_value_set([Value::Int(1)]);
    assert_eq!(rejected(parse_string_equals_func(user(), &ints, "")), "value must be a string for StringEquals condition");
    assert_eq!(rejected(parse_binary_equals_func(user(), &ints, "")), "value must be a string for BinaryEquals condition");
}

#[test]
fn string_value_validation_per_key() {
    let copy = new_key(S3_X_AMZ_COPY_SOURCE, "");
    assert!(new_string_equals_func("", copy.clone(), &owned(&["bucket/object"])).is_ok());
    assert_eq!(
        rejected(new_string_equals_func("", copy.clone(), &owned(&["bucket"]))),
        "invalid value 'bucket' for 's3:x-amz-copy-source' for StringEquals condition"
    );
    assert_eq!(rejected(new_string_equals_func("", copy.clone(), &owned(&["ab/object"]))), "Bucket name cannot be shorter than 3 characters");
    assert!(new_string_like_func("", copy.clone(), &owned(&["bucket/*"])).is_ok());
    assert!(rejected(new_string_like_func("", copy, &owned(&["bucket"]))).contains("invalid value 'bucket'"), "like still checks the copy source shape");

    let sse_c = new_key(S3_X_AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "");
    assert!(new_string_equals_func("", sse_c.clone(), &owned(&["AES256"])).is_ok());
    assert_eq!(
        rejected(new_string_equals_func("", sse_c, &owned(&["DES"]))),
        "invalid value 'DES' for 's3:x-amz-server-side-encryption-customer-algorithm' for StringEquals condition"
    );
    let sse = new_key(S3_X_AMZ_SERVER_SIDE_ENCRYPTION, "");
    assert!(new_string_equals_func("", sse.clone(), &owned(&["AES256", "aws:kms"])).is_ok());
    assert!(rejected(new_string_equals_func("", sse, &owned(&["rot13"]))).contains("'s3:x-amz-server-side-encryption'"));
    let directory = new_key(S3_X_AMZ_METADATA_DIRECTIVE, "");
    assert!(new_string_equals_func("", directory.clone(), &owned(&["COPY", "REPLACE"])).is_ok());
    assert!(rejected(new_string_equals_func("", directory, &owned(&["MOVE"]))).contains("'s3:x-amz-metadata-directive'"));
    let sha = new_key(S3_X_AMZ_CONTENT_SHA256, "");
    assert!(new_string_equals_func("", sha.clone(), &owned(&["UNSIGNED-PAYLOAD"])).is_ok());
    assert_eq!(
        rejected(new_string_equals_func("", sha, &owned(&[""]))),
        "invalid empty value for 's3:x-amz-content-sha256' for StringEquals condition"
    );
    // wildcard operators skip the exact value checks
    assert!(new_string_like_func("", new_key(S3_X_AMZ_SERVER_SIDE_ENCRYPTION, ""), &owned(&["anything*"])).is_ok());
}

#[test]
fn binary_equals_compares_decoded_values() {
    let f = func(new_binary_equals_func("", user(), &owned(&["aGVsbG8="])));
    assert!(ev(&f, &[("username", &["hello"])]));
    assert!(!ev(&f, &[("username", &["aGVsbG8="])]));
    assert_eq!(f.name().string(), "BinaryEquals");
    // the wire form is base64 again
    assert_eq!(f.to_map()[&user()], strs(&["aGVsbG8="]));
    assert_eq!(rejected(new_binary_equals_func("", user(), &owned(&["aGVsbG8*"]))), "illegal base64 data at input byte 7");
    assert!(parse_binary_equals_func(user(), &strs(&["aGk="]), "").is_ok());
    // bytes that are not UTF-8 become replacement characters, like a Go string conversion
    let raw = func(new_binary_equals_func("", user(), &owned(&["/w=="])));
    assert!(ev(&raw, &[("username", &["\u{FFFD}"])]));
}

// ---- IP address functions --------------------------------------------------------------------------------

fn ip_key() -> Key {
    new_key(AWS_SOURCE_IP, "")
}

#[test]
fn ip_address_matches_networks() {
    let f = func(parse_ip_address_func(ip_key(), &strs(&["10.0.0.0/8", "2001:db8::/32", "1.2.3.4"]), ""));
    assert!(ev(&f, &[("SourceIp", &["10.2.3.4"])]));
    assert!(ev(&f, &[("SourceIp", &["2001:db8::1"])]));
    assert!(ev(&f, &[("SourceIp", &["1.2.3.4"])]), "a bare address is a /32");
    assert!(!ev(&f, &[("SourceIp", &["1.2.3.5"])]));
    assert!(!ev(&f, &[("SourceIp", &["2001:db9::1"])]));
    assert!(!ev(&f, &[("SourceIp", &["not-an-ip"])]), "an unparsable address never matches");
    assert!(!ev(&f, &[("SourceIp", &["10.2.3.4", "garbage"])]));
    assert!(!ev(&f, &[]));
    assert!(ev(&f, &[("SourceIp", &["::ffff:10.2.3.4"])]), "an IPv4-mapped address is an IPv4 address");
    assert_eq!(f.string(), "IpAddress:aws:SourceIp:[1.2.3.4/32 10.0.0.0/8 2001:db8::/32]");
    assert_eq!(f.to_map()[&ip_key()], strs(&["10.0.0.0/8", "2001:db8::/32", "1.2.3.4/32"]));
    assert_eq!(f.name().string(), "IpAddress");
}

#[test]
fn not_ip_address_negates() {
    let f = func(parse_not_ip_address_func(ip_key(), &strs(&["10.0.0.0/8"]), ""));
    assert!(!ev(&f, &[("SourceIp", &["10.2.3.4"])]));
    assert!(ev(&f, &[("SourceIp", &["11.2.3.4"])]));
    assert!(ev(&f, &[]), "no address is outside every network");
    assert_eq!(f.name().string(), "NotIpAddress");
    let nets = vec![parse_cidr("10.0.0.0/8").unwrap()];
    assert!(new_not_ip_address_func(ip_key(), nets.clone()).is_ok());
    assert!(new_ip_address_func(ip_key(), nets).is_ok());
}

#[test]
fn ip_address_construction_errors() {
    assert_eq!(
        rejected(parse_ip_address_func(new_key(S3_PREFIX, ""), &strs(&["10.0.0.0/8"]), "")),
        "only aws:SourceIp key is allowed for IpAddress condition"
    );
    assert_eq!(
        rejected(parse_not_ip_address_func(new_key(S3_PREFIX, ""), &strs(&["10.0.0.0/8"]), "")),
        "only aws:SourceIp key is allowed for NotIpAddress condition"
    );
    assert_eq!(
        rejected(parse_ip_address_func(ip_key(), &new_value_set([Value::Int(5)]), "")),
        "value 5 must be string representation of CIDR for IpAddress condition"
    );
    assert_eq!(rejected(parse_ip_address_func(ip_key(), &strs(&["zzz"]), "")), "value zzz/32 must be CIDR string for IpAddress condition");
    assert_eq!(
        rejected(parse_not_ip_address_func(ip_key(), &strs(&["10.0.0.0/33"]), "")),
        "value 10.0.0.0/33 must be CIDR string for NotIpAddress condition"
    );
}

#[test]
fn cidr_parsing_and_networks() {
    let net = parse_cidr("10.1.2.3/8").unwrap();
    assert_eq!(net.string(), "10.0.0.0/8");
    assert!(net.includes(&parse_ip("10.9.9.9").unwrap()));
    assert!(!net.includes(&parse_ip("11.0.0.1").unwrap()));
    assert!(!net.includes(&parse_ip("2001:db8::1").unwrap()), "families do not mix");
    assert!(net.includes(&[10, 1, 1, 1]), "a four byte address works too");
    assert!(!net.includes(&[10, 1, 1]), "an address of another length matches nothing");
    assert!(net.includes(&parse_ip("::ffff:10.1.1.1").unwrap()), "an IPv4-mapped address is an IPv4 address");
    let v6 = parse_cidr("2001:db8:ffff::1/32").unwrap();
    assert_eq!(v6.string(), "2001:db8::/32");
    assert!(v6.includes(&parse_ip("2001:db8:1::5").unwrap()));
    assert!(!v6.includes(&parse_ip("10.0.0.1").unwrap()));
    assert!(!v6.includes(&[32, 1, 13, 184]), "a four byte address is not an IPv6 address");
    assert_eq!(parse_cidr("0.0.0.0/0").unwrap().string(), "0.0.0.0/0");
    assert_eq!(parse_cidr("::/0").unwrap().string(), "::/0");
    assert_eq!(parse_cidr("1.2.3.4/32").unwrap().string(), "1.2.3.4/32");
    // a network written as an IPv4-mapped IPv6 address prints and matches as IPv4
    let mapped = parse_cidr("::ffff:10.0.0.0/104").unwrap();
    assert_eq!(mapped.string(), "10.0.0.0/8");
    assert!(mapped.includes(&parse_ip("10.9.9.9").unwrap()));
    for bad in ["10.0.0.0", "10.0.0.0/", "10.0.0.0/33", "10.0.0.0/8x", "x/8", "::/129", "10.0.0.0/99999999", "10.0.0.0/-1"] {
        assert_eq!(parse_cidr(bad).unwrap_err(), format!("invalid CIDR address: {bad}"), "{bad}");
    }
    assert_eq!(parse_ip("1.2.3.4").unwrap().len(), 16);
    assert!(parse_ip("1.2.3").is_none());
    assert!(parse_ip("fe80::1%eth0").is_none(), "zones are not accepted");
}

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

fn secure() -> Key {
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

#[test]
fn functions_constructors_and_collection_traits() {
    let function = func(new_string_equals_func("", user(), &owned(&["a"])));
    let other_function = func(bool_func(secure(), true));
    assert_eq!(new_functions(function.clone()).len(), 1);
    assert_eq!(new_functions(vec![function.clone(), other_function.clone()]).len(), 2);
    assert_eq!(new_functions(new_functions([function.clone(), other_function.clone()])).len(), 2);
    let mut fs = new_functions(());
    fs.add_entry(function.clone());
    fs.add_entry(other_function.clone());
    assert_eq!(fs.len(), 2);
    
    assert_eq!((&fs).into_iter().count(), 2);
    let owned_fns: Vec<Function> = fs.clone().into_iter().collect();
    assert_eq!(owned_fns, vec![function, other_function]);
    fs.clear(); // DerefMut
    assert!(fs.is_empty());
}

#[test]
fn functions_equality_ignores_order() {
    let function = func(new_string_equals_func("", user(), &owned(&["a"])));
    let other_function = func(bool_func(secure(), true));
    let third_function = func(bool_func(secure(), false));
    assert!(new_functions([function.clone(), other_function.clone()]).equals(&new_functions([other_function.clone(), function.clone()])));
    assert!(!new_functions([function.clone(), other_function.clone()]).equals(&new_functions([function.clone(), third_function])));
    assert!(!new_functions([function.clone()]).equals(&new_functions([function.clone(), other_function.clone()])), "different sizes");
    assert_eq!(new_functions([function.clone(), other_function.clone()]).string(), format!("[{} {}]", other_function.string(), function.string()), "sorted by text");
    assert_eq!(new_functions([other_function.clone(), function.clone()]).string(), new_functions([function, other_function]).string());
}

#[test]
fn functions_json_decoding_errors() {
    let error = |text: &str| serde_json::from_str::<Functions>(text).unwrap_err().to_string();
    assert!(error("{}").contains("condition must not be empty"));
    assert!(error("null").contains("condition must not be empty"));
    assert!(error(r#"{"Nope":{"aws:username":["a"]}}"#).contains("invalid condition name 'Nope'"));
    assert!(error(r#"{"StringEquals":{"bogus":["a"]}}"#).contains("invalid condition key 'bogus'"));
    assert!(error(r#"{"StringEquals":{"aws:username":[1]}}"#).contains("value must be a string for StringEquals condition"));
    assert!(error(r#"{"StringEquals":{"aws:username":[]}}"#).contains("invalid value"));
    assert!(error("[]").contains("cannot unmarshal array into Go value of type map[string]map[string]condition.ValueSet"));
    let test_error = error(r#"{"StringEquals":[]}"#);
    assert!(test_error.contains("cannot unmarshal array into") && test_error.contains("of type map[string]condition.ValueSet"), "{test_error}");
    assert!(error(r#"{"StringEquals":{"aws:username":{"a":1}}}"#).contains("cannot unmarshal object into Go value of type []condition.Value"));
    assert!(error("{").contains("EOF") || error("{").contains("unexpected end"));
    // a null inner map is an empty set of keys: no function results
    let f: Functions = serde_json::from_str(r#"{"StringEquals":null,"Bool":{"aws:SecureTransport":[true]}}"#).unwrap();
    assert_eq!(f.len(), 1);
    // a repeated name or key replaces the earlier entry
    let f: Functions = serde_json::from_str(r#"{"StringEquals":{"aws:username":["a"]},"StringEquals":{"aws:username":["b"]}}"#).unwrap();
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].to_map()[&user()], strs(&["b"]));
}
