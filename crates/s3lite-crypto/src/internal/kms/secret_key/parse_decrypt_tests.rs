//! The builtin KMS key parsing and the two ciphers a stored data key can use.
use super::*;
use crate::internal::kms::errors::Error;

fn kms_error(error: &anyhow::Error) -> Error {
    s3lite_errkit::find::<_, Error>(error).expect("a KMS error in the chain").clone()
}

/// Seal a data key the way the builtin KMS does it with AES-256-GCM under an HMAC-SHA-256 derived key.
fn seal_aes256_gcm(key: &[u8], iv: &[u8; 16], nonce: &[u8; 12], plaintext: &[u8], aad: &[u8]) -> Vec<u8> {
    let mut mac = hmac_sha256(key);
    mac.update(iv);
    let aead = Aes256Gcm::new(&mac.finalize().into_bytes());
    aead.encrypt(&Nonce::from(*nonce), Payload { msg: plaintext, aad }).expect("sealing a data key")
}

/// Seal a data key the way a legacy writer did it with ChaCha20-Poly1305 under an HChaCha20 derived key.
fn seal_chacha20_poly1305(key: &[u8; 32], iv: &[u8; 16], nonce: &[u8; 12], plaintext: &[u8], aad: &[u8]) -> Vec<u8> {
    use chacha20poly1305::aead::array::Array;
    use chacha20poly1305::aead::{Aead as _, KeyInit as _};
    let sealing_key = chacha20::hchacha::<chacha20::R20>(&Array::from_fn(|index| key[index]), &Array::from(*iv));
    let aead = chacha20poly1305::ChaCha20Poly1305::new(&Array::from_fn(|index| sealing_key[index]));
    aead.encrypt(&chacha20poly1305::Nonce::from(*nonce), Payload { msg: plaintext, aad }).expect("sealing a data key")
}

#[test]
fn the_random_bytes_are_random() {
    let first: [u8; 28] = random_bytes();
    let second: [u8; 28] = random_bytes();
    assert_ne!(first, second, "two draws of the operating system randomness differ");
}

#[test]
fn the_trailer_of_a_data_key_is_the_iv_and_the_nonce() {
    let trailer: Vec<u8> = (0u8..=27).collect();
    let (iv, nonce) = split_trailer(&trailer);
    assert_eq!(iv, [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
    assert_eq!(nonce, [16u8, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27]);
}

#[test]
fn a_secret_key_is_a_key_id_and_a_base64_key() {
    let b64 = base64::engine::general_purpose::STANDARD.encode([5u8; 32]);
    let kms = parse_secret_key(&format!("master:{b64}")).expect("a valid secret key");
    assert_eq!(kms.default_key, "master");
    assert_eq!(kms.type_, BUILTIN);

    let error = parse_secret_key("no-colon-here").err().expect("a secret key without a colon");
    assert_eq!(error.to_string(), "kms: invalid secret key format");

    let error = parse_secret_key("master:not base64 !").err().expect("a key that is not base64");
    assert!(error.to_string().contains("Invalid symbol"), "{error}");

    let short = base64::engine::general_purpose::STANDARD.encode([5u8; 16]);
    let error = parse_secret_key(&format!("master:{short}")).err().expect("a key that is not 256 bit");
    assert_eq!(error.to_string(), "kms: invalid key length 16");
}

#[test]
fn a_builtin_kms_needs_a_256_bit_key() {
    assert!(new_builtin("master", &[1u8; 32]).is_ok());
    for (key, length) in [(&[][..], 0usize), (&[1u8; 31], 31), (&[1u8; 33], 33)] {
        let error = new_builtin("master", key).err().expect("a key of the wrong length");
        assert_eq!(error.to_string(), format!("kms: invalid key length {length}"));
    }
}

#[test]
fn an_aes_gcm_data_key_opens_with_the_master_key_and_the_matching_context() {
    let key = [7u8; 32];
    let iv = [1u8; 16];
    let nonce = [2u8; 12];
    let sealed = seal_aes256_gcm(&key, &iv, &nonce, b"a data key", b"the context");
    let parts = SealedParts { iv, nonce, ciphertext: &sealed, aad: b"the context" };
    assert_eq!(decrypt_aes256_gcm(&key, &parts).expect("the sealed data key"), b"a data key");

    let wrong_aad = SealedParts { iv, nonce, ciphertext: &sealed, aad: b"another context" };
    assert_eq!(kms_error(&decrypt_aes256_gcm(&key, &wrong_aad).err().expect("another context")), ERR_DECRYPT);

    let wrong_key = SealedParts { iv, nonce, ciphertext: &sealed, aad: b"the context" };
    assert_eq!(kms_error(&decrypt_aes256_gcm(&[8u8; 32], &wrong_key).err().expect("another master key")), ERR_DECRYPT);

    let wrong_iv = SealedParts { iv: [9u8; 16], nonce, ciphertext: &sealed, aad: b"the context" };
    assert_eq!(kms_error(&decrypt_aes256_gcm(&key, &wrong_iv).err().expect("another IV")), ERR_DECRYPT);
}

#[test]
fn a_chacha20_poly1305_data_key_opens_with_the_master_key_and_the_matching_context() {
    let key = [7u8; 32];
    let iv = [1u8; 16];
    let nonce = [2u8; 12];
    let sealed = seal_chacha20_poly1305(&key, &iv, &nonce, b"a legacy data key", b"the context");
    let parts = SealedParts { iv, nonce, ciphertext: &sealed, aad: b"the context" };
    assert_eq!(decrypt_cha_cha20_poly1305(&key, &parts).expect("the sealed data key"), b"a legacy data key");

    let wrong_aad = SealedParts { iv, nonce, ciphertext: &sealed, aad: b"another context" };
    assert_eq!(kms_error(&decrypt_cha_cha20_poly1305(&key, &wrong_aad).err().expect("another context")), ERR_DECRYPT);

    let wrong_key = SealedParts { iv, nonce, ciphertext: &sealed, aad: b"the context" };
    assert_eq!(kms_error(&decrypt_cha_cha20_poly1305(&[8u8; 32], &wrong_key).err().expect("another master key")), ERR_DECRYPT);
}

#[test]
fn a_plain_ciphertext_is_used_as_it_is() {
    assert_eq!(parse_ciphertext(&[]), (Vec::new(), SecretKeyType::Aes256));
    assert_eq!(parse_ciphertext(b"binary ciphertext"), (b"binary ciphertext".to_vec(), SecretKeyType::Aes256));
    // Braces at both ends but no JSON inside: the bytes stay as they are.
    assert_eq!(parse_ciphertext(b"{not json}"), (b"{not json}".to_vec(), SecretKeyType::Aes256));
}

#[test]
fn a_json_ciphertext_is_reordered_into_the_trailer_format() {
    let b64 = base64::engine::general_purpose::STANDARD;
    let text = format!(r#"{{"aead":"AES-256-GCM-HMAC-SHA-256","id":"k","iv":"{}","nonce":"{}","bytes":"{}"}}"#, b64.encode([1u8; 16]), b64.encode([2u8; 12]), b64.encode(b"body"));
    let (bytes, kind) = parse_ciphertext(text.as_bytes());
    assert_eq!(kind, SecretKeyType::Aes256);
    let mut expected = b"body".to_vec();
    expected.extend_from_slice(&[1u8; 16]);
    expected.extend_from_slice(&[2u8; 12]);
    assert_eq!(bytes, expected, "the bytes come first, then the IV and the nonce");

    let chacha = text.replace("AES-256-GCM-HMAC-SHA-256", "ChaCha20Poly1305");
    let (_, kind) = parse_ciphertext(chacha.as_bytes());
    assert_eq!(kind, SecretKeyType::ChaCha20);

    // An unknown AEAD name makes the JSON unreadable: the bytes are kept as they are.
    let unknown = text.replace("AES-256-GCM-HMAC-SHA-256", "AES-128-GCM");
    assert_eq!(parse_ciphertext(unknown.as_bytes()), (unknown.into_bytes(), SecretKeyType::Aes256));
}
#[test]
fn a_ciphertext_with_one_brace_only_is_plain() {
    assert_eq!(parse_ciphertext(b"{not closed"), (b"{not closed".to_vec(), SecretKeyType::Aes256), "only a JSON object is parsed");
}
