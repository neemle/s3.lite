use s3lite_policy::domain::policy::condition::*;
use crate::common::{bool_func, cv};
use std::collections::HashMap;

pub(super) fn strs(values: &[&str]) -> ValueSet {
    new_value_set(values.iter().map(|value_set| new_string_value(value_set)))
}

pub(super) fn owned(values: &[&str]) -> Vec<String> {
    values.iter().map(std::string::ToString::to_string).collect()
}

pub(super) fn func(value: Result<Function, String>) -> Function {
    value.unwrap_or_else(|error| panic!("function rejected: {error}"))
}

pub(super) fn rejected(value: Result<Function, String>) -> String {
    match value {
        Ok(f) => panic!("function accepted: {f}"),
        Err(error) => error,
    }
}

pub(super) fn user() -> Key {
    new_key(AWS_USERNAME, "")
}

pub(super) fn ev(f: &Function, pairs: &[(&str, &[&str])]) -> bool {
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

pub(super) fn ip_key() -> Key {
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
