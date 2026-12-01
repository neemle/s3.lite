use super::super::super::mysql_transport::{Connection, MySqlConnection};
use super::super::{MySQLArgs, MySQLTarget};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::internal::{event, logger, store};
use crate::prelude::Result;
use mysql::Params;
use serde_json::json;
use s3lite_logger::internal::store::Store;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

const PROBE: &str = "SELECT 1 FROM events;";
const CREATE_ACCESS: &str = "CREATE TABLE events (event_time DATETIME NOT NULL, event_data JSON)\n                                    ROW_FORMAT = Dynamic;";
const UPSERT: &str = "INSERT INTO events (key_name, value) VALUES (?, ?) ON DUPLICATE KEY UPDATE value=VALUES(value);";
const DELETE: &str = "DELETE FROM events WHERE key_hash = SHA2(?, 256);";
const INSERT: &str = "INSERT INTO events (event_time, event_data) VALUES (?, ?);";

enum Call {
    Ping(Result<()>),
    Execute(&'static str, Params, Result<()>),
}

struct ScriptedPool(Mutex<VecDeque<Call>>);

impl ScriptedPool {
    fn expect(calls: impl IntoIterator<Item = Call>) -> Arc<Self> {
        Arc::new(Self(Mutex::new(calls.into_iter().collect())))
    }

    fn assert_finished(&self) {
        assert!(self.0.lock().unwrap().is_empty(), "MySQL statements remain pending");
    }
}

impl MySqlConnection for ScriptedPool {
    fn ping(&self) -> Result<()> {
        let Some(Call::Ping(result)) = self.0.lock().unwrap().pop_front() else {
            panic!("unexpected MySQL ping");
        };
        result
    }

    fn execute(&self, sql: &str, params: Params) -> Result<()> {
        let Some(Call::Execute(expected_sql, expected_params, result)) = self.0.lock().unwrap().pop_front() else {
            panic!("unexpected MySQL SQL {sql}");
        };
        assert_eq!(sql, expected_sql);
        assert_eq!(params, expected_params);
        result
    }
}

fn notification(name: event::Name) -> event::Event {
    let mut item = event::Event {
        event_name: name,
        event_time: "2026-12-01T12:00:07.123Z".into(),
        ..Default::default()
    };
    item.s3.bucket.name = "photos".into();
    item.s3.object.key = "winter%20photos/ice.jpg".into();
    item
}

fn settings(format: &str) -> MySQLArgs {
    MySQLArgs {
        enable: true,
        table: "events".into(),
        format: format.into(),
        dsn: "archive@tcp(mysql.example:3306)/events".into(),
        ..Default::default()
    }
}

fn target(
    args: MySQLArgs,
    client: Arc<ScriptedPool>,
    queue: Option<Arc<dyn store::Store<event::Event>>>,
) -> MySQLTarget {
    args.ensure_valid().unwrap();
    let max_open = if args.max_open_connections > 0 { args.max_open_connections as usize } else { 100 };
    let mut target = MySQLTarget::new("archive", args, Arc::new(|_, _, _, _| {}), queue);
    target.dial = Arc::new(move |options| {
        assert_eq!(options.get_pool_opts().constraints(), mysql::PoolConstraints::new(0, max_open).unwrap());
        assert_eq!(options.get_ip_or_hostname(), "mysql.example");
        assert_eq!(options.get_db_name(), Some("events"));
        Ok(client.clone() as Connection)
    });
    target
}

#[test]
fn mysql_namespace_delivery_keeps_one_row_per_decoded_object_key() {
    let added = notification(event::OBJECT_CREATED_PUT);
    let removed = notification(event::OBJECT_REMOVED_DELETE);
    let key = "photos/winter photos/ice.jpg";
    let records = serde_json::to_vec(&json!({"Records": [&added]})).unwrap();
    let client = ScriptedPool::expect([
        Call::Ping(Ok(())),
        Call::Execute(PROBE, Params::Empty, Ok(())),
        Call::Ping(Ok(())),
        Call::Ping(Ok(())),
        Call::Execute(UPSERT, (key, records).into(), Ok(())),
        Call::Ping(Ok(())),
        Call::Execute(DELETE, (key,).into(), Ok(())),
    ]);
    let args = MySQLArgs { max_open_connections: 12, ..settings("namespace") };
    let target = target(args, Arc::clone(&client), None);

    target.save(added).unwrap();
    target.save(removed).unwrap();
    target.close().unwrap();
    assert_eq!(target.check_active().unwrap_err().downcast_ref(), Some(&store::StoreError::NotConnected));
    client.assert_finished();
}

#[test]
fn mysql_access_replay_keeps_a_failed_insert_and_retries_with_the_event_timestamp() {
    let dir = QueueDirectory::new();
    let queue = store::new_queue_store::<event::Event>(&dir.path().to_string_lossy(), 8, event::STORE_EXTENSION);
    queue.open().unwrap();
    let item = notification(event::OBJECT_CREATED_PUT);
    let records = serde_json::to_vec(&json!({"Records": [&item]})).unwrap();
    let params: Params = ("2026-12-01 12:00:07.123000", records).into();
    let client = ScriptedPool::expect([
        Call::Ping(Ok(())),
        Call::Execute(PROBE, Params::Empty, Err(anyhow::anyhow!("table does not exist"))),
        Call::Execute(CREATE_ACCESS, Params::Empty, Ok(())),
        Call::Ping(Ok(())),
        Call::Ping(Ok(())),
        Call::Execute(INSERT, params.clone(), Err(anyhow::anyhow!("archive unavailable"))),
        Call::Ping(Ok(())),
        Call::Execute(INSERT, params, Ok(())),
        Call::Ping(Ok(())),
    ]);
    let target = target(settings("access"), Arc::clone(&client), Some(Arc::new(queue)));

    let erased = &target as &dyn store::Target;
    assert_eq!(erased.name(), "archive:mysql");
    target.save(item).unwrap();
    let queue = target.store().unwrap();
    let [key]: [_; 1] = queue.list_all().try_into().unwrap();
    assert_eq!(erased.send_from_store(key.clone()).unwrap_err().to_string(), "archive unavailable");
    assert_eq!(queue.length(), 1);
    erased.send_from_store(key.clone()).unwrap();
    assert_eq!(queue.length(), 0);
    erased.send_from_store(key).unwrap();
    client.assert_finished();
}

#[test]
fn mysql_retries_setup_after_the_first_pool_cannot_ping() {
    let failures = Arc::new(Mutex::new(Vec::new()));
    let logged = Arc::clone(&failures);
    let logger: logger::LogOnce = Arc::new(move |_, error, id, _| {
        logged.lock().unwrap().push((id.to_string(), error.unwrap().to_string()));
    });
    let failed = ScriptedPool::expect([Call::Ping(Err(anyhow::anyhow!("access denied")))]);
    let recovered = ScriptedPool::expect([
        Call::Ping(Ok(())),
        Call::Execute(PROBE, Params::Empty, Ok(())),
        Call::Ping(Ok(())),
        Call::Ping(Ok(())),
    ]);
    let pools = Mutex::new(VecDeque::from([failed.clone(), recovered.clone()]));
    let mut target = MySQLTarget::new("archive", settings("namespace"), logger, None);
    target.dial = Arc::new(move |_| Ok(pools.lock().unwrap().pop_front().unwrap() as Connection));

    assert_eq!(target.init().unwrap_err().to_string(), "access denied");
    assert_eq!(target.check_active().unwrap_err().downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(target.is_active().unwrap());
    assert_eq!(*failures.lock().unwrap(), [("archive:mysql".into(), "access denied".into())]);
    failed.assert_finished();
    recovered.assert_finished();
}

#[test]
fn mysql_access_events_require_a_timestamp_and_a_prepared_insert() {
    let target = target(settings("access"), ScriptedPool::expect([]), None);
    let mut item = notification(event::OBJECT_CREATED_PUT);
    item.event_time.clear();
    assert!(target.send(item).unwrap_err().is::<chrono::ParseError>());
    let error = target.send(notification(event::OBJECT_CREATED_PUT)).unwrap_err();
    assert_eq!(error.to_string(), "sql: statement is closed");
}
