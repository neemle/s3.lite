use super::super::entry_value::{entry_to_value, new_with_connector};
use super::super::producer::AuditProducer;
use super::super::{Config, ConfigSASL, ConfigTLS, Target, new};
use crate::admin_types::logger::{audit, log};
use crate::internal::logger::Target as LogTarget;
use crate::internal::logger::target::loggertypes::TARGET_KAFKA;
use crate::internal::logger::target::queue_directory::QueueDirectory;
use crate::pkg::net::parse_host;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_kafka::{KafkaConfig, KafkaError, SaslMechanism};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[path = "target_init_send_tests/kafka_replay_and_produce_failures.rs"]
mod kafka_replay_and_produce_failures;
#[path = "target_init_send_tests/kafka_bootstrap_and_encoding.rs"]
mod kafka_bootstrap_and_encoding;

#[derive(Default)]
struct RecordingProducer {
    messages: Mutex<Vec<(String, Vec<u8>)>>,
    unavailable_topic: AtomicBool,
}

#[async_trait::async_trait]
impl AuditProducer for RecordingProducer {
    async fn send_unkeyed(&self, topic: &str, payload: Vec<u8>) -> s3lite_kafka::Result<()> {
        if self.unavailable_topic.load(Ordering::SeqCst) {
            return Err(KafkaError::NoPartitions(topic.into()));
        }
        self.messages.lock().push((topic.into(), payload));
        Ok(())
    }
}

fn audit_config() -> Config {
    Config {
        enabled: true,
        brokers: vec![parse_host("audit-kafka.example:9093").unwrap()],
        queue_size: 1,
        topic: "audit".into(),
        ..Default::default()
    }
}

fn capturing_target(
    config: Config,
    producer: Arc<RecordingProducer>,
    connections: Arc<Mutex<Vec<KafkaConfig>>>,
) -> Arc<Target> {
    new_with_connector(
        config,
        Box::new(move |settings| {
            connections.lock().push(settings.clone());
            Ok(producer.clone())
        }),
    )
}
