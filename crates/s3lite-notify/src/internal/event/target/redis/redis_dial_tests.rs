use super::{RedisArgs, dial_redis, dial_redis_with, new_redis_target};
use s3lite_notify_adapters::redis::connect as connect_redis;
use super::super::test_transport::{Exchange, Script};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::pkg::net::parse_host;
use ::redis::Value;
use std::io;
use std::sync::Arc;

fn settings() -> RedisArgs {
    RedisArgs {
        enable: true,
        addr: parse_host("redis.example:6379").unwrap(),
        key: "events".into(),
        ..Default::default()
    }
}

#[test]
fn redis_dial_names_the_connection_after_the_configured_authentication() {
    for (user, password, auth) in [
        ("", "", vec![]),
        ("", "fixture", vec!["AUTH", "fixture"]),
        ("writer", "fixture", vec!["AUTH", "writer", "fixture"]),
    ] {
        let mut exchanges = Vec::new();
        if !auth.is_empty() {
            exchanges.push(Exchange::responds(&auth, Value::Okay));
        }
        exchanges.push(Exchange::responds(&["CLIENT", "SETNAME", "s3.lite"], Value::Okay));
        let broker = Script::expect(exchanges);
        let args = RedisArgs { user: user.into(), password: password.into(), ..settings() };

        dial_redis_with(&args, |address| {
            assert_eq!(address, "redis.example:6379");
            Ok(broker.connect())
        }).unwrap();
        broker.assert_finished();
    }
}

#[test]
fn redis_dial_propagates_an_authentication_connection_reset_before_setting_the_client_name() {
    let broker = Script::expect([Exchange::rejects(
        &["AUTH", "writer", "fixture"],
        io::Error::from(io::ErrorKind::ConnectionReset).into(),
    )]);
    let args = RedisArgs { user: "writer".into(), password: "fixture".into(), ..settings() };

    let error = dial_redis_with(&args, |_| Ok(broker.connect())).err().unwrap();

    assert!(error.is::<::redis::RedisError>());
    broker.assert_finished();
}

#[test]
fn redis_settings_require_a_storage_key_and_an_absolute_queue_directory() {
    assert!(RedisArgs::default().ensure_valid().is_ok());
    let mut args = settings();
    args.key.clear();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "empty key");
    args.key = "events".into();
    args.queue_dir = "queue/events".into();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "queueDir path should be absolute");
}

#[tokio::test]
async fn redis_creates_its_queue_and_validates_that_the_directory_can_be_opened() {
    let directory = QueueDirectory::new();
    let args = RedisArgs {
        queue_dir: directory.path().to_string_lossy().into_owned(),
        queue_limit: 8,
        ..settings()
    };
    args.ensure_valid().unwrap();
    let target = new_redis_target("archive", args.clone(), Arc::new(|_, _, _, _| {})).unwrap();
    assert!(directory.path().join("s3lite-redis-archive").is_dir());
    assert_eq!(target.store().unwrap().length(), 0);
    target.close().unwrap();

    let blocker = directory.path().join("settings.json");
    std::fs::write(&blocker, "{}").unwrap();
    let args = RedisArgs { queue_dir: blocker.to_string_lossy().into_owned(), ..args };
    let error = new_redis_target("archive", args, Arc::new(|_, _, _, _| {})).err().unwrap();
    assert!(error.to_string().contains("unable to initialize the queue store of Redis `archive`"));
}

#[test]
fn a_refused_redis_dial_reports_the_connection_failure_before_any_authentication() {
    let error = connect_redis("127.0.0.1:1").err().unwrap();

    assert!(error.is::<::redis::RedisError>(), "expected a redis connection error, got {error}");
}

#[test]
fn redis_dial_reports_a_server_that_refuses_the_configured_address() {
    let args = RedisArgs { addr: parse_host("127.0.0.1:1").unwrap(), ..settings() };

    let failure = dial_redis(&args).err().unwrap();

    assert!(crate::pkg::net::is_conn_refused_err(&failure), "unexpected dial failure: {failure}");
}

// A server that accepts the client and its password but refuses to name it: the dial is not usable, and the
// refusal of the server - not a lost connection - is what the caller learns.
#[test]
fn redis_dial_reports_a_server_that_refuses_the_client_name() {
    let broker = Script::expect([
        Exchange::responds(&["AUTH", "writer", "fixture"], Value::Okay),
        Exchange::rejects(&["CLIENT", "SETNAME", "s3.lite"], ::redis::RedisError::from(io::Error::from(io::ErrorKind::PermissionDenied))),
    ]);
    let args = RedisArgs { user: "writer".into(), password: "fixture".into(), ..settings() };

    let error = dial_redis_with(&args, |_| Ok(broker.connect())).err().unwrap();

    assert!(error.is::<::redis::RedisError>(), "the answer of the server reaches the caller: {error}");
    broker.assert_finished();
}
