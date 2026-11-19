//! Shared helpers: header builders, the static-key KMS, the environment lock.
use s3lite_crypto::internal::kms::{self, KMS};
use http::{HeaderMap, HeaderName, HeaderValue};
use std::collections::HashMap;

pub const EXT_KEY: [u8; 32] = [9u8; 32];

/// A header with the given (name, value) pairs, set the way the HTTP server stores request headers.
pub fn hdr(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut header_map = HeaderMap::new();
    for (k, value) in pairs {
        header_map.insert(HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
    }
    header_map
}

/// A static-key KMS with the default key `my-key`.
pub fn builtin() -> Box<KMS> {
    kms::new_builtin("my-key", &[7u8; 32]).expect("32 byte key")
}

pub fn meta(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(k, pair)| (k.to_string(), pair.to_string())).collect()
}

pub fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The message chain of an error, for substring checks.
pub fn text(error: &anyhow::Error) -> String {
    format!("{:#}", error)
}

const KMS_VARS: &[&str] = &[
    "S3LITE_KMS_SERVER", "S3LITE_KMS_ENCLAVE", "S3LITE_KMS_SSE_KEY", "S3LITE_KMS_API_KEY", "S3LITE_KMS_KES_ENDPOINT",
    "S3LITE_KMS_KES_KEY_NAME", "S3LITE_KMS_KES_API_KEY", "S3LITE_KMS_KES_KEY_FILE", "S3LITE_KMS_KES_CERT_FILE",
    "S3LITE_KMS_KES_CAPATH", "S3LITE_KMS_KES_KEY_PASSWORD", "S3LITE_KMS_SECRET_KEY", "S3LITE_KMS_SECRET_KEY_FILE",
    "S3LITE_KMS_AUTO_ENCRYPTION",
];

/// Serialises the tests that read the process environment and starts each of them with every KMS variable unset.
pub struct Env {
    _guard: parking_lot::MutexGuard<'static, ()>,
}

fn clear() {
    for k in KMS_VARS {
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var(k) };
    }
}

/// Takes the environment lock, switches the env lookup on, clears the KMS variables and sets `pairs`.
pub fn env_with(pairs: &[(&str, &str)]) -> Env {
    let guard = s3lite_kernel::pkg::env::lock_set_env();
    s3lite_kernel::pkg::env::set_env_on();
    clear();
    for (k, value) in pairs {
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var(k, value) };
    }
    Env { _guard: guard }
}

impl Drop for Env {
    fn drop(&mut self) {
        clear();
    }
}

/// A fresh file in the temp dir holding `content`; the caller removes it.
pub fn temp_file(tag: &str, content: &str) -> std::path::PathBuf {
    let test_temp_dir = std::env::temp_dir().join(format!("s3lite-crypto-{}-{}", std::process::id(), tag));
    std::fs::write(&test_temp_dir, content).unwrap();
    test_temp_dir
}

/// `unwrap_err` for results whose value type is secret key material and therefore has no `Debug`.
pub trait ErrOf {
    fn err_of(self) -> anyhow::Error;
}

impl<T> ErrOf for anyhow::Result<T> {
    fn err_of(self) -> anyhow::Error {
        match self {
            Err(error) => error,
            Ok(_) => panic!("expected an error"),
        }
    }
}
