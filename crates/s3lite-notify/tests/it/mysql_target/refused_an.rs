use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{TempDir, clean, dead_addr, ev, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{MySQLArgs, MySQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use crate::mysql_target::mysql::Mysql;
use crate::mysql_target::packet_answer::{args_for, quiet, target_for};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_table_is_created_in_the_layout_of_the_format() {
    let _e = clean();
    for (format, create) in [(NAMESPACE_FORMAT, "CREATE TABLE events (\n"), (ACCESS_FORMAT, "CREATE TABLE events (event_time")] {
        let mysql = Mysql::start();
        mysql.behaviour.lock().table_missing = true;
        let target = target_for(&mysql.address, format, |_| {});
        assert!(target.is_active().unwrap());
        assert_eq!(mysql.count_of(create.trim_end()), 1, "{format}");
        target.close().unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_statement_is_an_error_of_the_save() {
    let _e = clean();
    let mysql = Mysql::start();
    let target = target_for(&mysql.address, NAMESPACE_FORMAT, |_| {});
    assert!(target.is_active().unwrap());
    mysql.behaviour.lock().statement_error = Some("disk full".to_string());
    assert!(target.save(ev("b", "k")).unwrap_err().to_string().contains("disk full"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unknown_format_is_an_error() {
    let _e = clean();
    let mysql = Mysql::start();
    let target = target_for(&mysql.address, "bogus", |_| {});
    assert_eq!(target.is_active().unwrap_err().to_string(), "unrecognized format");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_login_and_a_server_nobody_listens_at_are_errors() {
    let _e = clean();
    let mysql = Mysql::start();
    mysql.behaviour.lock().refuse_login = true;
    assert!(target_for(&mysql.address, NAMESPACE_FORMAT, |_| {}).is_active().is_err());
    let dead = target_for(&dead_addr(), NAMESPACE_FORMAT, |_| {});
    assert!(dead.is_active().is_err());
    assert!(dead.save(ev("b", "k")).is_err());
    dead.close().unwrap();
    assert!(dead.check_active().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dropped_connection_is_replaced_and_a_server_that_refuses_logins_is_an_error() {
    let _e = clean();
    let mysql = Mysql::start();
    let target = target_for(&mysql.address, NAMESPACE_FORMAT, |_| {});
    assert!(target.is_active().unwrap());
    mysql.hang_up();
    target.check_active().unwrap();
    mysql.hang_up();
    mysql.behaviour.lock().refuse_login = true;
    wait_for("the refusal to be noticed", || target.check_active().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dsn_is_built_from_the_fields_when_there_is_none() {
    let _e = clean();
    let mysql = Mysql::start();
    let (host, port) = mysql.address.rsplit_once(':').unwrap();
    let target = target_for(&mysql.address, NAMESPACE_FORMAT, |args| {
        args.dsn = String::new();
        args.host = xnet::parse_url(host).unwrap();
        args.port = port.to_string();
        args.user = "events".to_string();
        args.password = "s3cret".to_string();
        args.database = "events".to_string();
    });
    assert!(target.is_active().unwrap());
    let anonymous = target_for(&mysql.address, NAMESPACE_FORMAT, |args| {
        args.dsn = String::new();
        args.host = xnet::parse_url(host).unwrap();
        args.port = port.to_string();
    });
    assert!(anonymous.is_active().unwrap());
    assert_eq!(mysql.users.lock().len(), 2);
}

#[test]
fn a_dsn_is_parsed_into_connection_options() {
    let options = target::mysql_parse_dsn("user:pw@tcp(db.test:3307)/events?tls=false").unwrap();
    assert_eq!((options.get_ip_or_hostname().to_string(), options.get_tcp_port(), options.get_user(), options.get_db_name()), ("db.test".to_string(), 3307, Some("user"), Some("events")));
    let bare = target::mysql_parse_dsn("/").unwrap();
    assert_eq!((bare.get_ip_or_hostname().to_string(), bare.get_tcp_port(), bare.get_db_name()), ("127.0.0.1".to_string(), 3306, None));
    let named_host = target::mysql_parse_dsn("user@tcp(db.test)/events").unwrap();
    assert_eq!((named_host.get_ip_or_hostname().to_string(), named_host.get_tcp_port()), ("db.test".to_string(), 3306));
    let bad_port = target::mysql_parse_dsn("tcp(db.test:port)/events").unwrap();
    assert_eq!(bad_port.get_tcp_port(), 3306);
    assert!(target::mysql_parse_dsn("no slash").is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_events_are_stored_and_replayed_to_the_server() {
    let _e = clean();
    let mysql = Mysql::start();
    let directory = TempDir::new("mysql");
    let target = target_for(&mysql.address, NAMESPACE_FORMAT, |args| args.queue_dir = directory.path());
    assert!(target.store().is_some());
    target.save(ev("b", "queued")).unwrap();
    wait_for("the replay", || mysql.count_of("INSERT INTO events (key_name, value)") == 1);
    let missing = s3lite_logger::internal::store::Key { name: "gone".to_string(), extension: s3lite_bucket_rules::internal::event::STORE_EXTENSION.to_string(), item_count: 1, compress: false };
    target.send_from_store(missing).unwrap();
    target.close().unwrap();
}

#[test]
fn a_queue_directory_that_cannot_be_opened_is_an_error() {
    let _e = clean();
    let directory = TempDir::new("mysql-file");
    let blocker = directory.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let mut args = args_for("127.0.0.1:1", NAMESPACE_FORMAT);
    args.queue_dir = blocker.to_string_lossy().to_string();
    let error = target::new_my_sql_target("2", args, quiet()).err().expect("the queue cannot be opened").to_string();
    assert!(error.starts_with("unable to initialize the queue store of MySQL `2`"), "{error}");
}

fn recording_logger() -> (s3lite_logger::internal::logger::LogOnce, Arc<Mutex<Vec<String>>>) {
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = lines.clone();
    (Arc::new(move |_ctx, error, _id, _kind| seen.lock().push(error.map(ToString::to_string).unwrap_or_default())), lines)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dsn_that_is_not_one_and_a_refused_login_are_logged_and_a_refused_connection_is_not() {
    let _e = clean();
    let (logger, lines) = recording_logger();
    let mut broken = args_for("127.0.0.1:1", NAMESPACE_FORMAT);
    broken.dsn = "no slash".to_string();
    let target = target::new_my_sql_target("3", broken, logger).unwrap();
    assert!(target.is_active().is_err());
    assert_eq!(lines.lock().len(), 1, "{:?}", lines.lock());
    let (logger, lines) = recording_logger();
    let offline = target::new_my_sql_target("4", args_for(&dead_addr(), NAMESPACE_FORMAT), logger).unwrap();
    assert!(offline.is_active().is_err());
    assert!(lines.lock().is_empty(), "a refused connection is the offline case: {:?}", lines.lock());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_target_is_not_connected_and_odd_events_are_not_sent() {
    let _e = clean();
    let mysql = Mysql::start();
    let target = target_for(&mysql.address, NAMESPACE_FORMAT, |_| {});
    assert!(target.is_active().unwrap());
    assert!(target.save(ev("b", "100%")).is_err(), "a name with a broken escape is not sent");
    let access = target_for(&mysql.address, ACCESS_FORMAT, |_| {});
    let mut dateless = ev("b", "k");
    dateless.event_time = "yesterday".to_string();
    assert!(access.save(dateless).is_err(), "an event time that is no time is not sent");
    target.close().unwrap();
    let error = target.save(ev("b", "after")).unwrap_err();
    assert!(crate::common::is_not_connected(&error), "{error}");
    assert!(target.send(ev("b", "after")).unwrap_err().to_string().contains("statement is closed"));
}

#[test]
fn the_dsn_is_made_of_the_fields_in_every_shape() {
    for (user, password) in [("events", ""), ("", "s3cret")] {
        let mut args = args_for("127.0.0.1:1", NAMESPACE_FORMAT);
        args.dsn = String::new();
        args.host = xnet::parse_url("db.test").unwrap();
        args.port = "3306".to_string();
        args.user = user.to_string();
        args.password = password.to_string();
        let target = target::new_my_sql_target("5", args, quiet()).unwrap();
        let expected = if password.is_empty() { "events@tcp(db.test:3306)/" } else { ":s3cret@tcp(db.test:3306)/" };
        assert_eq!(target.args.dsn, expected);
    }
}

#[test]
fn a_dsn_with_brackets_in_the_wrong_order_has_the_default_address() {
    let options = target::mysql_parse_dsn(")tcp(/events").unwrap();
    assert_eq!((options.get_ip_or_hostname().to_string(), options.get_tcp_port()), ("127.0.0.1".to_string(), 3306));
}

#[test]
fn a_relative_queue_directory_is_refused_and_an_absolute_one_is_not() {
    let mut args = args_for("db.test:3306", NAMESPACE_FORMAT);
    args.queue_dir = "/absolute/queue".to_string();
    args.ensure_valid().unwrap();
    args.queue_dir = "relative".to_string();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "queueDir path should be absolute");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_queue_refuses_the_next_event_and_an_offline_server_keeps_the_stored_ones() {
    let _e = clean();
    let directory = TempDir::new("mysql-full");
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
