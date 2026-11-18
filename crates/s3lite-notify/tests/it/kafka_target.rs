//! The Kafka target against an in-process broker (`s3lite_testkit::kafka_broker`): keyed publishing, the options of the
//! producer (SASL, TLS, compression), refusals, an unreachable broker, the persistent queue and its batches.
//!
//! Not verified against a real broker: SCRAM logins, partition leadership changes and broker restarts.
use crate::common::{clean, dead_addr, ev, wait_for, TempDir};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::{self, is_kafka_conn_err, KafkaArgs, KafkaArgsSASL, KafkaArgsTLS, KafkaTarget};
use s3lite_testkit::kafka_broker::{tls_server_config, BrokerSettings, FakeKafka};
use std::sync::Arc;

const SERVER_CERTIFICATE: &[u8] = include_bytes!("../fixtures/go_tls/valid.crt");
const SERVER_KEY: &[u8] = include_bytes!("../fixtures/go_tls/valid.key");

async fn broker_with(settings: BrokerSettings) -> FakeKafka {
    FakeKafka::start(BrokerSettings { topics: vec![("events".to_string(), 4)], ..settings }).await
}

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

fn args_for(address: &str) -> KafkaArgs {
    KafkaArgs { enable: true, brokers: vec![xnet::parse_host(address).unwrap()], topic: "events".to_string(), ..Default::default() }
}

fn target_for(address: &str, tweak: impl FnOnce(&mut KafkaArgs)) -> Arc<KafkaTarget> {
    let mut args = args_for(address);
    tweak(&mut args);
    target::new_kafka_target("1", args, quiet()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_event_is_produced_with_the_object_path_as_its_key() {
    let _e = clean();
    let broker = broker_with(BrokerSettings::default()).await;
    let target = target_for(&broker.address(), |_| {});
    assert_eq!(target.name(), "1:kafka");
    assert!(target.store().is_none());
    assert!(target.is_active().unwrap());
    target.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
    let message = broker.produced().remove(0);
    assert_eq!((message.topic.as_str(), message.key.as_deref()), ("events", Some(&b"photos/holiday pics/cat.png"[..])));
    let record: serde_json::Value = serde_json::from_slice(&message.value).unwrap();
    assert_eq!(record["Key"], "photos/holiday pics/cat.png");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_producer_options_reach_the_broker() {
    let _e = clean();
    let plain = broker_with(BrokerSettings { plain_login: Some(("events".to_string(), "s3cret".to_string())), ..Default::default() }).await;
    let sasl = KafkaArgsSASL { enable: true, user: "events".to_string(), password: "s3cret".to_string(), mechanism: "plain".to_string() };
    let target = target_for(&plain.address(), |args| {
        args.sasl = sasl;
        args.producer.compression = "gzip".to_string();
    });
    target.save(ev("b", "k")).unwrap();
    assert_eq!(plain.produced()[0].codec, 1);
    let secured = broker_with(BrokerSettings { tls: Some(tls_server_config(SERVER_CERTIFICATE, SERVER_KEY, false)), ..Default::default() }).await;
    let tls = KafkaArgsTLS { enable: true, skip_verify: true, ..Default::default() };
    target_for(&secured.address(), |args| args.tls = tls).save(ev("b", "k")).unwrap();
    assert_eq!(secured.produced().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_message_is_an_error_and_a_connection_failure_is_not_connected() {
    let _e = clean();
    let broker = broker_with(BrokerSettings { produce_error: 87, ..Default::default() }).await;
    let target = target_for(&broker.address(), |_| {});
    assert!(target.save(ev("b", "k")).is_err());
    let dead = target_for(&dead_addr(), |_| {});
    assert!(dead.is_active().is_err());
    assert!(dead.save(ev("b", "k")).is_err());
    assert!(dead.send(ev("b", "k")).is_err());
}

#[test]
fn the_texts_of_offline_produce_errors_are_recognised() {
    for text in ["LeaderNotAvailable", "Connection error: refused", "Retry exceeded deadline"] {
        assert!(is_kafka_conn_err(&anyhow::anyhow!("{text}")), "{text}");
    }
    assert!(!is_kafka_conn_err(&anyhow::anyhow!("MessageTooLarge")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_setting_is_validated_before_connecting() {
    let _e = clean();
    let broker = broker_with(BrokerSettings::default()).await;
    let bad = target_for(&broker.address(), |args| args.version = "3.6".to_string());
    assert!(bad.is_active().unwrap_err().to_string().contains("invalid version `3.6`"));
    let good = target_for(&broker.address(), |args| args.version = "3.6.1".to_string());
    assert!(good.is_active().unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_events_are_stored_and_replayed_to_the_broker() {
    let _e = clean();
    let broker = broker_with(BrokerSettings::default()).await;
    let directory = TempDir::new("kafka");
    let target = target_for(&broker.address(), |args| args.queue_dir = directory.path());
    assert!(target.store().is_some());
    target.save(ev("b", "queued")).unwrap();
    wait_for("the replay", || !broker.produced().is_empty());
    let missing = s3lite_logger::internal::store::Key { name: "gone".to_string(), extension: s3lite_bucket_rules::internal::event::STORE_EXTENSION.to_string(), item_count: 1, compress: false };
    target.send_from_store(missing).unwrap();
    let missing_batch = s3lite_logger::internal::store::Key { name: "gone".to_string(), extension: s3lite_bucket_rules::internal::event::STORE_EXTENSION.to_string(), item_count: 2, compress: false };
    target.send_from_store(missing_batch).unwrap();
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_of_queued_events_is_produced_together() {
    let _e = clean();
    let broker = broker_with(BrokerSettings::default()).await;
    let directory = TempDir::new("kafka-batch");
    let target = target_for(&broker.address(), |args| {
        args.queue_dir = directory.path();
        args.batch_size = 3;
        args.batch_commit_timeout = std::time::Duration::from_millis(200);
    });
    for name in ["one", "two", "three"] {
        target.save(ev("b", name)).unwrap();
    }
    wait_for("the batch", || broker.produced().len() == 3);
    target.close().unwrap();
}

#[test]
fn a_queue_directory_that_cannot_be_opened_is_an_error() {
    let _e = clean();
    let directory = TempDir::new("kafka-file");
    let blocker = directory.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let mut args = args_for("127.0.0.1:1");
    args.queue_dir = blocker.to_string_lossy().to_string();
    let error = target::new_kafka_target("2", args, quiet()).err().expect("the queue cannot be opened").to_string();
    assert!(error.starts_with("unable to initialize the queue store of Kafka `2`"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_key_with_a_broken_escape_is_an_error_of_the_save() {
    let _e = clean();
    let broker = broker_with(BrokerSettings::default()).await;
    let target = target_for(&broker.address(), |_| {});
    assert!(target.save(ev("b", "100%")).is_err());
    assert!(broker.produced().is_empty());
}
