use s3lite_kernel::domain::kernel::json_text::JsonText;

fn read(document: &str) -> serde_json::Result<JsonText> {
    serde_json::from_str(document)
}

#[test]
fn every_kind_of_value_keeps_member_order_and_repeated_keys() {
    let document = r#"{ "z": null, "a": [true, 7, -7, 1.5, "<\u0041>", {}], "z": false }"#;
    let compact = r#"{"z":null,"a":[true,7,-7,1.5,"<A>",{}],"z":false}"#;
    let text = read(document).unwrap();
    assert_eq!(text.get(), compact);
    assert_eq!(serde_json::to_string(&text).unwrap(), compact);
    assert_eq!(serde_json::to_string(&text.clone()).unwrap(), compact);
}

#[test]
fn a_given_text_is_kept_as_it_is_and_embedded_as_json() {
    let text = JsonText::from_string(r#"{ "a": "\u003c" }"#.to_string()).unwrap();
    assert_eq!(text.get(), r#"{ "a": "\u003c" }"#);
    assert_eq!(serde_json::to_string(&[&text]).unwrap(), r#"[{"a":"<"}]"#);
    assert_eq!(
        s3lite_kernel::domain::kernel::wire_json::to_vec(&text).unwrap(),
        br#"{"a":"\u003c"}"#
    );
    assert_eq!(JsonText::default().get(), "null");
    assert_eq!(format!("{:?}", JsonText::default()), r#"JsonText("null")"#);
}

#[test]
fn what_is_not_one_value_is_refused() {
    for text in ["", "{", "1 2", "{\"a\"}", "[1,]"] {
        assert!(JsonText::from_string(text.to_string()).is_err(), "{text}");
        assert!(read(text).is_err(), "{text}");
    }
}

#[test]
fn input_that_is_no_json_value_is_named_in_the_refusal() {
    let bytes = serde::de::value::BytesDeserializer::<serde::de::value::Error>::new(b"1");
    let error = <JsonText as serde::Deserialize>::deserialize(bytes).unwrap_err();
    assert!(error.to_string().contains("expected a JSON value"), "{error}");
}

#[test]
fn nesting_stops_at_the_parsers_depth_limit() {
    let nested = |depth: usize| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    assert!(JsonText::from_string(nested(127)).is_ok());
    assert!(JsonText::from_string(nested(100_000)).is_err());
    assert!(read(&nested(100_000)).is_err());
}

#[test]
fn the_private_raw_value_key_is_an_ordinary_key() {
    let document = r#"{"$serde_json::private::RawValue":"[1]"}"#;
    assert_eq!(read(document).unwrap().get(), document);
    let value: serde_json::Value = serde_json::from_str(document).unwrap();
    assert_eq!(value["$serde_json::private::RawValue"], "[1]");
}
