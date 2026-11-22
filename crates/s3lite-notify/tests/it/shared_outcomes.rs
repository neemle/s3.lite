//! What every target shares: replaying a stored event, telling an offline service from a failing one, and the targets seen
//! through the `EventTarget` and queue-store target traits that the target list and the replay use.
use crate::common::{clean, dead_addr, ev};
use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{Event, TargetID};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logger::internal::store::{self, Key, Store, StoreError};
use s3lite_notify::internal::event::target::{self, deliver_stored, existing_only, is_conn_err, is_offline_error, log_unless_offline, not_connected_if_conn_err, not_connected_if_down, not_connected_if_refused};
use s3lite_notify::internal::event::EventTarget;
use std::io::{Error as IoError, ErrorKind};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn io_failure(kind: ErrorKind) -> anyhow::Error {
    IoError::from(kind).into()
}

#[test]
fn a_missing_item_is_nothing_and_any_other_failure_is_an_error() {
    assert_eq!(existing_only(Ok(7)).unwrap(), Some(7));
    assert_eq!(existing_only::<u8>(Err(io_failure(ErrorKind::NotFound))).unwrap(), None);
    assert_eq!(existing_only::<u8>(Err(anyhow!("disk on fire"))).unwrap_err().to_string(), "disk on fire");
}

/// A store with one entry that can be told to fail its read or its delete; it counts the deletions.
struct OneEntry {
    event: Mutex<Option<Event>>,
    read_error: Mutex<Option<ErrorKind>>,
    delete_error: Mutex<bool>,
    deleted: Mutex<usize>,
}

impl OneEntry {
    fn with(event: Option<Event>) -> OneEntry {
        OneEntry { event: Mutex::new(event), read_error: Mutex::new(None), delete_error: Mutex::new(false), deleted: Mutex::new(0) }
    }
}

impl Store<Event> for OneEntry {
    fn put(&self, _item: Event) -> Result<Key> {
        Err(anyhow!("not needed"))
    }
    fn put_multiple(&self, _items: Vec<Event>) -> Result<Key> {
        Err(anyhow!("not needed"))
    }
    fn get_value(&self, _key: &Key) -> Result<Event> {
        if let Some(kind) = *self.read_error.lock() {
            return Err(io_failure(kind));
        }
        self.event.lock().clone().ok_or_else(|| io_failure(ErrorKind::NotFound))
    }
    fn get_multiple(&self, _key: &Key) -> Result<Vec<Event>> {
        Err(anyhow!("not needed"))
    }
    fn get_raw(&self, _key: &Key) -> Result<Vec<u8>> {
        Err(anyhow!("not needed"))
    }
    fn length(&self) -> i32 {
        i32::from(self.event.lock().is_some())
    }
    fn list_all(&self) -> Vec<Key> {
        Vec::new()
    }
    fn delete_key(&self, _key: &Key) -> Result<()> {
        if *self.delete_error.lock() {
            return Err(anyhow!("cannot delete"));
        }
        *self.deleted.lock() += 1;
        *self.event.lock() = None;
        Ok(())
    }
    fn open(&self) -> Result<()> {
        Ok(())
    }
}

#[test]
fn a_stored_event_is_deleted_only_after_it_was_sent() {
    let key = Key::default();
    let sent: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let record = |event: Event| -> Result<()> {
        sent.lock().push(event.s3.object.key);
        Ok(())
    };
    let entry = OneEntry::with(Some(ev("b", "stored")));
    deliver_stored(&entry, &key, &record).unwrap();
    assert_eq!((sent.lock().clone(), *entry.deleted.lock()), (vec!["stored".to_string()], 1));
    deliver_stored(&entry, &key, &record).unwrap();
    assert_eq!((sent.lock().len(), *entry.deleted.lock()), (1, 1), "an entry that is gone is done: nothing sent, nothing deleted");

    let unreadable = OneEntry::with(Some(ev("b", "stored")));
    *unreadable.read_error.lock() = Some(ErrorKind::PermissionDenied);
    assert!(deliver_stored(&unreadable, &key, &record).is_err());
    assert_eq!((sent.lock().len(), unreadable.length()), (1, 1), "an entry that cannot be read is not sent and stays");

    let refused = OneEntry::with(Some(ev("b", "stored")));
    let failing = |_event: Event| -> Result<()> { Err(anyhow!("endpoint down")) };
    assert_eq!(deliver_stored(&refused, &key, &failing).unwrap_err().to_string(), "endpoint down");
    assert_eq!((*refused.deleted.lock(), refused.length()), (0, 1), "an event that could not be sent stays stored");

    let stuck = OneEntry::with(Some(ev("b", "stored")));
    *stuck.delete_error.lock() = true;
    assert_eq!(deliver_stored(&stuck, &key, &record).unwrap_err().to_string(), "cannot delete");
}

#[test]
fn failures_that_mean_the_service_is_not_there_are_told_apart() {
    let is_not_connected = |error: &anyhow::Error| matches!(error.downcast_ref::<StoreError>(), Some(StoreError::NotConnected));
    assert!(is_not_connected(&not_connected_if_down(io_failure(ErrorKind::ConnectionRefused))));
    assert_eq!(not_connected_if_down(anyhow!("403 Forbidden")).to_string(), "403 Forbidden");
    assert!(is_not_connected(&not_connected_if_refused(io_failure(ErrorKind::ConnectionRefused))));
    assert_eq!(not_connected_if_refused(io_failure(ErrorKind::PermissionDenied)).to_string(), IoError::from(ErrorKind::PermissionDenied).to_string());
    assert!(is_not_connected(&not_connected_if_conn_err(anyhow!("sql: database is closed"))));
    assert_eq!(not_connected_if_conn_err(anyhow!("syntax error")).to_string(), "syntax error");
}

#[test]
fn a_connection_error_of_a_database_is_recognised_by_its_text_or_its_kind() {
    for text in ["sql: database is closed", "sql: statement is closed", "invalid connection"] {
        assert!(is_conn_err(&anyhow!("{text}")), "{text}");
    }
    assert!(is_conn_err(&io_failure(ErrorKind::ConnectionRefused)));
    assert!(!is_conn_err(&anyhow!("syntax error")));
}

#[test]
fn only_a_failure_that_is_not_a_missing_service_is_logged_when_a_target_starts() {
    assert!(is_offline_error(&io_failure(ErrorKind::ConnectionRefused)));
    assert!(is_offline_error(&io_failure(ErrorKind::ConnectionReset)));
    assert!(!is_offline_error(&anyhow!("login refused")));
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = lines.clone();
    let logger: s3lite_logger::internal::logger::LogOnce = Arc::new(move |_ctx, error, id, _kind| seen.lock().push(format!("{id}: {}", error.map(ToString::to_string).unwrap_or_default())));
    let id = TargetID { id: "1".to_string(), name: "demo".to_string() };
    log_unless_offline(&logger, &id, &io_failure(ErrorKind::ConnectionRefused));
    log_unless_offline(&logger, &id, &io_failure(ErrorKind::ConnectionReset));
    assert!(lines.lock().is_empty());
    log_unless_offline(&logger, &id, &anyhow!("login refused"));
    assert_eq!(lines.lock().as_slice(), ["1:demo: login refused"]);
}

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

/// One target of every kind, each pointing at a service nobody listens at and none with a queue (a queue would start a replay
/// task per target, and the tasks block runtime threads while their targets try to connect).
fn targets_of_every_kind() -> Vec<(Arc<dyn EventTarget>, Arc<dyn store::Target>)> {
    let dead = dead_addr();
    let host = || xnet::parse_host(&dead).unwrap();
    let mut targets: Vec<(Arc<dyn EventTarget>, Arc<dyn store::Target>)> = Vec::new();
    macro_rules! push {
        ($target:expr) => {{
            let target = $target;
            targets.push((target.clone(), target));
        }};
    }
    push!(target::new_amqp_target("1", target::AMQPArgs { enable: true, url: format!("amqp://{dead}/"), ..Default::default() }, quiet()).unwrap());
    push!(target::new_elasticsearch_target("1", target::ElasticsearchArgs { enable: true, url: xnet::parse_url(&format!("http://{dead}")).unwrap(), index: "events".to_string(), ..Default::default() }, quiet()).unwrap());
    push!(target::new_kafka_target("1", target::KafkaArgs { enable: true, brokers: vec![host()], topic: "events".to_string(), ..Default::default() }, quiet()).unwrap());
    push!(target::new_mqtt_target("1", target::MQTTArgs { enable: true, broker: xnet::parse_url(&format!("tcp://{dead}")).unwrap(), topic: "events".to_string(), ..Default::default() }, quiet()).unwrap());
    push!(target::new_my_sql_target("1", target::MySQLArgs { enable: true, dsn: format!("u:p@tcp({dead})/events"), table: "events".to_string(), ..Default::default() }, quiet()).unwrap());
    push!(target::new_nats_target("1", target::NATSArgs { enable: true, address: host(), subject: "events".to_string(), ..Default::default() }, quiet()).unwrap());
    push!(target::new_nsq_target("1", target::NSQArgs { enable: true, nsqd_address: host(), topic: "events".to_string(), ..Default::default() }, quiet()).unwrap());
    let port = dead.rsplit(':').next().unwrap();
    push!(target::new_postgre_sql_target("1", target::PostgreSQLArgs { enable: true, connection_string: format!("host=127.0.0.1 port={port} user=u dbname=events"), table: "events".to_string(), ..Default::default() }, quiet()).unwrap());
    push!(target::new_redis_target("1", target::RedisArgs { enable: true, addr: host(), key: "events".to_string(), ..Default::default() }, quiet()).unwrap());
    let webhook = target::WebhookArgs { enable: true, endpoint: xnet::parse_httpurl(&format!("http://{dead}/hook")).unwrap(), ..Default::default() };
    push!(target::new_webhook_target(CancellationToken::new(), "1", webhook, quiet(), None).unwrap());
    targets
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_kind_of_target_is_driven_through_the_traits_of_the_target_list_and_the_replay() {
    let _e = clean();
    let key = Key { name: "queued".to_string(), extension: s3lite_bucket_rules::internal::event::STORE_EXTENSION.to_string(), item_count: 1, compress: false };
    for (target, replay) in targets_of_every_kind() {
        assert_eq!(target.id().id, "1");
        assert!(target.store().is_none(), "{}: no queue directory, no store", target.id());
        assert!(target.is_active().is_err(), "{}: nobody listens", target.id());
        assert!(target.save(ev("b", "k")).is_err(), "{}: a save without a queue reaches for the service", target.id());
        assert!(target.send_from_store(key.clone()).is_err(), "{}: the replay cannot reach the service", target.id());
        assert_eq!(replay.name(), target.id().string());
        assert!(replay.send_from_store(key.clone()).is_err());
        target.close().unwrap();
    }
}
