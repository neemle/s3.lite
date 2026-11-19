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
        brokers: brokers.iter().map(|byte| xnet::parse_host(byte).unwrap()).collect(),
        topic: "audit".into(),
        queue_size: 2,
        ..Default::default()
    }
}

#[test]
fn identity_of_the_sink() {
    let mem_sink = kafka::new(config(&["k:9092"]));
    assert_eq!((mem_sink.name().as_str(), mem_sink.string().as_str(), mem_sink.endpoint().as_str()), ("minio-kafka-audit", "kafka", "kafka"));
    assert_eq!(mem_sink.type_(), logger::target::loggertypes::TARGET_KAFKA);
    assert_eq!(mem_sink.stats().queue_length, 0);
}

#[test]
fn validation_needs_at_least_one_parsable_broker() {
    assert!(kafka::new(config(&[])).validate().unwrap_err().to_string().contains("no broker address found"));
    kafka::new(config(&["a:9092", "b:9093"])).validate().unwrap();
}

#[tokio::test]
async fn init_without_brokers_fails_before_any_connection() {
    let _e = clean();
    let mem_sink = kafka::new(config(&[]));
    let error = mem_sink.initialize(&ctx()).await.unwrap_err();
    assert!(error.to_string().contains("no broker address found"), "{error}");
}

#[test]
fn entries_queue_up_to_the_queue_size_and_are_then_refused() {
    let _e = clean();
    let mem_sink = kafka::new(config(&["k:9092"]));
    mem_sink.deliver_entry(CancellationToken::new(), json!(1)).unwrap();
    mem_sink.deliver_entry(CancellationToken::new(), json!(2)).unwrap();
    let error = mem_sink.deliver_entry(CancellationToken::new(), json!(3)).unwrap_err();
    assert!(error.to_string().to_lowercase().contains("full"), "{error}");
    let stats = mem_sink.stats();
    assert_eq!(stats.queue_length, 2);
    assert_eq!(stats.failed_messages, 1);
    mem_sink.cancel();
}

#[test]
fn a_cancelled_kafka_target_ignores_entries() {
    let mem_sink = kafka::new(config(&["k:9092"]));
    mem_sink.cancel();
    mem_sink.deliver_entry(CancellationToken::new(), json!(1)).unwrap();
    assert_eq!(mem_sink.stats().queue_length, 0);
}

#[test]
fn the_log_sink_interface_rejects_foreign_entries() {
    let mem_sink = kafka::new(config(&["k:9092"]));
    let sink: Arc<dyn LogSink> = mem_sink;
    let error = sink.deliver_entry(&ctx(), &42u8).unwrap_err();
    assert!(error.to_string().contains("unexpected log entry structure"), "{error}");
}
