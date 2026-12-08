//! Contract tests of `bucketname`: basic vs strict rule sets, IP-like names, `..`/`.-`/`-.`, the 3 and 63 byte
//! limits, the error texts the S3 client reports, and a parity run against the reference regular expressions.
use regex::Regex;
use s3lite_kernel::domain::kernel::bucketname::{
    is_valid, is_valid_strict, validate, validate_strict, BucketNameError, check_valid_bucket_name,
    check_valid_bucket_name_strict, is_valid_bucket_name, is_valid_bucket_name_strict,
};

#[test]
fn ordinary_dns_names_pass_both_rule_sets() {
    for n in ["abc", "my-bucket", "my.bucket.name", "a1b", "0bucket9", &"a".repeat(63)] {
        assert_eq!(validate(n), Ok(()), "basic {n}");
        assert_eq!(validate_strict(n), Ok(()), "strict {n}");
        assert!(is_valid(n) && is_valid_strict(n), "{n}");
    }
}

#[test]
fn strict_rejects_what_basic_allows() {
    for n in ["MyBucket", "my_bucket", "my:bucket", "ABC"] {
        assert_eq!(validate(n), Ok(()), "basic {n}");
        assert_eq!(validate_strict(n), Err(BucketNameError::InvalidCharacters), "strict {n}");
        assert!(is_valid(n));
        assert!(!is_valid_strict(n));
    }
}

#[test]
fn length_limits_are_3_and_63_bytes() {
    assert_eq!(validate("ab"), Err(BucketNameError::TooShort));
    assert_eq!(validate_strict("ab"), Err(BucketNameError::TooShort));
    assert_eq!(validate("abc"), Ok(()));
    assert_eq!(validate(&"a".repeat(63)), Ok(()));
    assert_eq!(validate(&"a".repeat(64)), Err(BucketNameError::TooLong));
    assert_eq!(validate_strict(&"a".repeat(64)), Err(BucketNameError::TooLong));
    // the limit counts bytes: 22 three-byte characters are 66 bytes
    assert_eq!(validate(&"\u{20ac}".repeat(22)), Err(BucketNameError::TooLong));
}

#[test]
fn empty_and_blank_names_are_reported_as_empty() {
    for n in ["", " ", "\t\n"] {
        assert_eq!(validate(n), Err(BucketNameError::Empty), "{n:?}");
        assert_eq!(validate_strict(n), Err(BucketNameError::Empty), "{n:?}");
    }
}

#[test]
fn ip_address_look_alikes_are_rejected_before_the_character_rules() {
    for n in ["192.168.1.1", "10.0.0.1", "1.2.3.4", "999.999.999.999"] {
        assert_eq!(validate(n), Err(BucketNameError::IpAddress), "{n}");
        assert_eq!(validate_strict(n), Err(BucketNameError::IpAddress), "{n}");
    }
    // not a dotted quad: three groups, a trailing dot, a letter
    for n in ["1.2.3", "1.2.3.4.5", "1.2.3.a", "a.2.3.4"] {
        assert_eq!(validate(n), Ok(()), "{n}");
    }
    assert_eq!(validate("1.2.3.4."), Err(BucketNameError::InvalidCharacters));
}

#[test]
fn double_dot_dot_dash_and_dash_dot_are_invalid() {
    for n in ["my..bucket", "my.-bucket", "my-.bucket"] {
        assert_eq!(validate(n), Err(BucketNameError::InvalidCharacters), "{n}");
        assert_eq!(validate_strict(n), Err(BucketNameError::InvalidCharacters), "{n}");
    }
    // a single dash or dot between labels is fine
    assert_eq!(validate("my-bucket.name"), Ok(()));
}

#[test]
fn first_and_last_character_must_be_alphanumeric() {
    for n in [".abc", "abc.", "-abc", "abc-", "_abc", "abc_", ":abc", "abc:"] {
        assert_eq!(validate(n), Err(BucketNameError::InvalidCharacters), "{n}");
        assert_eq!(validate_strict(n), Err(BucketNameError::InvalidCharacters), "{n}");
    }
}

#[test]
fn other_characters_are_invalid() {
    for n in ["my bucket", "my/bucket", "my*bucket", "bucket\u{e9}", "b\u{fc}cket", "my+bucket", "my@bucket"] {
        assert_eq!(validate(n), Err(BucketNameError::InvalidCharacters), "{n}");
        assert_eq!(validate_strict(n), Err(BucketNameError::InvalidCharacters), "{n}");
    }
}

#[test]
fn error_texts_are_the_ones_the_client_reports() {
    assert_eq!(BucketNameError::Empty.to_string(), "Bucket name cannot be empty");
    assert_eq!(BucketNameError::TooShort.to_string(), "Bucket name cannot be shorter than 3 characters");
    assert_eq!(BucketNameError::TooLong.to_string(), "Bucket name cannot be longer than 63 characters");
    assert_eq!(BucketNameError::IpAddress.to_string(), "Bucket name cannot be an ip address");
    assert_eq!(BucketNameError::InvalidCharacters.to_string(), "Bucket name contains invalid characters");
    let err: &dyn std::error::Error = &BucketNameError::TooShort;
    assert!(err.source().is_none());
}

#[test]
fn reference_spelled_wrappers_agree_with_the_idiomatic_functions() {
    for n in ["", "ab", "abc", "MyBucket", "my_bucket", "10.0.0.1", "a..b", &"x".repeat(64), "ok-name"] {
        assert_eq!(check_valid_bucket_name(n).is_ok(), validate(n).is_ok(), "{n:?}");
        assert_eq!(check_valid_bucket_name_strict(n).is_ok(), validate_strict(n).is_ok(), "{n:?}");
        assert_eq!(is_valid_bucket_name(n), is_valid(n), "{n:?}");
        assert_eq!(is_valid_bucket_name_strict(n), is_valid_strict(n), "{n:?}");
        if let Err(error) = check_valid_bucket_name_strict(n) {
            assert_eq!(error.to_string(), validate_strict(n).unwrap_err().to_string());
            assert!(s3lite_errkit::find::<_, BucketNameError>(&error).is_some());
        }
    }
}

#[test]
fn matches_the_reference_regular_expressions_on_a_generated_corpus() {
    let basic = Regex::new(r"^[A-Za-z0-9][A-Za-z0-9\.\-_:]{1,61}[A-Za-z0-9]$").unwrap();
    let strict = Regex::new(r"^[a-z0-9][a-z0-9\.\-]{1,61}[a-z0-9]$").unwrap();
    let alphabet = ['a', 'Z', '7', '.', '-', '_', ':', ' ', '/'];
    let mut corpus: Vec<String> = vec![String::new()];
    let mut frontier = corpus.clone();
    for _ in 0..4 {
        let mut next = Vec::new();
        for test_frontier in &frontier {
            for test_alphabet in alphabet {
                let mut extended = test_frontier.clone();
                extended.push(test_alphabet);
                next.push(extended);
            }
        }
        corpus.extend(next.iter().cloned());
        frontier = next;
    }
    assert!(corpus.len() > 7000);
    for n in &corpus {
        let plain = !n.contains("..") && !n.contains(".-") && !n.contains("-.") && !n.trim().is_empty() && n.len() >= 3;
        assert_eq!(is_valid(n), plain && basic.is_match(n), "basic {n:?}");
        assert_eq!(is_valid_strict(n), plain && strict.is_match(n), "strict {n:?}");
    }
}
