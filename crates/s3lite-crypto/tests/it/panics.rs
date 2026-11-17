//! Panic paths: the documented `CriticalIf` panics on programming errors, and panics inside a KMS implementation.
use super::common::*;
use s3lite_crypto::internal::crypto::*;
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
    SealedKey { Algorithm: algorithm.into(), ..Default::default() }
}

#[test]
fn a_wrong_sized_external_key_is_fatal_for_the_request() {
    assert_critical("GenerateKey", || GenerateKey(&[1u8; 31], None));
    let key = GenerateKey(&EXT_KEY, None);
    assert_critical("Seal", move || key.Seal(&[1u8; 5], [0u8; 32], "SSE-C", "b", "o"));
}

#[test]
fn an_exhausted_randomness_source_is_fatal() {
    assert_critical("GenerateKey", || GenerateKey(&EXT_KEY, Some(&mut Cursor::new(vec![0u8; 31]))));
    assert_critical("GenerateIV", || GenerateIV(Some(&mut Cursor::new(Vec::new()))));
}

#[test]
fn metadata_for_a_foreign_seal_algorithm_is_refused_by_panic() {
    assert_critical("SSE-C", || SSEC.CreateMetadata(None, &sealed(InsecureSealAlgorithm)));
    assert_critical("SSE-S3", || S3.CreateMetadata(None, "", &[], &sealed("x")));
    assert_critical("SSE-KMS", || S3KMS.CreateMetadata(None, "", &[], &sealed("x"), &Context::default()));
}

#[test]
fn a_key_id_without_a_data_key_or_the_reverse_is_refused_by_panic() {
    let ok = sealed(SealAlgorithm);
    assert_critical("S3 id only", || S3.CreateMetadata(None, "k", &[], &ok));
    assert_critical("S3 key only", || S3.CreateMetadata(None, "", b"dek", &ok));
    assert_critical("KMS id only", || S3KMS.CreateMetadata(None, "k", &[], &ok, &Context::default()));
    assert_critical("KMS key only", || S3KMS.CreateMetadata(None, "", b"dek", &ok, &Context::default()));
}

#[test]
fn the_panic_does_not_leave_global_state_behind() {
    catch_panic(|| GenerateKey(&[1u8; 3], None)).err().expect("fatal");
    let key = GenerateKey(&EXT_KEY, None);
    let sealed = key.Seal(&EXT_KEY, GenerateIV(None), "SSE-S3", "b", "o");
    let mut out = ObjectKey::default();
    out.Unseal(&EXT_KEY, &sealed, "SSE-S3", "b", "o").expect("the next request works");
    assert!(out == key);
}

/// A KMS connection whose first data key request panics.
struct Exploding(std::sync::atomic::AtomicBool);

#[async_trait::async_trait]
impl kms::Kms for Exploding {
    async fn Version(&self) -> anyhow::Result<String> {
        Ok("x".into())
    }
    async fn APIs(&self) -> anyhow::Result<Vec<s3lite_admin_types::KMSAPI>> {
        Ok(Vec::new())
    }
    async fn Status(&self) -> anyhow::Result<std::collections::HashMap<String, s3lite_admin_types::ItemState>> {
        Ok(Default::default())
    }
    async fn CreateKey(&self, _: &kms::CreateKeyRequest) -> anyhow::Result<()> {
        Ok(())
    }
    async fn ListKeys(&self, _: &kms::ListRequest) -> anyhow::Result<(Vec<s3lite_admin_types::KMSKeyInfo>, String)> {
        Ok((Vec::new(), String::new()))
    }
    async fn GenerateKey(&self, r: &GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        if self.0.swap(false, std::sync::atomic::Ordering::SeqCst) {
            panic!("kms backend exploded");
        }
        Ok(kms::DEK { KeyID: r.Name.clone(), Plaintext: vec![1; 32], Ciphertext: vec![2; 4], Version: 0 })
    }
    async fn Decrypt(&self, r: &kms::DecryptRequest) -> anyhow::Result<Vec<u8>> {
        Ok(r.Ciphertext.clone())
    }
    async fn MAC(&self, r: &kms::MACRequest) -> anyhow::Result<Vec<u8>> {
        Ok(r.Message.clone())
    }
}

#[tokio::test]
async fn a_panicking_kms_backend_fails_one_request_and_the_wrapper_keeps_working() {
    let k = Arc::new(kms::KMS {
        Type: kms::Builtin,
        DefaultKey: "d".into(),
        conn: Box::new(Exploding(std::sync::atomic::AtomicBool::new(true))),
        reqOK: Default::default(),
        reqErr: Default::default(),
        reqFail: Default::default(),
        latencyBuckets: vec![std::time::Duration::from_millis(10)],
        latency: vec![Default::default()],
    });
    let first = {
        let k = k.clone();
        tokio::spawn(async move { k.GenerateKey(&mut GenerateKeyRequest::default()).await.map(|_| ()) }).await
    };
    assert!(first.err().expect("the task panicked").is_panic());
    let dek = k.GenerateKey(&mut GenerateKeyRequest::default()).await.expect("the next request is served");
    assert_eq!(dek.KeyID, "d");
    let m = k.Metrics().await.unwrap();
    assert_eq!((m.ReqOK, m.ReqErr, m.ReqFail), (1, 0, 0), "the panicked request was not counted, nothing is poisoned");
}
