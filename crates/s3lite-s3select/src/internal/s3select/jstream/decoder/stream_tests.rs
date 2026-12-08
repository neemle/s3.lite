use std::io::Cursor;

use serde_json::{Value, json};

use super::new_decoder;
use crate::internal::s3select::jstream::errors::DecoderError;

fn decode(input: &[u8]) -> (Vec<Value>, Option<crate::prelude::Error>) {
    let mut decoder = new_decoder(Box::new(Cursor::new(input.to_vec()))).settle_fills();
    let decoded = decoder.stream().iter().collect();
    (decoded, decoder.err())
}

#[test]
fn values_and_object_key_order_survive_a_document_stream() {
    let input = br#"  {"z":null,"a":[true,false,[],{}]} -1.25 2e2 3e+0 4e-0 "#;
    let (values, error) = decode(input);
    assert!(error.is_none(), "{error:?}");
    let object = values[0].as_object().unwrap();
    assert_eq!(object.keys().map(String::as_str).collect::<Vec<_>>(), ["z", "a"]);
    assert_eq!(object["a"], json!([true, false, [], {}]));
    assert_eq!(
        values[1..]
            .iter()
            .map(|value| value.as_f64().unwrap())
            .collect::<Vec<_>>(),
        [-1.25, 200.0, 3.0, 4.0],
    );
}

#[test]
fn escaped_text_decodes_the_control_escapes_and_surrogate_pair() {
    let (values, error) = decode(r#""é\u00E9\u00e9\ud83d\ude03\n\r\t\b\f\\\/\"" "\ud800\n""#.as_bytes());
    assert!(error.is_none(), "{error:?}");
    assert_eq!(values[0], "ééé😃\n\r\t\x08\x0c\\/\"");
    assert_eq!(values[1], "\u{fffd}\n");
}

#[test]
fn missing_json_separators_and_invalid_escapes_report_the_syntax_location() {
    for (bad, context) in [
        ("[true false]", "after array element"),
        (r#"{"a" 1}"#, "after object key"),
        (r#"{"a": 1 "b": 2}"#, "after object key:value pair"),
        ("{invalid: 1}", "looking for beginning of object key string"),
        (r#""hello\q""#, "in string escape code"),
        ("\"a\u{0001}b\"", "in string literal"),
        (r#""\u00G0""#, "in unicode escape sequence"),
        (r#""\ud83d\u00q0""#, "in unicode escape sequence"),
        (r#"{"key\q": 1}"#, "in string escape code"),
        ("-x", "in negative numeric literal"),
        ("1.e2", "after decimal point in numeric literal"),
        ("-1.e2", "after decimal point in numeric literal"),
        ("1e+x", "in exponent of numeric literal"),
        ("nulk", "in literal null"),
        ("?", "looking for beginning of value"),
    ] {
        let input = format!("true\n{bad}\n");
        let (values, error) = decode(input.as_bytes());
        assert_eq!(values[0], true);
        let error = error.unwrap();
        let detail = error.downcast_ref::<DecoderError>().unwrap();
        assert_eq!(detail.context, context, "{bad}: {error:#}");
        assert_eq!(detail.pos[0], 2, "{bad}: {error:#}");
    }
}

#[test]
fn incomplete_strings_and_signed_fractions_report_their_last_token() {
    for (input, message) in [
        (b"\"unfinished".as_slice(), "invalid character"),
        (b"-1.25", "unexpected end of JSON input"),
    ] {
        let (_, error) = decode(input);
        let error = error.unwrap();
        let error = error.downcast_ref::<DecoderError>().unwrap();
        assert_eq!(error.pos[0], 1);
        assert_eq!(error.msg, message, "{error}");
    }
}

#[test]
fn lone_or_mismatched_surrogates_become_replacement_characters() {
    let (values, error) = decode(br#""\ud800\u0041" "\udc00\udc00" "\ud800""#);
    assert!(error.is_none(), "{error:?}");
    assert_eq!(values, [json!("\u{fffd}"), json!("\u{fffd}"), json!("\u{fffd}")]);
}

#[test]
fn a_number_outside_the_json_float_range_is_replaced_with_null() {
    let (values, error) = decode(b"1e999 ");
    assert!(error.is_none(), "{error:?}");
    assert_eq!(values, [Value::Null]);
}

#[test]
fn incomplete_boolean_and_nested_member_report_truncated_json() {
    for input in [b"tr".as_slice(), b"{\"field\":"] {
        let (_, error) = decode(input);
        let error = error.unwrap();
        let detail = error.downcast_ref::<DecoderError>().unwrap();
        assert_eq!(detail.msg, "unexpected end of JSON input", "{error:#}");
    }
}

#[test]
fn strings_extend_the_scratch_buffer_for_both_literal_bytes_and_unicode() {
    let ascii = "a".repeat(2100);
    let almost_full = "b".repeat(1022);
    let input = format!(" \t\r \"{almost_full}\\u0041\" \"{ascii}\" ");
    let (values, error) = decode(input.as_bytes());
    assert!(error.is_none(), "{error:?}");
    assert_eq!(values[0], format!("{almost_full}A"));
    assert_eq!(values[1], ascii);
}

#[test]
fn the_recursion_limit_applies_to_both_arrays_and_objects() {
    for (opening, closing) in [("[", "]"), ("{\"field\":", "}")] {
        let doc = format!("{}null{}", opening.repeat(101), closing.repeat(101));
        let (_, error) = decode(doc.as_bytes());
        let error = error.unwrap();
        assert_eq!(
            error.downcast_ref::<DecoderError>().unwrap().msg,
            "maximum recursion depth exceeded"
        );
    }
}

#[test]
fn zero_is_read_normally_and_a_missing_exponent_remains_a_number_error() {
    let (values, error) = decode(b"0 0.25 1E2 ");
    assert!(error.is_none(), "{error:?}");
    assert_eq!(
        values.iter().map(|value| value.as_f64().unwrap()).collect::<Vec<_>>(),
        [0.0, 0.25, 100.0],
    );
    let (_, error) = decode(b"1E ");
    assert!(error.unwrap().to_string().contains("invalid float literal"));
}

#[test]
fn object_serialization_keeps_order_and_escapes_json_line_separators() {
    use super::wire_marshal::{wire_marshal_key, wire_marshal_value};

    let mut bytes = Vec::new();
    wire_marshal_value(&json!({"z":[1.0, false], "a":"x\u{2028}y\u{2029}z"}), &mut bytes);
    assert_eq!(bytes, br#"{"z":[1,false],"a":"x\u2028y\u2029z"}"#);

    bytes.clear();
    let key = crate::internal::s3select::rawbytes::bytes_to_string(b"k\xff");
    wire_marshal_key(&key, &mut bytes);
    assert_eq!(bytes, b"\"k\xff\"");
}
