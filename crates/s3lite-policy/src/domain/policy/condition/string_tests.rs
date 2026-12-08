use super::*;
use std::collections::HashMap;

#[test]
fn string_conditions_distinguish_case_patterns_and_negation() {
    type Constructor = fn(&str, Key, &[String]) -> Result<Function, String>;
    let key = S3_PREFIX.to_key();
    let cases: [(Constructor, &str, &str, bool); 8] = [
        (new_string_equals_func, "private/", "private/", true),
        (new_string_equals_func, "private/*", "private/a", false),
        (new_string_not_equals_func, "private/", "Private/", true),
        (new_string_equals_ignore_case_func, "Private/", "private/", true),
        (new_string_not_equals_ignore_case_func, "Private/", "private/", false),
        (new_string_like_func, "private/*", "private/a", true),
        (new_string_like_func, "private/*", "public/a", false),
        (new_string_not_like_func, "private/*", "public/a", true),
    ];
    for (construct, operand, request, expected) in cases {
        let function = construct("", key.clone(), &[operand.to_owned()]).unwrap();
        let context = HashMap::from([(key.name(), vec![request.to_owned()])]);
        assert_eq!(function.evaluate(&context), expected, "{function} with {request}");
        assert_eq!(function.to_map()[&key].to_slice(), [new_string_value(operand)]);
    }
    for name in [
        STRING_EQUALS,
        STRING_NOT_EQUALS,
        STRING_EQUALS_IGNORE_CASE,
        STRING_NOT_EQUALS_IGNORE_CASE,
        STRING_LIKE,
        STRING_NOT_LIKE,
    ] {
        let invalid = new_value_set([Value::Int(1)]);
        assert!(
            new_function(&parse_name(name).unwrap(), key.clone(), &invalid)
                .unwrap_err()
                .contains("value must be a string")
        );
    }
    let unknown = new_key(KeyName::from("aws:UnknownKey"), "");
    assert!(
        new_string_equals_func("", unknown, &["private/".to_owned()])
            .unwrap()
            .to_map()
            .is_empty()
    );
}

#[test]
fn string_quantifiers_consider_every_value_and_substitute_the_first_request_value() {
    let key = S3_PREFIX.to_key();
    let operands = ["home/${aws:username}/".to_owned()];
    let exact = new_string_equals_func(FOR_ALL_VALUES, key.clone(), &operands).unwrap();
    let patterns = ["home/${aws:username}/*".to_owned()];
    let all = new_string_like_func(FOR_ALL_VALUES, key.clone(), &patterns).unwrap();
    let any = new_string_like_func(FOR_ANY_VALUE, key.clone(), &patterns).unwrap();
    let mut context = HashMap::from([
        (
            key.name(),
            vec!["home/alice/".to_owned(), "home/alice/report".to_owned()],
        ),
        (AWS_USERNAME.to_key().name(), vec!["alice".to_owned(), "bob".to_owned()]),
    ]);
    assert!(all.evaluate(&context));
    assert!(!exact.evaluate(&context));
    assert!(any.evaluate(&context));
    context.get_mut(&key.name()).unwrap().insert(0, "home/bob/".to_owned());
    assert!(!all.evaluate(&context));
    assert!(any.evaluate(&context));
    context.insert(key.name(), vec!["home/alice/".to_owned()]);
    assert!(exact.evaluate(&context));
    context.insert(AWS_USERNAME.to_key().name(), vec![]);
    context.insert(key.name(), vec!["home/${aws:username}/".to_owned()]);
    assert!(exact.evaluate(&context));
    context.insert(AWS_USERNAME.to_key().name(), vec![String::new()]);
    assert!(exact.evaluate(&context));
    assert!(exact.evaluate(&HashMap::new()));
    assert!(all.evaluate(&HashMap::new()));
    assert!(!any.evaluate(&HashMap::new()));
    assert_eq!(
        exact.to_string(),
        "ForAllValues:StringEquals:s3:prefix:[\"home/${aws:username}/\"]"
    );
}

#[test]
fn exact_string_conditions_validate_s3_operation_headers() {
    for (key, allowed, forbidden) in [
        (
            S3_X_AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM.to_key(),
            vec!["AES256"],
            "aws:kms",
        ),
        (
            S3_X_AMZ_SERVER_SIDE_ENCRYPTION.to_key(),
            vec!["AES256", "aws:kms"],
            "AES128",
        ),
        (S3_X_AMZ_METADATA_DIRECTIVE.to_key(), vec!["COPY", "REPLACE"], "MOVE"),
        (S3_X_AMZ_CONTENT_SHA256.to_key(), vec!["UNSIGNED-PAYLOAD"], ""),
    ] {
        let values: Vec<String> = allowed.into_iter().map(str::to_owned).collect();
        assert!(new_string_equals_func("", key.clone(), &values).is_ok());
        let error = new_string_equals_func("", key, &[forbidden.to_owned()]).unwrap_err();
        assert!(error.starts_with("invalid"));
    }
    let directive = S3_X_AMZ_METADATA_DIRECTIVE.to_key();
    assert!(new_string_like_func("", directive.clone(), &["C*".to_owned()]).is_ok());
    assert!(new_string_not_like_func("", directive, &["C*".to_owned()]).is_ok());
    let copy_source = S3_X_AMZ_COPY_SOURCE.to_key();
    assert!(new_string_equals_func("", copy_source.clone(), &["source-bucket/nested/object".to_owned()]).is_ok());
    assert!(new_string_like_func("", copy_source.clone(), &["source-bucket/nested/*".to_owned()]).is_ok());
    assert!(
        new_string_equals_func("", copy_source.clone(), &["source-bucket/".to_owned()])
            .unwrap_err()
            .contains("invalid value")
    );
    assert!(
        new_string_equals_func("", copy_source, &["x/object".to_owned()])
            .unwrap_err()
            .contains("shorter than 3")
    );
}

#[test]
fn copy_source_bucket_names_enforce_the_client_naming_rules() {
    for valid in ["abc", "169.data.10.1", "bucket.9", "Bucket_2:archive", "10.20.30.data"] {
        assert_eq!(check_valid_bucket_name(valid), Ok(()), "{valid}");
    }
    assert_eq!(check_valid_bucket_name(&"a".repeat(63)), Ok(()));
    for (name, diagnostic) in [
        (" \t", "cannot be empty"),
        ("a/b", "path separators"),
        ("a\\b", "path separators"),
        (".", "relative path element"),
        ("..", "relative path element"),
        ("ab", "shorter than 3"),
        ("192.168.0.1", "ip address"),
        ("192..0.1", "invalid characters"),
        ("a.-b", "invalid characters"),
        ("a-.b", "invalid characters"),
        ("-bucket", "invalid characters"),
        ("bucket-", "invalid characters"),
        ("buck@et", "invalid characters"),
    ] {
        assert!(
            check_valid_bucket_name(name).unwrap_err().contains(diagnostic),
            "{name}"
        );
    }
    assert!(
        check_valid_bucket_name(&"a".repeat(64))
            .unwrap_err()
            .contains("longer than 63")
    );
}

#[test]
fn binary_conditions_decode_standard_base64_and_report_the_corrupt_offset() {
    for (encoded, decoded) in [
        ("", &b""[..]),
        ("TWFu", &b"Man"[..]),
        ("TWE=", &b"Ma"[..]),
        ("TQ==", &b"M"[..]),
        ("+///", &[251, 255, 255][..]),
        ("aGVs\r\nbG8=\r\n", &b"hello"[..]),
        ("TWFu\r\n", &b"Man"[..]),
        ("TQ=\r\n=", &b"M"[..]),
    ] {
        assert_eq!(wire_base64_decode(encoded).unwrap(), decoded, "{encoded:?}");
    }
    for (encoded, offset) in [
        ("T WFu", 1),
        ("TWF", 0),
        ("T=", 1),
        ("TQ=", 3),
        ("TQ=X", 2),
        ("TQ==X", 4),
    ] {
        assert_eq!(wire_base64_decode(encoded), Err(offset), "{encoded}");
    }
    let key = S3_PREFIX.to_key();
    let operands = new_value_set([new_string_value("cHJpdmF0ZS8=")]);
    let function = parse_binary_equals_func(key.clone(), &operands, "").unwrap();
    assert!(function.evaluate(&HashMap::from([(key.name(), vec!["private/".to_owned()])])));
    assert!(!function.evaluate(&HashMap::from([(key.name(), vec!["cHJpdmF0ZS8=".to_owned()])])));
    assert_eq!(function.to_map()[&key], operands);
    assert!(
        parse_binary_equals_func(key.clone(), &new_value_set([Value::Bool(true)]), "")
            .unwrap_err()
            .contains("must be a string")
    );
    assert_eq!(
        new_binary_equals_func("", key, &["TQ=".to_owned()]).unwrap_err(),
        "illegal base64 data at input byte 3"
    );
}

#[test]
fn binary_equals_keeps_the_lossy_compatibility_behavior_pending_dos_179() {
    // Preserve the current UTF-8 replacement and serialized value until DOS-179 decides the byte representation.
    let key = AWS_USERNAME.to_key();
    let condition = new_binary_equals_func("", key.clone(), &["/w==".to_owned()]).unwrap();
    let values = HashMap::from([(key.name(), vec!["\u{FFFD}".to_owned()])]);
    assert!(condition.evaluate(&values));
    assert_eq!(condition.to_map()[&key].to_slice(), [new_string_value("77+9")]);
}
