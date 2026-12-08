use super::*;
use anyhow::anyhow;

#[test]
fn the_json_kind_of_a_claim_is_reported_to_its_reader() {
    assert_eq!(vtype(&serde_json::Value::Null), ValueType::Null);
    assert_eq!(vtype(&serde_json::Value::from(true)), ValueType::Boolean);
    assert_eq!(vtype(&serde_json::Value::from(7)), ValueType::Number);
    assert_eq!(vtype(&serde_json::Value::from("seven")), ValueType::String);
    assert_eq!(vtype(&serde_json::json!([1, 2])), ValueType::Array);
    assert_eq!(vtype(&serde_json::json!({"a": 1})), ValueType::Object);
}

#[test]
fn every_member_of_an_object_reaches_the_callback_with_its_kind() {
    let mut seen: Vec<(String, String, ValueType)> = Vec::new();
    object_each(
        br#"{"a":"text","b":2,"c":{"d":3},"e":[1],"f":null,"g":true}"#,
        |key, value, kind, offset| {
            assert_eq!(offset, 0, "the port does not report byte offsets");
            seen.push((String::from_utf8(key.to_vec()).unwrap(), String::from_utf8_lossy(value).into_owned(), kind));
            Ok(())
        },
    )
    .unwrap();
    seen.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(
        seen,
        vec![
            ("a".to_string(), "text".to_string(), ValueType::String),
            ("b".to_string(), "2".to_string(), ValueType::Number),
            ("c".to_string(), r#"{"d":3}"#.to_string(), ValueType::Object),
            ("e".to_string(), "[1]".to_string(), ValueType::Array),
            ("f".to_string(), "null".to_string(), ValueType::Null),
            ("g".to_string(), "true".to_string(), ValueType::Boolean),
        ],
        "a string member arrives as its text, every other member as its raw JSON"
    );
}

#[test]
fn a_callback_that_refuses_a_member_stops_the_walk() {
    let error = object_each(br#"{"a":"1","b":"2"}"#, |key, _value, _kind, _offset| {
        if key == b"b" {
            Err(anyhow!("no b here"))
        } else {
            Ok(())
        }
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "no b here");
}

#[test]
fn something_that_is_not_an_object_has_no_members_to_walk() {
    let error = object_each(b"[1,2]", |_key, _value, _kind, _offset| Ok(())).unwrap_err();
    assert_eq!(error.to_string(), "Value is not an object");
    assert!(object_each(b"not json", |_key, _value, _kind, _offset| Ok(())).is_err(), "a payload that is not JSON at all is refused before any callback runs");
}

#[test]
fn a_string_claim_is_read_as_text_and_a_number_claim_as_an_integer() {
    assert_eq!(parse_string(b"s3literoot").unwrap(), "s3literoot");
    assert!(parse_string(&[0xff, 0xfe]).is_err(), "text that is not UTF-8 is not a claim");
    assert_eq!(parse_int(b"1700000000").unwrap(), 1_700_000_000);
    assert_eq!(parse_int(b"-5").unwrap(), -5);
    assert!(parse_int(b"1.5").is_err(), "a claim with a fraction is not a whole number of seconds");
    assert!(parse_int(&[0xff]).is_err(), "a claim that is not UTF-8 cannot be parsed");
}

#[test]
fn one_member_can_be_taken_out_of_a_payload_by_name() {
    let (raw, kind, offset) = get_value(br#"{"alg":"HS256","typ":"JWT"}"#, "alg").unwrap();
    assert_eq!(raw, b"HS256", "a string member is handed over without its quotes");
    assert_eq!(kind, ValueType::String);
    assert_eq!(offset, 0);

    let (raw, kind, _) = get_value(br#"{"exp":1700000000}"#, "exp").unwrap();
    assert_eq!(raw, b"1700000000");
    assert_eq!(kind, ValueType::Number);

    let error = get_value(br#"{"alg":"HS256"}"#, "typ").unwrap_err();
    assert_eq!(error.to_string(), "Key path not found");
    assert!(get_value(b"[1,2]", "alg").is_err(), "an array has no member to take");
    assert!(get_value(b"not json", "alg").is_err());
}