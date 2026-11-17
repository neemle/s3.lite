//! Condition functions: construction, validation, evaluation, text and JSON forms.
use crate::common::cv;
use s3lite_policy::domain::policy::condition::*;
use std::collections::HashMap;

fn strs(vals: &[&str]) -> ValueSet {
    NewValueSet(vals.iter().map(|v| NewStringValue(v)))
}

fn owned(vals: &[&str]) -> Vec<String> {
    vals.iter().map(std::string::ToString::to_string).collect()
}

fn func(r: Result<Function, String>) -> Function {
    r.unwrap_or_else(|e| panic!("function rejected: {e}"))
}

fn rejected(r: Result<Function, String>) -> String {
    match r {
        Ok(f) => panic!("function accepted: {f}"),
        Err(e) => e,
    }
}

fn user() -> Key {
    NewKey(AWSUsername, "")
}

fn ev(f: &Function, pairs: &[(&str, &[&str])]) -> bool {
    f.evaluate(&cv(pairs))
}

// ---- string functions ------------------------------------------------------------------------------------

#[test]
fn string_equals_matches_any_value() {
    let f = func(NewStringEqualsFunc("", user(), &owned(&["alice", "bob"])));
    assert!(ev(&f, &[("username", &["alice"])]));
    assert!(ev(&f, &[("username", &["carol", "bob"])]), "one matching request value is enough");
    assert!(!ev(&f, &[("username", &["carol"])]));
    assert!(!ev(&f, &[]), "no request value, no match");
    assert!(!ev(&f, &[("username", &["ALICE"])]), "case sensitive");
    assert_eq!(f.name().String(), "StringEquals");
    assert_eq!(f.key(), user());
}

#[test]
fn string_qualifiers() {
    let all = func(NewStringEqualsFunc(forAllValues, user(), &owned(&["alice", "bob"])));
    assert!(ev(&all, &[("username", &["alice", "bob"])]));
    assert!(ev(&all, &[("username", &["alice"])]));
    assert!(!ev(&all, &[("username", &["alice", "carol"])]), "every request value has to be listed");
    assert!(ev(&all, &[]), "ForAllValues holds for an empty request set");
    assert_eq!(all.name().String(), "ForAllValues:StringEquals");
    let any = func(NewStringEqualsFunc(forAnyValue, user(), &owned(&["alice"])));
    assert!(ev(&any, &[("username", &["alice", "carol"])]));
    assert!(!ev(&any, &[]));
    assert!(rejected(NewStringEqualsFunc("ForSome", user(), &owned(&["a"]))).contains("set qualifier"));
}

#[test]
fn string_not_equals_and_ignore_case() {
    let ne = func(NewStringNotEqualsFunc("", user(), &owned(&["alice"])));
    assert!(!ev(&ne, &[("username", &["alice"])]));
    assert!(ev(&ne, &[("username", &["bob"])]));
    assert!(ev(&ne, &[]), "a missing value is not equal");
    let ic = func(NewStringEqualsIgnoreCaseFunc("", user(), &owned(&["Alice"])));
    assert!(ev(&ic, &[("username", &["aLICE"])]));
    assert!(!ev(&ic, &[("username", &["bob"])]));
    let nic = func(NewStringNotEqualsIgnoreCaseFunc("", user(), &owned(&["Alice"])));
    assert!(!ev(&nic, &[("username", &["ALICE"])]));
    assert!(ev(&nic, &[("username", &["bob"])]));
    // Go's simple lower casing: U+0130 maps to a plain 'i'
    let dotted = func(NewStringEqualsIgnoreCaseFunc("", user(), &owned(&["\u{130}"])));
    assert!(ev(&dotted, &[("username", &["i"])]));
}

#[test]
fn string_values_may_use_policy_variables() {
    let f = func(NewStringEqualsFunc("", NewKey(S3Prefix, ""), &owned(&["home/${aws:username}/"])));
    assert!(ev(&f, &[("prefix", &["home/alice/"]), ("username", &["alice"])]));
    assert!(!ev(&f, &[("prefix", &["home/bob/"]), ("username", &["alice"])]));
    // an empty first value and an empty list leave the variable text alone
    assert!(ev(&f, &[("prefix", &["home/${aws:username}/"]), ("username", &[""])]));
    assert!(ev(&f, &[("prefix", &["home/${aws:username}/"]), ("username", &[])]));
}

#[test]
fn string_like_uses_wildcards() {
    let like = func(NewStringLikeFunc("", NewKey(S3Prefix, ""), &owned(&["home/*", "pub?ic"])));
    assert!(ev(&like, &[("prefix", &["home/alice"])]));
    assert!(ev(&like, &[("prefix", &["public"])]));
    assert!(!ev(&like, &[("prefix", &["other"])]));
    assert!(!ev(&like, &[]));
    let all = func(NewStringLikeFunc(forAllValues, NewKey(S3Prefix, ""), &owned(&["home/*"])));
    assert!(ev(&all, &[("prefix", &["home/a", "home/b"])]));
    assert!(!ev(&all, &[("prefix", &["home/a", "elsewhere"])]));
    assert!(ev(&all, &[]));
    let not_like = func(NewStringNotLikeFunc("", NewKey(S3Prefix, ""), &owned(&["home/*"])));
    assert!(!ev(&not_like, &[("prefix", &["home/a"])]));
    assert!(ev(&not_like, &[("prefix", &["x"])]));
    let any = func(NewStringLikeFunc(forAnyValue, NewKey(S3Prefix, ""), &owned(&["home/*"])));
    assert!(ev(&any, &[("prefix", &["x", "home/a"])]));
}

#[test]
fn string_functions_render_and_map() {
    let f = func(NewStringEqualsFunc("", user(), &owned(&["b", "a"])));
    assert_eq!(f.String(), r#"StringEquals:aws:username:["a" "b"]"#);
    assert_eq!(f.to_string(), f.String());
    let m = f.toMap();
    assert_eq!(m.len(), 1);
    assert_eq!(m[&user()], strs(&["a", "b"]));
    assert_eq!(f.clone_function(), f);
    // an unknown key yields no map entry
    let bogus = func(NewStringEqualsFunc("", NewKey(KeyName::from("bogus"), ""), &owned(&["a"])));
    assert!(bogus.toMap().is_empty());
    // a value needing escapes is quoted like Go
    let quoted = func(NewStringEqualsFunc("", user(), &owned(&["a\"b\n"])));
    assert_eq!(quoted.String(), r#"StringEquals:aws:username:["a\"b\n"]"#);
}

#[test]
fn string_constructors_from_value_sets() {
    assert!(newStringEqualsFunc(user(), &strs(&["a"]), "").is_ok());
    assert!(newStringNotEqualsFunc(user(), &strs(&["a"]), "").is_ok());
    assert!(newStringEqualsIgnoreCaseFunc(user(), &strs(&["a"]), "").is_ok());
    assert!(newStringNotEqualsIgnoreCaseFunc(user(), &strs(&["a"]), "").is_ok());
    assert!(newStringLikeFunc(user(), &strs(&["a"]), "").is_ok());
    assert!(newStringNotLikeFunc(user(), &strs(&["a"]), "").is_ok());
    let ints = NewValueSet([NewIntValue(1)]);
    assert_eq!(rejected(newStringEqualsFunc(user(), &ints, "")), "value must be a string for StringEquals condition");
    assert_eq!(rejected(newBinaryEqualsFunc(user(), &ints, "")), "value must be a string for BinaryEquals condition");
}

#[test]
fn string_value_validation_per_key() {
    let copy = NewKey(S3XAmzCopySource, "");
    assert!(NewStringEqualsFunc("", copy.clone(), &owned(&["bucket/object"])).is_ok());
    assert_eq!(
        rejected(NewStringEqualsFunc("", copy.clone(), &owned(&["bucket"]))),
        "invalid value 'bucket' for 's3:x-amz-copy-source' for StringEquals condition"
    );
    assert_eq!(rejected(NewStringEqualsFunc("", copy.clone(), &owned(&["ab/object"]))), "Bucket name cannot be shorter than 3 characters");
    assert!(NewStringLikeFunc("", copy.clone(), &owned(&["bucket/*"])).is_ok());
    assert!(rejected(NewStringLikeFunc("", copy, &owned(&["bucket"]))).contains("invalid value 'bucket'"), "like still checks the copy source shape");

    let sse_c = NewKey(S3XAmzServerSideEncryptionCustomerAlgorithm, "");
    assert!(NewStringEqualsFunc("", sse_c.clone(), &owned(&["AES256"])).is_ok());
    assert_eq!(
        rejected(NewStringEqualsFunc("", sse_c, &owned(&["DES"]))),
        "invalid value 'DES' for 's3:x-amz-server-side-encryption-customer-algorithm' for StringEquals condition"
    );
    let sse = NewKey(S3XAmzServerSideEncryption, "");
    assert!(NewStringEqualsFunc("", sse.clone(), &owned(&["AES256", "aws:kms"])).is_ok());
    assert!(rejected(NewStringEqualsFunc("", sse, &owned(&["rot13"]))).contains("'s3:x-amz-server-side-encryption'"));
    let dir = NewKey(S3XAmzMetadataDirective, "");
    assert!(NewStringEqualsFunc("", dir.clone(), &owned(&["COPY", "REPLACE"])).is_ok());
    assert!(rejected(NewStringEqualsFunc("", dir, &owned(&["MOVE"]))).contains("'s3:x-amz-metadata-directive'"));
    let sha = NewKey(S3XAmzContentSha256, "");
    assert!(NewStringEqualsFunc("", sha.clone(), &owned(&["UNSIGNED-PAYLOAD"])).is_ok());
    assert_eq!(
        rejected(NewStringEqualsFunc("", sha, &owned(&[""]))),
        "invalid empty value for 's3:x-amz-content-sha256' for StringEquals condition"
    );
    // wildcard operators skip the exact value checks
    assert!(NewStringLikeFunc("", NewKey(S3XAmzServerSideEncryption, ""), &owned(&["anything*"])).is_ok());
}

#[test]
fn binary_equals_compares_decoded_values() {
    let f = func(NewBinaryEqualsFunc("", user(), &owned(&["aGVsbG8="])));
    assert!(ev(&f, &[("username", &["hello"])]));
    assert!(!ev(&f, &[("username", &["aGVsbG8="])]));
    assert_eq!(f.name().String(), "BinaryEquals");
    // the wire form is base64 again
    assert_eq!(f.toMap()[&user()], strs(&["aGVsbG8="]));
    assert_eq!(rejected(NewBinaryEqualsFunc("", user(), &owned(&["aGVsbG8*"]))), "illegal base64 data at input byte 7");
    assert!(newBinaryEqualsFunc(user(), &strs(&["aGk="]), "").is_ok());
    // bytes that are not UTF-8 become replacement characters, like a Go string conversion
    let raw = func(NewBinaryEqualsFunc("", user(), &owned(&["/w=="])));
    assert!(ev(&raw, &[("username", &["\u{FFFD}"])]));
}

// ---- IP address functions --------------------------------------------------------------------------------

fn ip_key() -> Key {
    NewKey(AWSSourceIP, "")
}

#[test]
fn ip_address_matches_networks() {
    let f = func(newIPAddressFunc(ip_key(), &strs(&["10.0.0.0/8", "2001:db8::/32", "1.2.3.4"]), ""));
    assert!(ev(&f, &[("SourceIp", &["10.2.3.4"])]));
    assert!(ev(&f, &[("SourceIp", &["2001:db8::1"])]));
    assert!(ev(&f, &[("SourceIp", &["1.2.3.4"])]), "a bare address is a /32");
    assert!(!ev(&f, &[("SourceIp", &["1.2.3.5"])]));
    assert!(!ev(&f, &[("SourceIp", &["2001:db9::1"])]));
    assert!(!ev(&f, &[("SourceIp", &["not-an-ip"])]), "an unparsable address never matches");
    assert!(!ev(&f, &[("SourceIp", &["10.2.3.4", "garbage"])]));
    assert!(!ev(&f, &[]));
    assert!(ev(&f, &[("SourceIp", &["::ffff:10.2.3.4"])]), "an IPv4-mapped address is an IPv4 address");
    assert_eq!(f.String(), "IpAddress:aws:SourceIp:[1.2.3.4/32 10.0.0.0/8 2001:db8::/32]");
    assert_eq!(f.toMap()[&ip_key()], strs(&["10.0.0.0/8", "2001:db8::/32", "1.2.3.4/32"]));
    assert_eq!(f.name().String(), "IpAddress");
}

#[test]
fn not_ip_address_negates() {
    let f = func(newNotIPAddressFunc(ip_key(), &strs(&["10.0.0.0/8"]), ""));
    assert!(!ev(&f, &[("SourceIp", &["10.2.3.4"])]));
    assert!(ev(&f, &[("SourceIp", &["11.2.3.4"])]));
    assert!(ev(&f, &[]), "no address is outside every network");
    assert_eq!(f.name().String(), "NotIpAddress");
    let nets = vec![parse_cidr("10.0.0.0/8").unwrap()];
    assert!(NewNotIPAddressFunc(ip_key(), nets.clone()).is_ok());
    assert!(NewIPAddressFunc(ip_key(), nets).is_ok());
}

#[test]
fn ip_address_construction_errors() {
    assert_eq!(
        rejected(newIPAddressFunc(NewKey(S3Prefix, ""), &strs(&["10.0.0.0/8"]), "")),
        "only aws:SourceIp key is allowed for IpAddress condition"
    );
    assert_eq!(
        rejected(newNotIPAddressFunc(NewKey(S3Prefix, ""), &strs(&["10.0.0.0/8"]), "")),
        "only aws:SourceIp key is allowed for NotIpAddress condition"
    );
    assert_eq!(
        rejected(newIPAddressFunc(ip_key(), &NewValueSet([NewIntValue(5)]), "")),
        "value 5 must be string representation of CIDR for IpAddress condition"
    );
    assert_eq!(rejected(newIPAddressFunc(ip_key(), &strs(&["zzz"]), "")), "value zzz/32 must be CIDR string for IpAddress condition");
    assert_eq!(
        rejected(newNotIPAddressFunc(ip_key(), &strs(&["10.0.0.0/33"]), "")),
        "value 10.0.0.0/33 must be CIDR string for NotIpAddress condition"
    );
}

#[test]
fn cidr_parsing_and_networks() {
    let net = parse_cidr("10.1.2.3/8").unwrap();
    assert_eq!(net.ip, vec![10, 0, 0, 0]);
    assert_eq!(net.mask, vec![255, 0, 0, 0]);
    assert_eq!(net.String(), "10.0.0.0/8");
    assert!(net.Contains(&parse_ip("10.9.9.9").unwrap()));
    assert!(!net.Contains(&parse_ip("11.0.0.1").unwrap()));
    assert!(!net.Contains(&parse_ip("2001:db8::1").unwrap()), "families do not mix");
    assert!(net.Contains(&[10, 1, 1, 1]), "a four byte address works too");
    let v6 = parse_cidr("2001:db8:ffff::1/32").unwrap();
    assert_eq!(v6.String(), "2001:db8::/32");
    assert!(v6.Contains(&parse_ip("2001:db8:1::5").unwrap()));
    assert!(!v6.Contains(&parse_ip("10.0.0.1").unwrap()));
    assert_eq!(parse_cidr("0.0.0.0/0").unwrap().String(), "0.0.0.0/0");
    assert_eq!(parse_cidr("::/0").unwrap().String(), "::/0");
    assert_eq!(parse_cidr("1.2.3.4/32").unwrap().String(), "1.2.3.4/32");
    // a network written as an IPv4-mapped IPv6 address prints and matches as IPv4
    let mapped = parse_cidr("::ffff:10.0.0.0/104").unwrap();
    assert_eq!(mapped.String(), "10.0.0.0/8");
    assert!(mapped.Contains(&parse_ip("10.9.9.9").unwrap()));
    for bad in ["10.0.0.0", "10.0.0.0/", "10.0.0.0/33", "10.0.0.0/8x", "x/8", "::/129", "10.0.0.0/99999999", "10.0.0.0/-1"] {
        assert_eq!(parse_cidr(bad).unwrap_err(), format!("invalid CIDR address: {bad}"), "{bad}");
    }
    assert_eq!(parse_ip("1.2.3.4").unwrap().len(), 16);
    assert!(parse_ip("1.2.3").is_none());
    assert!(parse_ip("fe80::1%eth0").is_none(), "zones are not accepted");
}

#[test]
fn malformed_networks_are_inert() {
    let broken = IpNet { ip: vec![1, 2, 3], mask: vec![255] };
    assert_eq!(broken.String(), "<nil>");
    assert!(!broken.Contains(&[1, 2, 3, 4]));
    let odd_mask = IpNet { ip: vec![10, 0, 0, 0], mask: vec![255, 255] };
    assert_eq!(odd_mask.String(), "<nil>");
    assert!(!odd_mask.Contains(&[10, 0, 0, 1]));
    let v6_ip = IpNet { ip: parse_ip("2001:db8::").unwrap(), mask: vec![255; 4] };
    assert_eq!(v6_ip.String(), "<nil>");
}

// ---- numeric functions -----------------------------------------------------------------------------------

fn max_keys() -> Key {
    NewKey(S3MaxKeys, "")
}

#[test]
fn numeric_comparisons() {
    let cases: Vec<(&str, Function, [bool; 3])> = vec![
        ("NumericEquals", NewNumericEqualsFunc(max_keys(), 5), [false, true, false]),
        ("NumericNotEquals", NewNumericNotEqualsFunc(max_keys(), 5), [true, false, true]),
        ("NumericLessThan", NewNumericLessThanFunc(max_keys(), 5), [true, false, false]),
        ("NumericLessThanEquals", NewNumericLessThanEqualsFunc(max_keys(), 5), [true, true, false]),
        ("NumericGreaterThan", NewNumericGreaterThanFunc(max_keys(), 5), [false, false, true]),
        ("NumericGreaterThanEquals", NewNumericGreaterThanEqualsFunc(max_keys(), 5), [false, true, true]),
    ];
    for (name, f, [lt, eq, gt]) in cases {
        assert_eq!(f.name().String(), name);
        assert_eq!(ev(&f, &[("max-keys", &["4"])]), lt, "{name} 4");
        assert_eq!(ev(&f, &[("max-keys", &["5"])]), eq, "{name} 5");
        assert_eq!(ev(&f, &[("max-keys", &["6"])]), gt, "{name} 6");
        assert!(!ev(&f, &[("max-keys", &["many"])]), "{name} with text");
        assert!(!ev(&f, &[]), "{name} without a value");
        assert_eq!(f.String(), format!("{name}:false:s3:max-keys:5"));
        assert_eq!(f.toMap()[&max_keys()], NewValueSet([NewIntValue(5)]));
    }
}

#[test]
fn numeric_greater_than_if_exists() {
    let f = NewNumericGreaterThanIfExistsFunc(max_keys(), 5);
    assert!(ev(&f, &[]), "an absent key passes the IfExists form");
    assert!(ev(&f, &[("max-keys", &["9"])]));
    assert!(!ev(&f, &[("max-keys", &["1"])]));
    assert_eq!(f.name().String(), "NumericGreaterThan", "the direct constructor keeps the plain name");
    assert_eq!(f.String(), "NumericGreaterThan:true:s3:max-keys:5");
    let named = func(newNumericGreaterThanIfExistsFunc(max_keys(), &strs(&["5"]), ""));
    assert_eq!(named.name().String(), "NumericGreaterThanIfExists");
    assert!(ev(&named, &[]));
}

#[test]
fn numeric_values_from_value_sets() {
    assert_eq!(func(newNumericEqualsFunc(max_keys(), &NewValueSet([NewIntValue(7)]), "")).String(), "NumericEquals:false:s3:max-keys:7");
    assert_eq!(func(newNumericNotEqualsFunc(max_keys(), &strs(&["-7"]), "")).String(), "NumericNotEquals:false:s3:max-keys:-7");
    assert!(newNumericLessThanFunc(max_keys(), &strs(&["1"]), "").is_ok());
    assert!(newNumericLessThanEqualsFunc(max_keys(), &strs(&["1"]), "").is_ok());
    assert!(newNumericGreaterThanFunc(max_keys(), &strs(&["1"]), "").is_ok());
    assert!(newNumericGreaterThanEqualsFunc(max_keys(), &strs(&["1"]), "").is_ok());
    assert_eq!(
        rejected(newNumericEqualsFunc(max_keys(), &strs(&["x"]), "")),
        r#"value x must be a int for NumericEquals condition: strconv.Atoi: parsing "x": invalid syntax"#
    );
    assert_eq!(
        rejected(newNumericEqualsFunc(max_keys(), &NewValueSet([NewBoolValue(true)]), "")),
        "value true must be a int for NumericEquals condition"
    );
    assert_eq!(
        rejected(newNumericEqualsFunc(max_keys(), &NewValueSet([NewIntValue(1), NewIntValue(2)]), "")),
        "only one value is allowed for NumericEquals condition"
    );
    assert_eq!(
        rejected(newNumericEqualsFunc(max_keys(), &ValueSet::default(), "")),
        "only one value is allowed for NumericEquals condition"
    );
}

// ---- date functions --------------------------------------------------------------------------------------

fn now_key() -> Key {
    NewKey(AWSCurrentTime, "")
}

fn date(ctor: fn(Key, &ValueSet, &str) -> Result<Function, String>, v: &str) -> Function {
    func(ctor(now_key(), &strs(&[v]), ""))
}

#[test]
fn date_comparisons() {
    let base = "2020-01-01T00:00:00Z";
    let before = [("CurrentTime", &["2019-12-31T23:59:59Z"][..])];
    let same = [("CurrentTime", &["2020-01-01T00:00:00Z"][..])];
    let after = [("CurrentTime", &["2020-01-01T00:00:01Z"][..])];
    let cases: Vec<(&str, fn(Key, &ValueSet, &str) -> Result<Function, String>, [bool; 3])> = vec![
        ("DateEquals", newDateEqualsFunc, [false, true, false]),
        ("DateNotEquals", newDateNotEqualsFunc, [true, false, true]),
        ("DateLessThan", newDateLessThanFunc, [true, false, false]),
        ("DateLessThanEquals", newDateLessThanEqualsFunc, [true, true, false]),
        ("DateGreaterThan", newDateGreaterThanFunc, [false, false, true]),
        ("DateGreaterThanEquals", newDateGreaterThanEqualsFunc, [false, true, true]),
    ];
    for (name, ctor, [lt, eq, gt]) in cases {
        let f = date(ctor, base);
        assert_eq!(f.name().String(), name);
        assert_eq!(ev(&f, &before), lt, "{name} before");
        assert_eq!(ev(&f, &same), eq, "{name} same");
        assert_eq!(ev(&f, &after), gt, "{name} after");
        assert!(!ev(&f, &[("CurrentTime", &["not a time"])]), "{name} garbage");
        assert!(!ev(&f, &[]), "{name} absent");
        assert_eq!(f.String(), format!("{name}:aws:CurrentTime:{base}"));
        assert_eq!(f.toMap()[&now_key()], strs(&[base]));
    }
}

#[test]
fn date_zones_and_fractions() {
    let f = date(newDateEqualsFunc, "2020-01-01T00:00:00Z");
    assert!(ev(&f, &[("CurrentTime", &["2020-01-01T01:00:00+01:00"])]), "the same instant in another zone");
    assert!(ev(&f, &[("CurrentTime", &["2019-12-31T16:30:00-07:30"])]));
    assert!(!ev(&f, &[("CurrentTime", &["2020-01-01T00:00:00.5Z"])]));
    let gt = date(newDateGreaterThanFunc, "2020-01-01T00:00:00Z");
    assert!(ev(&gt, &[("CurrentTime", &["2020-01-01T00:00:00.000000001Z"])]));
    assert!(ev(&gt, &[("CurrentTime", &["2020-01-01T00:00:00,5Z"])]), "a comma is accepted as the decimal sign");
    assert!(ev(&gt, &[("CurrentTime", &["2020-01-01T00:00:00.123456789012Z"])]), "digits beyond nanoseconds are cut");
    assert!(ev(&gt, &[("CurrentTime", &["2020-01-01T1:02:03Z"])]), "the hour may have one digit");
    // the stored zone is kept in the text form
    let offset = date(newDateEqualsFunc, "2020-01-01T02:00:00+02:00");
    assert_eq!(offset.String(), "DateEquals:aws:CurrentTime:2020-01-01T02:00:00+02:00");
    assert!(ev(&offset, &[("CurrentTime", &["2020-01-01T00:00:00Z"])]));
    let negative = date(newDateEqualsFunc, "2019-12-31T16:30:00-07:30");
    assert_eq!(negative.String(), "DateEquals:aws:CurrentTime:2019-12-31T16:30:00-07:30");
    // leap years
    assert!(newDateEqualsFunc(now_key(), &strs(&["2020-02-29T00:00:00Z"]), "").is_ok());
    assert!(newDateEqualsFunc(now_key(), &strs(&["2000-02-29T00:00:00Z"]), "").is_ok());
    assert!(newDateEqualsFunc(now_key(), &strs(&["2021-02-29T00:00:00Z"]), "").is_err());
    assert!(newDateEqualsFunc(now_key(), &strs(&["1900-02-29T00:00:00Z"]), "").is_err());
    assert!(newDateEqualsFunc(now_key(), &strs(&["2021-04-31T00:00:00Z"]), "").is_err());
    // dates before 1970 and years far apart order correctly
    let old = date(newDateLessThanFunc, "1969-12-31T23:59:59Z");
    assert!(ev(&old, &[("CurrentTime", &["1960-06-15T12:00:00Z"])]));
    assert!(!ev(&old, &[("CurrentTime", &["1970-01-01T00:00:00Z"])]));
}

#[test]
fn date_parse_errors_use_go_wording() {
    let err = |v: &str| rejected(newDateEqualsFunc(now_key(), &strs(&[v]), ""));
    let prefix = |v: &str| format!("value {v} must be a time.Time string for DateEquals condition: parsing time ");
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
    ] {
        let e = err(input);
        assert!(e.starts_with(&prefix(input)), "{input}: {e}");
        assert!(e.contains(needle), "{input}: {e} lacks {needle}");
    }
    // non ASCII bytes are shown as \x escapes in the quoted text
    let e = err("2020-01-01T00:00:00\u{e9}");
    assert!(e.contains("\\xc3\\xa9"), "{e}");
}

#[test]
fn date_construction_errors() {
    assert_eq!(
        rejected(newDateEqualsFunc(now_key(), &NewValueSet([NewIntValue(5)]), "")),
        "value 5 must be a time.Time for DateEquals condition"
    );
    assert_eq!(
        rejected(newDateEqualsFunc(now_key(), &strs(&["2020-01-01T00:00:00Z", "2021-01-01T00:00:00Z"]), "")),
        "only one value is allowed for DateEquals condition"
    );
    assert!(newDateNotEqualsFunc(now_key(), &strs(&["2020-01-01T00:00:00Z"]), "").is_ok());
}

// ---- Bool and Null ---------------------------------------------------------------------------------------

fn secure() -> Key {
    NewKey(AWSSecureTransport, "")
}

#[test]
fn bool_function_compares_the_first_request_value_textually() {
    let f = func(NewBoolFunc(secure(), true));
    assert!(ev(&f, &[("SecureTransport", &["true"])]));
    assert!(!ev(&f, &[("SecureTransport", &["false"])]));
    assert!(!ev(&f, &[("SecureTransport", &["TRUE"])]), "the text has to be identical");
    assert!(!ev(&f, &[]));
    assert_eq!(f.String(), "Bool:aws:SecureTransport:true");
    assert_eq!(f.name().String(), "Bool");
    assert_eq!(f.toMap()[&secure()], strs(&["true"]));
    let from_text = func(newBooleanFunc(secure(), &strs(&["T"]), ""));
    assert!(ev(&from_text, &[("SecureTransport", &["T"])]));
    assert!(!ev(&from_text, &[("SecureTransport", &["true"])]));
    let bogus = func(newBooleanFunc(NewKey(KeyName::from("aws:SecureTransport"), ""), &strs(&["false"]), ""));
    assert!(ev(&bogus, &[("SecureTransport", &["false"])]));
}

#[test]
fn bool_function_construction_errors() {
    assert_eq!(rejected(newBooleanFunc(user(), &strs(&["true"]), "")), "only aws:SecureTransport key is allowed for Bool condition");
    assert_eq!(rejected(newBooleanFunc(secure(), &strs(&["true", "false"]), "")), "only one value is allowed for boolean condition");
    assert_eq!(rejected(newBooleanFunc(secure(), &ValueSet::default(), "")), "only one value is allowed for boolean condition");
    assert_eq!(rejected(newBooleanFunc(secure(), &strs(&["yes"]), "")), "value must be a boolean string for boolean condition");
    assert_eq!(rejected(newBooleanFunc(secure(), &NewValueSet([NewIntValue(1)]), "")), "value must be a boolean for boolean condition");
    assert!(newBooleanFunc(secure(), &NewValueSet([NewBoolValue(false)]), "").is_ok());
    assert!(NewBoolFunc(user(), true).is_err());
}

#[test]
fn null_function_checks_presence() {
    let absent = func(NewNullFunc(NewKey(S3Prefix, ""), true));
    assert!(ev(&absent, &[]));
    assert!(!ev(&absent, &[("prefix", &["x"])]));
    let present = func(NewNullFunc(NewKey(S3Prefix, ""), false));
    assert!(!ev(&present, &[]));
    assert!(ev(&present, &[("prefix", &["x"])]));
    assert_eq!(absent.String(), "Null:s3:prefix:true");
    assert_eq!(absent.name().String(), "Null");
    assert_eq!(absent.toMap()[&NewKey(S3Prefix, "")], NewValueSet([NewBoolValue(true)]));
    assert!(newNullFunc(NewKey(S3Prefix, ""), &strs(&["false"]), "").is_ok());
    assert_eq!(rejected(newNullFunc(NewKey(S3Prefix, ""), &strs(&["maybe"]), "")), "value must be a boolean string for Null condition");
    assert_eq!(rejected(newNullFunc(NewKey(S3Prefix, ""), &NewValueSet([NewIntValue(1)]), "")), "value must be a boolean for Null condition");
    assert_eq!(rejected(newNullFunc(NewKey(S3Prefix, ""), &ValueSet::default(), "")), "only one value is allowed for Null condition");
    let bogus = func(NewNullFunc(NewKey(KeyName::from("bogus"), ""), true));
    assert!(bogus.toMap().is_empty());
}

// ---- Functions -------------------------------------------------------------------------------------------

#[test]
fn functions_are_a_conjunction() {
    let a = func(NewStringEqualsFunc("", user(), &owned(&["alice"])));
    let b = func(NewBoolFunc(secure(), true));
    let all = NewFunctions([a.clone(), b.clone()]);
    assert!(all.Evaluate(&cv(&[("username", &["alice"]), ("SecureTransport", &["true"])])));
    assert!(!all.Evaluate(&cv(&[("username", &["alice"]), ("SecureTransport", &["false"])])));
    assert!(!all.Evaluate(&cv(&[("SecureTransport", &["true"])])));
    assert!(NewFunctions(()).Evaluate(&HashMap::new()), "no function, no restriction");
    assert!(NewFunctions(()).IsEmpty() && NewFunctions(()).is_empty());
    assert_eq!(all.Keys(), NewKeySet([user(), secure()]));
}

#[test]
fn functions_constructors_and_collection_traits() {
    let a = func(NewStringEqualsFunc("", user(), &owned(&["a"])));
    let b = func(NewBoolFunc(secure(), true));
    assert_eq!(NewFunctions(a.clone()).len(), 1);
    assert_eq!(NewFunctions(vec![a.clone(), b.clone()]).len(), 2);
    assert_eq!(NewFunctions(NewFunctions([a.clone(), b.clone()])).len(), 2);
    let mut fs = NewFunctions(());
    fs.Add(a.clone());
    fs.Add(b.clone());
    assert_eq!(fs.len(), 2);
    let by_ref: Vec<&Function> = (&fs).into_iter().collect();
    assert_eq!(by_ref.len(), 2);
    let owned_fns: Vec<Function> = fs.clone().into_iter().collect();
    assert_eq!(owned_fns, vec![a, b]);
    assert_eq!(fs.Clone(), fs);
    fs.clear(); // DerefMut
    assert!(fs.is_empty());
}

#[test]
fn functions_equality_ignores_order() {
    let a = func(NewStringEqualsFunc("", user(), &owned(&["a"])));
    let b = func(NewBoolFunc(secure(), true));
    let c = func(NewBoolFunc(secure(), false));
    assert!(NewFunctions([a.clone(), b.clone()]).Equals(&NewFunctions([b.clone(), a.clone()])));
    assert!(!NewFunctions([a.clone(), b.clone()]).Equals(&NewFunctions([a.clone(), c])));
    assert!(!NewFunctions([a.clone()]).Equals(&NewFunctions([a.clone(), b.clone()])), "different sizes");
    assert_eq!(NewFunctions([a.clone(), b.clone()]).String(), format!("[{} {}]", b.String(), a.String()), "sorted by text");
    assert_eq!(NewFunctions([b.clone(), a.clone()]).String(), NewFunctions([a.clone(), b.clone()]).String());
}

#[test]
fn functions_json_form() {
    let fs = NewFunctions([
        func(NewStringEqualsFunc("", user(), &owned(&["b", "a"]))),
        func(NewBoolFunc(secure(), true)),
        NewNumericLessThanFunc(max_keys(), 3),
        func(NewStringEqualsFunc(forAllValues, NewKey(S3Prefix, ""), &owned(&["x"]))),
    ]);
    let text = String::from_utf8(fs.MarshalJSON().unwrap()).unwrap();
    assert_eq!(
        text,
        r#"{"Bool":{"aws:SecureTransport":["true"]},"ForAllValues:StringEquals":{"s3:prefix":["x"]},"NumericLessThan":{"s3:max-keys":[3]},"StringEquals":{"aws:username":["a","b"]}}"#
    );
    let back: Functions = serde_json::from_str(&text).unwrap();
    assert!(back.Equals(&fs), "{back:?}");
    assert_eq!(serde_json::to_string(&fs).unwrap(), text);
    assert_eq!(NewFunctions(()).MarshalJSON().unwrap(), b"{}");
    // a function without values cannot be encoded
    let empty = NewFunctions(func(NewStringEqualsFunc("", user(), &[])));
    assert_eq!(empty.MarshalJSON().unwrap_err().to_string(), "invalid value set map[]");
    assert!(serde_json::to_string(&empty).is_err());
}

#[test]
fn functions_json_decoding_errors() {
    let err = |s: &str| serde_json::from_str::<Functions>(s).unwrap_err().to_string();
    assert!(err("{}").contains("condition must not be empty"));
    assert!(err("null").contains("condition must not be empty"));
    assert!(err(r#"{"Nope":{"aws:username":["a"]}}"#).contains("invalid condition name 'Nope'"));
    assert!(err(r#"{"StringEquals":{"bogus":["a"]}}"#).contains("invalid condition key 'bogus'"));
    assert!(err(r#"{"StringEquals":{"aws:username":[1]}}"#).contains("value must be a string for StringEquals condition"));
    assert!(err(r#"{"StringEquals":{"aws:username":[]}}"#).contains("invalid value"));
    assert!(err("[]").contains("cannot unmarshal array into Go value of type map[string]map[string]condition.ValueSet"));
    let e = err(r#"{"StringEquals":[]}"#);
    assert!(e.contains("cannot unmarshal array into") && e.contains("of type map[string]condition.ValueSet"), "{e}");
    assert!(err(r#"{"StringEquals":{"aws:username":{"a":1}}}"#).contains("cannot unmarshal object into Go value of type []condition.Value"));
    assert!(err("{").contains("EOF") || err("{").contains("unexpected end"));
    // a null inner map is an empty set of keys: no function results
    let f: Functions = serde_json::from_str(r#"{"StringEquals":null,"Bool":{"aws:SecureTransport":[true]}}"#).unwrap();
    assert_eq!(f.len(), 1);
    // a repeated name or key replaces the earlier entry
    let f: Functions = serde_json::from_str(r#"{"StringEquals":{"aws:username":["a"]},"StringEquals":{"aws:username":["b"]}}"#).unwrap();
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].toMap()[&user()], strs(&["b"]));
}
