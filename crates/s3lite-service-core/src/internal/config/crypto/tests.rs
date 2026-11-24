//! The encrypted configuration objects: what the KMS seals with a context comes back with the same context and not otherwise.
use super::*;

fn kms_with(key_byte: u8) -> Box<kms::KMS> {
    kms::new_builtin("test-key", &[key_byte; 32]).expect("kms")
}

fn context(object: &str) -> kms::Context {
    kms::Context::from([("bucket".to_string(), "config".to_string()), ("object".to_string(), object.to_string())])
}

async fn sealed(plaintext: &[u8]) -> Vec<u8> {
    encrypt_bytes(&kms_with(1), plaintext, &context("iam.json")).await.expect("encrypt")
}

#[tokio::test]
async fn a_sealed_config_opens_with_the_context_it_was_sealed_with() {
    let ciphertext = sealed(b"{\"users\":[]}").await;
    assert_eq!(ciphertext[0], 1, "the version of the format");
    assert_ne!(&ciphertext[5..], b"{\"users\":[]}".as_slice());
    let opened = decrypt_bytes(&kms_with(1), &ciphertext, &context("iam.json")).await.expect("decrypt");
    assert_eq!(opened, b"{\"users\":[]}");
}

#[tokio::test]
async fn an_empty_config_is_sealed_too() {
    let ciphertext = sealed(b"").await;
    assert_eq!(decrypt_bytes(&kms_with(1), &ciphertext, &context("iam.json")).await.unwrap(), Vec::<u8>::new());
}

#[tokio::test]
async fn another_context_or_another_key_does_not_open_it() {
    let ciphertext = sealed(b"secret config").await;
    assert!(decrypt_bytes(&kms_with(1), &ciphertext, &context("other.json")).await.is_err(), "the context is bound");
    assert!(decrypt_bytes(&kms_with(2), &ciphertext, &context("iam.json")).await.is_err(), "the key is bound");
}

#[tokio::test]
async fn a_changed_body_is_not_authentic() {
    let mut ciphertext = sealed(b"secret config").await;
    let last = ciphertext.len() - 1;
    ciphertext[last] ^= 0xff;
    assert!(decrypt_bytes(&kms_with(1), &ciphertext, &context("iam.json")).await.is_err());
}

async fn open_error(ciphertext: &[u8]) -> String {
    decrypt_bytes(&kms_with(1), ciphertext, &context("iam.json")).await.unwrap_err().to_string()
}

#[tokio::test]
async fn a_header_that_is_not_ours_is_refused() {
    let mut unknown_version = sealed(b"x").await;
    unknown_version[0] = 9;
    assert!(open_error(&unknown_version).await.contains("unknown ciphertext version 9"));
    let mut too_large = sealed(b"x").await;
    too_large[1..5].copy_from_slice(&(MAX_METADATA_SIZE + 1).to_le_bytes());
    assert!(open_error(&too_large).await.contains("too large"));
    assert!(!open_error(&[1, 0]).await.is_empty(), "a header cut short");
    let mut cut_metadata = sealed(b"x").await;
    cut_metadata.truncate(8);
    assert!(!open_error(&cut_metadata).await.is_empty(), "metadata cut short");
}

fn reframed(ciphertext: &[u8], change: impl FnOnce(&mut EncryptedObject)) -> Vec<u8> {
    let size = u32::from_le_bytes([ciphertext[1], ciphertext[2], ciphertext[3], ciphertext[4]]) as usize;
    let mut object: EncryptedObject = serde_json::from_slice(&ciphertext[5..5 + size]).expect("metadata");
    change(&mut object);
    let mut out = encrypted_header(&serde_json::to_vec(&object).unwrap());
    out.extend_from_slice(&ciphertext[5 + size..]);
    out
}

#[tokio::test]
async fn metadata_that_does_not_fit_the_algorithm_is_not_authentic() {
    let ciphertext = sealed(b"secret config").await;
    let short_nonce = reframed(&ciphertext, |object| object.nonce.truncate(3));
    assert_eq!(open_error(&short_nonce).await, sio::NOT_AUTHENTIC.to_string());
    let other_key = reframed(&ciphertext, |object| object.kms_key[0] ^= 0xff);
    assert!(!open_error(&other_key).await.is_empty(), "a damaged sealed key");
}

#[tokio::test]
async fn metadata_that_is_no_json_is_refused() {
    let mut ciphertext = encrypted_header(b"not json");
    ciphertext.extend_from_slice(b"body");
    assert!(!open_error(&ciphertext).await.is_empty());
}

/// The sealed config with its metadata document changed by `change`.
async fn with_metadata(change: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let sealed = sealed(b"x").await;
    let size = u32::from_le_bytes([sealed[1], sealed[2], sealed[3], sealed[4]]) as usize;
    let mut metadata: serde_json::Value = serde_json::from_slice(&sealed[5..5 + size]).unwrap();
    change(&mut metadata);
    let document = serde_json::to_vec(&metadata).unwrap();
    [vec![1], (document.len() as u32).to_le_bytes().to_vec(), document, sealed[5 + size..].to_vec()].concat()
}

#[tokio::test]
async fn a_metadata_that_is_not_ours_is_refused() {
    assert!(open_error(&with_metadata(|metadata| metadata["kmskey"] = serde_json::json!(5)).await).await.contains("invalid type"), "a key that is no text");
    assert!(open_error(&with_metadata(|metadata| metadata["kmskey"] = serde_json::json!("%%% not base64")).await).await.to_lowercase().contains("invalid"), "a key that is no base64");
    assert!(!open_error(&with_metadata(|metadata| metadata["nonce"] = serde_json::json!("AAAA")).await).await.is_empty(), "a nonce of another size is not authentic");
}
