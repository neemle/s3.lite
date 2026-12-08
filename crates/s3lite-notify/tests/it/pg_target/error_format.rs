use crate::common::{clean, dead_addr, ev};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{PostgreSQLArgs, PostgreSQLTarget};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use crate::pg_target::constants::{JSONB, TEXT, TIMESTAMPTZ};
use crate::pg_target::behaviour::Behaviour;
use crate::pg_target::postgres::Postgres;
use crate::pg_target::session::Session;

pub(super) fn message(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    out.extend_from_slice(body);
    out
}

pub(super) fn error_response(code: &str, text: &str) -> Vec<u8> {
    let mut body = Vec::new();
    for (field, value) in [(b'S', "ERROR"), (b'C', code), (b'M', text)] {
        body.push(field);
        body.extend_from_slice(value.as_bytes());
        body.push(0);
    }
    body.push(0);
    message(b'E', &body)
}

fn int32_at(bytes: &[u8], at: usize) -> i32 {
    i32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

pub(super) fn int16_at(bytes: &[u8], at: usize) -> i16 {
    i16::from_be_bytes(bytes[at..at + 2].try_into().unwrap())
}

/// The text up to the next NUL and the offset after it.
pub(super) fn cstring_at(bytes: &[u8], at: usize) -> (String, usize) {
    let end = at + bytes[at..].iter().position(|byte| *byte == 0).unwrap();
    (String::from_utf8_lossy(&bytes[at..end]).to_string(), end + 1)
}

/// The parameter types the fake reports for a statement: `$n` is text, except the event time and the JSON column.
pub(super) fn parameter_types(sql: &str) -> Vec<i32> {
    let count = (1..=9).filter(|index| sql.contains(&format!("${index}"))).count();
    (1..=count)
        .map(|index| match index {
            1 if sql.contains("event_time") => TIMESTAMPTZ,
            2 if sql.contains("value") || sql.contains("event_data") => JSONB,
            _ => TEXT,
        })
        .collect()
}

fn read_exact_bytes(connection: &mut TcpStream, length: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0_u8; length];
    connection.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn startup(connection: &mut TcpStream, behaviour: &Mutex<Behaviour>) -> Option<()> {
    let length = int32_at(&read_exact_bytes(connection, 4)?, 0) as usize;
    read_exact_bytes(connection, length - 4)?;
    let password = behaviour.lock().password.clone();
    if let Some(password) = password {
        connection.write_all(&message(b'R', &3_i32.to_be_bytes())).ok()?;
        let tag = read_exact_bytes(connection, 1)?[0];
        let length = int32_at(&read_exact_bytes(connection, 4)?, 0) as usize;
        let body = read_exact_bytes(connection, length - 4)?;
        let given = String::from_utf8_lossy(&body[..body.len() - 1]).to_string();
        if tag != b'p' || given != password {
            connection.write_all(&error_response("28P01", "password authentication failed")).ok()?;
            return None;
        }
    }
    let mut greeting = message(b'R', &0_i32.to_be_bytes());
    greeting.extend(message(b'Z', b"I"));
    connection.write_all(&greeting).ok()
}

/// The answer to Execute and Close, and nothing for any other message.
pub(super) fn static_answer(tag: u8) -> Vec<u8> {
    match tag {
        b'E' => message(b'C', b"INSERT 0 1\0"),
        b'C' => message(b'3', b""),
        _ => Vec::new(),
    }
}

/// The parameter values of a Bind message, from the offset of their count.
pub(super) fn bind_values(body: &[u8], mut at: usize) -> Vec<Vec<u8>> {
    let count = int16_at(body, at) as usize;
    at += 2;
    let mut values = Vec::new();
    for _ in 0..count {
        let length = int32_at(body, at);
        at += 4;
        let value = if length < 0 { Vec::new() } else { body[at..at + length as usize].to_vec() };
        at += length.max(0) as usize;
        values.push(value);
    }
    values
}

/// One frontend message: its tag and its body.
fn read_message(connection: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let header = read_exact_bytes(connection, 5)?;
    let body = read_exact_bytes(connection, int32_at(&header, 1) as usize - 4)?;
    Some((header[0], body))
}

pub(super) fn serve(mut connection: TcpStream, statements: &Mutex<Vec<String>>, parameters: &Mutex<Vec<Vec<Vec<u8>>>>, behaviour: &Mutex<Behaviour>) {
    if startup(&mut connection, behaviour).is_none() {
        return;
    }
    let mut session = Session { statements, parameters, behaviour, prepared: Vec::new(), pending_error: None };
    while let Some((tag, body)) = read_message(&mut connection) {
        let Some(answer) = session.answer(tag, &body) else { return };
        if connection.write_all(&answer).is_err() {
            return;
        }
    }
}

/// The error a statement is answered with, when the behaviour asks for one.
pub(super) fn statement_failure(sql: &str, behaviour: &Mutex<Behaviour>) -> Option<Vec<u8>> {
    let mut behaviour = behaviour.lock();
    if sql.starts_with("SELECT 1 FROM") && behaviour.table_missing {
        return Some(error_response("42P01", "relation does not exist"));
    }
    if sql.starts_with("CREATE TABLE") {
        behaviour.table_missing = false;
        return None;
    }
    behaviour.statement_error.as_ref().filter(|_| sql.starts_with("INSERT") || sql.starts_with("DELETE")).map(|text| error_response("XX000", text))
}

pub(super) fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

pub(super) fn args_for(address: &str, format: &str) -> PostgreSQLArgs {
    PostgreSQLArgs { enable: true, format: format.to_string(), connection_string: format!("host=127.0.0.1 port={} user=events dbname=events sslmode=disable", address.rsplit(':').next().unwrap()), table: "events".to_string(), ..Default::default() }
}

pub(super) fn target_for(address: &str, format: &str, tweak: impl FnOnce(&mut PostgreSQLArgs)) -> Arc<PostgreSQLTarget> {
    let mut args = args_for(address, format);
    tweak(&mut args);
    target::new_postgre_sql_target("1", args, quiet()).unwrap()
}

fn timed(event: &mut s3lite_bucket_rules::internal::event::Event) {
    event.event_time = "2024-01-02T03:04:05.678Z".to_string();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_namespace_format_upserts_and_deletes_rows_by_object_key() {
    let _e = clean();
    let postgres = Postgres::start();
    let target = target_for(&postgres.address, NAMESPACE_FORMAT, |_| {});
    assert_eq!(target.name(), "1:postgresql");
    assert!(target.store().is_none());
    assert!(target.is_active().unwrap());
    target.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
    let mut removal = ev("photos", "old.png");
    removal.event_name = OBJECT_REMOVED_DELETE;
    target.save(removal).unwrap();
    assert_eq!(postgres.count_of("INSERT INTO events (key, value)"), 1);
    assert_eq!(postgres.count_of("DELETE FROM events"), 1);
    let parameters: Vec<Vec<Vec<u8>>> = postgres.parameters.lock().iter().filter(|values| !values.is_empty()).cloned().collect();
    assert_eq!(parameters[0][0], b"photos/holiday pics/cat.png");
    assert!(String::from_utf8_lossy(&parameters[0][1]).contains("\"Records\""));
    assert_eq!(parameters[1][0], b"photos/old.png");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_access_format_inserts_a_row_per_event() {
    let _e = clean();
    let postgres = Postgres::start();
    let target = target_for(&postgres.address, "Access", |_| {});
    let mut event = ev("photos", "a.png");
    timed(&mut event);
    target.save(event).unwrap();
    assert_eq!(postgres.count_of("INSERT INTO events (event_time, event_data)"), 1);
    let mut broken = ev("photos", "b.png");
    broken.event_time = "yesterday".to_string();
    assert!(target.save(broken).is_err());
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_table_is_created_in_the_layout_of_the_format() {
    let _e = clean();
    for (format, create) in [(NAMESPACE_FORMAT, "CREATE TABLE events (key VARCHAR"), (ACCESS_FORMAT, "CREATE TABLE events (event_time")] {
        let postgres = Postgres::start();
        postgres.behaviour.lock().table_missing = true;
        let target = target_for(&postgres.address, format, |_| {});
        assert!(target.is_active().unwrap());
        assert_eq!(postgres.count_of(create), 1, "{format}");
        target.close().unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_statement_is_an_error_of_the_save() {
    let _e = clean();
    let postgres = Postgres::start();
    let target = target_for(&postgres.address, NAMESPACE_FORMAT, |_| {});
    assert!(target.is_active().unwrap());
    postgres.behaviour.lock().statement_error = Some("disk full".to_string());
    let error = target.save(ev("b", "k")).unwrap_err();
    assert!(format!("{error:#}").contains("disk full") || error.to_string().contains("db error"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unknown_format_is_an_error() {
    let _e = clean();
    let postgres = Postgres::start();
    let target = target_for(&postgres.address, "bogus", |_| {});
    assert_eq!(target.is_active().unwrap_err().to_string(), "unrecognized format");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_password_is_answered_in_clear_text() {
    let _e = clean();
    let postgres = Postgres::start();
    postgres.behaviour.lock().password = Some("s3cret".to_string());
    let good = target_for(&postgres.address, NAMESPACE_FORMAT, |args| {
        args.connection_string = String::new();
        args.host = s3lite_kernel::domain::kernel::net::parse_host("127.0.0.1").unwrap();
        args.port = postgres.address.rsplit(':').next().unwrap().to_string();
        args.username = "events".to_string();
        args.password = "s3cret".to_string();
        args.database = "it's events".to_string();
        args.connection_string = format!("{} sslmode=disable", target::psql_conn_string(args));
    });
    assert!(good.is_active().unwrap());
    let bad = target_for(&postgres.address, NAMESPACE_FORMAT, |args| args.connection_string.push_str(" password=wrong"));
    assert!(bad.is_active().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_nobody_listens_at_is_an_error() {
    let _e = clean();
    let target = target_for(&dead_addr(), NAMESPACE_FORMAT, |_| {});
    assert!(target.is_active().is_err());
    assert!(target.save(ev("b", "k")).is_err());
    target.close().unwrap();
}
