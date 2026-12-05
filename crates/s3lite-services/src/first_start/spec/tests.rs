//! The parser of the first-start environment variables.
use super::*;
use std::collections::HashMap;

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(k, value)| (k.to_string(), value.to_string())).collect()
}

fn parse(pairs: &[(&str, &str)]) -> Result<BootstrapSpec, SpecErrors> {
    let vars = env(pairs);
    parse_env(&|k: &str| vars.get(k).cloned())
}

fn msg(pairs: &[(&str, &str)]) -> String {
    parse(pairs).unwrap_err().to_string()
}

#[test]
fn nothing_set_is_an_empty_spec() {
    assert!(parse(&[]).unwrap().is_empty());
}

#[test]
fn several_buckets_with_flags() {
    let spec = parse(&[(ENV_BUCKETS, "photos, logs:versioning ,vault:lock,a.b-c:versioning+lock")]).unwrap();
    let got: Vec<(&str, bool, bool)> = spec
        .buckets
        .iter()
        .map(|bucket| (bucket.name.as_str(), bucket.versioning, bucket.object_lock))
        .collect();
    assert_eq!(
        got,
        vec![
            ("photos", false, false),
            ("logs", true, false),
            ("vault", true, true),
            ("a.b-c", true, true)
        ]
    );
}

#[test]
fn invalid_bucket_names_are_rejected_with_entry_position() {
    for bad in [
        "ab",
        "Photos",
        "-abc",
        "abc-",
        "a..b",
        "192.168.1.1",
        ".s3lite.sys",
        "a_b",
        "x".repeat(64).as_str(),
    ] {
        let message = msg(&[(ENV_BUCKETS, &format!("good-one,{bad}"))]);
        assert!(message.starts_with("S3LITE_DEFAULT_BUCKETS: entry 2"), "{bad}: {message}");
        assert!(message.contains("not a valid S3 bucket name"), "{bad}: {message}");
    }
}

#[test]
fn empty_entry_duplicate_and_unknown_flag() {
    assert!(msg(&[(ENV_BUCKETS, "abc,,def")]).contains("entry 2"));
    assert!(msg(&[(ENV_BUCKETS, "abc,def,")]).contains("empty entry"));
    assert!(msg(&[(ENV_BUCKETS, "abc,abc:lock")]).contains("listed more than once"));
    assert!(msg(&[(ENV_BUCKETS, "abc:worm")]).contains("unknown flag \"worm\""));
    assert!(msg(&[(ENV_BUCKETS, "abc:")]).contains("unknown flag"));
}

#[test]
fn all_problems_are_reported_in_one_pass() {
    let message = msg(&[(ENV_BUCKETS, "AB"), (ENV_ACCESS_KEY, "ak")]);
    assert!(
        message.contains("S3LITE_DEFAULT_BUCKETS") && message.contains("S3LITE_DEFAULT_SECRET_KEY"),
        "{message}"
    );
}

#[test]
fn access_key_pair_is_both_or_none() {
    assert!(msg(&[(ENV_ACCESS_KEY, "appkey")]).contains("S3LITE_DEFAULT_SECRET_KEY: must be set together"));
    assert!(msg(&[(ENV_SECRET_KEY, "appsecret")]).contains("S3LITE_DEFAULT_ACCESS_KEY: must be set together"));
    let spec = parse(&[(ENV_ACCESS_KEY, "appkey"), (ENV_SECRET_KEY, "appsecret")]).unwrap();
    let k = spec.access_key.unwrap();
    assert_eq!((k.access_key.as_str(), k.secret_key.expose()), ("appkey", "appsecret"));
}

#[test]
fn access_key_rules_and_secrets_stay_out_of_messages() {
    let message = msg(&[(ENV_ACCESS_KEY, "a,"), (ENV_SECRET_KEY, "tops3cr")]);
    assert!(
        message.contains("length must be between 3 and 20") && message.contains("'=' or ','"),
        "{message}"
    );
    assert!(message.contains("at least 8 characters"), "{message}");
    assert!(!message.contains("tops3cr"), "secret leaked: {message}");
    assert!(msg(&[
        (ENV_ACCESS_KEY, "a-very-long-access-key-x"),
        (ENV_SECRET_KEY, "longenough")
    ])
    .contains("between 3 and 20"));
}

#[test]
fn debug_output_redacts_the_secret() {
    let spec = parse(&[(ENV_ACCESS_KEY, "appkey"), (ENV_SECRET_KEY, "hunter2hunter2")]).unwrap();
    assert!(!format!("{spec:?}").contains("hunter2"));
}

#[test]
fn extra_key_must_not_equal_root() {
    let spec = parse(&[(ENV_ACCESS_KEY, "rootuser"), (ENV_SECRET_KEY, "appsecret")]).unwrap();
    let error = spec.check_against_root("rootuser").unwrap_err();
    assert_eq!(error.var, ENV_ACCESS_KEY);
    assert!(spec.check_against_root("someone-else").is_ok());
    assert!(parse(&[]).unwrap().check_against_root("rootuser").is_ok());
}
