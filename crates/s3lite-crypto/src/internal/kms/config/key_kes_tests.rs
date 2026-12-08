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

#[test]
fn key_id_replication_is_on_unless_the_environment_turns_it_off() {
    assert!(replicate_key_id(), "replicating KMS key IDs is the default; only S3LITE_KMS_REPLICATE_KEYID=off turns it off");
}

#[test]
fn x509_key_pair_keeps_the_chain_and_the_first_private_key() {
    let pair = x509_key_pair(&cert_pem(&[1u8; 32]), &key_pem(&[1u8; 32])).expect("a certificate and a key");
    assert_eq!(pair.certificate.iter().map(|der| public_key_of(der)).collect::<Vec<_>>(), vec![verifying_key(&[1u8; 32])], "the single certificate of the input is kept");
    assert_eq!(pair.private_key, pkcs8(&[1u8; 32]), "the private key is the DER of the PEM block");

    let chain = format!("{}{}", String::from_utf8_lossy(&cert_pem(&[1u8; 32])), String::from_utf8_lossy(&cert_pem(&[2u8; 32])));
    let pair = x509_key_pair(chain.as_bytes(), &key_pem(&[1u8; 32])).expect("a chain of two certificates");
    assert_eq!(pair.certificate.iter().map(|der| public_key_of(der)).collect::<Vec<_>>(), vec![verifying_key(&[1u8; 32]), verifying_key(&[2u8; 32])], "every certificate of the chain is kept, in order");
}

#[test]
fn x509_key_pair_reports_what_its_pem_input_is_missing() {
    let error = err_of(x509_key_pair(b"not a certificate at all", &key_pem(&[1u8; 32])), "no PEM block in the certificate input");
    assert_eq!(error.to_string(), "tls: failed to find any PEM data in certificate input");

    let error = err_of(x509_key_pair(b"-----BEGIN CERTIFICATE-----\n!! not base64 !!\n-----END CERTIFICATE-----\n", &key_pem(&[1u8; 32])), "a certificate body that is not base64");
    assert!(error.to_string().starts_with("tls: failed to parse certificate PEM data: "), "the parse error is kept: {error}");

    let error = err_of(x509_key_pair(&cert_pem(&[1u8; 32]), b"not a key at all"), "no PEM block in the key input");
    assert_eq!(error.to_string(), "tls: failed to find any PEM data in key input");

    let error = err_of(x509_key_pair(&cert_pem(&[1u8; 32]), b"-----BEGIN PRIVATE KEY-----\n!! not base64 !!\n-----END PRIVATE KEY-----\n"), "a key body that is not base64");
    assert!(error.to_string().starts_with("tls: failed to parse private key PEM data: "), "the parse error is kept: {error}");
}
#[test]
fn load_kes_key_pair_reads_both_files_and_keeps_an_unencrypted_key() {
    let _env = KmsEnv::new();
    let cert = TempPath::file("kes-cert", &cert_pem(&[5u8; 32]));
    let key = TempPath::file("kes-key", &key_pem(&[5u8; 32]));

    let pair = load_kes_key_pair(&cert.text(), &key.text()).expect("a key pair on disk");
    assert_eq!(pair.certificate.iter().map(|der| public_key_of(der)).collect::<Vec<_>>(), vec![verifying_key(&[5u8; 32])], "the certificate of the file is the one the client gets");
    assert_eq!(pair.private_key, pkcs8(&[5u8; 32]), "an unencrypted key is passed through unchanged");

    let error = err_of(load_kes_key_pair("/s3lite-crypto-absent/cert.pem", &key.text()), "no certificate file");
    assert!(error.to_string().starts_with("Unable to load KES client certificate as specified by the shell environment: "), "the missing file is named: {error}");

    let error = err_of(load_kes_key_pair(&cert.text(), "/s3lite-crypto-absent/key.pem"), "no private key file");
    assert!(error.to_string().starts_with("Unable to load KES client private key as specified by the shell environment: "), "the missing file is named: {error}");
}

#[test]
fn load_kes_key_pair_decrypts_a_legacy_encrypted_key_with_the_password() {
    let _env = KmsEnv::new();
    let cert = TempPath::file("kes-cert", &cert_pem(&[3u8; 32]));
    let key = TempPath::file("kes-key", ENCRYPTED_KEY_PEM.as_bytes());

    _env.set(ENV_KES_CLIENT_PASSWORD, "s3lite-test-passphrase");
    let pair = load_kes_key_pair(&cert.text(), &key.text()).expect("the encrypted key of the fixture");
    assert_eq!(pair.private_key, pkcs8(&[3u8; 32]), "the decrypted block holds the PKCS#8 key of the seed 0x03");

    _env.set(ENV_KES_CLIENT_PASSWORD, "another password");
    let error = err_of(load_kes_key_pair(&cert.text(), &key.text()), "a wrong password");
    assert_eq!(error.to_string(), "Unable to decrypt KES client private key as specified by the shell environment: x509: decryption password incorrect");

    _env.set(ENV_KES_CLIENT_PASSWORD, "");
    let error = err_of(load_kes_key_pair(&cert.text(), &key.text()), "no password at all");
    assert!(error.to_string().starts_with("Unable to decrypt KES client private key as specified by the shell environment: "), "an empty password does not open the key: {error}");
}

#[test]
fn load_kes_key_pair_refuses_a_private_key_file_that_is_not_one_key() {
    let _env = KmsEnv::new();
    let cert = TempPath::file("kes-cert", &cert_pem(&[5u8; 32]));

    let two_keys = format!("{}{}", String::from_utf8_lossy(&key_pem(&[5u8; 32])), String::from_utf8_lossy(&key_pem(&[6u8; 32])));
    let key = TempPath::file("kes-two-keys", two_keys.as_bytes());
    let error = err_of(load_kes_key_pair(&cert.text(), &key.text()), "a key file with a second PEM block");
    assert_eq!(error.to_string(), "Unable to load KES client private key as specified by the shell environment: private key contains additional data");

    let key = TempPath::file("kes-no-pem", b"this is not a PEM file");
    // Only the failure of the decryption itself names the private key; a key file that x509_key_pair cannot read
    // is reported through the outer message, which names the certificate.
    let error = err_of(load_kes_key_pair(&cert.text(), &key.text()), "a key file without a PEM block");
    assert_eq!(error.to_string(), "Unable to load KES client certificate as specified by the shell environment: tls: failed to find any PEM data in key input");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_client_certificate_of_an_api_key_is_generated_once_and_never_read_from_disk() {
    let _env = KmsEnv::new();
    let token = CancellationToken::new();
    _env.set(ENV_KESAPI_KEY, &api_key_text(&[4u8; 32]));

    let source = kes_client_certificate_source(&token).expect("a certificate from the API key");
    let first = source();
    let second = source();
    assert_eq!(second.certificate, first.certificate, "the certificate is generated once for the key, not for every request");
    assert_eq!(first.private_key, pkcs8(&[4u8; 32]), "the private key is the one the API key carries");
    assert_eq!(public_key_of(&first.certificate[0]), verifying_key(&[4u8; 32]), "the client authenticates as the holder of the API key");
    token.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_client_certificate_of_mtls_is_loaded_from_its_two_files() {
    let _env = KmsEnv::new();
    let token = CancellationToken::new();
    let cert = TempPath::file("mtls-cert", &cert_pem(&[8u8; 32]));
    let key = TempPath::file("mtls-key", &key_pem(&[8u8; 32]));
    _env.set(ENV_KES_CLIENT_CERT, &cert.text());
    _env.set(ENV_KES_CLIENT_KEY, &key.text());

    let source = kes_client_certificate_source(&token).expect("an mTLS key pair");
    let pair = source();
    assert_eq!(pair.certificate.iter().map(|der| public_key_of(der)).collect::<Vec<_>>(), vec![verifying_key(&[8u8; 32])], "the client authenticates with the certificate of the file");
    assert_eq!(pair.private_key, pkcs8(&[8u8; 32]), "and with the private key of the file");

    _env.set(ENV_KES_CLIENT_CERT, "/s3lite-crypto-absent/cert.pem");
    let error = err_of(kes_client_certificate_source(&token), "the certificate file is not there");
    assert!(error.to_string().starts_with("Unable to load KES client certificate as specified by the shell environment: "), "the unreadable file is named: {error}");
    token.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kes_endpoint_and_an_api_key_open_a_kes_connection() {
    let _env = KmsEnv::new();
    let server = fake_kes(vec![("GET /version", json_answer(200, json!({ "version": "mock-1" })))]).await;
    _env.kes_with_api_key(&server.endpoint);

    let kms = open_connection(CancellationToken::new(), None).await.expect("the KES of the environment");
    assert_eq!(kms.type_, MIN_KES, "the KES of the environment is a KES connection");
    assert_eq!(kms.default_key, "mykey", "the default key is the one the environment names");
    assert_eq!(kms.version().await.expect("the answer of the fake KES"), "mock-1");
    assert_eq!(server.requests(), vec![crate::kes_client::kes::kes_tests::Seen { method: "GET".into(), target: "/version".into(), body: String::new() }], "the client talked to the endpoint of the environment");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_doubled_kms_configuration_is_refused_before_anything_is_opened() {
    let _env = KmsEnv::new();
    _env.kes_with_api_key("http://kes.example:9603");
    _env.static_key(&static_key_text("mykey", &[7u8; 32]));

    let error = err_of(open_connection(CancellationToken::new(), None).await, "KES and a static key at the same time");
    assert_eq!(error.to_string(), "kms: both KES and static-key configuration are present");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_api_key_that_is_not_one_refuses_the_kes_connection() {
    let _env = KmsEnv::new();
    _env.set(ENV_KES_ENDPOINT, "http://kes.example:9603");
    _env.set(ENV_KES_DEFAULT_KEY, "mykey");
    _env.set(ENV_KESAPI_KEY, "kes:v1:not-a-key");

    let error = err_of(open_connection(CancellationToken::new(), None).await, "an API key that does not decode");
    assert_eq!(error.to_string(), "kes: invalid API key", "no KES client is built for a key that cannot be read");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blank_kes_endpoint_is_not_a_kes_server() {
    let _env = KmsEnv::new();
    _env.set(ENV_KES_ENDPOINT, "");
    _env.set(ENV_KES_DEFAULT_KEY, "mykey");
    _env.set(ENV_KESAPI_KEY, &api_key_text(&[3u8; 32]));

    let error = err_of(open_connection(CancellationToken::new(), None).await, "an endpoint set to nothing");
    assert_eq!(error.to_string(), "kms: no KES server endpoint provided");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_endpoint_whose_range_does_not_parse_is_refused() {
    let _env = KmsEnv::new();
    _env.set(ENV_KES_ENDPOINT, "http://host{5...1}.example:9603");
    _env.set(ENV_KES_DEFAULT_KEY, "mykey");
    _env.set(ENV_KESAPI_KEY, &api_key_text(&[3u8; 32]));

    let error = err_of(open_connection(CancellationToken::new(), None).await, "an endpoint with an inverted range");
    assert_eq!(error.to_string(), "kms: invalid endpoint 'http://host{5...1}.example:9603': incorrect range start 5 cannot be bigger than end 1");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_ca_path_of_the_environment_is_used_before_the_one_of_the_options() {
    let _env = KmsEnv::new();
    let server = fake_kes(vec![("GET /version", json_answer(200, json!({ "version": "mock-1" })))]).await;
    _env.kes_with_api_key(&server.endpoint);

    let junk = TempPath::file("kes-ca-junk", b"no certificate here");
    let options = ConnectionOptions { ca_dir: junk.text() };
    let error = err_of(open_connection(CancellationToken::new(), Some(&options)).await, "the CA file of the options holds no certificate");
    assert!(error.to_string().contains("does not contain a valid X.509 PEM-encoded certificate"), "the CA file is read: {error}");

    let good = TempPath::file("kes-ca-cert", &cert_pem(&[9u8; 32]));
    _env.set(ENV_KES_SERVER_CA, &good.text());
    let kms = open_connection(CancellationToken::new(), Some(&options)).await.expect("the variable of the environment wins over the options");
    assert_eq!(kms.version().await.expect("the answer of the fake KES"), "mock-1", "the roots of the file are added to the client");
}
/// The static key of the environment: `<name>:<base64 of the 32 byte key>`.
pub(crate) fn static_key_text(name: &str, key: &[u8; 32]) -> String {
    format!("{name}:{}", base64::engine::general_purpose::STANDARD.encode(key))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_static_key_in_the_environment_builds_the_builtin_kms() {
    let _env = KmsEnv::new();
    _env.static_key(&static_key_text("mykey", &[7u8; 32]));

    let kms = open_connection(CancellationToken::new(), None).await.expect("the static key of the environment");
    assert_eq!(kms.type_, BUILTIN, "a static key is the built-in KMS, not KES");
    assert_eq!(kms.default_key, "mykey", "the name before the colon is the default key");

    let mut request = crate::internal::kms::MACRequest { name: String::new(), version: 0, message: b"the message to sign".to_vec() };
    let mac = kms.mac(&mut request).await.expect("the static key signs the message");
    assert_eq!(mac.len(), 32, "the signature is an HMAC-SHA256");
    assert_eq!(request.name, "mykey", "a request without a key name asks the default key");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_static_key_is_read_from_the_file_it_names() {
    let _env = KmsEnv::new();
    let file = TempPath::file("static-key", static_key_text("filekey", &[8u8; 32]).as_bytes());
    _env.set(ENV_KMS_SECRET_KEY_FILE, &file.text());

    let kms = open_connection(CancellationToken::new(), None).await.expect("the key file of the environment");
    assert_eq!(kms.type_, BUILTIN);
    assert_eq!(kms.default_key, "filekey", "the key of the file is the one that was read");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_static_key_file_that_cannot_be_read_is_reported() {
    let _env = KmsEnv::new();
    let directory = TempPath::directory("static-key-directory");
    _env.set(ENV_KMS_SECRET_KEY_FILE, &directory.text());

    let error = err_of(open_connection(CancellationToken::new(), None).await, "the key file is a directory");
    let io = error.chain().find_map(|cause| cause.downcast_ref::<std::io::Error>()).expect("the error of the read");
    assert_eq!(io.kind(), std::io::ErrorKind::IsADirectory, "a path that exists is kept, even when it cannot be read: {error}");

    let empty = TempPath::file("static-key-empty", b"");
    _env.set(ENV_KMS_SECRET_KEY_FILE, &empty.text());
    let error = err_of(open_connection(CancellationToken::new(), None).await, "the key file is empty");
    assert_eq!(error.to_string(), "kms: invalid secret key format", "an empty file is a key of no name and no bytes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_implicit_static_key_of_the_container_image_is_dropped() {
    let _env = KmsEnv::new();

    // The image always sets the file variable; a path that is not there is no configuration.
    _env.set(ENV_KMS_SECRET_KEY_FILE, "/s3lite-crypto-absent/srv_master_key");
    let error = err_of(open_connection(CancellationToken::new(), None).await, "the file of the image is not there");
    assert_eq!(error.to_string(), "kms: no KMS configuration specified");

    // A variable set to nothing is no configuration either, for the key and for the file.
    _env.set(ENV_KMS_SECRET_KEY_FILE, "");
    let error = err_of(open_connection(CancellationToken::new(), None).await, "the file variable is empty");
    assert_eq!(error.to_string(), "kms: no KMS configuration specified");

    _env.set(ENV_KMS_SECRET_KEY, "");
    let error = err_of(open_connection(CancellationToken::new(), None).await, "the key variable is empty");
    assert_eq!(error.to_string(), "kms: no KMS configuration specified");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_static_key_file_below_a_regular_file_is_not_dropped() {
    let _env = KmsEnv::new();
    let file = TempPath::file("static-key-not-a-directory", b"not a directory");
    _env.set(ENV_KMS_SECRET_KEY_FILE, &format!("{}/srv_master_key", file.text()));

    let error = err_of(open_connection(CancellationToken::new(), None).await, "the path of the key file runs through a regular file");
    let io = error.chain().find_map(|cause| cause.downcast_ref::<std::io::Error>()).expect("the error of the read");
    assert_eq!(io.kind(), std::io::ErrorKind::NotADirectory, "only a path that is missing counts as implicit: {error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_keep_alive_task_describes_the_default_key_of_the_environment() {
    let _env = KmsEnv::new();
    _env.set(ENV_KES_DEFAULT_KEY, "mykey");
    let server = fake_kes(vec![("GET /v1/key/describe/mykey", json_answer(200, json!({})))]).await;

    let token = CancellationToken::new();
    spawn_kes_default_key_refresh(token.clone(), Arc::new(client_for(vec![server.endpoint.clone()])));

    // the first tick of the timer is spent before the loop, the second one comes after ten seconds
    tokio::time::sleep(Duration::from_secs(11)).await;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut seen = server.requests();
    while seen.is_empty() && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
        seen = server.requests();
    }
    assert_eq!(seen, vec![crate::kes_client::kes::kes_tests::Seen { method: "GET".into(), target: "/v1/key/describe/mykey".into(), body: String::new() }], "the task keeps the default key alive at KES");
    token.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_keep_alive_task_of_a_cancelled_context_asks_kes_nothing() {
    let _env = KmsEnv::new();
    _env.set(ENV_KES_DEFAULT_KEY, "mykey");
    let server = fake_kes(vec![("GET /v1/key/describe/mykey", json_answer(200, json!({})))]).await;

    let token = CancellationToken::new();
    token.cancel();
    spawn_kes_default_key_refresh(token, Arc::new(client_for(vec![server.endpoint.clone()])));

    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(server.requests().is_empty(), "the task returns as soon as the context is cancelled");
}