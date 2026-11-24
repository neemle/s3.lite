//! The kafka sink against an in-process broker (`s3lite_testkit::kafka_broker`): delivery, failures, SASL, TLS and the
//! persistent queue.
//!
//! Not verified against a real broker: SCRAM logins, partition leadership changes and broker restarts.
use crate::it_tests::common::{clean, ctx, wait_for};
use s3lite_kernel::domain::kernel::net as xnet;
use crate::internal::logger::target::kafka;
use crate::internal::logger::LogSink;
use s3lite_testkit::kafka_broker::{tls_server_config, BrokerSettings, FakeKafka};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

const SERVER_CERTIFICATE: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt"));
const SERVER_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key"));

async fn broker_with(settings: BrokerSettings) -> FakeKafka {
    FakeKafka::start(BrokerSettings { topics: vec![("audit".to_string(), 2)], ..settings }).await
}

fn config_for(broker: &FakeKafka) -> kafka::Config {
    kafka::Config { enabled: true, brokers: vec![xnet::parse_host(broker.address()).unwrap()], topic: "audit".into(), queue_size: 10, ..Default::default() }
}

async fn stop(target: &Arc<kafka::Target>) {
    let target = target.clone();
    tokio::task::spawn_blocking(move || target.cancel()).await.unwrap();
}

fn produced_json(broker: &FakeKafka) -> Vec<serde_json::Value> {
    broker.produced().iter().map(|message| serde_json::from_slice(&message.value).unwrap()).collect()
}

fn queue_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("s3lite-logsink-kafka-{}-{}", std::process::id(), tag))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn entries_are_produced_to_the_topic_without_a_key() {
    let _e = clean();
    let broker = broker_with(BrokerSettings::default()).await;
    let target = kafka::new(config_for(&broker));
    target.initialize(&ctx()).await.unwrap();
    assert!(target.is_online(CancellationToken::new()));
    target.deliver_entry(CancellationToken::new(), json!({"n": 1})).unwrap();
    wait_for("the message", || !broker.produced().is_empty());
    assert_eq!(broker.produced()[0].topic, "audit");
    assert_eq!(broker.produced()[0].key, None);
    assert_eq!(produced_json(&broker), vec![json!({"n": 1})]);
    wait_for("the counters", || target.stats().total_messages == 1);
    assert_eq!(target.stats().failed_messages, 0);
    stop(&target).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_message_counts_as_failed_and_goes_to_the_log_once_callback() {
    let _e = clean();
    let broker = broker_with(BrokerSettings { produce_error: 87, ..Default::default() }).await;
    let reported = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let mut settings = config_for(&broker);
    let sink = reported.clone();
    settings.log_once = Some(Arc::new(move |_, error, id| sink.lock().push(format!("{id}: {error}"))));
    let target = kafka::new(settings);
    target.initialize(&ctx()).await.unwrap();
    target.deliver_entry(CancellationToken::new(), json!({"n": 1})).unwrap();
    wait_for("the failure", || target.stats().failed_messages == 1);
    assert!(!target.is_online(CancellationToken::new()));
    wait_for("the report", || !reported.lock().is_empty());
    assert!(reported.lock()[0].starts_with("audit: "), "{:?}", reported.lock());
    stop(&target).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_setting_is_checked_when_the_producer_connects() {
    let _e = clean();
    let broker = broker_with(BrokerSettings::default()).await;
    let mut settings = config_for(&broker);
    settings.version = "3.6".to_string();
    let error = kafka::new(settings.clone()).initialize(&ctx()).await.unwrap_err();
    assert!(error.to_string().contains("invalid version `3.6`"), "{error}");
    settings.version = "3.6.1".to_string();
    let target = kafka::new(settings);
    target.initialize(&ctx()).await.unwrap();
    stop(&target).await;
    let error = kafka::new(kafka::Config::default()).init().unwrap_err();
    assert!(error.to_string().contains("no broker address found"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disabled_target_does_nothing_on_initialization() {
    let _e = clean();
    let target = kafka::new(kafka::Config { enabled: false, ..Default::default() });
    target.initialize(&ctx()).await.unwrap();
    assert!(!target.is_online(CancellationToken::new()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plain_credentials_are_sent_and_checked() {
    let _e = clean();
    let broker = broker_with(BrokerSettings { plain_login: Some(("audit".to_string(), "s3cret".to_string())), ..Default::default() }).await;
    let mut settings = config_for(&broker);
    settings.sasl = kafka::ConfigSASL { enable: true, user: "audit".to_string(), password: "s3cret".to_string(), mechanism: "plain".to_string() };
    let target = kafka::new(settings.clone());
    target.initialize(&ctx()).await.unwrap();
    stop(&target).await;
    settings.sasl.password = "wrong".to_string();
    assert!(kafka::new(settings).initialize(&ctx()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tls_with_skipped_verification_reaches_a_tls_broker() {
    let _e = clean();
    let broker = broker_with(BrokerSettings { tls: Some(tls_server_config(SERVER_CERTIFICATE, SERVER_KEY, false)), ..Default::default() }).await;
    let mut settings = config_for(&broker);
    settings.tls = kafka::ConfigTLS { enable: true, skip_verify: true, ..Default::default() };
    let target = kafka::new(settings);
    target.initialize(&ctx()).await.unwrap();
    target.deliver_entry(CancellationToken::new(), json!({"n": 1})).unwrap();
    wait_for("the message", || !broker.produced().is_empty());
    stop(&target).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_entries_are_persisted_and_replayed_to_the_topic() {
    let _e = clean();
    let directory = queue_dir("replay");
    let broker = broker_with(BrokerSettings::default()).await;
    let mut settings = config_for(&broker);
    settings.queue_dir = directory.to_string_lossy().to_string();
    let target = kafka::new(settings);
    target.initialize(&ctx()).await.unwrap();
    target.deliver_entry(CancellationToken::new(), json!({"persisted": 1})).unwrap();
    wait_for("the replayed message", || !broker.produced().is_empty());
    assert_eq!(produced_json(&broker), vec![json!({"persisted": 1})]);
    let store_dir = directory.join("minio-kafka-audit");
    wait_for("the store to be emptied", || std::fs::read_dir(&store_dir).is_ok_and(|entries| entries.count() == 0));
    stop(&target).await;
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unusable_queue_directory_fails_the_initialization() {
    let _e = clean();
    let file = queue_dir("notadir");
    std::fs::write(&file, b"x").unwrap();
    let mut settings = config_for(&FakeKafka::start(BrokerSettings::default()).await);
    settings.queue_dir = file.to_string_lossy().to_string();
    let error = kafka::new(settings).initialize(&ctx()).await.unwrap_err();
    assert!(error.to_string().contains("unable to initialize the queue store of minio-kafka-audit webhook"), "{error}");
    let _ = std::fs::remove_file(&file);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_stored_entry_stays_in_the_store() {
    let _e = clean();
    let directory = queue_dir("refused");
    let broker = broker_with(BrokerSettings { produce_error: 87, ..Default::default() }).await;
    let mut settings = config_for(&broker);
    settings.queue_dir = directory.to_string_lossy().to_string();
    let target = kafka::new(settings);
    target.initialize(&ctx()).await.unwrap();
    target.deliver_entry(CancellationToken::new(), json!({"refused": 1})).unwrap();
    wait_for("the attempt", || target.stats().failed_messages >= 1);
    let store_dir = directory.join("minio-kafka-audit");
    assert_eq!(std::fs::read_dir(&store_dir).unwrap().count(), 1, "the refused entry stays");
    stop(&target).await;
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn log_entries_of_the_server_are_converted_to_json() {
    use s3lite_admin_types::logger::{audit, log};
    let _e = clean();
    let target = kafka::new(kafka::Config { queue_size: 5, ..Default::default() });
    let sink: Arc<dyn LogSink> = target.clone();
    sink.deliver_entry(&ctx(), &log::Entry::default()).unwrap();
    sink.deliver_entry(&ctx(), &audit::Entry::default()).unwrap();
    sink.deliver_entry(&ctx(), &json!({"raw": true})).unwrap();
    assert_eq!(target.stats().queue_length, 3);
    target.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_target_has_no_producer_and_no_logger_loop_to_start() {
    let _e = clean();
    let broker = broker_with(BrokerSettings::default()).await;
    let target = kafka::new(config_for(&broker));
    target.initialize(&ctx()).await.unwrap();
    stop(&target).await;
    let error = target.send(json!({"late": true})).unwrap_err();
    assert!(error.to_string().contains("the producer is not connected"), "{error}");
    let started = target.clone();
    tokio::task::spawn_blocking(move || started.start_kafka_logger()).await.unwrap();
    assert!(broker.produced().is_empty());
}

#[test]
fn a_full_buffer_is_no_error_for_a_cancelled_caller() {
    let _e = clean();
    let mut small = kafka::Config { queue_size: 1, ..Default::default() };
    small.enabled = true;
    let target = kafka::new(small);
    target.deliver_entry(CancellationToken::new(), json!(1)).unwrap();
    assert_eq!(target.deliver_entry(CancellationToken::new(), json!(2)).unwrap_err().to_string(), "log buffer full");
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    target.deliver_entry(cancelled, json!(3)).unwrap();
    assert_eq!(target.stats().failed_messages, 1);
    target.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_message_without_a_callback_is_counted_and_not_logged() {
    let _e = clean();
    let broker = broker_with(BrokerSettings { produce_error: 87, ..Default::default() }).await;
    let target = kafka::new(config_for(&broker));
    target.initialize(&ctx()).await.unwrap();
    target.deliver_entry(CancellationToken::new(), json!({"refused": 1})).unwrap();
    wait_for("the failure", || target.stats().failed_messages >= 1);
    stop(&target).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replay_that_is_refused_is_logged_through_the_callback_of_the_configuration() {
    let _e = clean();
    let directory = queue_dir("replay-log");
    let broker = broker_with(BrokerSettings { produce_error: 87, ..Default::default() }).await;
    let mut settings = config_for(&broker);
    settings.queue_dir = directory.to_string_lossy().to_string();
    let seen: Arc<parking_lot::Mutex<Vec<String>>> = Arc::default();
    let sink = seen.clone();
    settings.log_once = Some(Arc::new(move |_context, error, id| sink.lock().push(format!("{id}: {error}"))));
    let target = kafka::new(settings);
    target.initialize(&ctx()).await.unwrap();
    target.deliver_entry(CancellationToken::new(), json!({"refused": 1})).unwrap();
    wait_for("the replay to be logged", || seen.lock().iter().any(|line| line.contains("unable to send log entry to 'minio-kafka-audit'")));
    stop(&target).await;
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_log_sink_interface_forwards_to_the_kafka_target() {
    let _e = clean();
    let broker = broker_with(BrokerSettings::default()).await;
    let target = kafka::new(config_for(&broker));
    let sink: Arc<dyn LogSink> = target.clone();
    assert_eq!((sink.endpoint().as_str(), sink.stats().queue_length), ("kafka", 0));
    assert!(!sink.is_online(&ctx()));
    sink.initialize(&ctx()).await.unwrap();
    assert!(sink.is_online(&ctx()));
    assert!(sink.as_any().downcast_ref::<kafka::Target>().is_some());
    sink.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_before_the_initialization_connects_the_producer_first() {
    let _e = clean();
    let broker = broker_with(BrokerSettings::default()).await;
    let target = kafka::new(config_for(&broker));
    let sending = target.clone();
    tokio::task::spawn_blocking(move || sending.send(json!({"early": true}))).await.unwrap().unwrap();
    assert_eq!(produced_json(&broker), [json!({"early": true})]);
    assert!(target.is_online(CancellationToken::new()));
    stop(&target).await;
}
