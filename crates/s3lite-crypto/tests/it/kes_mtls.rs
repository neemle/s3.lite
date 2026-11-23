//! KES authentication with a client certificate and private key read from files (`S3LITE_KMS_KES_CERT_FILE` /
//! `S3LITE_KMS_KES_KEY_FILE`), the optional key password and the CA path.
use crate::common::{env_with, text};
use super::kes::{api_key, start_mock};
use s3lite_crypto::internal::kms::{self, ConnectionOptions, KMS};
use s3lite_crypto::kms_go::kes;
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;

fn fixture(name: &str) -> String {
    format!("{}/tests/it/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// A directory of files that is removed when the test ends.
struct Files(PathBuf);

impl Files {
    fn new(tag: &str) -> Files {
        let directory = std::env::temp_dir().join(format!("s3lite-crypto-mtls-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        Files(directory)
    }

    fn write(&self, name: &str, content: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, content).unwrap();
        path.to_str().unwrap().to_string()
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The connection settings of a KES that authenticates with certificate and key files.
fn mtls_env<'a>(endpoint: &'a str, cert: &'a str, key: &'a str, extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut pairs = vec![("S3LITE_KMS_KES_ENDPOINT", endpoint), ("S3LITE_KMS_KES_KEY_NAME", "my-key"), ("S3LITE_KMS_KES_CERT_FILE", cert), ("S3LITE_KMS_KES_KEY_FILE", key)];
    pairs.extend_from_slice(extra);
    pairs
}

async fn open(pairs: &[(&str, &str)], options: Option<&ConnectionOptions>, cancel: &CancellationToken) -> anyhow::Result<Box<KMS>> {
    let _env = env_with(pairs);
    kms::open_connection(cancel.clone(), options).await
}

/// Connects with the files and sends one request: the client identity is built by the first request.
async fn version_with(cert: &str, key: &str, extra: &[(&str, &str)]) -> anyhow::Result<String> {
    let endpoint = start_mock().await;
    let cancel = CancellationToken::new();
    let k = open(&mtls_env(&endpoint, cert, key, extra), None, &cancel).await?;
    let version = k.version().await;
    cancel.cancel();
    version
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn private_keys_of_every_pem_label_authenticate_the_client() {
    let pkcs8_files = Files::new("pkcs8");
    let key = kes::parse_api_key(&api_key()).unwrap();
    let generated = kes::generate_certificate(&key);
    let pkcs8_cert = pkcs8_files.write("client.crt", &pem::encode(&pem::Pem::new("CERTIFICATE", generated.certificate[0].clone())));
    let pkcs8_key = pkcs8_files.write("client.key", &pem::encode(&pem::Pem::new("PRIVATE KEY", generated.private_key)));
    let cases = [
        ("PKCS#8", pkcs8_cert, pkcs8_key),
        ("PKCS#1 RSA", fixture("rsa_pkcs1.crt.fixture"), fixture("rsa_pkcs1.key.fixture")),
        ("SEC1 EC", fixture("ec_sec1.crt.fixture"), fixture("ec_sec1.key.fixture")),
    ];
    for (what, cert, key) in cases {
        assert_eq!(version_with(&cert, &key, &[]).await.unwrap(), "mock-1", "{what}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_encrypted_private_key_is_decrypted_with_the_configured_password() {
    let cert = fixture("ec_sec1.crt.fixture");
    let key = fixture("ec_sec1_encrypted.key.fixture");
    assert_eq!(version_with(&cert, &key, &[("S3LITE_KMS_KES_KEY_PASSWORD", "test-password")]).await.unwrap(), "mock-1");
    let wrong = version_with(&cert, &key, &[("S3LITE_KMS_KES_KEY_PASSWORD", "wrong-password")]).await.unwrap_err();
    assert!(text(&wrong).contains("Unable to decrypt KES client private key as specified by the shell environment"), "{}", text(&wrong));
    let missing = version_with(&cert, &key, &[]).await.unwrap_err();
    assert!(text(&missing).contains("Unable to decrypt KES client private key"), "{}", text(&missing));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unreadable_or_malformed_certificate_and_key_files_are_refused_with_their_cause() {
    let files = Files::new("malformed");
    let good_cert = fixture("ec_sec1.crt.fixture");
    let good_key = fixture("ec_sec1.key.fixture");
    let two_keys = files.write("two.key", &format!("{0}{0}", std::fs::read_to_string(&good_key).unwrap()));
    let bad_cert_pem = files.write("bad.crt", "-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----\n");
    let bad_key_pem = files.write("bad.key", "-----BEGIN EC PRIVATE KEY-----\n!!!!\n-----END EC PRIVATE KEY-----\n");
    let not_pem = files.write("not.pem", "this is not PEM data");
    let missing = files.write("missing-parent", "x") + "/missing";
    let cases = [
        (missing.clone(), good_key.clone(), "Unable to load KES client certificate as specified by the shell environment"),
        (good_cert.clone(), missing, "Unable to load KES client private key as specified by the shell environment"),
        (good_cert.clone(), two_keys, "private key contains additional data"),
        (good_cert.clone(), not_pem.clone(), "tls: failed to find any PEM data in key input"),
        (not_pem, good_key.clone(), "tls: failed to find any PEM data in certificate input"),
        (bad_cert_pem, good_key, "tls: failed to parse certificate PEM data"),
        (good_cert, bad_key_pem, "tls: failed to parse private key PEM data"),
    ];
    for (cert, key, want) in cases {
        let error = version_with(&cert, &key, &[]).await.unwrap_err();
        assert!(text(&error).contains(want), "wanted `{want}` in `{}`", text(&error));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_private_key_that_does_not_fit_any_pem_label_is_refused_at_the_first_request() {
    let files = Files::new("unusable");
    // a well formed PKCS#8 block holding bytes that are no key
    let unusable = files.write("unusable.key", &pem::encode(&pem::Pem::new("PRIVATE KEY", vec![1u8, 2, 3, 4])));
    let error = version_with(&fixture("ec_sec1.crt.fixture"), &unusable, &[]).await.unwrap_err();
    assert!(text(&error).contains("unable to use the client certificate / private key"), "{}", text(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_ca_path_comes_from_the_variable_or_from_the_connection_options() {
    let files = Files::new("ca");
    let endpoint = start_mock().await;
    let (cert, key, authority) = (fixture("ec_sec1.crt.fixture"), fixture("ec_sec1.key.fixture"), fixture("rsa_pkcs1.crt.fixture"));
    let cancel = CancellationToken::new();
    open(&mtls_env(&endpoint, &cert, &key, &[("S3LITE_KMS_KES_CAPATH", &authority)]), None, &cancel).await.expect("a CA file from the variable");
    let options = ConnectionOptions { ca_dir: authority };
    open(&mtls_env(&endpoint, &cert, &key, &[]), Some(&options), &cancel).await.expect("a CA file from the options");
    let not_a_certificate = files.write("ca.pem", "no certificate in here");
    let error = open(&mtls_env(&endpoint, &cert, &key, &[("S3LITE_KMS_KES_CAPATH", &not_a_certificate)]), None, &cancel).await.err().expect("refused");
    assert!(text(&error).contains("does not contain a valid X.509 PEM-encoded certificate"), "{}", text(&error));
    cancel.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unusable_api_key_or_endpoint_list_is_refused_at_connect_time() {
    let cancel = CancellationToken::new();
    let with = |endpoint: &str, api_key: &str| vec![("S3LITE_KMS_KES_ENDPOINT", endpoint.to_string()), ("S3LITE_KMS_KES_KEY_NAME", "k".to_string()), ("S3LITE_KMS_KES_API_KEY", api_key.to_string())];
    let cases = [
        (with("https://kes:7373", "kes:v1:???"), "kes: invalid API key"),
        (with("https://kes-{3...1}:7373", &api_key()), "invalid endpoint"),
        (with("", &api_key()), "no KES server endpoint provided"),
    ];
    for (pairs, want) in cases {
        let borrowed: Vec<(&str, &str)> = pairs.iter().map(|(name, value)| (*name, value.as_str())).collect();
        let error = open(&borrowed, None, &cancel).await.err().expect("refused");
        assert!(text(&error).contains(want), "wanted `{want}` in `{}`", text(&error));
    }
}
