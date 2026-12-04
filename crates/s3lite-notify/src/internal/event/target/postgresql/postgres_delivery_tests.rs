use s3lite_notify_adapters::postgres::{Connection, PostgresConnection};
use super::{PostgreSQLArgs, PostgreSQLTarget};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::internal::{event, logger, store};
use crate::prelude::Result;
use bytes::BytesMut;
use chrono::{DateTime, Utc};
use s3lite_logger::internal::store::Store;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tokio_postgres::types::{ToSql, Type};

const PROBE: &str = "SELECT 1 FROM events;";
const CREATE_NAMESPACE: &str = "CREATE TABLE events (key VARCHAR PRIMARY KEY, value JSONB);";
const UPDATE: &str = "INSERT INTO events (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value;";
const DELETE: &str = "DELETE FROM events WHERE key = $1;";
const INSERT: &str = "INSERT INTO events (event_time, event_data) VALUES ($1, $2);";

enum Parameter {
    Key(String),
    Time(DateTime<Utc>),
    Records(Value),
}

impl Parameter {
    fn check(&self, actual: &(dyn ToSql + Sync)) {
        let (kind, expected): (Type, &dyn ToSql) = match self {
            Self::Key(key) => (Type::VARCHAR, key),
            Self::Time(time) => (Type::TIMESTAMPTZ, time),
            Self::Records(records) => (Type::JSONB, records),
        };
        let mut expected_bytes = BytesMut::new();
        let mut actual_bytes = BytesMut::new();
        assert!(matches!(expected.to_sql_checked(&kind, &mut expected_bytes).unwrap(), tokio_postgres::types::IsNull::No));
        assert!(matches!(actual.to_sql_checked(&kind, &mut actual_bytes).unwrap(), tokio_postgres::types::IsNull::No));
        assert_eq!(actual_bytes, expected_bytes);
    }
}

enum Call {
    Ping(Result<()>),
    Execute(&'static str, Vec<Parameter>, Result<()>),
}

#[derive(Default)]
struct ScriptedConnection {
    calls: Mutex<VecDeque<Call>>,
    closed: std::sync::atomic::AtomicBool,
}

impl ScriptedConnection {
    fn expect(calls: impl IntoIterator<Item = Call>) -> Arc<Self> {
        Arc::new(Self { calls: Mutex::new(calls.into_iter().collect()), ..Default::default() })
    }

    fn assert_finished(&self) {
        assert!(self.calls.lock().unwrap().is_empty(), "PostgreSQL statements remain pending");
    }
}

impl PostgresConnection for ScriptedConnection {
    fn is_closed(&self) -> bool {
        self.closed.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn ping(&self) -> Result<()> {
        let Some(Call::Ping(result)) = self.calls.lock().unwrap().pop_front() else {
            panic!("unexpected PostgreSQL ping");
        };
        result
    }

    fn execute(&self, sql: &str, params: &[&(dyn ToSql + Sync)]) -> Result<()> {
        let Some(Call::Execute(expected_sql, expected_params, result)) = self.calls.lock().unwrap().pop_front() else {
            panic!("unexpected PostgreSQL SQL {sql}");
        };
        assert_eq!(sql, expected_sql);
        assert_eq!(params.len(), expected_params.len());
        for (actual, expected) in params.iter().zip(expected_params) {
            expected.check(*actual);
        }
        result
    }
}

fn notification(name: event::Name) -> event::Event {
    let mut notification = event::Event {
        event_name: name,
        event_time: "2026-12-01T12:00:07.123Z".into(),
        ..Default::default()
    };
    notification.s3.bucket.name = "photos".into();
    notification.s3.object.key = "winter%20photos/ice.jpg".into();
    notification
}

fn settings(format: &str) -> PostgreSQLArgs {
    PostgreSQLArgs {
        enable: true,
        table: "events".into(),
        format: format.into(),
        connection_string: "host=pg.example dbname=archive".into(),
        ..Default::default()
    }
}

fn target(format: &str, queue: Option<Arc<dyn store::Store<event::Event>>>, log: logger::LogOnce) -> PostgreSQLTarget {
    let args = settings(format);
    args.ensure_valid().unwrap();
    PostgreSQLTarget::new("archive", args.clone(), args.connection_string, log, queue)
}

#[test]
fn namespace_delivery_creates_a_missing_table_and_updates_or_removes_the_decoded_key() {
    let added = notification(event::OBJECT_CREATED_PUT);
    let removed = notification(event::OBJECT_REMOVED_DELETE);
    let key = "photos/winter photos/ice.jpg";
    let client = ScriptedConnection::expect([
        Call::Ping(Ok(())),
        Call::Execute(PROBE, vec![], Err(anyhow::anyhow!("relation does not exist"))),
        Call::Execute(CREATE_NAMESPACE, vec![], Ok(())),
        Call::Ping(Ok(())),
        Call::Ping(Ok(())),
        Call::Execute(UPDATE, vec![Parameter::Key(key.into()), Parameter::Records(json!({"Records": [&added]}))], Ok(())),
        Call::Ping(Ok(())),
        Call::Execute(DELETE, vec![Parameter::Key(key.into())], Ok(())),
    ]);
    let mut target = target("namespace", None, Arc::new(|_, _, _, _| {}));
    let connected = Arc::clone(&client);
    target.dial = Arc::new(move |dsn| {
        assert_eq!(dsn, "host=pg.example dbname=archive");
        Ok(connected.clone() as Connection)
    });

    target.save(added).unwrap();
    target.save(removed).unwrap();
    client.assert_finished();
    client.closed.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(target.is_active().unwrap_err().downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn access_replay_keeps_a_failed_insert_and_deletes_it_after_a_successful_retry() {
    let directory = QueueDirectory::new();
    let queue = store::new_queue_store::<event::Event>(&directory.path().to_string_lossy(), 8, event::STORE_EXTENSION);
    queue.open().unwrap();
    let item = notification(event::OBJECT_CREATED_PUT);
    let timestamp = "2026-12-01T12:00:07.123Z".parse::<DateTime<Utc>>().unwrap();
    let records = json!({"Records": [&item]});
    let client = ScriptedConnection::expect([
        Call::Ping(Ok(())),
        Call::Execute(PROBE, vec![], Ok(())),
        Call::Ping(Ok(())),
        Call::Ping(Ok(())),
        Call::Execute(INSERT, vec![Parameter::Time(timestamp), Parameter::Records(records.clone())], Err(anyhow::anyhow!("archive unavailable"))),
        Call::Ping(Ok(())),
        Call::Execute(INSERT, vec![Parameter::Time(timestamp), Parameter::Records(records)], Ok(())),
        Call::Ping(Ok(())),
    ]);
    let mut target = target("access", Some(Arc::new(queue)), Arc::new(|_, _, _, _| {}));
    let connected = Arc::clone(&client);
    target.dial = Arc::new(move |_| Ok(connected.clone() as Connection));

    let id = &target as &dyn store::Target;
    assert_eq!(id.name(), "archive:postgresql");
    target.save(item).unwrap();
    let queue = target.store().unwrap();
    let [key]: [_; 1] = queue.list_all().try_into().unwrap();
    assert_eq!(id.send_from_store(key.clone()).unwrap_err().to_string(), "archive unavailable");
    assert_eq!(queue.length(), 1);
    id.send_from_store(key.clone()).unwrap();
    assert_eq!(queue.length(), 0);
    id.send_from_store(key).unwrap();
    client.assert_finished();
}

#[test]
fn failed_postgres_setup_releases_the_connection_and_retry_can_prepare_the_table() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&log);
    let mut target = target("namespace", None, Arc::new(move |_, error, id, _| {
        captured.lock().unwrap().push((id.to_string(), error.unwrap().to_string()));
    }));
    let failed_ping = ScriptedConnection::expect([Call::Ping(Err(anyhow::anyhow!("no permission to ping")))]);
    let failed_create = ScriptedConnection::expect([
        Call::Ping(Ok(())),
        Call::Execute(PROBE, vec![], Err(anyhow::anyhow!("relation does not exist"))),
        Call::Execute(CREATE_NAMESPACE, vec![], Err(anyhow::anyhow!("no permission to create events"))),
    ]);
    let recovered = ScriptedConnection::expect([
        Call::Ping(Ok(())),
        Call::Execute(PROBE, vec![], Ok(())),
        Call::Ping(Ok(())),
        Call::Ping(Ok(())),
    ]);
    let connections = Mutex::new(VecDeque::from([failed_ping.clone(), failed_create.clone(), recovered.clone()]));
    target.dial = Arc::new(move |_| Ok(connections.lock().unwrap().pop_front().unwrap() as Connection));

    assert_eq!(target.init().unwrap_err().to_string(), "no permission to ping");
    assert_eq!(target.init().unwrap_err().to_string(), "no permission to create events");
    assert_eq!(target.check_active().unwrap_err().downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(target.is_active().unwrap());
    assert_eq!(*log.lock().unwrap(), [
        ("archive:postgresql".into(), "no permission to ping".into()),
        ("archive:postgresql".into(), "no permission to create events".into()),
    ]);
    failed_ping.assert_finished();
    failed_create.assert_finished();
    recovered.assert_finished();
}

#[test]
fn postgres_rejects_bad_access_timestamps_and_unprepared_statements() {
    let target = target("access", None, Arc::new(|_, _, _, _| {}));
    let mut item = notification(event::OBJECT_CREATED_PUT);
    item.event_time.clear();
    assert!(target.send(item).unwrap_err().is::<chrono::ParseError>());
    assert_eq!(
        target.send(notification(event::OBJECT_CREATED_PUT)).unwrap_err().to_string(),
        "sql: statement is closed",
    );
}
