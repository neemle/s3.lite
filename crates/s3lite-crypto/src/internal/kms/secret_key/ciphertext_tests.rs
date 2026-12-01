//! The JSON shape a data key ciphertext had in earlier versions of the builtin KMS.
use super::*;
use base64::Engine as _;
use crate::internal::kms::errors::Error;

fn kms_error(error: &anyhow::Error) -> Error {
    s3lite_errkit::find::<_, Error>(error).expect("a KMS error in the chain").clone()
}

/// A ciphertext as a legacy writer stored it: the AEAD name plus three base64 fields.
fn json(aead: &str, id: &str, iv: &[u8], nonce: &[u8], bytes: &[u8]) -> String {
    let b64 = base64::engine::general_purpose::STANDARD;
    format!(
        r#"{{"aead":"{aead}","id":"{id}","iv":"{}","nonce":"{}","bytes":"{}"}}"#,
        b64.encode(iv),
        b64.encode(nonce),
        b64.encode(bytes)
    )
}

#[test]
fn an_aes_256_gcm_ciphertext_keeps_all_its_pieces() {
    let text = json(AES256GCM, "my-key", &[1u8; 16], &[2u8; 12], b"sealed body");
    let mut out = Ciphertext::default();
    out.unmarshal_json(text.as_bytes()).expect("a legacy AES-256-GCM ciphertext");
    assert_eq!(out.algorithm, SecretKeyType::Aes256);
    assert_eq!(out.id, "my-key");
    assert_eq!(out.iv, vec![1u8; 16], "the IV keeps its 16 bytes");
    assert_eq!(out.nonce, vec![2u8; 12], "the nonce keeps its 12 bytes");
    assert_eq!(out.bytes, b"sealed body");
}

#[test]
fn a_chacha20_poly1305_ciphertext_is_recognised() {
    let text = json(CHACHA20POLY1305, "k", &[3u8; 16], &[4u8; 12], b"body");
    let mut out = Ciphertext::default();
    out.unmarshal_json(text.as_bytes()).expect("a legacy ChaCha20-Poly1305 ciphertext");
    assert_eq!(out.algorithm, SecretKeyType::ChaCha20);
    assert_eq!(out.nonce, vec![4u8; 12]);
}

#[test]
fn an_unknown_aead_is_not_a_data_key() {
    let text = json("AES-128-GCM", "k", &[1u8; 16], &[2u8; 12], b"body");
    let mut out = Ciphertext::default();
    let error = out.unmarshal_json(text.as_bytes()).err().expect("an unknown AEAD must be refused");
    assert_eq!(kms_error(&error), ERR_DECRYPT);
}

#[test]
fn the_iv_and_the_nonce_must_have_exactly_their_sizes() {
    let mut out = Ciphertext::default();
    let short_iv = json(AES256GCM, "k", &[1u8; 15], &[2u8; 12], b"body");
    let error = out.unmarshal_json(short_iv.as_bytes()).err().expect("a 15 byte IV is not a key");
    assert_eq!(kms_error(&error), ERR_DECRYPT);

    let long_nonce = json(AES256GCM, "k", &[1u8; 16], &[2u8; 13], b"body");
    let error = out.unmarshal_json(long_nonce.as_bytes()).err().expect("a 13 byte nonce is not a key");
    assert_eq!(kms_error(&error), ERR_DECRYPT);
}

#[test]
fn text_that_is_not_ciphertext_json_is_refused() {
    let mut out = Ciphertext::default();
    for text in ["", "not json", "{}", r#"{"aead":"AES-256-GCM-HMAC-SHA-256"}"#] {
        let error = out.unmarshal_json(text.as_bytes()).err().expect("no ciphertext in this text");
        assert_eq!(kms_error(&error), ERR_DECRYPT, "for {text}");
    }
}

#[test]
fn a_null_field_and_undecodable_base64_are_not_a_key() {
    let mut out = Ciphertext::default();
    // A writer that left the IV out as null: the field becomes empty, so the size check refuses it.
    let null_iv = r#"{"aead":"AES-256-GCM-HMAC-SHA-256","id":"k","iv":null,"nonce":"AAECAwQFBgcICQoL","bytes":"Ym9keQ=="}"#;
    let error = out.unmarshal_json(null_iv.as_bytes()).err().expect("a null IV is not 16 bytes");
    assert_eq!(kms_error(&error), ERR_DECRYPT);

    let broken_b64 = r#"{"aead":"AES-256-GCM-HMAC-SHA-256","id":"k","iv":"!!!!","nonce":"AAECAwQFBgcICQoL","bytes":"Ym9keQ=="}"#;
    let error = out.unmarshal_json(broken_b64.as_bytes()).err().expect("base64 that cannot be decoded");
    assert_eq!(kms_error(&error), ERR_DECRYPT);
}