use super::super::new_redis_target;
use super::{RedisArgs, RedisTarget};
use crate::internal::{event, store};
use crate::pkg::net::parse_host;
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
        target.save(record).unwrap_err(),
    ];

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
