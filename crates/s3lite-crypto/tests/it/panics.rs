//! Panic paths: the documented `CriticalIf` panics on programming errors, and panics inside a KMS implementation.
use crate::common::EXT_KEY;
use anyhow::anyhow;
use s3lite_crypto::internal::crypto::{
    INSECURE_SEAL_ALGORITHM, KmsDataKey, ObjectKey, ObjectPath, S3, S3KMS, SEAL_ALGORITHM, SSEC,
    SealedKey, generate_iv, generate_key, key,
};
use base64::Engine as _;
use hmac::KeyInit as _;
use md5::Digest as _;
use rand::TryRng as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_crypto::internal::kms::{self, Context, GenerateKeyRequest};
use s3lite_logger::internal::logger::ErrCriticalT;
use s3lite_testkit::catch_panic;
use std::io::Cursor;
use std::sync::Arc;

/// Runs `f` and asserts that it panicked with the logger's `ErrCritical` payload.
fn assert_critical<R>(what: &str, f: impl FnOnce() -> R + std::panic::UnwindSafe) {
    let payload = std::panic::catch_unwind(f).err().unwrap_or_else(|| panic!("{what}: expected a panic"));
    assert!(payload.downcast_ref::<ErrCriticalT>().is_some(), "{what}: the payload must be ErrCritical");
}

fn sealed(algorithm: &str) -> SealedKey {
    SealedKey { algorithm: algorithm.into(), ..Default::default() }
}

#[test]
fn a_wrong_sized_external_key_is_fatal_for_the_request() {
    assert_critical("GenerateKey", || generate_key(&[1u8; 31], None));
    let key = generate_key(&EXT_KEY, None);
    assert_critical("Seal", move || key.seal(&[1u8; 5], [0u8; 32], "SSE-C", ObjectPath { bucket: "b", object: "o" }));
}

#[test]
fn an_exhausted_randomness_source_is_fatal() {
    assert_critical("GenerateKey", || generate_key(&EXT_KEY, Some(&mut Cursor::new(vec![0u8; 31]))));
    assert_critical("GenerateIV", || generate_iv(Some(&mut Cursor::new(Vec::new()))));
}

#[test]
fn metadata_for_a_foreign_seal_algorithm_is_refused_by_panic() {
    assert_critical("SSE-C", || SSEC.create_metadata(None, &sealed(INSECURE_SEAL_ALGORITHM)));
    assert_critical("SSE-S3", || S3.create_metadata(None, "", &[], &sealed("x")));
    assert_critical("SSE-KMS", || S3KMS.create_metadata(None, KmsDataKey { key_id: "", ciphertext: &[] }, &sealed("x"), &Context::default()));
}

#[test]
fn a_key_id_without_a_data_key_or_the_reverse_is_refused_by_panic() {
    let ok = sealed(SEAL_ALGORITHM);
    assert_critical("S3 id only", || S3.create_metadata(None, "k", &[], &ok));
    assert_critical("S3 key only", || S3.create_metadata(None, "", b"dek", &ok));
    assert_critical("KMS id only", || S3KMS.create_metadata(None, KmsDataKey { key_id: "k", ciphertext: &[] }, &ok, &Context::default()));
    assert_critical("KMS key only", || S3KMS.create_metadata(None, KmsDataKey { key_id: "", ciphertext: b"dek" }, &ok, &Context::default()));
}

#[test]
fn the_panic_does_not_leave_global_state_behind() {
    catch_panic(|| generate_key(&[1u8; 3], None)).err().expect("fatal");
    let key = generate_key(&EXT_KEY, None);
    let sealed = key.seal(&EXT_KEY, generate_iv(None), "SSE-S3", ObjectPath { bucket: "b", object: "o" });
    let mut out = ObjectKey::default();
    out.unseal(&EXT_KEY, &sealed, "SSE-S3", ObjectPath { bucket: "b", object: "o" }).expect("the next request works");
    assert!(out == key);
}

/// A KMS connection whose first data key request panics.
struct Exploding(std::sync::atomic::AtomicBool);

#[async_trait::async_trait]
impl kms::Kms for Exploding {
    async fn version(&self) -> anyhow::Result<String> {
        Ok("x".into())
    }
    async fn ap_is(&self) -> anyhow::Result<Vec<s3lite_admin_types::KMSAPI>> {
        Ok(Vec::new())
    }
    async fn status(&self) -> anyhow::Result<std::collections::HashMap<String, s3lite_admin_types::ItemState>> {
        Ok(Default::default())
    }
    async fn create_key(&self, _: &kms::CreateKeyRequest) -> anyhow::Result<()> {
        Ok(())
    }
    async fn list_keys(&self, _: &kms::ListRequest) -> anyhow::Result<(Vec<s3lite_admin_types::KMSKeyInfo>, String)> {
        Ok((Vec::new(), String::new()))
    }
    async fn generate_key(&self, generate_key_request: &GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        if self.0.swap(false, std::sync::atomic::Ordering::SeqCst) {
            panic!("kms backend exploded");
        }
        Ok(kms::DEK { key_id: generate_key_request.name.clone(), plaintext: vec![1; 32], ciphertext: vec![2; 4], version: 0 })
    }
    async fn decrypt(&self, decrypt_request: &kms::DecryptRequest) -> anyhow::Result<Vec<u8>> {
        Ok(decrypt_request.ciphertext.clone())
    }
    async fn mac(&self, mac_request: &kms::MACRequest) -> anyhow::Result<Vec<u8>> {
        Ok(mac_request.message.clone())
    }
}

#[tokio::test]
async fn a_panicking_kms_backend_fails_one_request_and_the_wrapper_keeps_working() {
    let k = Arc::new(kms::KMS {
        type_: kms::BUILTIN,
        default_key: "d".into(),
        conn: Box::new(Exploding(std::sync::atomic::AtomicBool::new(true))),
        req_ok: Default::default(),
        req_err: Default::default(),
        req_fail: Default::default(),
        latency_buckets: vec![std::time::Duration::from_millis(10)],
        latency: vec![Default::default()],
    });
    let first = {
        let k = k.clone();
        tokio::spawn(async move { k.generate_key(&mut GenerateKeyRequest::default()).await.map(|_| ()) }).await
    };
    assert!(first.err().expect("the task panicked").is_panic());
    let dek = k.generate_key(&mut GenerateKeyRequest::default()).await.expect("the next request is served");
    assert_eq!(dek.key_id, "d");
    let metrics = k.metrics().await.unwrap();
    assert_eq!((metrics.req_ok, metrics.req_err, metrics.req_fail), (1, 0, 0), "the panicked request was not counted, nothing is poisoned");
}
