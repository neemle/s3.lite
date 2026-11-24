//! The gRPC backend of the client against the in-process etcd of `fake_etcd.rs`: keys under a namespace, leases, watches,
//! locks, TLS and the ways the first contact with the cluster can fail.
use crate::it_tests::fake_etcd::FakeEtcd;
use crate::{EtcdClient, EtcdConfig, EtcdTls, WatchEvent};
use std::time::Duration;

const CA_PEM: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca1.pem"));
const SERVER_CERTIFICATE: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt"));
const SERVER_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key"));

fn config_for(fake: &FakeEtcd) -> EtcdConfig {
    EtcdConfig { endpoints: vec![fake.endpoint().to_string()], dial_timeout: Duration::from_secs(5), ..Default::default() }
}

async fn client_of(fake: &FakeEtcd, prefix: &str) -> EtcdClient {
    EtcdClient::connect(&config_for(fake), prefix).await.unwrap()
}

fn error_text(result: anyhow::Result<EtcdClient>) -> String {
    match result {
        Ok(_) => panic!("the cluster was reached"),
        Err(error) => error.to_string(),
    }
}

#[tokio::test]
async fn keys_prefixes_and_the_namespace() {
    let fake = FakeEtcd::start().await;
    let client = client_of(&fake, "ns/").await;
    assert_eq!(client.endpoints(), vec![fake.endpoint().to_string()]);
    client.put("a/1", b"one", None).await.unwrap();
    client.put("a/2", b"two", None).await.unwrap();
    client.put("b/1", b"three", None).await.unwrap();
    assert_eq!(fake.value("ns/a/1").as_deref(), Some(&b"one"[..]));
    assert_eq!(client.get("a/1").await.unwrap().as_deref(), Some(&b"one"[..]));
    assert_eq!(client.get("a/").await.unwrap(), None, "a prefix is not a key");
    let listed = client.get_prefix("a/", false).await.unwrap();
    assert_eq!(listed.iter().map(|pair| (pair.key.as_str(), pair.value.as_slice())).collect::<Vec<_>>(), [("a/1", &b"one"[..]), ("a/2", &b"two"[..])]);
    let keys = client.get_prefix("", true).await.unwrap();
    assert_eq!(keys.len(), 3);
    assert!(keys.iter().all(|pair| pair.value.is_empty()));
    client.delete("a/1").await.unwrap();
    assert_eq!(fake.value("ns/a/1"), None);
    client.delete_prefix("a/").await.unwrap();
    client.delete_prefix("").await.unwrap();
    assert!(client.get_prefix("", false).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_leased_key_goes_away_with_its_lease() {
    let fake = FakeEtcd::start().await;
    let client = client_of(&fake, "").await;
    let lease = client.grant(30).await.unwrap();
    client.put("leased", b"v", Some(lease)).await.unwrap();
    assert_eq!(fake.lease_count(), 1);
    client.revoke(lease).await.unwrap();
    assert_eq!(client.get("leased").await.unwrap(), None);
    assert!(client.put("orphan", b"v", Some(lease)).await.is_err(), "the lease is gone");
    fake.fail_grants("etcdserver: too many leases");
    assert!(client.grant(30).await.unwrap_err().to_string().contains("too many leases"));
}

#[tokio::test]
async fn a_watch_reports_the_changes_below_its_prefix() {
    let fake = FakeEtcd::start().await;
    let client = client_of(&fake, "ns/").await;
    let mut watch = client.watch_prefix("watched/").await.unwrap();
    client.put("other/x", b"0", None).await.unwrap();
    client.put("watched/x", b"1", None).await.unwrap();
    assert_eq!(watch.next().await.unwrap().unwrap(), [WatchEvent::Put("watched/x".into())]);
    client.delete("watched/x").await.unwrap();
    assert_eq!(watch.next().await.unwrap().unwrap(), [WatchEvent::Delete("watched/x".into())]);
}

#[tokio::test]
async fn a_canceled_watch_is_an_error_with_the_reason() {
    let fake = FakeEtcd::start().await;
    fake.cancel_watches();
    let client = client_of(&fake, "").await;
    let mut watch = client.watch_prefix("watched/").await.unwrap();
    let error = watch.next().await.unwrap_err();
    assert!(error.to_string().contains("etcd watch canceled: compacted"), "{error}");
}

#[tokio::test]
async fn a_lock_is_exclusive_until_it_is_released() {
    let fake = FakeEtcd::start().await;
    let client = client_of(&fake, "").await;
    let first = client.lock("locks/a", 30).await.unwrap();
    let rival = client.clone();
    let second = tokio::spawn(async move { rival.lock("locks/a", 30).await.map(|_| ()).is_ok() });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!second.is_finished(), "the lock is held");
    first.release().await.unwrap();
    assert!(tokio::time::timeout(Duration::from_secs(10), second).await.unwrap().unwrap());
}

#[tokio::test]
async fn a_lock_keeps_its_lease_alive_until_the_lease_is_gone() {
    let fake = FakeEtcd::start().await;
    let client = client_of(&fake, "").await;
    let lock = client.lock("locks/b", 3).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert_eq!(fake.lease_count(), 1, "renewed, not expired");
    fake.expire_leases();
    tokio::time::sleep(Duration::from_millis(1300)).await;
    drop(lock);
}

#[tokio::test]
async fn a_lock_without_a_lease_is_an_error() {
    let fake = FakeEtcd::start().await;
    let client = client_of(&fake, "").await;
    fake.fail_grants("etcdserver: no space");
    assert!(client.lock("locks/c", 3).await.err().expect("no lease, no lock").to_string().contains("no space"));
}

#[tokio::test]
async fn a_call_that_is_not_answered_fails_like_an_unreachable_cluster() {
    let fake = FakeEtcd::start().await;
    let config = EtcdConfig { call_timeout: Duration::from_millis(200), ..config_for(&fake) };
    let client = EtcdClient::connect(&config, "").await.unwrap();
    fake.hang_reads();
    let error = client.get("k").await.unwrap_err().to_string();
    assert!(error.contains("deadline exceeded"), "{error}");
}

#[tokio::test]
async fn a_cluster_nobody_answers_for_is_an_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let config = EtcdConfig { endpoints: vec![dead], dial_timeout: Duration::from_millis(500), ..Default::default() };
    assert!(EtcdClient::connect(&config, "").await.is_err());
}

#[tokio::test]
async fn a_member_that_does_not_answer_the_status_call_is_a_deadline_error() {
    let fake = FakeEtcd::start().await;
    fake.hang_status();
    let config = EtcdConfig { dial_timeout: Duration::from_millis(300), ..config_for(&fake) };
    let error = error_text(EtcdClient::connect(&config, "").await);
    assert!(error.contains("deadline exceeded"), "{error}");
}

#[tokio::test]
async fn the_dial_timeout_defaults_and_the_keep_alive_settings_are_accepted() {
    let fake = FakeEtcd::start().await;
    for (time, timeout) in [(Duration::ZERO, Duration::ZERO), (Duration::from_secs(10), Duration::ZERO), (Duration::from_secs(10), Duration::from_secs(3))] {
        let config = EtcdConfig { dial_timeout: Duration::ZERO, keep_alive_time: time, keep_alive_timeout: timeout, ..config_for(&fake) };
        EtcdClient::connect(&config, "").await.unwrap();
    }
}

#[tokio::test]
async fn a_login_needs_the_auth_service_of_the_cluster() {
    let fake = FakeEtcd::start().await;
    let config = EtcdConfig { username: "root".to_string(), password: "pw".to_string(), ..config_for(&fake) };
    assert!(EtcdClient::connect(&config, "").await.is_err());
}

fn tls_files(name: &str) -> String {
    format!("{}/tests/fixtures/go_tls/{name}", env!("CARGO_MANIFEST_DIR"))
}

async fn tls_fake() -> FakeEtcd {
    s3lite_tlskit::install_default_crypto_provider();
    let identity = tonic::transport::Identity::from_pem(SERVER_CERTIFICATE, SERVER_KEY);
    let builder = tonic::transport::Server::builder().tls_config(tonic::transport::ServerTlsConfig::new().identity(identity)).unwrap();
    FakeEtcd::start_with(builder).await
}

#[tokio::test]
async fn tls_with_the_signing_ca_and_a_client_certificate() {
    let fake = tls_fake().await;
    let endpoint = fake.endpoint().replace("http://", "https://");
    let tls = EtcdTls { ca_pem: CA_PEM.to_vec(), client_cert_file: tls_files("valid.crt"), client_key_file: tls_files("valid.key") };
    let config = EtcdConfig { endpoints: vec![endpoint], tls: Some(tls), dial_timeout: Duration::from_secs(5), ..Default::default() };
    let client = EtcdClient::connect(&config, "").await.unwrap();
    client.put("k", b"v", None).await.unwrap();
    assert_eq!(client.get("k").await.unwrap().as_deref(), Some(&b"v"[..]));
}

#[tokio::test]
async fn tls_without_a_client_certificate_and_with_a_certificate_without_its_key() {
    let fake = tls_fake().await;
    let endpoint = fake.endpoint().replace("http://", "https://");
    for (cert, key) in [("", ""), ("valid.crt", "")] {
        let tls = EtcdTls { ca_pem: CA_PEM.to_vec(), client_cert_file: if cert.is_empty() { String::new() } else { tls_files(cert) }, client_key_file: key.to_string() };
        let config = EtcdConfig { endpoints: vec![endpoint.clone()], tls: Some(tls), dial_timeout: Duration::from_secs(5), ..Default::default() };
        EtcdClient::connect(&config, "").await.unwrap();
    }
}

#[tokio::test]
async fn tls_with_the_system_roots_does_not_trust_the_test_ca() {
    let fake = tls_fake().await;
    let endpoint = fake.endpoint().replace("http://", "https://");
    let config = EtcdConfig { endpoints: vec![endpoint], tls: Some(EtcdTls::default()), dial_timeout: Duration::from_secs(2), ..Default::default() };
    assert!(EtcdClient::connect(&config, "").await.is_err());
}

#[tokio::test]
async fn a_client_certificate_file_that_cannot_be_read_names_the_file() {
    let fake = tls_fake().await;
    let tls = EtcdTls { ca_pem: CA_PEM.to_vec(), client_cert_file: tls_files("absent.crt"), client_key_file: tls_files("valid.key") };
    let config = EtcdConfig { tls: Some(tls), ..config_for(&fake) };
    assert!(error_text(EtcdClient::connect(&config, "").await).contains("absent.crt"));
    let tls = EtcdTls { ca_pem: CA_PEM.to_vec(), client_cert_file: tls_files("valid.crt"), client_key_file: tls_files("absent.key") };
    let config = EtcdConfig { tls: Some(tls), ..config_for(&fake) };
    assert!(error_text(EtcdClient::connect(&config, "").await).contains("absent.key"));
}

#[tokio::test]
async fn a_watch_that_the_server_ends_reports_the_end() {
    let fake = FakeEtcd::start().await;
    fake.end_watches();
    let client = client_of(&fake, "").await;
    let mut watch = client.watch_prefix("watched/").await.unwrap();
    assert_eq!(watch.next().await.unwrap(), None);
}
