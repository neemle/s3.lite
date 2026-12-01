//! The KMS connection trait's data types: the KMS type names and the DEK text codec.
use super::*;

#[test]
fn each_kms_type_names_itself() {
    assert_eq!(MIN_KES.string(), "s3.lite KES");
    assert_eq!(BUILTIN.string(), "s3.lite builtin");
    assert_eq!(Type::MinKes, MIN_KES);
    assert_eq!(Type::Builtin, BUILTIN);
    assert_ne!(MIN_KES, BUILTIN);
}

#[test]
fn a_dek_is_written_as_its_key_id_and_ciphertext() {
    let dek = DEK { key_id: "master".to_string(), version: 0, plaintext: b"never written".to_vec(), ciphertext: b"sealed".to_vec() };
    assert_eq!(String::from_utf8(dek.marshal_text().expect("a DEK is always marshalable")).expect("utf-8"), r#"{"keyid":"master","ciphertext":"c2VhbGVk"}"#, "an unversioned KMS omits the version");

    let versioned = DEK { key_id: "master".to_string(), version: 7, plaintext: Vec::new(), ciphertext: Vec::new() };
    assert_eq!(String::from_utf8(versioned.marshal_text().expect("a DEK is always marshalable")).expect("utf-8"), r#"{"keyid":"master","version":7,"ciphertext":""}"#);

    let empty = DEK::default();
    assert_eq!(String::from_utf8(empty.marshal_text().expect("a DEK is always marshalable")).expect("utf-8"), r#"{"keyid":"","ciphertext":""}"#);
}

#[test]
fn a_dek_is_read_back_from_its_text_and_loses_its_plaintext() {
    let mut dek = DEK { key_id: "stale".to_string(), version: 42, plaintext: b"a plaintext that must go".to_vec(), ciphertext: b"stale".to_vec() };
    dek.unmarshal_text(br#"{"keyid":"master","version":3,"ciphertext":"aGk="}"#).expect("the text of a DEK");
    assert_eq!(dek.key_id, "master");
    assert_eq!(dek.version, 3);
    assert_eq!(dek.ciphertext, b"hi".to_vec());
    assert!(dek.plaintext.is_empty(), "the plaintext of a stored DEK is never kept");

    // The version is optional; the ciphertext may be absent or null and becomes empty.
    dek.unmarshal_text(br#"{"keyid":"only-a-key"}"#).expect("a DEK without a version or a ciphertext");
    assert_eq!((dek.key_id.as_str(), dek.version, dek.ciphertext.as_slice()), ("only-a-key", 0, &[][..]));
    dek.unmarshal_text(br#"{"keyid":"k","ciphertext":null}"#).expect("a null ciphertext");
    assert!(dek.ciphertext.is_empty());
}

#[test]
fn a_dek_that_is_not_json_is_refused() {
    let mut dek = DEK::default();
    for text in ["".as_bytes(), b"not json".as_slice(), br#"{"keyid":"k","ciphertext":"not base64 !"}"#.as_slice()] {
        assert!(dek.unmarshal_text(text).is_err(), "{:?} is not the text of a DEK", std::str::from_utf8(text).unwrap_or("<empty>"));
    }
    let error = dek.unmarshal_text(br#"{"ciphertext":"!!!"}"#).err().expect("a ciphertext that is not base64");
    assert!(error.to_string().contains("Invalid symbol"), "{error}");
    assert!(dek.unmarshal_text(br#"{"keyid":"k","version":"three"}"#).is_err(), "a version that is not a number");
}

#[test]
fn the_ciphertext_codec_round_trips_through_base64() {
    use base64::Engine as _;
    let mut dek = DEK::default();
    for bytes in [Vec::new(), vec![0u8, 1, 253, 254, 255], vec![b'x'; 512]] {
        let text = DEK { key_id: String::new(), version: 0, plaintext: Vec::new(), ciphertext: bytes.clone() }.marshal_text().expect("a DEK");
        dek.unmarshal_text(&text).expect("the text just written");
        assert_eq!(dek.ciphertext, bytes, "the {} byte ciphertext survives", bytes.len());
        let json: serde_json::Value = serde_json::from_slice(&text).expect("the text is JSON");
        assert_eq!(json["ciphertext"].as_str().expect("a string"), base64::engine::general_purpose::STANDARD.encode(&bytes));
    }
}
#[test]
fn a_ciphertext_that_is_not_a_string_is_refused() {
    let mut dek = DEK::default();
    let error = dek.unmarshal_text(br#"{"keyid":"k","ciphertext":123}"#).err().expect("a number is not a base64 ciphertext");
    assert!(error.to_string().contains("invalid type"), "{error}");
}
