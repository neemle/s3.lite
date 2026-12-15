use super::super::new_redis_target;
use super::super::test_transport::{Exchange, Script};
use super::{RedisArgs, RedisTarget};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::internal::{event, store};
use crate::pkg::net::parse_host;
use s3lite_logger::internal::store::Store;
use std::io;
use std::sync::Arc;

fn target(format: &str) -> Arc<RedisTarget> {
    let args = RedisArgs {
        enable: true,
        addr: parse_host("redis.example:6379").unwrap(),
        key: "objects".into(),
        format: format.into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    new_redis_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap()
}

fn record() -> event::Event {
    let mut record = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    record.s3.bucket.name = "archive".into();
    record.s3.object.key = "reports%2Fdaily+summary.json".into();
    record.event_time = "2026-06-01T00:00:00Z".into();
    record
}

#[test]
fn a_refused_redis_dial_is_reported_as_offline() {
    let mut target = target("");
    let pool = &mut Arc::get_mut(&mut target).unwrap().pool;
    Arc::get_mut(pool).unwrap().dial = Box::new(|| {
        let refused = io::Error::from(io::ErrorKind::ConnectionRefused);
        Err(::redis::RedisError::from(refused).into())
    });
    let record = record();

    let errors = [
        target.check_active().unwrap_err(),
        target.send(record.clone()).unwrap_err(),
    ];

    let saved = target.save(record).unwrap_err();
    assert!(crate::pkg::net::is_conn_refused_err(&saved), "the first connection reaches the caller as refused: {saved}");
    for error in errors {
        assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    }
}

fn arguments(command: &::redis::Cmd) -> Vec<&str> {
    command.args_iter().map(|argument| {
        let ::redis::Arg::Simple(bytes) = argument else { panic!("ordinary Redis argument") };
        std::str::from_utf8(bytes).unwrap()
    }).collect()
}

#[test]
fn redis_namespace_updates_and_deletes_use_the_same_decoded_object_field() {
    let target = target("Namespace");
    let mut object = record();
    let insert = target.event_command(object.clone()).unwrap();
    let insert = arguments(&insert);
    assert_eq!(&insert[..3], ["HSET", "objects", "archive/reports/daily summary.json"]);
    let payload: serde_json::Value = serde_json::from_str(insert[3]).unwrap();
    assert_eq!(payload["Records"].as_array().unwrap().len(), 1);

    object.event_name = event::OBJECT_REMOVED_DELETE;
    let delete = target.event_command(object).unwrap();
    assert_eq!(arguments(&delete), ["HDEL", "objects", "archive/reports/daily summary.json"]);
}

#[test]
fn redis_access_appends_events_with_their_recorded_time() {
    let log = target("Access").event_command(record()).unwrap();
    let log = arguments(&log);
    assert_eq!(&log[..2], ["RPUSH", "objects"]);
    let payload: serde_json::Value = serde_json::from_str(log[2]).unwrap();
    assert_eq!(payload[0]["EventTime"], "2026-06-01T00:00:00Z");
    assert_eq!(payload[0]["Event"].as_array().unwrap().len(), 1);
}

#[test]
fn redis_can_initialize_an_unused_key_and_deliver_a_namespace_event() {
    let record = record();
    let payload = serde_json::json!({"Records": [&record]});
    let script = Script::expect([
        Exchange::ping(),
        Exchange::responds(&["TYPE", "objects"], ::redis::Value::SimpleString("none".into())),
        Exchange::ping(),
        Exchange::ping(),
        Exchange::ping(),
        Exchange::ping(),
        Exchange::responds(&["HSET", "objects", "archive/reports/daily summary.json"], ::redis::Value::Int(1))
            .with_json(payload),
        Exchange::ping(),
        Exchange::ping(),
    ]);
    let mut target = target("namespace");
    let pool = &mut Arc::get_mut(&mut target).unwrap().pool;
    let broker = script.clone();
    let scripted = broker.clone();
    Arc::get_mut(pool).unwrap().dial = Box::new(move || Ok(scripted.connect()));

    target.save(record).unwrap();
    assert!(target.is_active().unwrap());
    target.close().unwrap();
    assert_eq!(target.check_active().unwrap_err().to_string(), "redigo: get on closed pool");
    script.assert_finished();
}

#[test]
fn redis_replay_keeps_the_file_after_a_failed_append_until_the_next_successful_send() {
    let directory = QueueDirectory::new();
    let queue = store::new_queue_store::<event::Event>(&directory.path().to_string_lossy(), 8, event::STORE_EXTENSION);
    queue.open().unwrap();
    let record = record();
    let payload = serde_json::json!([{"EventTime": &record.event_time, "Event": [&record]}]);
    let script = Script::expect([
        Exchange::ping(),
        Exchange::responds(&["TYPE", "objects"], ::redis::Value::SimpleString("list".into())),
        Exchange::ping(),
        Exchange::ping(),
        Exchange::ping(),
        Exchange::ping(),
        Exchange::rejects(&["RPUSH", "objects"], io::Error::from(io::ErrorKind::ConnectionReset).into())
            .with_json(payload.clone()),
        Exchange::ping(),
        Exchange::ping(),
        Exchange::responds(&["RPUSH", "objects"], ::redis::Value::Int(1)).with_json(payload),
        Exchange::ping(),
        Exchange::ping(),
    ]);
    let mut target = target("access");
    let target_mut = Arc::get_mut(&mut target).unwrap();
    target_mut.store = Some(Arc::new(queue));
    let broker = script.clone();
    Arc::get_mut(&mut target_mut.pool).unwrap().dial = Box::new(move || Ok(broker.connect()));

    let replay = target.as_ref() as &dyn store::Target;
    assert_eq!(replay.name(), "archive:redis");
    target.save(record).unwrap();
    let queue = target.store().unwrap();
    let [key]: [_; 1] = queue.list_all().try_into().unwrap();
    let error = replay.send_from_store(key.clone()).unwrap_err();
    assert!(error.is::<::redis::RedisError>());
    assert_eq!(queue.length(), 1);

    replay.send_from_store(key.clone()).unwrap();
    assert_eq!(queue.length(), 0);
    replay.send_from_store(key).unwrap();
    script.assert_finished();
}

#[test]
fn redis_logs_a_conflicting_existing_key_and_returns_it_as_an_initialization_error() {
    let script = Script::expect([
        Exchange::ping(),
        Exchange::responds(&["TYPE", "objects"], ::redis::Value::SimpleString("list".into())),
    ]);
    let mut target = target("namespace");
    let target_mut = Arc::get_mut(&mut target).unwrap();
    let broker = script.clone();
    Arc::get_mut(&mut target_mut.pool).unwrap().dial = Box::new(move || Ok(broker.connect()));
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = Arc::clone(&log);
    target_mut.logger_once = Arc::new(move |_, error, id, _| {
        seen.lock().unwrap().push((id.to_string(), error.unwrap().to_string()));
    });

    let message = "expected type hash does not match with available type list";
    assert_eq!(target.is_active().unwrap_err().to_string(), message);
    assert_eq!(*log.lock().unwrap(), [("archive:redis".into(), message.into())]);
    script.assert_finished();
}


#[test]
fn a_redis_server_that_refuses_the_first_ping_returns_the_refusal() {
    let mut target = target("");
    let refused = ::redis::RedisError::from(io::Error::from(io::ErrorKind::ConnectionRefused));
    let broker = Script::expect([Exchange::rejects(&["PING"], refused)]);
    let pool = &mut Arc::get_mut(&mut target).unwrap().pool;
    let scripted = broker.clone();
    Arc::get_mut(pool).unwrap().dial = Box::new(move || Ok(scripted.connect()));

    let failure = target.init().unwrap_err();

    assert!(crate::pkg::net::is_conn_refused_err(&failure), "the refusal itself reaches the caller: {failure}");
    broker.assert_finished();
}

// A server that answers the connection but refuses the health query: the target is not active, and the answer of
// the server reaches the caller instead of the offline error, because a refused query is not a lost connection.
#[test]
fn a_redis_server_that_answers_but_refuses_the_health_query_keeps_the_target_inactive() {
    let mut target = target("");
    let reset = ::redis::RedisError::from(io::Error::from(io::ErrorKind::ConnectionReset));
    let broker = Script::expect([Exchange::rejects(&["PING"], reset)]);
    let pool = &mut Arc::get_mut(&mut target).unwrap().pool;
    let scripted = broker.clone();
    Arc::get_mut(pool).unwrap().dial = Box::new(move || Ok(scripted.connect()));

    let error = target.check_active().unwrap_err();

    assert!(error.is::<::redis::RedisError>(), "the answer of the server is reported: {error}");
    assert!(error.to_string().contains("connection reset"), "{error}");
    broker.assert_finished();
}

// An idle connection that no longer answers the health check is dropped and the target dials a fresh one: the
// health check of the pool runs on the connection type the target really keeps, before the query of the target.
#[test]
fn a_redis_connection_that_fails_the_health_check_when_borrowed_is_replaced_by_a_fresh_dial() {
    let reset = ::redis::RedisError::from(io::Error::from(io::ErrorKind::ConnectionReset));
    let broker = Script::expect([
        Exchange::ping(),
        Exchange::rejects(&["PING"], reset),
        Exchange::ping(),
    ]);
    let mut target = target("");
    let pool = &mut Arc::get_mut(&mut target).unwrap().pool;
    let scripted = broker.clone();
    Arc::get_mut(pool).unwrap().dial = Box::new(move || Ok(scripted.connect()));

    target.check_active().unwrap();
    target.check_active().unwrap();

    assert_eq!(target.pool.idle.lock().unwrap().len(), 1, "the fresh connection is returned to the pool");
    broker.assert_finished();
}

#[test]
fn redis_refuses_an_unknown_journal_format_and_an_object_key_that_is_not_escaped() {
    let mut unknown = target("namespace");
    Arc::get_mut(&mut unknown).unwrap().args.format = "parquet".into();
    assert_eq!(unknown.event_command(record()).unwrap_err().to_string(), "unrecognized format");

    let broken = target("namespace");
    let mut object = record();
    object.s3.object.key = "daily%escape.csv".into();
    assert_eq!(broken.event_command(object).unwrap_err().to_string(), r#"invalid URL escape "%es""#);
}

#[test]
fn a_redis_send_never_reaches_the_server_when_the_event_key_is_broken() {
    let broker = Script::expect([]);
    let mut target = target("namespace");
    let pool = &mut Arc::get_mut(&mut target).unwrap().pool;
    let scripted = broker.clone();
    Arc::get_mut(pool).unwrap().dial = Box::new(move || Ok(scripted.connect()));
    let mut object = record();
    object.s3.object.key = "daily%escape.csv".into();

    let error = target.send(object).unwrap_err();

    assert_eq!(error.to_string(), r#"invalid URL escape "%es""#);
    broker.assert_finished();
}
