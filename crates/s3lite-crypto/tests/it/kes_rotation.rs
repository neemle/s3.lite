//! A KES client certificate that is replaced on disk and reloaded (SIGHUP) is used by the next request.
use super::common::{env_with, text};
use super::kes::start_mock;
use s3lite_crypto::internal::kms::{self, KMS};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

fn fixture(name: &str) -> String {
    format!("{}/tests/it/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn raise_hangup() {
    let command = format!("kill -HUP {}", std::process::id());
    assert!(std::process::Command::new("sh").args(["-c", &command]).status().unwrap().success());
}

/// The certificate and key files of one connection, in a directory of their own.
fn identity_files() -> (PathBuf, PathBuf) {
    let directory = std::env::temp_dir().join(format!("s3lite-crypto-rotation-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let cert = directory.join("client.crt");
    let key = directory.join("client.key");
    std::fs::copy(fixture("ec_sec1.crt.fixture"), &cert).unwrap();
    std::fs::copy(fixture("ec_sec1.key.fixture"), &key).unwrap();
    (cert, key)
}

async fn connect_with(cert: &Path, key: &Path, cancel: &CancellationToken) -> Box<KMS> {
    let endpoint = start_mock().await;
    let _env = env_with(&[
        ("S3LITE_KMS_KES_ENDPOINT", &endpoint),
        ("S3LITE_KMS_KES_KEY_NAME", "my-key"),
        ("S3LITE_KMS_KES_CERT_FILE", cert.to_str().unwrap()),
        ("S3LITE_KMS_KES_KEY_FILE", key.to_str().unwrap()),
    ]);
    kms::open_connection(cancel.clone(), None).await.unwrap()
}

/// Asks for a reload until a request fails; the reload listens on a thread of its own, so it may start late.
async fn failure_after_reload(connection: &KMS) -> anyhow::Error {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        raise_hangup();
        match connection.version().await {
            Err(error) => return error,
            Ok(_) => assert!(Instant::now() < deadline, "the new certificate was never used"),
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reloaded_certificate_replaces_the_cached_client() {
    // a listener of the test itself: the signal must never end the test process
    let _hangups = signal(SignalKind::hangup()).unwrap();
    let (cert, key) = identity_files();
    let cancel = CancellationToken::new();
    let connection = connect_with(&cert, &key, &cancel).await;
    assert_eq!(connection.version().await.unwrap(), "mock-1");

    // another certificate, beside a private key block that holds no key
    std::fs::copy(fixture("rsa_pkcs1.crt.fixture"), &cert).unwrap();
    std::fs::write(&key, pem::encode(&pem::Pem::new("PRIVATE KEY", vec![1u8, 2, 3, 4]))).unwrap();
    let error = failure_after_reload(&connection).await;
    assert!(text(&error).contains("unable to use the client certificate / private key"), "{}", text(&error));
    cancel.cancel();
    std::fs::remove_dir_all(cert.parent().unwrap()).unwrap();
}
