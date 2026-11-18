//! The kafka sink without a broker: identity, validation, buffering and the SCRAM client plumbing.
use crate::common::{clean, ctx};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logsink::internal::logger::target::kafka;
use s3lite_logsink::internal::logger::{self as logger, LogSink};
use serde_json::json;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn config(brokers: &[&str]) -> kafka::Config {
    kafka::Config {
        enabled: true,
        brokers: brokers.iter().map(|b| xnet::parse_host(b).unwrap()).collect(),
        topic: "audit".into(),
        queue_size: 2,
        ..Default::default()
    }
}

#[test]
fn identity_of_the_sink() {
    let t = kafka::new(config(&["k:9092"]));
    assert_eq!((t.name().as_str(), t.string().as_str(), t.endpoint().as_str()), ("minio-kafka-audit", "kafka", "kafka"));
    assert_eq!(t.type_(), logger::target::loggertypes::TARGET_KAFKA);
    assert_eq!(t.stats().queue_length, 0);
}

#[test]
fn validation_needs_at_least_one_parsable_broker() {
    assert!(kafka::new(config(&[])).validate().unwrap_err().to_string().contains("no broker address found"));
    kafka::new(config(&["a:9092", "b:9093"])).validate().unwrap();
}

#[tokio::test]
async fn init_without_brokers_fails_before_any_connection() {
    let _e = clean();
    let t = kafka::new(config(&[]));
    let error = t.initialize(&ctx()).await.unwrap_err();
    assert!(error.to_string().contains("no broker address found"), "{error}");
}

#[test]
fn entries_queue_up_to_the_queue_size_and_are_then_refused() {
    let _e = clean();
    let t = kafka::new(config(&["k:9092"]));
    t.deliver_entry(CancellationToken::new(), json!(1)).unwrap();
    t.deliver_entry(CancellationToken::new(), json!(2)).unwrap();
    let error = t.deliver_entry(CancellationToken::new(), json!(3)).unwrap_err();
    assert!(error.to_string().to_lowercase().contains("full"), "{error}");
    let s = t.stats();
    assert_eq!(s.queue_length, 2);
    assert_eq!(s.failed_messages, 1);
    t.cancel();
}

#[test]
fn a_cancelled_kafka_target_ignores_entries() {
    let t = kafka::new(config(&["k:9092"]));
    t.cancel();
    t.deliver_entry(CancellationToken::new(), json!(1)).unwrap();
    assert_eq!(t.stats().queue_length, 0);
}

#[test]
fn the_log_sink_interface_rejects_foreign_entries() {
    let t = kafka::new(config(&["k:9092"]));
    let sink: Arc<dyn LogSink> = t;
    let error = sink.deliver_entry(&ctx(), &42u8).unwrap_err();
    assert!(error.to_string().contains("unexpected log entry structure"), "{error}");
}

#[test]
fn the_sasl_mechanism_selects_the_scram_client_and_defaults_to_plain() {
    use s3lite_kafka::SaslMechanism;
    assert_eq!(kafka::sasl_mechanism("SHA512"), SaslMechanism::ScramSha512);
    assert_eq!(kafka::sasl_mechanism("sha256"), SaslMechanism::ScramSha256);
    assert_eq!(kafka::sasl_mechanism("plain"), SaslMechanism::Plain);
    assert_eq!(kafka::sasl_mechanism(""), SaslMechanism::Plain);
}

#[test]
fn the_version_setting_is_validated() {
    kafka::validate_kafka_version("2.1.0").unwrap();
    kafka::validate_kafka_version("3.6.1.2").unwrap();
    assert!(kafka::validate_kafka_version("3.6").is_err());
    assert!(kafka::validate_kafka_version("a.b.c").is_err());
}
