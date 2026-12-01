//! The builtin single-key KMS connection: every data key is sealed under one master key.
use super::*;
use crate::internal::kms::Context;
use crate::internal::kms::errors::Error;

fn conn() -> SecretKey {
    SecretKey { key_id: "master".to_string(), key: vec![3u8; 32] }
}

fn kms_error(error: &anyhow::Error) -> Error {
    s3lite_errkit::find::<_, Error>(error).expect("a KMS error in the chain").clone()
}

#[tokio::test]
async fn the_builtin_connection_is_online_and_lists_no_apis() {
    let k = conn();
    assert_eq!(k.version().await.expect("the version of the builtin KMS"), "v1");

    let error = k.ap_is().await.err().expect("the builtin KMS has no API list");
    assert_eq!(kms_error(&error), ERR_NOT_SUPPORTED);

    let status = k.status().await.expect("the status of the builtin KMS");
    assert_eq!(status.len(), 1, "the builtin KMS is not an external service");
    assert_eq!(status.get("127.0.0.1"), Some(&admin_types::ITEM_ONLINE));
}

#[tokio::test]
async fn the_listing_matches_the_prefix_and_the_continue_at_name() {
    let k = conn();
    let (keys, continue_at) = k.list_keys(&ListRequest::default()).await.expect("the listing of the only key");
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].name, "master");
    assert_eq!(continue_at, "");

    let (keys, _) = k.list_keys(&ListRequest { prefix: "mas".to_string(), ..Default::default() }).await.expect("a matching prefix");
    assert_eq!(keys.len(), 1);

    let (keys, _) = k.list_keys(&ListRequest { prefix: "other".to_string(), ..Default::default() }).await.expect("a prefix that matches nothing");
    assert!(keys.is_empty());

    let (keys, _) = k.list_keys(&ListRequest { prefix: "m".to_string(), continue_at: "zzz".to_string(), ..Default::default() }).await.expect("a continue-at past the only key");
    assert!(keys.is_empty(), "the key must match the continue-at name as well");
}

#[tokio::test]
async fn the_one_key_exists_and_no_other_key_can_be_created() {
    let k = conn();
    let error = k.create_key(&CreateKeyRequest { name: "another".to_string(), ..Default::default() }).await.err().expect("the builtin KMS creates no other key");
    assert_eq!(kms_error(&error), ERR_NOT_SUPPORTED);

    let error = k.create_key(&CreateKeyRequest { name: "master".to_string(), ..Default::default() }).await.err().expect("the builtin key already exists");
    assert_eq!(kms_error(&error), ERR_KEY_EXISTS);
}

#[tokio::test]
async fn a_data_key_is_sealed_under_the_master_key_and_the_context() {
    let k = conn();
    let context = Context::from([("bucket".to_string(), "bucket/one".to_string())]);
    let dek = k.generate_key(&GenerateKeyRequest { name: "master".to_string(), associated_data: context.clone() }).await.expect("a data key");
    assert_eq!(dek.key_id, "master");
    assert_eq!(dek.version, 0, "the builtin KMS does not version its key");
    assert_eq!(dek.plaintext.len(), 32);
    assert!(dek.ciphertext.len() >= 32 + 16 + RAND_SIZE, "the sealed data key carries its IV and nonce trailer");
    assert_ne!(dek.ciphertext[..32], dek.plaintext[..32]);

    let plaintext = k.decrypt(&DecryptRequest { name: "master".to_string(), ciphertext: dek.ciphertext.clone(), associated_data: context, ..Default::default() }).await.expect("the context the key was generated with");
    assert_eq!(plaintext, dek.plaintext);

    let other = Context::from([("bucket".to_string(), "other/one".to_string())]);
    let error = k.decrypt(&DecryptRequest { name: "master".to_string(), ciphertext: dek.ciphertext.clone(), associated_data: other, ..Default::default() }).await.err().expect("another context");
    assert_eq!(kms_error(&error), ERR_DECRYPT);

    let error = k.decrypt(&DecryptRequest { name: "another".to_string(), ciphertext: dek.ciphertext.clone(), ..Default::default() }).await.err().expect("another key name");
    assert_eq!(kms_error(&error), ERR_KEY_NOT_FOUND);

    let error = k.decrypt(&DecryptRequest { name: "master".to_string(), ciphertext: vec![9u8; RAND_SIZE - 1], ..Default::default() }).await.err().expect("a ciphertext without a full trailer");
    assert_eq!(kms_error(&error), ERR_DECRYPT, "a stored data key shorter than its trailer cannot be authentic");

    let error = k.decrypt(&DecryptRequest { name: "master".to_string(), ciphertext: vec![9u8; RAND_SIZE], ..Default::default() }).await.err().expect("a trailer without a body");
    assert_eq!(kms_error(&error), ERR_DECRYPT);

    let error = k.generate_key(&GenerateKeyRequest { name: "another".to_string(), ..Default::default() }).await.err().expect("another key name");
    assert_eq!(kms_error(&error), ERR_KEY_NOT_FOUND);
}

#[tokio::test]
async fn two_generated_data_keys_are_different() {
    let k = conn();
    let request = GenerateKeyRequest { name: "master".to_string(), associated_data: Context::default() };
    let first = k.generate_key(&request).await.expect("the first data key");
    let second = k.generate_key(&request).await.expect("the second data key");
    assert_ne!(first.plaintext, second.plaintext);
    assert_ne!(first.ciphertext, second.ciphertext);
}

#[tokio::test]
async fn the_mac_is_an_hmac_of_the_message_under_the_master_key() {
    let k = conn();
    let mac = k.mac(&MACRequest { name: "master".to_string(), message: b"a message".to_vec(), ..Default::default() }).await.expect("the MAC of the builtin key");
    let mut expected = hmac_sha256(&k.key);
    expected.update(b"a message");
    assert_eq!(mac, expected.finalize().into_bytes().to_vec());
    assert_eq!(mac.len(), 32);
}