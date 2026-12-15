//! The client certificate settings, observed through `Producer::connect`.
use std::time::Duration;

use s3lite_kafka::{KafkaConfig, KafkaError, Producer, TlsSettings};
use s3lite_testkit::kafka_broker::{tls_server_config, BrokerSettings, FakeKafka};

const SERVER_CERTIFICATE: &[u8] = include_bytes!("fixtures/reference_tls/valid.crt");
const SERVER_KEY: &[u8] = include_bytes!("fixtures/reference_tls/valid.key");

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/reference_tls/{name}", env!("CARGO_MANIFEST_DIR"))
}

async fn connect(certificate: String, key: String) -> Result<(), KafkaError> {
    let tls = Some(tls_server_config(SERVER_CERTIFICATE, SERVER_KEY, false));
    let broker = FakeKafka::start(BrokerSettings { topics: vec![("events".to_string(), 1)], tls, ..Default::default() }).await;
    let mut config = KafkaConfig::new(vec![broker.address().to_string()]);
    config.deadline = Duration::from_secs(1);
    config.tls = Some(TlsSettings { skip_verify: true, client_cert_file: certificate, client_key_file: key, ..Default::default() });
    Producer::connect(&config).await?.send("events", b"key", b"value".to_vec()).await?;
    assert_eq!(broker.produced().len(), 1);
    Ok(())
}

async fn refusal(certificate: String, key: String) -> String {
    let error = connect(certificate, key).await.expect_err("the client identity is refused");
    assert!(matches!(&error, KafkaError::Tls(_)), "{error}");
    error.to_string()
}

#[tokio::test]
async fn a_matching_certificate_and_key_connect() {
    connect(fixture("valid.crt"), fixture("valid.key")).await.unwrap();
}

#[tokio::test]
async fn one_file_without_the_other_is_no_identity() {
    connect(fixture("valid.crt"), String::new()).await.unwrap();
    connect(String::new(), fixture("valid.key")).await.unwrap();
}

#[tokio::test]
async fn a_missing_key_file_is_reported() {
    refusal(fixture("valid.crt"), fixture("absent.key")).await;
}

#[tokio::test]
async fn a_key_file_without_a_private_key_is_reported_by_name() {
    let error = refusal(fixture("valid.crt"), fixture("valid.crt")).await;
    assert!(error.contains("private key in") && error.contains("valid.crt"), "{error}");
}

#[tokio::test]
async fn a_key_that_does_not_belong_to_the_certificate_is_refused() {
    refusal(fixture("valid.crt"), fixture("ca2leaf.key")).await;
}
