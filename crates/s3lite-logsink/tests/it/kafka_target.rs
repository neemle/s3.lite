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
        Enabled: true,
        Brokers: brokers.iter().map(|b| xnet::ParseHost(b).unwrap()).collect(),
        Topic: "audit".into(),
        QueueSize: 2,
        ..Default::default()
    }
}

#[test]
fn identity_of_the_sink() {
    let t = kafka::New(config(&["k:9092"]));
    assert_eq!((t.Name().as_str(), t.String().as_str(), t.Endpoint().as_str()), ("minio-kafka-audit", "kafka", "kafka"));
    assert_eq!(t.Type(), logger::target::loggertypes::TargetKafka);
    assert_eq!(t.Stats().QueueLength, 0);
}

#[test]
fn validation_needs_at_least_one_parsable_broker() {
    assert!(kafka::New(config(&[])).validate().unwrap_err().to_string().contains("no broker address found"));
    kafka::New(config(&["a:9092", "b:9093"])).validate().unwrap();
}

#[tokio::test]
async fn init_without_brokers_fails_before_any_connection() {
    let _e = clean();
    let t = kafka::New(config(&[]));
    let err = t.Init(&ctx()).await.unwrap_err();
    assert!(err.to_string().contains("no broker address found"), "{err}");
}

#[test]
fn entries_queue_up_to_the_queue_size_and_are_then_refused() {
    let _e = clean();
    let t = kafka::New(config(&["k:9092"]));
    t.Send(CancellationToken::new(), json!(1)).unwrap();
    t.Send(CancellationToken::new(), json!(2)).unwrap();
    let err = t.Send(CancellationToken::new(), json!(3)).unwrap_err();
    assert!(err.to_string().to_lowercase().contains("full"), "{err}");
    let s = t.Stats();
    assert_eq!(s.QueueLength, 2);
    assert_eq!(s.FailedMessages, 1);
    t.Cancel();
}

#[test]
fn a_cancelled_kafka_target_ignores_entries() {
    let t = kafka::New(config(&["k:9092"]));
    t.Cancel();
    t.Send(CancellationToken::new(), json!(1)).unwrap();
    assert_eq!(t.Stats().QueueLength, 0);
}

#[test]
fn the_log_sink_interface_rejects_foreign_entries() {
    let t = kafka::New(config(&["k:9092"]));
    let sink: Arc<dyn LogSink> = t;
    let err = sink.Send(&ctx(), &42u8).unwrap_err();
    assert!(err.to_string().contains("unexpected log entry structure"), "{err}");
}

#[test]
fn the_sasl_mechanism_selects_the_scram_client_and_defaults_to_plain() {
    use s3lite_gostd::vendor::sarama;
    let mut cfg = config(&["k:9092"]);
    let mut sc = sarama::NewConfig();
    cfg.SASL.Mechanism = "SHA512".into();
    kafka::initScramClient(&cfg, &mut sc);
    assert_eq!(sc.Net.SASL.Mechanism.0, sarama::SASLTypeSCRAMSHA512);
    assert!(sc.Net.SASL.SCRAMClientGeneratorFunc.is_some());
    cfg.SASL.Mechanism = "sha256".into();
    kafka::initScramClient(&cfg, &mut sc);
    assert_eq!(sc.Net.SASL.Mechanism.0, sarama::SASLTypeSCRAMSHA256);
    let mut plain = sarama::NewConfig();
    cfg.SASL.Mechanism = "plain".into();
    kafka::initScramClient(&cfg, &mut plain);
    assert_eq!(plain.Net.SASL.Mechanism.0, sarama::SASLTypePlaintext);
    assert!(plain.Net.SASL.SCRAMClientGeneratorFunc.is_none());
}
