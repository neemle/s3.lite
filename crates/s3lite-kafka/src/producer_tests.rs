//! The producer against an in-process broker (`s3lite_testkit::kafka_broker`): partitioning, compression, SASL, TLS and
//! the failures of the broker and of the connection.
//!
//! Not verified against a real broker: SCRAM logins and the produce versions above the lowest the fake speaks.
use crate::{Compression, KafkaConfig, KafkaError, Producer, SaslConfig, SaslMechanism, TlsSettings};
use s3lite_testkit::kafka_broker::{tls_server_config, BrokerSettings, FakeKafka};
use std::time::Duration;
use tokio::net::TcpListener;

const CA_PEM: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/ca1.pem"));
const OTHER_CA_PEM: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/ca2.pem"));
const SERVER_CERTIFICATE: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.crt"));
const SERVER_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.key"));

fn topics() -> BrokerSettings {
    BrokerSettings { topics: vec![("events".to_string(), 4), ("empty".to_string(), 0)], ..Default::default() }
}

fn config_for(broker: &FakeKafka) -> KafkaConfig {
    let mut config = KafkaConfig::new(vec![broker.address().to_string()]);
    config.deadline = Duration::from_secs(1);
    config
}

fn tls_settings(skip_verify: bool, root_cas_pem: Option<&[u8]>) -> TlsSettings {
    TlsSettings { skip_verify, root_cas_pem: root_cas_pem.map(<[u8]>::to_vec), ..Default::default() }
}

async fn tls_broker(tls12_only: bool) -> FakeKafka {
    FakeKafka::start(BrokerSettings { tls: Some(tls_server_config(SERVER_CERTIFICATE, SERVER_KEY, tls12_only)), ..topics() }).await
}

#[test]
fn the_settings_texts_select_mechanisms_and_codecs() {
    assert_eq!(SaslMechanism::from_setting("SHA512"), SaslMechanism::ScramSha512);
    assert_eq!(SaslMechanism::from_setting("sha256"), SaslMechanism::ScramSha256);
    assert_eq!(SaslMechanism::from_setting("plain"), SaslMechanism::Plain);
    assert_eq!(SaslMechanism::from_setting(""), SaslMechanism::Plain);
    let codecs = [("none", Compression::None), ("GZIP", Compression::Gzip), ("snappy", Compression::Snappy), ("lz4", Compression::Lz4), ("zstd", Compression::Zstd)];
    for (text, codec) in codecs {
        assert_eq!(Compression::from_setting(text), Some(codec));
    }
    assert_eq!(Compression::from_setting("brotli"), None);
    assert_eq!(Compression::default(), Compression::None);
}

#[test]
fn the_version_setting_is_major_minor_patch_with_an_optional_build() {
    crate::validate_version("2.1.0").unwrap();
    crate::validate_version("3.6.1.2").unwrap();
    for bad in ["3.6", "a.b.c", "1..2", "1.2.3.4.5", ""] {
        assert_eq!(crate::validate_version(bad).unwrap_err().to_string(), format!("kafka: invalid version `{bad}`"));
    }
}

#[tokio::test]
async fn a_producer_needs_a_broker_address() {
    let error = Producer::connect(&KafkaConfig::new(Vec::new())).await.err().expect("no broker, no producer");
    assert_eq!(error.to_string(), "kafka: no broker address found");
    assert!(!error.is_connection());
}

#[tokio::test]
async fn keyed_messages_go_to_the_partition_of_their_key() {
    let broker = FakeKafka::start(topics()).await;
    let producer = Producer::connect(&config_for(&broker)).await.unwrap();
    for key in ["a", "b", "c", "zz", "a"] {
        producer.send("events", key.as_bytes(), format!("value of {key}").into_bytes()).await.unwrap();
    }
    let seen: Vec<(i32, Option<Vec<u8>>, Vec<u8>)> = broker.produced().into_iter().map(|message| (message.partition, message.key, message.value)).collect();
    let expected: Vec<(i32, &str)> = vec![(0, "a"), (3, "b"), (2, "c"), (1, "zz"), (0, "a")];
    for ((partition, key), (seen_partition, seen_key, seen_value)) in expected.into_iter().zip(seen) {
        assert_eq!((seen_partition, seen_key), (partition, Some(key.as_bytes().to_vec())));
        assert_eq!(seen_value, format!("value of {key}").into_bytes());
    }
}

#[tokio::test]
async fn unkeyed_messages_have_no_key_and_spread_over_the_partitions() {
    let broker = FakeKafka::start(topics()).await;
    let producer = Producer::connect(&config_for(&broker)).await.unwrap();
    for round in 0..120_u8 {
        producer.send_unkeyed("events", vec![round]).await.unwrap();
    }
    let produced = broker.produced();
    assert_eq!(produced.len(), 120);
    assert!(produced.iter().all(|message| message.key.is_none()));
    let mut partitions: Vec<i32> = produced.iter().map(|message| message.partition).collect();
    partitions.sort_unstable();
    partitions.dedup();
    assert_eq!(partitions, vec![0, 1, 2, 3]);
}

#[tokio::test]
async fn a_topic_without_partitions_is_refused_by_name() {
    let broker = FakeKafka::start(topics()).await;
    let producer = Producer::connect(&config_for(&broker)).await.unwrap();
    for topic in ["empty", "unknown"] {
        let error = producer.send(topic, b"key", b"value".to_vec()).await.unwrap_err();
        assert!(matches!(&error, KafkaError::NoPartitions(name) if name == topic), "{error}");
        assert_eq!(error.to_string(), format!("kafka: topic {topic:?} has no partitions"));
    }
    assert!(broker.produced().is_empty());
}

#[tokio::test]
async fn a_refusal_of_the_broker_is_a_client_error_and_not_a_connection_error() {
    let broker = FakeKafka::start(BrokerSettings { produce_error: 87, ..topics() }).await;
    let producer = Producer::connect(&config_for(&broker)).await.unwrap();
    let error = producer.send("events", b"key", b"value".to_vec()).await.unwrap_err();
    assert!(matches!(error, KafkaError::Client(_)), "{error}");
    assert!(!error.is_connection());
}

#[tokio::test]
async fn a_leader_that_cannot_be_reached_fails_the_first_send() {
    let dead = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let broker = FakeKafka::start(BrokerSettings { advertised_port: Some(dead), ..topics() }).await;
    let producer = Producer::connect(&config_for(&broker)).await.unwrap();
    let error = producer.send("events", b"key", b"value".to_vec()).await.unwrap_err();
    assert!(matches!(error, KafkaError::Client(_)), "{error}");
}

#[tokio::test]
async fn a_broker_that_went_away_fails_the_sends() {
    let broker = FakeKafka::start(topics()).await;
    let producer = Producer::connect(&config_for(&broker)).await.unwrap();
    // the partitions of the topic are known by now, so the failures below come from the produce calls themselves
    producer.send("events", b"key", b"first".to_vec()).await.unwrap();
    broker.shutdown();
    assert!(producer.send("events", b"key", b"value".to_vec()).await.is_err());
    assert!(producer.send_unkeyed("events", b"value".to_vec()).await.is_err());
    // a topic that was never used needs the topic list of the broker, which is gone as well
    assert!(producer.send("other", b"key", b"value".to_vec()).await.is_err());
    assert!(producer.send_unkeyed("other", b"value".to_vec()).await.is_err());
}

#[tokio::test]
async fn nobody_listening_is_a_connection_error() {
    let dead = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().to_string();
    let mut config = KafkaConfig::new(vec![dead]);
    config.deadline = Duration::from_secs(1);
    let error = Producer::connect(&config).await.err().expect("nobody listens");
    assert!(error.is_connection(), "{error}");
}

#[tokio::test]
async fn every_compression_setting_reaches_the_wire() {
    let broker = FakeKafka::start(topics()).await;
    for codec in [Compression::None, Compression::Gzip, Compression::Snappy, Compression::Lz4, Compression::Zstd] {
        let mut config = config_for(&broker);
        config.compression = codec;
        let producer = Producer::connect(&config).await.unwrap();
        producer.send("events", b"key", vec![b'x'; 4096]).await.unwrap();
    }
    let codecs: Vec<u8> = broker.produced().iter().map(|message| message.codec).collect();
    assert_eq!(codecs, vec![0, 1, 2, 3, 4]);
}

fn plain(user: &str, password: &str) -> Option<SaslConfig> {
    Some(SaslConfig { mechanism: SaslMechanism::Plain, username: user.to_string(), password: password.to_string() })
}

#[tokio::test]
async fn plain_logins_are_checked_by_the_broker() {
    let broker = FakeKafka::start(BrokerSettings { plain_login: Some(("audit".to_string(), "s3cret".to_string())), ..topics() }).await;
    let mut config = config_for(&broker);
    config.sasl = plain("audit", "s3cret");
    let producer = Producer::connect(&config).await.unwrap();
    producer.send("events", b"key", b"value".to_vec()).await.unwrap();
    assert_eq!(broker.produced().len(), 1);
    config.sasl = plain("audit", "wrong");
    let error = Producer::connect(&config).await.err().expect("the password is wrong");
    assert!(matches!(error, KafkaError::Client(_)), "{error}");
}

#[tokio::test]
async fn scram_mechanisms_are_asked_for_by_name() {
    let broker = FakeKafka::start(topics()).await;
    for mechanism in [SaslMechanism::ScramSha256, SaslMechanism::ScramSha512] {
        let mut config = config_for(&broker);
        config.sasl = Some(SaslConfig { mechanism, username: "u".to_string(), password: "p".to_string() });
        assert!(Producer::connect(&config).await.is_err());
    }
    // the client retries a refused handshake until its deadline: every attempt names the mechanism again
    let mut asked = broker.mechanisms();
    asked.dedup();
    assert_eq!(asked, vec!["SCRAM-SHA-256", "SCRAM-SHA-512"]);
}

#[tokio::test]
async fn tls_with_the_signing_ca_delivers_and_a_foreign_ca_is_refused() {
    let broker = tls_broker(false).await;
    let mut config = config_for(&broker);
    config.tls = Some(tls_settings(false, Some(CA_PEM)));
    Producer::connect(&config).await.unwrap().send("events", b"key", b"value".to_vec()).await.unwrap();
    assert_eq!(broker.produced().len(), 1);
    config.tls = Some(tls_settings(false, Some(OTHER_CA_PEM)));
    assert!(Producer::connect(&config).await.is_err());
}

#[tokio::test]
async fn skipping_the_verification_accepts_any_certificate_over_tls_1_3_and_1_2() {
    for tls12_only in [false, true] {
        let broker = tls_broker(tls12_only).await;
        let mut config = config_for(&broker);
        config.tls = Some(tls_settings(true, None));
        Producer::connect(&config).await.unwrap().send("events", b"key", b"value".to_vec()).await.unwrap();
        assert_eq!(broker.produced().len(), 1, "tls12_only={tls12_only}");
    }
}

#[tokio::test]
async fn the_system_roots_do_not_trust_the_test_ca() {
    let broker = tls_broker(false).await;
    let mut config = config_for(&broker);
    config.tls = Some(tls_settings(false, None));
    assert!(Producer::connect(&config).await.is_err());
}

#[tokio::test]
async fn a_bad_client_certificate_file_fails_before_any_connection() {
    let broker = tls_broker(false).await;
    let mut config = config_for(&broker);
    let mut settings = tls_settings(true, None);
    settings.client_cert_file = "/nonexistent/client.crt".to_string();
    settings.client_key_file = "/nonexistent/client.key".to_string();
    config.tls = Some(settings);
    let error = Producer::connect(&config).await.err().expect("the client files are missing");
    assert!(matches!(&error, KafkaError::Tls(_)), "{error}");
    assert!(broker.produced().is_empty());
}
