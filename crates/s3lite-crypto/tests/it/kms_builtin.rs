//! The static-key KMS (`S3LITE_KMS_SECRET_KEY`): data keys, legacy ciphertexts, key management calls, metrics.
use crate::common::{b64, builtin, meta, text};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use hmac::{Hmac, Mac};
use s3lite_crypto::internal::kms::{self, Context, CreateKeyRequest, DecryptRequest, GenerateKeyRequest, ListRequest, MACRequest, KMS};
use sha2::Sha256;

const KEY: [u8; 32] = [7u8; 32];

fn ctx(pairs: &[(&str, &str)]) -> Context {
    Context(meta(pairs))
}

async fn dek(k: &KMS, context: Context) -> kms::DEK {
    k.generate_key(&mut GenerateKeyRequest { associated_data: context, ..Default::default() }).await.unwrap()
}

async fn decrypt(k: &KMS, ciphertext: &[u8], context: Context) -> anyhow::Result<Vec<u8>> {
    k.decrypt(&DecryptRequest { name: "my-key".into(), ciphertext: ciphertext.to_vec(), associated_data: context, ..Default::default() }).await
}

fn kms_err(error: &anyhow::Error) -> kms::Error {
    s3lite_errkit::find::<_, kms::Error>(&error).expect("a kms::Error").clone()
}

#[test]
fn constructors_validate_the_key() {
    assert!(text(&kms::new_builtin("k", &[1u8; 16]).err().unwrap()).contains("invalid key length 16"));
    assert!(text(&kms::parse_secret_key("no-colon").err().unwrap()).contains("invalid secret key format"));
    assert!(kms::parse_secret_key("k:!!!").is_err());
    let k = kms::parse_secret_key(&format!("my-key:{}", b64(&KEY))).unwrap();
    assert_eq!((k.default_key.as_str(), k.type_, k.type_.string().as_str()), ("my-key", kms::BUILTIN, "s3.lite builtin"));
    assert_eq!(kms::MIN_KES.string(), "s3.lite KES");
}

#[tokio::test]
async fn data_keys_round_trip_and_bind_the_context() {
    let k = builtin();
    let context = ctx(&[("bucket", "bucket/object")]);
    let test_dek = dek(&k, context.clone()).await;
    assert_eq!((test_dek.key_id.as_str(), test_dek.plaintext.len(), test_dek.version), ("my-key", 32, 0));
    assert_eq!(decrypt(&k, &test_dek.ciphertext, context).await.unwrap(), test_dek.plaintext);
    let error = decrypt(&k, &test_dek.ciphertext, ctx(&[("bucket", "other")])).await.unwrap_err();
    assert_eq!(kms_err(&error), kms::ERR_DECRYPT);
    assert_ne!(dek(&k, Context::default()).await.plaintext, test_dek.plaintext, "every data key is fresh");
}

#[tokio::test]
async fn a_tampered_or_truncated_ciphertext_is_refused() {
    let k = builtin();
    let test_dek = dek(&k, Context::default()).await;
    for i in [0, test_dek.ciphertext.len() / 2, test_dek.ciphertext.len() - 1] {
        let mut bad = test_dek.ciphertext.clone();
        bad[i] ^= 1;
        assert_eq!(kms_err(&decrypt(&k, &bad, Context::default()).await.unwrap_err()), kms::ERR_DECRYPT, "byte {i}");
    }
}

/// Pins a real bug: a stored data key shorter than the 28 byte IV+nonce trailer made the slicing panic.
#[tokio::test]
async fn a_ciphertext_shorter_than_its_trailer_is_a_decrypt_error_not_a_panic() {
    let k = builtin();
    for len in [0usize, 1, 27] {
        let error = decrypt(&k, &vec![0u8; len], Context::default()).await.unwrap_err();
        assert_eq!(kms_err(&error), kms::ERR_DECRYPT, "len {len}");
    }
}

#[tokio::test]
async fn unknown_key_names_are_not_found() {
    let k = builtin();
    let error = k.generate_key(&mut GenerateKeyRequest { name: "nope".into(), ..Default::default() }).await.unwrap_err();
    assert_eq!(kms_err(&error), kms::ERR_KEY_NOT_FOUND);
    let request = DecryptRequest { name: "nope".into(), ..Default::default() };
    assert_eq!(kms_err(&k.decrypt(&request).await.unwrap_err()), kms::ERR_KEY_NOT_FOUND);
}

fn legacy_json(algorithm: &str, iv: &[u8], nonce: &[u8], bytes: &[u8]) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "aead": algorithm, "id": "my-key", "iv": b64(iv), "nonce": b64(nonce), "bytes": b64(bytes) })).unwrap()
}

#[tokio::test]
async fn legacy_json_ciphertexts_with_aes_still_decrypt() {
    let (iv, nonce) = ([3u8; 16], [4u8; 12]);
    let mut prf = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(&KEY).unwrap();
    prf.update(&iv);
    let sealing = prf.finalize().into_bytes();
    let aad = ctx(&[("a", "b")]).marshal_text().unwrap();
    let ct = aes_gcm::Aes256Gcm::new_from_slice(&sealing).unwrap().encrypt(&aes_gcm::Nonce::try_from(&nonce[..]).unwrap(), Payload { msg: &[0x5au8; 32], aad: &aad }).unwrap();
    let json = legacy_json("AES-256-GCM-HMAC-SHA-256", &iv, &nonce, &ct);
    assert_eq!(decrypt(&builtin(), &json, ctx(&[("a", "b")])).await.unwrap(), vec![0x5au8; 32]);
    assert!(decrypt(&builtin(), &json, Context::default()).await.is_err());
}

#[tokio::test]
async fn legacy_json_ciphertexts_with_chacha_still_decrypt() {
    use chacha20poly1305::ChaCha20Poly1305;
    let (iv, nonce) = ([5u8; 16], [6u8; 12]);
    let sealing = chacha20::hchacha::<chacha20::R20>((&KEY).into(), (&iv).into());
    let aad = Context::default().marshal_text().unwrap();
    let ct = ChaCha20Poly1305::new_from_slice(sealing.as_slice()).unwrap().encrypt(&chacha20poly1305::Nonce::try_from(&nonce[..]).unwrap(), Payload { msg: &[0x6bu8; 32], aad: &aad }).unwrap();
    let json = legacy_json("ChaCha20Poly1305", &iv, &nonce, &ct);
    assert_eq!(decrypt(&builtin(), &json, Context::default()).await.unwrap(), vec![0x6bu8; 32]);
}

#[tokio::test]
async fn malformed_legacy_json_is_a_decrypt_error() {
    let k = builtin();
    let bad_alg = legacy_json("DES", &[0u8; 16], &[0u8; 12], b"x");
    let short_iv = legacy_json("ChaCha20Poly1305", &[0u8; 8], &[0u8; 12], b"x");
    for ciphertext in [bad_alg, short_iv, b"{not json}".to_vec(), b"{}".to_vec()] {
        let error = decrypt(&k, &ciphertext, Context::default()).await.unwrap_err();
        assert_eq!(kms_err(&error), kms::ERR_DECRYPT, "{}", String::from_utf8_lossy(&ciphertext));
    }
}

#[tokio::test]
async fn mac_is_hmac_sha256_of_the_message() {
    let k = builtin();
    let got = k.mac(&mut MACRequest { message: b"message".to_vec(), ..Default::default() }).await.unwrap();
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(&KEY).unwrap();
    mac.update(b"message");
    assert_eq!(got, mac.finalize().into_bytes().to_vec());
}

#[tokio::test]
async fn key_management_is_limited_to_the_single_key() {
    let k = builtin();
    let create = |name: &str| CreateKeyRequest { name: name.into() };
    assert_eq!(kms_err(&k.create_key(&create("my-key")).await.unwrap_err()), kms::ERR_KEY_EXISTS);
    assert_eq!(kms_err(&k.create_key(&create("another")).await.unwrap_err()), kms::ERR_NOT_SUPPORTED);
    assert_eq!(kms_err(&k.ap_is().await.unwrap_err()), kms::ERR_NOT_SUPPORTED);
    assert_eq!(k.version().await.unwrap(), "v1");
}

#[tokio::test]
async fn list_keys_filters_by_prefix_and_resolves_the_wildcard() {
    let k = builtin();
    let list = |prefix: &str, continue_at: &str| ListRequest { prefix: prefix.into(), continue_at: continue_at.into(), limit: 0 };
    let names = |listing: (Vec<s3lite_admin_types::KMSKeyInfo>, String)| listing.0.into_iter().map(|i| i.name).collect::<Vec<_>>();
    assert_eq!(names(k.list_keys(&mut list("*", "")).await.unwrap()), vec!["my-key"]);
    assert_eq!(names(k.list_keys(&mut list("my", "")).await.unwrap()), vec!["my-key"]);
    assert!(names(k.list_keys(&mut list("zzz", "")).await.unwrap()).is_empty());
    assert!(names(k.list_keys(&mut list("", "zzz")).await.unwrap()).is_empty());
}

#[tokio::test]
async fn status_reports_the_builtin_endpoint_online() {
    let state = builtin().status().await.unwrap();
    assert_eq!((state.name.as_str(), state.default_key_id.as_str()), ("s3.lite builtin", "my-key"));
    assert_eq!(state.endpoints.get("127.0.0.1"), Some(&s3lite_admin_types::ITEM_ONLINE));
}

#[tokio::test]
async fn metrics_count_successes_and_defined_errors() {
    let k = builtin();
    let test_dek = dek(&k, Context::default()).await;
    decrypt(&k, &test_dek.ciphertext, Context::default()).await.unwrap();
    decrypt(&k, &test_dek.ciphertext, ctx(&[("x", "y")])).await.unwrap_err();
    let metrics = k.metrics().await.unwrap();
    assert_eq!((metrics.req_ok, metrics.req_err, metrics.req_fail), (2, 1, 0));
    let slowest = *metrics.latency.keys().max().unwrap();
    assert_eq!(metrics.latency[&slowest], 3, "the cumulative histogram ends with every request");
}

#[tokio::test]
async fn an_opening_brace_alone_does_not_make_a_legacy_ciphertext() {
    let k = builtin();
    let test_dek = dek(&k, Context::default()).await;
    let mut starts_like_json = test_dek.ciphertext.clone();
    starts_like_json[0] = b'{';
    *starts_like_json.last_mut().unwrap() = b'x';
    assert_eq!(kms_err(&decrypt(&k, &starts_like_json, Context::default()).await.unwrap_err()), kms::ERR_DECRYPT, "read as a binary ciphertext, which does not authenticate");
    let mut ends_like_json = test_dek.ciphertext.clone();
    ends_like_json[0] = b'x';
    *ends_like_json.last_mut().unwrap() = b'}';
    assert_eq!(kms_err(&decrypt(&k, &ends_like_json, Context::default()).await.unwrap_err()), kms::ERR_DECRYPT);
}

#[tokio::test]
async fn legacy_json_with_an_unusable_member_is_a_decrypt_error() {
    let k = builtin();
    let bad_nonce = legacy_json("AES-256-GCM-HMAC-SHA-256", &[0u8; 16], &[0u8; 11], b"x");
    let not_base64 = br#"{"aead":"ChaCha20Poly1305","iv":"%%%","nonce":"AAAA","bytes":"AAAA"}"#.to_vec();
    let null_members = br#"{"aead":"ChaCha20Poly1305","iv":null,"nonce":null,"bytes":null}"#.to_vec();
    let numeric_member = br#"{"aead":"ChaCha20Poly1305","iv":5}"#.to_vec();
    for ciphertext in [bad_nonce, not_base64, null_members, numeric_member] {
        let error = decrypt(&k, &ciphertext, Context::default()).await.unwrap_err();
        assert_eq!(kms_err(&error), kms::ERR_DECRYPT, "{}", String::from_utf8_lossy(&ciphertext));
    }
}

#[tokio::test]
async fn a_legacy_chacha_ciphertext_is_bound_to_its_context() {
    use chacha20poly1305::ChaCha20Poly1305;
    let (iv, nonce) = ([5u8; 16], [6u8; 12]);
    let sealing = chacha20::hchacha::<chacha20::R20>((&KEY).into(), (&iv).into());
    let aad = ctx(&[("a", "b")]).marshal_text().unwrap();
    let ct = ChaCha20Poly1305::new_from_slice(sealing.as_slice()).unwrap().encrypt(&chacha20poly1305::Nonce::try_from(&nonce[..]).unwrap(), Payload { msg: &[0x6bu8; 32], aad: &aad }).unwrap();
    let json = legacy_json("ChaCha20Poly1305", &iv, &nonce, &ct);
    assert_eq!(decrypt(&builtin(), &json, ctx(&[("a", "b")])).await.unwrap(), vec![0x6bu8; 32]);
    assert_eq!(kms_err(&decrypt(&builtin(), &json, Context::default()).await.unwrap_err()), kms::ERR_DECRYPT);
}
