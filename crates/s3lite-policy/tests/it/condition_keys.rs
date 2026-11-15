//! Condition keys, key names, key sets, operator names, values and value sets.
use crate::common::cv;
use s3lite_policy::domain::policy::condition::*;
use s3lite_policy::domain::policy::Error;

#[test]
fn parse_key_splits_name_and_variable() {
    let k = parseKey("s3:prefix").unwrap();
    assert_eq!((k.name.clone(), k.variable.as_str()), (S3Prefix, ""));
    let k = parseKey("s3:ExistingObjectTag/color").unwrap();
    assert_eq!((k.name.clone(), k.variable.as_str()), (ExistingObjectTag, "color"));
    assert_eq!(k.String(), "s3:ExistingObjectTag/color");
    assert_eq!(k.to_string(), "s3:ExistingObjectTag/color");
    assert_eq!(k.Name(), "ExistingObjectTag/color");
    assert_eq!(k.VarName(), "${s3:ExistingObjectTag}");
    assert!(k.Is(ExistingObjectTag) && !k.Is(S3Prefix));
    assert!(k.IsValid());
    assert_eq!(parseKey("bogus").unwrap_err(), "invalid condition key 'bogus'");
    assert_eq!(parseKey("s3:prefixx/y").unwrap_err(), "invalid condition key 's3:prefixx/y'");
    let typed = ParseKey("bogus").unwrap_err();
    assert_eq!(typed.to_string(), "invalid condition key 'bogus'");
    assert!(typed.downcast_ref::<Error>().is_some());
    assert_eq!(ParseKey("aws:username").unwrap(), NewKey(AWSUsername, ""));
}

#[test]
fn plain_key_names() {
    let k = NewKey(AWSUsername, "");
    assert_eq!(k.Name(), "username");
    assert_eq!(k.String(), "aws:username");
    assert_eq!(k.VarName(), "${aws:username}");
    assert!(!NewKey(KeyName::from("zzz:nothing"), "").IsValid());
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
        assert_eq!(KeyName::from(full).Name(), short, "{full}");
    }
    let n = KeyName::from(String::from("aws:SourceIp"));
    assert_eq!(n.String(), "aws:SourceIp");
    assert_eq!(n.to_string(), "aws:SourceIp");
    assert_eq!(n.VarName(), "${aws:SourceIp}");
    assert_eq!(n.ToKey(), NewKey(AWSSourceIP, ""));
    assert!(n.IsValid());
    assert!(!KeyName::from("aws:nothing").IsValid());
}

#[test]
fn well_known_key_lists() {
    assert!(AllSupportedKeys.contains(&S3Prefix));
    assert!(AllSupportedKeys.contains(&AWSSourceIP));
    assert!(AllSupportedKeys.contains(&JWTSub));
    assert!(CommonKeys.contains(&AWSSourceIP));
    assert!(!CommonKeys.contains(&S3Prefix));
    assert!(CommonKeysMap.get(&AWSSourceIP).copied().unwrap_or(false));
    assert!(!CommonKeysMap.contains_key(&S3Prefix));
    assert!(JWTKeys.contains(&JWTSub) && JWTKeys.contains(&JWTClientID));
    assert!(AllSupportedAdminKeys.contains(&AWSSourceIP));
    assert!(AllSupportedSTSKeys.contains(&STSDurationSeconds) && AllSupportedSTSKeys.contains(&LDAPUser));
    assert!(!AllSupportedSTSKeys.contains(&S3Prefix));
    assert_eq!(KeyName::from("s3:prefix").String(), S3Prefix.String());
}

#[test]
fn key_sets() {
    let mut a = NewKeySet([NewKey(S3Prefix, ""), NewKey(AWSUsername, "")]);
    assert!(!a.IsEmpty());
    assert!(a.Contains(&NewKey(S3Prefix, "")));
    assert!(!a.Contains(&NewKey(S3Delimiter, "")));
    a.Add(NewKey(S3Delimiter, ""));
    assert_eq!(a.ToSlice().len(), 3);
    assert_eq!(a.String(), keySetGoFmt(&a));
    assert!(a.String().starts_with('[') && a.String().ends_with(']'));
    assert_eq!(a.Clone(), a);

    // Match accepts a key with a variable when the bare key name is in the set
    let tags = NewKeySet([ExistingObjectTag.ToKey()]);
    assert!(tags.Match(&NewKey(ExistingObjectTag, "color")));
    assert!(tags.Match(&ExistingObjectTag.ToKey()));
    assert!(!tags.Match(&NewKey(S3Prefix, "")));
    let exact = NewKeySet([NewKey(ExistingObjectTag, "color")]);
    assert!(exact.Match(&NewKey(ExistingObjectTag, "color")));
    assert!(!exact.Match(&NewKey(ExistingObjectTag, "size")));

    let b = NewKeySet([NewKey(S3Prefix, ""), NewKey(S3MaxKeys, "")]);
    let diff = a.Difference(&b);
    assert_eq!(diff, NewKeySet([NewKey(AWSUsername, ""), NewKey(S3Delimiter, "")]));
    assert_eq!(keySetDifference(&a, &b), diff);
    assert!(a.Difference(&a).IsEmpty());

    let mut m = NewKeySet(std::iter::empty());
    assert!(m.IsEmpty());
    m.Merge(&a);
    m.Merge(&b);
    assert_eq!(m.len(), 4);
    let by_ref: Vec<&Key> = (&m).into_iter().collect();
    assert_eq!(by_ref.len(), 4);
    let owned: Vec<Key> = m.clone().into_iter().collect();
    assert_eq!(owned.len(), 4);
    m.clear(); // DerefMut
    assert!(m.is_empty());
}

#[test]
fn operator_names_and_qualifiers() {
    assert_eq!(Names.len(), 24);
    assert!(Names.contains(&stringEquals) && Names.contains(&dateGreaterThanEquals));
    assert_eq!(Qualifiers, &[forAllValues, forAnyValue]);
    let plain = Name::plain(stringEquals);
    assert_eq!(plain.String(), "StringEquals");
    assert_eq!(plain.to_string(), "StringEquals");
    assert!(plain.IsValid());
    let q = Name { qualifier: forAllValues.into(), name: stringLike.into() };
    assert_eq!(q.String(), "ForAllValues:StringLike");
    assert!(q.IsValid());
    assert!(!Name { qualifier: "ForSome".into(), name: stringLike.into() }.IsValid());
    assert!(!Name::plain("Nope").IsValid());
    assert_eq!(Name::default().String(), "");

    assert_eq!(parseName("StringEquals").unwrap(), plain);
    assert_eq!(parseName("ForAnyValue:StringEquals").unwrap(), Name { qualifier: forAnyValue.into(), name: stringEquals.into() });
    assert_eq!(parseName("a:b:c").unwrap_err(), "invalid condition name 'a:b:c'");
    assert_eq!(parseName("Nope").unwrap_err(), "invalid condition name 'Nope'");
    assert_eq!(parseName("ForSome:StringEquals").unwrap_err(), "invalid condition name 'ForSome:StringEquals'");
}

#[test]
fn values_have_a_type_and_a_text_form() {
    assert_eq!(NewStringValue("x").String(), "x");
    assert_eq!(NewIntValue(-7).String(), "-7");
    assert_eq!(NewBoolValue(true).String(), "true");
    assert_eq!(NewIntValue(5).to_string(), "5");
    assert_eq!(NewStringValue("x").GetString().unwrap(), "x");
    assert_eq!(NewIntValue(5).GetInt().unwrap(), 5);
    assert!(NewBoolValue(true).GetBool().unwrap());
    assert_eq!(NewIntValue(1).GetString().unwrap_err().to_string(), "not a string Value");
    assert_eq!(NewStringValue("1").GetInt().unwrap_err().to_string(), "not a int Value");
    assert_eq!(NewStringValue("true").GetBool().unwrap_err().to_string(), "not a bool Value");
    assert_eq!(Value::from("s"), Value::Str("s".into()));
    assert_eq!(Value::from(String::from("s")), Value::Str("s".into()));
    assert_eq!(Value::from(true), Value::Bool(true));
    assert_eq!(Value::from(9_i64), Value::Int(9));
}

#[test]
fn values_serialise_by_type() {
    assert_eq!(serde_json::to_string(&NewStringValue("a\"b")).unwrap(), r#""a\"b""#);
    assert_eq!(serde_json::to_string(&NewIntValue(5)).unwrap(), "5");
    assert_eq!(serde_json::to_string(&NewBoolValue(false)).unwrap(), "false");
    assert_eq!(serde_json::from_str::<Value>("true").unwrap(), Value::Bool(true));
    assert_eq!(serde_json::from_str::<Value>("null").unwrap(), Value::Bool(false), "null is the zero bool, like Go");
    assert_eq!(serde_json::from_str::<Value>("12").unwrap(), Value::Int(12));
    assert_eq!(serde_json::from_str::<Value>(r#""x""#).unwrap(), Value::Str("x".into()));
    let e = serde_json::from_str::<Value>("1.5").unwrap_err().to_string();
    assert!(e.contains("unknown json data '[49 46 53]'"), "{e}");
    let e = serde_json::from_str::<Value>(r#"{"a":1}"#).unwrap_err().to_string();
    assert!(e.contains("unknown json data"), "{e}");
}

#[test]
fn value_sets() {
    let mut s = NewValueSet([NewStringValue("b"), NewStringValue("a"), NewStringValue("a")]);
    assert_eq!(s.len(), 2);
    assert!(!s.IsEmpty());
    s.Add(NewIntValue(3));
    assert_eq!(s.ToSlice(), vec![Value::Str("a".into()), Value::Str("b".into()), Value::Int(3)]);
    assert_eq!(s.Clone(), s);
    let by_ref: Vec<&Value> = (&s).into_iter().collect();
    assert_eq!(by_ref.len(), 3);
    s.clear(); // DerefMut
    assert!(s.IsEmpty());
    assert_eq!(serde_json::to_string(&s).unwrap_err().to_string(), "invalid value set map[]");
    let two = NewValueSet([NewStringValue("a"), NewBoolValue(true)]);
    assert_eq!(serde_json::to_string(&two).unwrap(), r#"["a",true]"#);
}

#[test]
fn value_set_decoding() {
    let one: ValueSet = serde_json::from_str(r#""x""#).unwrap();
    assert_eq!(one, NewValueSet([NewStringValue("x")]));
    let three: ValueSet = serde_json::from_str(r#"["x", 2, false]"#).unwrap();
    assert_eq!(three.len(), 3);
    let e = serde_json::from_str::<ValueSet>(r#"["x","x"]"#).unwrap_err().to_string();
    assert!(e.contains("duplicate value found 'x'"), "{e}");
    let e = serde_json::from_str::<ValueSet>("[]").unwrap_err().to_string();
    assert!(e.contains("invalid value"), "{e}");
    let e = serde_json::from_str::<ValueSet>(r#"{"a":1}"#).unwrap_err().to_string();
    assert!(e.contains("cannot unmarshal object into Go value of type []condition.Value"), "{e}");
    let e = serde_json::from_str::<ValueSet>(r#"["x", 1.5, 2.5]"#).unwrap_err().to_string();
    assert!(e.contains("unknown json data '[49 46 53]'"), "the first bad element is reported: {e}");
}

#[test]
fn request_values_are_found_by_name_or_mime_form() {
    let key = NewKey(S3XAmzCopySource, "");
    assert_eq!(getValuesByKey(&cv(&[("x-amz-copy-source", &["a"])]), &key), vec!["a"]);
    assert_eq!(getValuesByKey(&cv(&[("X-Amz-Copy-Source", &["b"])]), &key), vec!["b"]);
    assert!(getValuesByKey(&cv(&[("other", &["c"])]), &key).is_empty());
    // the exact name wins over the canonical header form
    assert_eq!(getValuesByKey(&cv(&[("x-amz-copy-source", &["a"]), ("X-Amz-Copy-Source", &["b"])]), &key), vec!["a"]);
}

#[test]
fn paths_split_into_bucket_and_object() {
    assert_eq!(path2BucketAndObject("/b/o/x"), ("b".to_string(), "o/x".to_string()));
    assert_eq!(path2BucketAndObject("b/o"), ("b".to_string(), "o".to_string()));
    assert_eq!(path2BucketAndObject("/b"), ("b".to_string(), String::new()));
    assert_eq!(path2BucketAndObject(""), (String::new(), String::new()));
}

#[test]
fn go_style_scalar_parsers() {
    for t in ["1", "t", "T", "TRUE", "true", "True"] {
        assert_eq!(go_parse_bool(t), Some(true), "{t}");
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
    assert_eq!(go_base64_decode("\n\r\n").unwrap(), b"", "an input of line breaks only decodes to nothing");
}

#[test]
fn bucket_name_rules() {
    assert!(check_valid_bucket_name("my-bucket.1").is_ok());
    assert!(check_valid_bucket_name("abc").is_ok());
    for (name, msg) in [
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
    ] {
        assert_eq!(check_valid_bucket_name(name).unwrap_err(), msg, "{name:?}");
    }
    assert_eq!(check_valid_bucket_name(&"a".repeat(64)).unwrap_err(), "Bucket name cannot be longer than 63 characters");
    assert!(check_valid_bucket_name(&"a".repeat(63)).is_ok());
}
