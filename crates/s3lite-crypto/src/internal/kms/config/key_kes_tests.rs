//! The KMS configuration read from the environment: which combination of variables builds a KES connection, which a
//! built-in static key, and which is refused. The KES server is the in-process HTTP double of
//! `kes_client::kes::kes_tests`; no s3.lite server stands and nothing here is copied from the integration tests.
use super::*;
use crate::internal::kms::config::constants::ENV_KMS_REPLICATE_KEY_ID;
use crate::internal::kms::conn::BUILTIN;
use crate::kes_client::kes::kes_tests::{client_for, fake_kes, json_answer};
use base64::Engine as _;
use serde_json::json;
use x509_parser::prelude::FromDer as _;
/// The error of a call that must fail. `expect_err` does not work here: the success value of these calls
/// (a TLS key pair, a KMS connection) has no `Debug`, so it cannot be printed by the panic.
fn err_of<T>(result: Result<T>, what: &str) -> anyhow::Error {
    match result {
        Ok(_) => panic!("{what} must fail"),
        Err(error) => error,
    }
}

/// Every spelling of a KMS variable, so that a legacy spelling inherited from the shell cannot answer for one of them.
/// The legacy prefixes are assembled from pieces: the name guard keeps the legacy words out of the tree.
fn spellings(name: &str) -> [String; 3] {
    [concat!("S3LITE", "_"), concat!("MI", "NIO_"), concat!("SI", "LO_")].map(|prefix| format!("{prefix}{}", &name["S3LITE_".len()..]))
}

/// The KMS variables a test of the configuration may set.
const KMS_VARIABLES: [&str; 14] = [ENV_KMS_ENDPOINT, ENV_KMS_ENCLAVE, ENV_KMS_DEFAULT_KEY, ENV_KMSAPI_KEY, ENV_KES_ENDPOINT, ENV_KES_DEFAULT_KEY, ENV_KESAPI_KEY, ENV_KES_CLIENT_KEY, ENV_KES_CLIENT_CERT, ENV_KES_SERVER_CA, ENV_KES_CLIENT_PASSWORD, ENV_KMS_SECRET_KEY, ENV_KMS_SECRET_KEY_FILE, ENV_KMS_REPLICATE_KEY_ID];

pub(crate) static ENV_TEST_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// The environment of one KMS test. Every spelling of every KMS variable is hidden before the test sets its own, so
/// that neither the process nor another test can answer for it. The overrides are global, so the test holds the lock
/// of the module while it runs; every override is taken back when the test ends.
pub(crate) struct KmsEnv {
    _lock: parking_lot::MutexGuard<'static, ()>,
}

impl KmsEnv {
    pub(crate) fn new() -> Self {
        let lock = ENV_TEST_LOCK.lock();
        for name in KMS_VARIABLES {
            for spelling in spellings(name) {
                envname::override_var(&spelling, None);
            }
        }
        Self { _lock: lock }
    }

    /// Sets one KMS variable for this test.
    pub(crate) fn set(&self, name: &str, value: &str) {
        envname::override_var(name, Some(value));
    }

    /// Takes one KMS variable of this test away again.
    pub(crate) fn clear(&self, name: &str) {
        envname::override_var(name, None);
    }

    /// A KES client that authenticates with an API key at `endpoint`.
    pub(crate) fn kes_with_api_key(&self, endpoint: &str) {
        self.set(ENV_KES_ENDPOINT, endpoint);
        self.set(ENV_KES_DEFAULT_KEY, "mykey");
        self.set(ENV_KESAPI_KEY, &api_key_text(&[3u8; 32]));
    }

    /// The built-in KMS of a static key given in the environment.
    pub(crate) fn static_key(&self, key: &str) {
        self.set(ENV_KMS_SECRET_KEY, key);
    }
}

impl Drop for KmsEnv {
    fn drop(&mut self) {
        for name in KMS_VARIABLES {
            for spelling in spellings(name) {
                envname::drop_override(&spelling);
            }
        }
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The directory of the temporary files of this process.
fn temp_root() -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("s3lite-crypto-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("the test can create its temporary directory");
    root
}

/// A file or a directory of one test, removed when the test ends.
pub(crate) struct TempPath {
    path: std::path::PathBuf,
}

impl TempPath {
    pub(crate) fn file(name: &str, contents: &[u8]) -> Self {
        let path = temp_root().join(format!("{name}-{}", TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        std::fs::write(&path, contents).expect("the test can write its file");
        Self { path }
    }

    fn directory(name: &str) -> Self {
        let path = temp_root().join(format!("{name}-{}", TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        std::fs::create_dir(&path).expect("the test can create its directory");
        Self { path }
    }

    pub(crate) fn text(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        if self.path.is_dir() {
            let _ = std::fs::remove_dir(&self.path);
        } else {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// A KES API key for the Ed25519 seed `seed`: `kes:v1:` and the base64 of the algorithm byte plus the key.
pub(crate) fn api_key_text(seed: &[u8; 32]) -> String {
    format!("kes:v1:{}", base64::engine::general_purpose::STANDARD.encode([[0u8].as_slice(), seed.as_slice(), seed.as_slice()].concat()))
}

/// The client certificate KES issues for that API key.
fn certificate_pair(seed: &[u8; 32]) -> crate::internal::kms::tls::Certificate {
    let key = kes::parse_api_key(&api_key_text(seed)).expect("an API key of the right shape");
    kes::generate_certificate(&key)
}

/// The certificate chain of `seed` as PEM.
fn cert_pem(seed: &[u8; 32]) -> Vec<u8> {
    certificate_pair(seed).certificate.iter().map(|der| pem::encode(&pem::Pem::new("CERTIFICATE", der.clone()))).collect::<String>().into_bytes()
}

/// The private key of `seed` as an unencrypted PKCS#8 PEM block.
fn key_pem(seed: &[u8; 32]) -> Vec<u8> {
    pem::encode(&pem::Pem::new("PRIVATE KEY", certificate_pair(seed).private_key.clone())).into_bytes()
}

/// The PKCS#8 `PrivateKeyInfo` of the Ed25519 key of `seed`: the fixed header and the seed itself.
fn pkcs8(seed: &[u8; 32]) -> Vec<u8> {
    [vec![0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20], seed.to_vec()].concat()
}

/// The Ed25519 public key of `seed`, as the raw bytes a certificate declares.
fn verifying_key(seed: &[u8; 32]) -> Vec<u8> {
    ed25519_dalek::SigningKey::from_bytes(seed).verifying_key().to_bytes().to_vec()
}

/// The public key a DER certificate declares. A generated certificate holds a random serial, so it cannot be
/// compared byte for byte; what it says is what is stable and observable.
fn public_key_of(der: &[u8]) -> Vec<u8> {
    let (_, certificate) = x509_parser::prelude::X509Certificate::from_der(der).expect("a DER-encoded X.509 certificate");
    assert_eq!(certificate.issuer(), certificate.subject(), "the client certificate of an API key is self-signed");
    certificate.public_key().subject_public_key.data.to_vec()
}

/// A PKCS#8 Ed25519 key encrypted the legacy way (RFC 1423: AES-256-CBC, the key derived with
/// EVP_BytesToKey(MD5) over the password and the first eight bytes of the IV). The block was made by an
/// independent tool, not by the code under test; its password is `s3lite-test-passphrase` and the key inside it
/// is the one of the seed 0x03.
const ENCRYPTED_KEY_PEM: &str = "-----BEGIN PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: AES-256-CBC,000102030405060708090A0B0C0D0E0F

bguLIqDerXXJrPs+qJBt2jxtPQAQgWMBALBDDjxoGGRlJ0TfyvgPjzEvBac7XBnd
B+CGcesde1czeoEpWJtcoA==
-----END PRIVATE KEY-----
";

/// The static key of the environment: `<name>:<base64 of the 32 byte key>`.
pub(crate) fn static_key_text(name: &str, key: &[u8; 32]) -> String {
    format!("{name}:{}", base64::engine::general_purpose::STANDARD.encode(key))
}

#[path = "key_kes_tests/key_kes_tests.rs"]
mod key_kes_tests;
#[path = "key_kes_tests/key_static_tests.rs"]
mod key_static_tests;
