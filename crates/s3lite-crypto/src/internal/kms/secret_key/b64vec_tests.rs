//! The base64 fields of the ciphertext JSON: absent or null means empty, garbage is an error.
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct Holder {
    #[serde(default, deserialize_with = "super::deserialize")]
    value: Vec<u8>,
}

#[test]
fn a_base64_field_decodes_to_its_bytes() {
    let holder = serde_json::from_str::<Holder>(r#"{"value":"AAECA3dv"}"#).expect("valid base64");
    assert_eq!(holder.value, vec![0, 1, 2, 3, b'w', b'o']);
}

#[test]
fn a_null_or_absent_field_is_empty() {
    assert_eq!(serde_json::from_str::<Holder>(r#"{"value":null}"#).expect("null means empty").value, Vec::<u8>::new());
    assert_eq!(serde_json::from_str::<Holder>("{}").expect("an absent field means empty").value, Vec::<u8>::new());
}

#[test]
fn a_field_that_is_not_base64_fails_to_decode() {
    let error = serde_json::from_str::<Holder>("{\"value\":\"###\"}").err().expect("not base64 at all");
    assert!(error.to_string().contains("Invalid symbol"), "the base64 error reaches the caller: {error}");
}
#[test]
fn a_field_that_is_neither_a_string_nor_null_fails_to_decode() {
    let error = serde_json::from_str::<Holder>(r#"{"value":123}"#).err().expect("a number is not base64");
    assert!(error.to_string().contains("invalid type"), "{error}");
}
