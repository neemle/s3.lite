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

#[tokio::test]
async fn kafka_disk_replay_retains_a_failed_entry_and_deletes_it_after_delivery() {
    let directory = QueueDirectory::new();
    let producer = Arc::new(RecordingProducer::default());
    let target = capturing_target(
        Config { queue_dir: directory.config_path(), ..audit_config() },
        producer.clone(),
        Arc::default(),
    );
    let ctx = Ctx::background();
    target.initialize(&ctx).await.unwrap();
    let entry = json!({"event": "PutObject"});
    target.deliver_entry(ctx.to_token(), entry.clone()).unwrap();
    let state = target.store.read().clone().unwrap();
    let keys = state.list_all();
    assert_eq!(keys.len(), 1);
    let store: &dyn crate::internal::store::Target = target.as_ref();
    assert_eq!(store.name(), "s3lite-kafka-audit");

    producer.unavailable_topic.store(true, Ordering::SeqCst);
    assert!(store.send_from_store(keys[0].clone()).is_err());
    assert_eq!(state.list_all(), keys);
    assert_eq!(target.stats().failed_messages, 1);
    producer.unavailable_topic.store(false, Ordering::SeqCst);
    store.send_from_store(keys[0].clone()).unwrap();
    store.send_from_store(keys[0].clone()).unwrap();
    target.cancel();

    assert!(state.list_all().is_empty());
    assert_eq!(*producer.messages.lock(), [("audit".into(), entry.to_string().into_bytes())]);
    assert_eq!(target.stats().total_messages, 2);
}

#[tokio::test]
async fn kafka_queue_open_failure_is_returned_before_connecting_to_the_broker() {
    let connections = Arc::new(Mutex::new(Vec::new()));
    let target = capturing_target(
        Config {
            queue_dir: std::env::current_exe().unwrap().to_str().unwrap().into(),
            ..audit_config()
        },
        Arc::default(),
        connections.clone(),
    );
    let error = target.initialize(&Ctx::background()).await.unwrap_err();

    assert!(error.to_string().contains("unable to initialize the queue store of s3lite-kafka-audit"));
    assert!(connections.lock().is_empty());
    assert!(target.store.read().is_none());
}

#[test]
fn kafka_replay_logger_reports_only_errors_to_the_configured_callback() {
    let messages = Arc::new(Mutex::new(Vec::new()));
    let seen = messages.clone();
    let target = new(Config {
        log_once: Some(Arc::new(move |context, error, id| {
            seen.lock().push((context.is_cancelled(), error.to_string(), id.to_owned()));
        })),
        ..audit_config()
    });
    let context = Ctx::background().child();
    context.cancel();
    let callback = target.store_log_once();
    callback(&context, None, "audit", &[]);
    callback(&context, Some(&anyhow::anyhow!("read failed")), "audit", &[]);

    assert_eq!(*messages.lock(), [(true, "read failed".into(), "audit".into())]);
}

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

#[tokio::test]
async fn kafka_initialization_passes_broker_credentials_to_the_producer() {
    let producer = Arc::new(RecordingProducer::default());
    let connections = Arc::new(Mutex::new(Vec::new()));
    let target = capturing_target(
        Config {
            version: "2.8.0".into(),
            sasl: ConfigSASL {
                enable: true,
                user: "auditor".into(),
                password: "kafka-fixture".into(),
                mechanism: "sha256".into(),
            },
            tls: ConfigTLS {
                enable: true,
                skip_verify: true,
                client_tls_cert: "/srv/audit/client.crt".into(),
                client_tls_key: "/srv/audit/client.key".into(),
                ..Default::default()
            },
            ..audit_config()
        },
        producer.clone(),
        connections.clone(),
    );
    let ctx = Ctx::background();
    let sink: &dyn LogTarget = target.as_ref();

    sink.initialize(&ctx).await.unwrap();
    let entry = json!({"message": "user logged in"});
    target.send(entry.clone()).unwrap();
    let online_before_cancel = sink.is_online(&ctx);
    sink.cancel();

    let connections = connections.lock();
    assert_eq!(connections.len(), 1);
    let config = &connections[0];
    assert_eq!(config.brokers, ["audit-kafka.example:9093"]);
    assert_eq!(config.deadline, Duration::from_secs(10));
    let sasl = config.sasl.as_ref().unwrap();
    assert_eq!(sasl.mechanism, SaslMechanism::ScramSha256);
    assert_eq!(sasl.username, "auditor");
    assert_eq!(sasl.password, "kafka-fixture");
    let tls = config.tls.as_ref().unwrap();
    assert!(tls.skip_verify);
    assert_eq!(tls.client_cert_file, "/srv/audit/client.crt");
    assert_eq!(tls.client_key_file, "/srv/audit/client.key");
    drop(connections);
    let messages = producer.messages.lock();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].0, "audit");
    assert_eq!(serde_json::from_slice::<Value>(&messages[0].1).unwrap(), entry);
    drop(messages);
    assert!(online_before_cancel);
    assert_eq!(sink.type_(), TARGET_KAFKA);
    assert_eq!(sink.endpoint(), "kafka");
    assert_eq!(sink.string(), "kafka");
    assert_eq!(target.name(), "s3lite-kafka-audit");
    assert!(sink.as_any().is::<Target>());
    assert!(
        target
            .send(json!({"message": "cancelled"}))
            .unwrap_err()
            .to_string()
            .contains("producer is not connected")
    );
}

#[test]
fn kafka_produce_failure_updates_stats_and_recovers_on_the_existing_connection() {
    let producer = Arc::new(RecordingProducer::default());
    let connections = Arc::new(Mutex::new(Vec::new()));
    let errors = Arc::new(Mutex::new(Vec::new()));
    let reported = errors.clone();
    let target = capturing_target(
        Config {
            log_once: Some(Arc::new(move |_, error, topic| {
                reported.lock().push((error.to_string(), topic.to_owned()));
            })),
            ..audit_config()
        },
        producer.clone(),
        connections.clone(),
    );
    let context = CancellationToken::new();

    producer.unavailable_topic.store(true, Ordering::SeqCst);
    target.log_entry(json!({"message": "failed"}));
    assert!(!target.is_online(context.clone()));
    assert_eq!(target.stats().total_messages, 1);
    assert_eq!(target.stats().failed_messages, 1);
    assert_eq!(
        *errors.lock(),
        [(
            "kafka: topic \"audit\" has no partitions".to_string(),
            "audit".to_string()
        )]
    );

    producer.unavailable_topic.store(false, Ordering::SeqCst);
    target.log_entry(json!({"message": "delivered"}));
    assert!(target.is_online(context));
    assert_eq!(target.stats().total_messages, 2);
    assert_eq!(target.stats().failed_messages, 1);
    assert_eq!(connections.lock().len(), 1);
    assert_eq!(producer.messages.lock().len(), 1);
    let config = &connections.lock()[0];
    assert!(config.tls.is_none());
    assert!(config.sasl.is_none());
}

#[tokio::test]
async fn disabled_and_malformed_kafka_settings_stop_before_bootstrap() {
    let ctx = Ctx::background();
    let producer = Arc::new(RecordingProducer::default());
    let connections = Arc::new(Mutex::new(Vec::new()));
    let disabled = capturing_target(
        Config {
            enabled: false,
            ..audit_config()
        },
        producer.clone(),
        connections.clone(),
    );
    disabled.initialize(&ctx).await.unwrap();
    assert!(!disabled.is_online(ctx.to_token()));

    let bad_version = capturing_target(
        Config {
            version: "latest".into(),
            ..audit_config()
        },
        producer,
        connections.clone(),
    );
    let error = bad_version.initialize(&ctx).await.unwrap_err();
    assert!(matches!(error.downcast_ref(), Some(KafkaError::Config(message)) if message.contains("invalid version")));

    let no_broker = new(Config {
        enabled: true,
        ..Default::default()
    });
    let error = no_broker.initialize(&ctx).await.unwrap_err();
    assert_eq!(error.to_string(), "no broker address found");
    assert!(connections.lock().is_empty());
}

#[tokio::test]
async fn failed_kafka_bootstrap_leaves_a_bounded_queue_and_reports_dropped_entries() {
    let target = new_with_connector(
        audit_config(),
        Box::new(|_| Err(KafkaError::Tls("unable to read the client certificate".into()).into())),
    );
    let ctx = Ctx::background();
    let error = target.initialize(&ctx).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref(), Some(KafkaError::Tls(message)) if message == "unable to read the client certificate")
    );

    let sink: &dyn LogTarget = target.as_ref();
    assert!(sink.deliver_entry(&ctx, &"unsupported audit entry").is_err());
    sink.deliver_entry(&ctx, &json!({"message": "queued"})).unwrap();
    assert_eq!(sink.stats().queue_length, 1);
    let error = sink.deliver_entry(&ctx, &json!({"message": "overflow"})).unwrap_err();
    assert_eq!(error.to_string(), "log buffer full");
    assert_eq!(sink.stats().total_messages, 1);
    assert_eq!(sink.stats().failed_messages, 1);

    let cancelled = ctx.child();
    cancelled.cancel();
    sink.deliver_entry(&cancelled, &json!({"message": "request cancelled"}))
        .unwrap();
    assert_eq!(sink.stats().total_messages, 1);
    assert_eq!(sink.stats().failed_messages, 1);
    sink.cancel();
    target.start_kafka_logger();
    sink.deliver_entry(&ctx, &json!({"message": "retired target"})).unwrap();
    assert_eq!(sink.stats().queue_length, 0);
}

#[test]
fn kafka_counts_failed_entries_when_no_error_callback_is_configured() {
    let producer = Arc::new(RecordingProducer::default());
    let target = capturing_target(audit_config(), producer.clone(), Arc::default());
    producer.unavailable_topic.store(true, Ordering::SeqCst);

    target.log_entry(json!({"event": "GetObject"}));

    assert_eq!(target.stats().total_messages, 1);
    assert_eq!(target.stats().failed_messages, 1);
    assert!(producer.messages.lock().is_empty());
}

#[test]
fn kafka_encodes_logger_and_audit_entries_and_rejects_other_input_types() {
    let audit_entry = audit::Entry {
        event: "GetObject".into(),
        request_id: "request-0123".into(),
        ..Default::default()
    };
    let log_entry = log::Entry {
        message: "user logged in".into(),
        ..Default::default()
    };
    let log_value = entry_to_value(&log_entry).unwrap();
    let audit_value = entry_to_value(&audit_entry).unwrap();

    assert_eq!(log_value["message"], "user logged in");
    assert_eq!(audit_value["event"], "GetObject");
    assert_eq!(audit_value["requestID"], "request-0123");
    assert_eq!(entry_to_value(&log_value).unwrap(), log_value);
    assert_eq!(
        entry_to_value(&"unstructured").unwrap_err().to_string(),
        "unexpected log entry structure"
    );
}
