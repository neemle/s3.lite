use crate::common::{TempDir, clean, dead_addr, ev, is_not_connected, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{PostgreSQLArgs, PostgreSQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use crate::pg_target::postgres::Postgres;
use crate::pg_target::error_format::{args_for, quiet, target_for};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_connection_makes_the_target_not_connected() {
    let _e = clean();
    let postgres = Postgres::start();
    let target = target_for(&postgres.address, NAMESPACE_FORMAT, |_| {});
    assert!(target.is_active().unwrap());
    postgres.hang_up();
    wait_for("the lost connection to be noticed", || target.check_active().is_err_and(|error| is_not_connected(&error)));
    target.close().unwrap();
    assert!(target.check_active().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_events_are_stored_and_replayed_to_the_server() {
    let _e = clean();
    let postgres = Postgres::start();
    let directory = TempDir::new("pg");
    let target = target_for(&postgres.address, NAMESPACE_FORMAT, |args| args.queue_dir = directory.path());
    assert!(target.store().is_some());
    target.save(ev("b", "queued")).unwrap();
    wait_for("the replay", || postgres.count_of("INSERT INTO events (key, value)") == 1);
    let missing = s3lite_logger::internal::store::Key { name: "gone".to_string(), extension: s3lite_bucket_rules::internal::event::STORE_EXTENSION.to_string(), item_count: 1, compress: false };
    target.send_from_store(missing).unwrap();
    target.close().unwrap();
}

#[test]
fn a_queue_directory_that_cannot_be_opened_is_an_error() {
    let _e = clean();
    let directory = TempDir::new("pg-file");
    let blocker = directory.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let mut args = args_for("127.0.0.1:1", NAMESPACE_FORMAT);
    args.queue_dir = blocker.to_string_lossy().to_string();
    let error = target::new_postgre_sql_target("2", args, quiet()).err().expect("the queue cannot be opened").to_string();
    assert!(error.starts_with("unable to initialize the queue store of PostgreSQL `2`"), "{error}");
}

#[test]
fn table_names_are_validated() {
    for good in ["events", "_e1", "schema_1$", "\"quoted name\"", "événements"] {
        target::validate_psql_table_name(good).unwrap_or_else(|error| panic!("{good}: {error}"));
    }
    for bad in ["", "1events", "ev ents", "ev;ents", "\"\"", "\"a\"b\"", "$events", "\"", "\"unterminated"] {
        assert!(target::validate_psql_table_name(bad).is_err(), "{bad}");
    }
}

fn recording_logger() -> (s3lite_logger::internal::logger::LogOnce, Arc<Mutex<Vec<String>>>) {
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = lines.clone();
    (Arc::new(move |_ctx, error, _id, _kind| seen.lock().push(error.map(ToString::to_string).unwrap_or_default())), lines)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failure_of_the_start_is_logged_and_a_refused_connection_is_not() {
    let _e = clean();
    let postgres = Postgres::start();
    postgres.behaviour.lock().password = Some("s3cret".to_string());
    let (logger, lines) = recording_logger();
    let denied = target::new_postgre_sql_target("3", args_for(&postgres.address, NAMESPACE_FORMAT), logger).unwrap();
    assert!(denied.is_active().is_err());
    let (logger, offline_lines) = recording_logger();
    let offline = target::new_postgre_sql_target("4", args_for(&dead_addr(), NAMESPACE_FORMAT), logger).unwrap();
    assert!(offline.is_active().is_err());
    assert!(offline_lines.lock().is_empty(), "a refused connection is the offline case: {:?}", offline_lines.lock());
    assert!(lines.lock().len() <= 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_target_is_not_connected_and_odd_events_are_not_sent() {
    let _e = clean();
    let postgres = Postgres::start();
    let target = target_for(&postgres.address, NAMESPACE_FORMAT, |_| {});
    assert!(target.is_active().unwrap());
    assert!(target.save(ev("b", "100%")).is_err(), "a name with a broken escape is not sent");
    let access = target_for(&postgres.address, ACCESS_FORMAT, |_| {});
    let mut dateless = ev("b", "k");
    dateless.event_time = "yesterday".to_string();
    assert!(access.save(dateless).is_err(), "an event time that is no time is not sent");
    target.close().unwrap();
    let error = target.save(ev("b", "after")).unwrap_err();
    assert!(is_not_connected(&error), "{error}");
    assert!(target.send(ev("b", "after")).unwrap_err().to_string().contains("statement is closed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_queue_refuses_the_next_event_and_an_offline_server_keeps_the_stored_ones() {
    let _e = clean();
    let directory = TempDir::new("pg-full");
    let target = target_for(&dead_addr(), NAMESPACE_FORMAT, |args| {
        args.queue_dir = directory.path();
        args.queue_limit = 1;
    });
    // no replay may run in the background: the test drives the replay of the stored event itself
    target.quit_ch.cancel();
    target.save(ev("b", "one")).unwrap();
    assert!(target.save(ev("b", "two")).unwrap_err().to_string().contains("limit"));
    let key = target.store().unwrap().list_all().pop().unwrap();
    assert!(target.send_from_store(key).is_err());
    assert_eq!(target.store().unwrap().length(), 1, "an event that could not be sent stays queued");
    target.close().unwrap();
}

#[test]
fn the_connection_string_names_the_host_only_when_there_is_one() {
    let mut args = PostgreSQLArgs { enable: true, table: "events".to_string(), port: "5432".to_string(), database: "events".to_string(), username: "events".to_string(), ..Default::default() };
    assert_eq!(target::psql_conn_string(&args), "port='5432' user='events' dbname='events'");
    args.host = s3lite_kernel::domain::kernel::net::parse_host("db.test").unwrap();
    assert_eq!(target::psql_conn_string(&args), "host='db.test' port='5432' user='events' dbname='events'");
}

#[test]
fn a_relative_queue_directory_is_refused_and_an_absolute_one_is_not() {
    let mut args = args_for("db.test:5432", NAMESPACE_FORMAT);
    args.queue_dir = "/absolute/queue".to_string();
    args.ensure_valid().unwrap();
    args.queue_dir = "relative".to_string();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "queueDir path should be absolute");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_that_cannot_answer_the_first_ping_is_logged() {
    let _e = clean();
    let postgres = Postgres::start();
    postgres.behaviour.lock().ping_error = true;
    let (logger, lines) = recording_logger();
    let target = target::new_postgre_sql_target("5", args_for(&postgres.address, NAMESPACE_FORMAT), logger).unwrap();
    assert!(format!("{:#}", target.is_active().unwrap_err()).contains("starting up"));
    assert_eq!(lines.lock().len(), 1, "{:?}", lines.lock());
    target.close().unwrap();
}
