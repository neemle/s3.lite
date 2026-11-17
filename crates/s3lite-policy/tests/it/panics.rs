//! Panic paths: hostile request values and documents must never panic the evaluator or the parsers.
//!
//! The engine runs on request threads with attacker influenced input (headers become condition values, policy
//! documents come from the admin API), so a panic here is a remote crash of the request, or of the node when
//! it happens inside a lock. Every case runs through `catch_panic` and has to come back `Ok`.
use crate::common::{args_cv, cv};
use s3lite_policy::domain::policy::condition::*;
use s3lite_policy::domain::policy::*;
use s3lite_testkit::catch_panic;

/// Strings that stress byte slicing: multi-byte characters at every offset, truncation, NUL, huge values.
fn hostile_strings() -> Vec<String> {
    let mut v: Vec<String> = [
        "", "\u{0}", "\u{e9}", "\u{e9}0:00xx", "+\u{e9}:00", "+\u{e9}:a\u{e9}", "Z\u{e9}", "\u{1F600}", "${", "${}", "${\u{e9}}", "$${a}",
        "2020-01-01T00:00:00\u{e9}0:00xx", "2020-01-01T00:00:00+\u{e9}:00", "2020-01-01T00:00:00+0\u{e9}:00",
        "2020-01-01T00:00:00+01:\u{e9}", "2020-01-01T00:00:00.\u{e9}Z", "2020-01-01T00:00:00,9\u{e9}", "\u{e9}020-01-01T00:00:00Z",
        "2020-\u{e9}-01T00:00:00Z", "2020-01-01T\u{e9}:00:00Z", "10.0.0.\u{e9}", "::\u{e9}", "1\u{e9}", "-\u{e9}", "%\u{e9}",
        "\u{ff}\u{fe}", "\\", "\\u", "\\ud800", "*", "?", "**", "a*?*b", "arn:aws:s3:::\u{e9}", "arn:aws:s3:::*\u{e9}/",
    ]
    .iter()
    .map(std::string::ToString::to_string)
    .collect();
    v.push("a".repeat(100_000));
    v.push("\u{e9}".repeat(50_001));
    v.push("2020-01-01T00:00:00".to_string() + &"9".repeat(5000));
    v
}

fn no_panic<R>(what: &str, f: impl FnOnce() -> R) {
    if let Err(msg) = catch_panic(f) {
        panic!("{what} panicked: {msg}");
    }
}

#[test]
fn date_conditions_survive_hostile_values() {
    let key = NewKey(AWSCurrentTime, "");
    for ctor in [newDateEqualsFunc, newDateGreaterThanFunc, newDateLessThanEqualsFunc] {
        let f = ctor(key.clone(), &NewValueSet([NewStringValue("2020-01-01T00:00:00Z")]), "").unwrap();
        for s in hostile_strings() {
            no_panic(&format!("evaluating {:?}", s.chars().take(30).collect::<String>()), || {
                assert!(!f.evaluate(&cv(&[("CurrentTime", &[s.as_str()])])), "garbage must not satisfy a date condition");
            });
            no_panic("constructing", || {
                let _ = ctor(key.clone(), &NewValueSet([NewStringValue(&s)]), "");
            });
        }
    }
}

#[test]
fn multibyte_zone_offsets_are_parse_errors_not_panics() {
    // regression: the offset digits were cut out of the text by byte index, which panics inside a character
    let key = NewKey(AWSCurrentTime, "");
    for bad in ["2020-01-01T00:00:00\u{e9}0:00xx", "2020-01-01T00:00:00+\u{e9}:a\u{e9}", "2020-01-01T00:00:00+0\u{e9}:00"] {
        let e = newDateEqualsFunc(key.clone(), &NewValueSet([NewStringValue(bad)]), "").unwrap_err();
        assert!(e.contains("as \"Z07:00\""), "{bad:?}: {e}");
    }
}

#[test]
fn string_numeric_ip_and_bool_conditions_survive_hostile_values() {
    let funcs: Vec<(Key, Function)> = vec![
        (NewKey(AWSUsername, ""), NewStringEqualsFunc("", NewKey(AWSUsername, ""), &["${aws:username}".to_string()]).unwrap()),
        (NewKey(S3Prefix, ""), NewStringLikeFunc(forAllValues, NewKey(S3Prefix, ""), &["a*?*b".to_string()]).unwrap()),
        (NewKey(S3Prefix, ""), NewStringNotEqualsIgnoreCaseFunc("", NewKey(S3Prefix, ""), &["\u{130}".to_string()]).unwrap()),
        (NewKey(S3MaxKeys, ""), NewNumericGreaterThanFunc(NewKey(S3MaxKeys, ""), 1)),
        (NewKey(AWSSourceIP, ""), newIPAddressFunc(NewKey(AWSSourceIP, ""), &NewValueSet([NewStringValue("10.0.0.0/8")]), "").unwrap()),
        (NewKey(AWSSecureTransport, ""), NewBoolFunc(NewKey(AWSSecureTransport, ""), true).unwrap()),
    ];
    for (key, f) in funcs {
        for s in hostile_strings() {
            no_panic(&format!("{} with {:?}", f.String(), s.chars().take(20).collect::<String>()), || {
                let _ = f.evaluate(&cv(&[(key.Name().as_str(), &[s.as_str()])]));
            });
        }
    }
    for s in hostile_strings() {
        no_panic("parse_cidr", || {
            let _ = parse_cidr(&s);
        });
        no_panic("parse_ip", || {
            let _ = parse_ip(&s);
        });
        no_panic("go_base64_decode", || {
            let _ = go_base64_decode(&s);
        });
        no_panic("check_valid_bucket_name", || {
            let _ = check_valid_bucket_name(&s);
        });
        no_panic("parseKey", || {
            let _ = parseKey(&s);
        });
        no_panic("parseName", || {
            let _ = parseName(&s);
        });
        no_panic("go_atoi", || {
            let _ = go_atoi(&s);
        });
    }
}

#[test]
fn empty_request_value_lists_do_not_panic_policy_variables() {
    // regression: `${aws:username}` indexed the first request value without checking that there was one
    let empty = cv(&[("username", &[])]);
    let r = NewResource("home/${aws:username}/*");
    no_panic("resource variable", || assert!(!r.Match("home/alice/x", &empty)));
    assert!(r.Match("home/${aws:username}/x", &empty), "the variable stays literal");
    let f = NewStringEqualsFunc("", NewKey(S3Prefix, ""), &["home/${aws:username}/".to_string()]).unwrap();
    no_panic("condition variable", || {
        assert!(!f.evaluate(&cv(&[("prefix", &["home/alice/"]), ("username", &[])])));
    });
    let st = Statement {
        Effect: Allow,
        Actions: NewActionSet(GetObjectAction),
        Resources: NewResourceStrings(&["home/${aws:username}/*"]),
        ..Default::default()
    };
    no_panic("statement", || {
        assert!(!st.IsAllowed(&args_cv(GetObjectAction, "home", "alice/x", empty.clone())));
    });
}

#[test]
fn resources_and_patterns_survive_hostile_text() {
    for s in hostile_strings() {
        no_panic("ParseResource", || {
            let _ = ParseResource(&s);
        });
        let r = NewResource(&s);
        no_panic("Resource::Match", || {
            let _ = r.Match("bucket/object", &cv(&[("username", &["u"])]));
            let _ = r.MatchResource(&s);
            let _ = r.IsValid();
            let _ = r.ValidateBucket("bucket");
            let _ = r.String();
        });
        no_panic("Action", || {
            let a = Action::from(s.as_str());
            let _ = (a.IsValid(), a.IsObjectAction(), AdminAction::from(s.as_str()).IsValid(), AdminAction::from(s.as_str()).HasResource());
            let _ = NewActionSet(a).Match(GetObjectAction);
        });
        no_panic("Principal", || {
            let _ = NewPrincipal(s.as_str()).Match(&s);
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
            let _ = ParseConfig(prefix);
            let _ = ParseConfigStrict(prefix);
            let _ = ParseBucketPolicyConfig(prefix, "b");
            let _ = Policy::UnmarshalJSON(prefix);
            let _ = BucketPolicy::UnmarshalJSON(prefix);
        });
    }
    // flip every byte to a few troublesome values, including invalid UTF-8 and multi-byte lead bytes
    for i in 0..bytes.len() {
        for repl in [0x00u8, 0x22, 0x5c, 0x7b, 0x7d, 0xc3, 0xff] {
            let mut doc = bytes.to_vec();
            doc[i] = repl;
            no_panic("ParseConfig mutation", || {
                let _ = ParseConfig(doc.as_slice());
                let _ = ParseConfigStrict(doc.as_slice());
                let _ = ParseBucketPolicyConfig(doc.as_slice(), "b");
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
                let _ = ParseConfig(doc.as_bytes());
                let _ = ParseConfigStrict(doc.as_bytes());
                let _ = Policy::UnmarshalJSON(doc.as_bytes());
                let _ = ParseBucketPolicyConfig(doc.as_bytes(), "b");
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
    let r = catch_panic(|| -> u8 { panic!("boom {}", 1) });
    assert_eq!(r, Err("boom 1".to_string()));
}
