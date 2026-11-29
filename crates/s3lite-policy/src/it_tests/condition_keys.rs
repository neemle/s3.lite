//! Condition keys, key names, key sets, operator names, values and value sets.
use crate::it_tests::common::cv;
use crate::domain::policy::condition::*;

#[test]
fn plain_key_names() {
    let k = new_key(AWS_USERNAME, "");
    assert_eq!(k.name(), "username");
    assert_eq!(k.string(), "aws:username");
    assert_eq!(k.var_name(), "${aws:username}");
    assert!(!new_key(KeyName::from("zzz:nothing"), "").is_valid());
}

#[test]
fn strict_unit_key_variable_suffix_and_keyset_deref() {
    let key = parse_key("s3:ExistingObjectTag/team").unwrap();
    assert_eq!(key.variable, "team");
    assert_eq!(key.name(), "ExistingObjectTag/team");
    assert_eq!(key.string(), "s3:ExistingObjectTag/team");
    assert!(key.is_valid());

    let set = new_key_set([key.clone()]);
    assert_eq!(set.len(), 1, "KeySet dereferences to its ordered set");
    assert!(set.contains(&key), "KeySet membership dereferences to BTreeSet::contains");
    let base_set = new_key_set([KeyName::from("s3:ExistingObjectTag").to_key()]);
    assert!(base_set.match_(&key), "a base key covers its variable-qualified form");
}

#[test]
fn key_name_strips_the_namespace_prefixes() {
    for (full, short) in [
        ("aws:username", "username"),
        ("jwt:sub", "sub"),
        ("ldap:user", "user"),
        ("sts:duration", "duration"),
        ("svc:parent", "parent"),
        ("s3:prefix", "prefix"),
        ("s3tables:namespace", "namespace"),
        ("kms:key", "kms:key"),
        ("nocolon", "nocolon"),
        ("a:b:c", "a:b:c"),
    ] {
        assert_eq!(KeyName::from(full).name(), short, "{full}");
    }
    let n = KeyName::from(String::from("aws:SourceIp"));
    assert_eq!(n.string(), "aws:SourceIp");
    assert_eq!(n.to_string(), "aws:SourceIp");
    assert_eq!(n.var_name(), "${aws:SourceIp}");
    assert_eq!(n.to_key(), new_key(AWS_SOURCE_IP, ""));
    assert!(n.is_valid());
    assert!(!KeyName::from("aws:nothing").is_valid());
}

#[test]
fn well_known_key_lists() {
    assert!(ALL_SUPPORTED_KEYS.contains(&S3_PREFIX));
    assert!(ALL_SUPPORTED_KEYS.contains(&AWS_SOURCE_IP));
    assert!(ALL_SUPPORTED_KEYS.contains(&JWT_SUB));
    assert!(COMMON_KEYS.contains(&AWS_SOURCE_IP));
    assert!(!COMMON_KEYS.contains(&S3_PREFIX));
    assert!(COMMON_KEYS_MAP.get(&AWS_SOURCE_IP).copied().unwrap_or(false));
    assert!(!COMMON_KEYS_MAP.contains_key(&S3_PREFIX));
    assert!(JWT_KEYS.contains(&JWT_SUB) && JWT_KEYS.contains(&JWT_CLIENT_ID));
    assert!(ALL_SUPPORTED_ADMIN_KEYS.contains(&AWS_SOURCE_IP));
    assert!(ALL_SUPPORTED_STS_KEYS.contains(&STS_DURATION_SECONDS) && ALL_SUPPORTED_STS_KEYS.contains(&LDAP_USER));
    assert!(!ALL_SUPPORTED_STS_KEYS.contains(&S3_PREFIX));
    assert_eq!(KeyName::from("s3:prefix").string(), S3_PREFIX.string());
}

#[test]
fn operator_names_and_qualifiers() {
    assert_eq!(NAMES.len(), 24);
    assert!(NAMES.contains(&STRING_EQUALS) && NAMES.contains(&DATE_GREATER_THAN_EQUALS));
    assert_eq!(QUALIFIERS, &[FOR_ALL_VALUES, FOR_ANY_VALUE]);
    let plain = Name::plain(STRING_EQUALS);
    assert_eq!(plain.string(), "StringEquals");
    assert_eq!(plain.to_string(), "StringEquals");
    assert!(plain.is_valid());
    let name = Name { qualifier: FOR_ALL_VALUES.into(), name: STRING_LIKE.into() };
    assert_eq!(name.string(), "ForAllValues:StringLike");
    assert!(name.is_valid());
    assert!(!Name { qualifier: "ForSome".into(), name: STRING_LIKE.into() }.is_valid());
    assert!(!Name::plain("Nope").is_valid());
    assert_eq!(Name::default().string(), "");

    assert_eq!(parse_name("StringEquals").unwrap(), plain);
    assert_eq!(parse_name("ForAnyValue:StringEquals").unwrap(), Name { qualifier: FOR_ANY_VALUE.into(), name: STRING_EQUALS.into() });
    assert_eq!(parse_name("a:b:c").unwrap_err(), "invalid condition name 'a:b:c'");
    assert_eq!(parse_name("Nope").unwrap_err(), "invalid condition name 'Nope'");
    assert_eq!(parse_name("ForSome:StringEquals").unwrap_err(), "invalid condition name 'ForSome:StringEquals'");
}

#[test]
fn values_serialise_by_type() {
    assert_eq!(serde_json::to_string(&new_string_value("a\"b")).unwrap(), r#""a\"b""#);
    assert_eq!(serde_json::to_string(&Value::Int(5)).unwrap(), "5");
    assert_eq!(serde_json::to_string(&Value::Bool(false)).unwrap(), "false");
    assert_eq!(serde_json::from_str::<Value>("true").unwrap(), Value::Bool(true));
    assert_eq!(serde_json::from_str::<Value>("null").unwrap(), Value::Bool(false), "null is the zero bool, like Go");
    assert_eq!(serde_json::from_str::<Value>("12").unwrap(), Value::Int(12));
    assert_eq!(serde_json::from_str::<Value>(r#""x""#).unwrap(), Value::Str("x".into()));
    let error = serde_json::from_str::<Value>("1.5").unwrap_err().to_string();
    assert!(error.contains("unknown json data '[49 46 53]'"), "{error}");
    let error = serde_json::from_str::<Value>(r#"{"a":1}"#).unwrap_err().to_string();
    assert!(error.contains("unknown json data"), "{error}");
}

#[test]
fn only_string_values_can_be_read_as_strings() {
    assert_eq!(new_string_value("a").get_string().unwrap(), "a");
    assert_eq!(Value::Int(1).get_string().unwrap_err().to_string(), "not a string Value");
    assert_eq!(Value::Bool(true).get_string().unwrap_err().to_string(), "not a string Value");
}

#[test]
fn value_sets() {
    let mut value_set = new_value_set([new_string_value("b"), new_string_value("a"), new_string_value("a")]);
    assert_eq!(value_set.len(), 2);
    assert!(!value_set.is_blank());
    value_set.add_entry(Value::Int(3));
    assert_eq!(value_set.to_slice(), vec![Value::Str("a".into()), Value::Str("b".into()), Value::Int(3)]);

    assert_eq!((&value_set).into_iter().count(), 3);
    value_set.clear(); // DerefMut
    assert!(value_set.is_blank());
    assert_eq!(serde_json::to_string(&value_set).unwrap_err().to_string(), "invalid value set map[]");
    let two = new_value_set([new_string_value("a"), Value::Bool(true)]);
    assert_eq!(serde_json::to_string(&two).unwrap(), r#"["a",true]"#);
}

#[test]
fn value_set_decoding() {
    let one: ValueSet = serde_json::from_str(r#""x""#).unwrap();
    assert_eq!(one, new_value_set([new_string_value("x")]));
    let three: ValueSet = serde_json::from_str(r#"["x", 2, false]"#).unwrap();
    assert_eq!(three.len(), 3);
    let error = serde_json::from_str::<ValueSet>(r#"["x","x"]"#).unwrap_err().to_string();
    assert!(error.contains("duplicate value found 'x'"), "{error}");
    let error = serde_json::from_str::<ValueSet>("[]").unwrap_err().to_string();
    assert!(error.contains("invalid value"), "{error}");
    let error = serde_json::from_str::<ValueSet>(r#"{"a":1}"#).unwrap_err().to_string();
    assert!(error.contains("cannot unmarshal object into Go value of type []condition.Value"), "{error}");
    let error = serde_json::from_str::<ValueSet>(r#"["x", 1.5, 2.5]"#).unwrap_err().to_string();
    assert!(error.contains("unknown json data '[49 46 53]'"), "the first bad element is reported: {error}");
}

#[test]
fn request_values_are_found_by_name_or_mime_form() {
    let key = new_key(S3_X_AMZ_COPY_SOURCE, "");
    assert_eq!(get_values_by_key(&cv(&[("x-amz-copy-source", &["a"])]), &key), vec!["a"]);
    assert_eq!(get_values_by_key(&cv(&[("X-Amz-Copy-Source", &["b"])]), &key), vec!["b"]);
    assert!(get_values_by_key(&cv(&[("other", &["c"])]), &key).is_empty());
    // the exact name wins over the canonical header form
    assert_eq!(get_values_by_key(&cv(&[("x-amz-copy-source", &["a"]), ("X-Amz-Copy-Source", &["b"])]), &key), vec!["a"]);
}

#[test]
fn paths_split_into_bucket_and_object() {
    assert_eq!(path2_bucket_and_object("/b/o/x"), ("b".to_string(), "o/x".to_string()));
    assert_eq!(path2_bucket_and_object("b/o"), ("b".to_string(), "o".to_string()));
    assert_eq!(path2_bucket_and_object("/b"), ("b".to_string(), String::new()));
    assert_eq!(path2_bucket_and_object(""), (String::new(), String::new()));
}

#[test]
fn go_style_scalar_parsers() {
    for item in ["1", "t", "T", "TRUE", "true", "True"] {
        assert_eq!(go_parse_bool(item), Some(true), "{item}");
    }
    for f in ["0", "f", "F", "FALSE", "false", "False"] {
        assert_eq!(go_parse_bool(f), Some(false), "{f}");
    }
    for bad in ["", "yes", "tRUE", "2"] {
        assert_eq!(go_parse_bool(bad), None, "{bad}");
    }
    assert_eq!(go_atoi("42"), Ok(42));
    assert_eq!(go_atoi("-42"), Ok(-42));
    assert_eq!(go_atoi("+42"), Ok(42));
    assert_eq!(go_atoi("x").unwrap_err(), r#"strconv.Atoi: parsing "x": invalid syntax"#);
    assert_eq!(go_atoi("").unwrap_err(), r#"strconv.Atoi: parsing "": invalid syntax"#);
    assert_eq!(go_atoi("-").unwrap_err(), r#"strconv.Atoi: parsing "-": invalid syntax"#);
    assert_eq!(go_atoi("4 2").unwrap_err(), r#"strconv.Atoi: parsing "4 2": invalid syntax"#);
    assert_eq!(go_atoi("99999999999999999999").unwrap_err(), r#"strconv.Atoi: parsing "99999999999999999999": value out of range"#);
}

#[test]
fn base64_decoding_reports_the_go_error_offset() {
    assert_eq!(go_base64_decode("aGVsbG8=").unwrap(), b"hello");
    assert_eq!(go_base64_decode("aGVsbG8h").unwrap(), b"hello!");
    assert_eq!(go_base64_decode("aGk=").unwrap(), b"hi");
    assert_eq!(go_base64_decode("aA==").unwrap(), b"h");
    assert_eq!(go_base64_decode("").unwrap(), b"");
    assert_eq!(go_base64_decode("aGVs\nbG8=").unwrap(), b"hello", "newlines are skipped");
    assert_eq!(go_base64_decode("aGVs\r\nbG8=\n").unwrap(), b"hello");
    assert_eq!(go_base64_decode("aGVsbG8*").unwrap_err(), 7, "illegal symbol");
    assert_eq!(go_base64_decode("aGV").unwrap_err(), 0, "truncated quantum");
    assert_eq!(go_base64_decode("a=").unwrap_err(), 1, "padding after one symbol");
    assert_eq!(go_base64_decode("=").unwrap_err(), 0);
    assert_eq!(go_base64_decode("aA=").unwrap_err(), 3, "padding is cut short");
    assert_eq!(go_base64_decode("aA=x").unwrap_err(), 2, "garbage where the second pad belongs");
    assert_eq!(go_base64_decode("aA==\nx").unwrap_err(), 5, "garbage after the padding");
    assert_eq!(go_base64_decode("aGk=\n").unwrap(), b"hi");
    assert_eq!(go_base64_decode("aGk=\r\n").unwrap(), b"hi", "line breaks after the padding");
    assert_eq!(go_base64_decode("aA=\r=").unwrap(), b"h", "a carriage return between the two pad characters");
    assert_eq!(go_base64_decode("aA=\n=").unwrap(), b"h", "a line feed between the two pad characters");
    assert_eq!(go_base64_decode("++++").unwrap(), [0xfb, 0xef, 0xbe], "plus is symbol 62");
    assert_eq!(go_base64_decode("////").unwrap(), [0xff, 0xff, 0xff], "slash is symbol 63");
    assert_eq!(go_base64_decode("\n\r\n").unwrap(), b"", "an input of line breaks only decodes to nothing");
}

#[test]
fn bucket_name_rules() {
    assert!(check_valid_bucket_name("my-bucket.1").is_ok());
    assert!(check_valid_bucket_name("abc").is_ok());
    assert!(check_valid_bucket_name("1.2.3").is_ok(), "three groups of digits are no address");
    assert!(check_valid_bucket_name("1.2.3.4.5").is_ok(), "five groups of digits are no address");
    assert!(check_valid_bucket_name("a_b:c").is_ok());
    assert!(check_valid_bucket_name("1.2.3.a").is_ok(), "a group with a letter is no address");
    for (name, message) in [
        ("", "Bucket name cannot be empty"),
        ("   ", "Bucket name cannot be empty"),
        ("a/b", "Bucket name cannot contain path separators"),
        ("a\\b", "Bucket name cannot contain path separators"),
        (".", "Bucket name cannot be a relative path element"),
        ("..", "Bucket name cannot be a relative path element"),
        ("ab", "Bucket name cannot be shorter than 3 characters"),
        ("1.2.3.4", "Bucket name cannot be an ip address"),
        ("a..b", "Bucket name contains invalid characters"),
        ("a.-b", "Bucket name contains invalid characters"),
        ("a-.b", "Bucket name contains invalid characters"),
        ("-abc", "Bucket name contains invalid characters"),
        ("abc$", "Bucket name contains invalid characters"),
        ("abc-", "Bucket name contains invalid characters"),
        ("ab\u{e9}", "Bucket name contains invalid characters"),
        ("1..3.4", "Bucket name contains invalid characters"),
    ] {
        assert_eq!(check_valid_bucket_name(name).unwrap_err(), message, "{name:?}");
    }
    assert_eq!(check_valid_bucket_name(&"a".repeat(64)).unwrap_err(), "Bucket name cannot be longer than 63 characters");
    assert!(check_valid_bucket_name(&"a".repeat(63)).is_ok());
}
