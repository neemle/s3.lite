//! Panic paths: hostile request values and documents must never panic the evaluator or the parsers.
//!
//! The engine runs on request threads with attacker influenced input (headers become condition values, policy
//! documents come from the admin API), so a panic here is a remote crash of the request, or of the node when
//! it happens inside a lock. Every case runs through `catch_panic` and has to come back `Ok`.
use crate::common::{args_cv, cv, resource_strings};
use s3lite_policy::domain::policy::{
    ALLOW, BucketPolicy, GET_OBJECT_ACTION, Policy, Statement, action, new_action_set,
    new_principal, new_resource, parse_bucket_policy_config, parse_config, parse_config_strict,
    parse_resource, resource,
};
use s3lite_policy::domain::policy::condition::{
    AWS_CURRENT_TIME, Functions, S3_PREFIX, key, new_date_equals_func, new_date_greater_than_func,
    new_date_less_than_equals_func, new_key, new_string_value, new_value_set,
};
use base64::Engine as _;
use std::fmt::Write as _;
use s3lite_testkit::catch_panic;

/// Strings that stress byte slicing: multi-byte characters at every offset, truncation, NUL, huge values.
fn hostile_strings() -> Vec<String> {
    let mut malformed_inputs: Vec<String> = [
        "", "\u{0}", "\u{e9}", "\u{e9}0:00xx", "+\u{e9}:00", "+\u{e9}:a\u{e9}", "Z\u{e9}", "\u{1F600}", "${", "${}", "${\u{e9}}", "$${a}",
        "2020-01-01T00:00:00\u{e9}0:00xx", "2020-01-01T00:00:00+\u{e9}:00", "2020-01-01T00:00:00+0\u{e9}:00",
        "2020-01-01T00:00:00+01:\u{e9}", "2020-01-01T00:00:00.\u{e9}Z", "2020-01-01T00:00:00,9\u{e9}", "\u{e9}020-01-01T00:00:00Z",
        "2020-\u{e9}-01T00:00:00Z", "2020-01-01T\u{e9}:00:00Z", "10.0.0.\u{e9}", "::\u{e9}", "1\u{e9}", "-\u{e9}", "%\u{e9}",
        "\u{ff}\u{fe}", "\\", "\\u", "\\ud800", "*", "?", "**", "a*?*b", "arn:aws:s3:::\u{e9}", "arn:aws:s3:::*\u{e9}/",
    ]
    .iter()
    .map(std::string::ToString::to_string)
    .collect();
    malformed_inputs.push("a".repeat(100_000));
    malformed_inputs.push("\u{e9}".repeat(50_001));
    malformed_inputs.push("2020-01-01T00:00:00".to_string() + &"9".repeat(5000));
    malformed_inputs
}

fn no_panic<R>(what: &str, f: impl FnOnce() -> R) {
    if let Err(message) = catch_panic(f) {
        panic!("{what} panicked: {message}");
    }
}

#[test]
fn date_conditions_survive_hostile_values() {
    let key = new_key(AWS_CURRENT_TIME, "");
    for ctor in [new_date_equals_func, new_date_greater_than_func, new_date_less_than_equals_func] {
        let f = ctor(key.clone(), &new_value_set([new_string_value("2020-01-01T00:00:00Z")]), "").unwrap();
        for hostile_string in hostile_strings() {
            no_panic(&format!("evaluating {:?}", hostile_string.chars().take(30).collect::<String>()), || {
                assert!(!f.evaluate(&cv(&[("CurrentTime", &[hostile_string.as_str()])])), "garbage must not satisfy a date condition");
            });
            no_panic("constructing", || {
                let _ = ctor(key.clone(), &new_value_set([new_string_value(&hostile_string)]), "");
            });
        }
    }
}

#[test]
fn multibyte_zone_offsets_are_parse_errors_not_panics() {
    // regression: the offset digits were cut out of the text by byte index, which panics inside a character
    let key = new_key(AWS_CURRENT_TIME, "");
    for bad in ["2020-01-01T00:00:00\u{e9}0:00xx", "2020-01-01T00:00:00+\u{e9}:a\u{e9}", "2020-01-01T00:00:00+0\u{e9}:00"] {
        let error = new_date_equals_func(key.clone(), &new_value_set([new_string_value(bad)]), "").unwrap_err();
        assert!(error.contains("as \"Z07:00\""), "{bad:?}: {error}");
    }
}

#[test]
fn empty_request_value_lists_do_not_panic_policy_variables() {
    // regression: `${aws:username}` indexed the first request value without checking that there was one
    let empty = cv(&[("username", &[])]);
    let resource = new_resource("home/${aws:username}/*");
    no_panic("resource variable", || assert!(!resource.match_("home/alice/x", &empty)));
    assert!(resource.match_("home/${aws:username}/x", &empty), "the variable stays literal");
    let f = new_string_equals_func("", new_key(S3_PREFIX, ""), &["home/${aws:username}/".to_string()]).unwrap();
    no_panic("condition variable", || {
        assert!(!f.evaluate(&cv(&[("prefix", &["home/alice/"]), ("username", &[])])));
    });
    let state = Statement {
        effect: ALLOW,
        actions: new_action_set(GET_OBJECT_ACTION),
        resources: resource_strings(&["home/${aws:username}/*"]),
        ..Default::default()
    };
    no_panic("statement", || {
        assert!(!state.is_allowed(&args_cv(GET_OBJECT_ACTION, "home", "alice/x", empty.clone())));
    });
}

#[test]
fn resources_and_patterns_survive_hostile_text() {
    for hostile_string in hostile_strings() {
        no_panic("ParseResource", || {
            let _ = parse_resource(&hostile_string);
        });
        let resource = new_resource(&hostile_string);
        no_panic("Resource::Match", || {
            let _ = resource.match_("bucket/object", &cv(&[("username", &["u"])]));
            let _ = resource.match_resource(&hostile_string);
            let _ = resource.is_valid();
            let _ = resource.validate_bucket("bucket");
            let _ = resource.string();
        });
        no_panic("Action", || {
            let action = Action::from(hostile_string.as_str());
            let _ = (action.is_valid(), action.is_object_action(), AdminAction::from(hostile_string.as_str()).is_valid(), AdminAction::from(hostile_string.as_str()).has_resource());
            let _ = new_action_set(action).match_(GET_OBJECT_ACTION);
        });
        no_panic("Principal", || {
            let _ = new_principal(hostile_string.as_str()).match_(&hostile_string);
        });
    }
}

#[test]
fn hostile_documents_are_rejected_without_panicking() {
    let base = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],"Condition":{"StringEquals":{"aws:username":["a"]},"DateGreaterThan":{"aws:CurrentTime":["2020-01-01T00:00:00Z"]}}}]}"#;
    let bytes = base.as_bytes();
    // truncate at every offset
    for n in 0..=bytes.len() {
        let prefix = &bytes[..n];
        no_panic("ParseConfig prefix", || {
            let _ = parse_config(prefix);
            let _ = parse_config_strict(prefix);
            let _ = parse_bucket_policy_config(prefix, "b");
            let _ = Policy::unmarshal_json(prefix);
            let _ = BucketPolicy::unmarshal_json(prefix);
        });
    }
    // flip every byte to a few troublesome values, including invalid UTF-8 and multi-byte lead bytes
    for i in 0..bytes.len() {
        for replication in [0x00u8, 0x22, 0x5c, 0x7b, 0x7d, 0xc3, 0xff] {
            let mut doc = bytes.to_vec();
            doc[i] = replication;
            no_panic("ParseConfig mutation", || {
                let _ = parse_config(doc.as_slice());
                let _ = parse_config_strict(doc.as_slice());
                let _ = parse_bucket_policy_config(doc.as_slice(), "b");
            });
        }
    }
}

#[test]
fn deeply_nested_documents_stay_within_a_worker_stack() {
    // request workers run on 2 MiB stacks; a deeply nested document must be rejected or accepted without a stack overflow
    let run = |doc: String| {
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                let _ = parse_config(doc.as_bytes());
                let _ = parse_config_strict(doc.as_bytes());
                let _ = Policy::unmarshal_json(doc.as_bytes());
                let _ = parse_bucket_policy_config(doc.as_bytes(), "b");
                let _ = serde_json::from_str::<Functions>(&doc);
            })
            .unwrap()
            .join()
            .expect("no panic or abort on a deep document");
    };
    for depth in [100usize, 999, 1_000, 1_001, 5_000, 10_000, 100_000] {
        run(format!("{{\"Statement\":[{{\"Action\":{}1{}}}]}}", "[".repeat(depth), "]".repeat(depth)));
        run(format!("{{\"Statement\":[{{\"Condition\":{{\"StringEquals\":{{\"aws:username\":{}1{}}}}}}}]}}", "[".repeat(depth), "]".repeat(depth)));
        run(format!("{}{}", "{\"a\":".repeat(depth), "}".repeat(depth)));
        run("[".repeat(depth));
    }
}

#[test]
fn panicking_helper_reports_the_message() {
    // the harness itself: a panic inside the closure is caught and its text kept
    let panic_result = catch_panic(|| -> u8 { panic!("boom {}", 1) });
    assert_eq!(panic_result, Err("boom 1".to_string()));
}
