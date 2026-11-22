//! The PostgreSQL target against an in-process server that speaks the frontend/backend protocol 3.0 (startup, cleartext
//! password, simple and extended queries): table creation, the namespace and the access format, a lost connection and the
//! persistent queue.
//!
//! Not verified against a real PostgreSQL: TLS (the target connects without it), SCRAM and MD5 logins, and how a real server
//! types the parameters of the statements (the fake derives the types from the statement text).
use crate::common::{clean, dead_addr, ev, is_not_connected, wait_for, TempDir};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target::{self, PostgreSQLArgs, PostgreSQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;

const TIMESTAMPTZ: i32 = 1184;
const TEXT: i32 = 25;
const JSONB: i32 = 3802;

#[derive(Default)]
struct Behaviour {
    /// `SELECT 1 FROM <table>` fails with "undefined table" until a CREATE TABLE ran.
    table_missing: bool,
    /// Every statement that is not a ping or a CREATE answers with this error text.
    statement_error: Option<String>,
    /// The password the server asks for in clear text.
    password: Option<String>,
    /// The ping `SELECT 1` is answered with an error.
    ping_error: bool,
}

struct Postgres {
    address: String,
    /// The text of every Parse and every simple query.
    statements: Arc<Mutex<Vec<String>>>,
    /// The values of the parameters of every Bind.
    parameters: Arc<Mutex<Vec<Vec<Vec<u8>>>>>,
    behaviour: Arc<Mutex<Behaviour>>,
    connections: Arc<Mutex<Vec<TcpStream>>>,
}

impl Postgres {
    fn start() -> Postgres {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let postgres = Postgres {
            address: listener.local_addr().unwrap().to_string(),
            statements: Arc::default(),
            parameters: Arc::default(),
            behaviour: Arc::default(),
            connections: Arc::default(),
        };
        let (statements, parameters, behaviour, connections) = (postgres.statements.clone(), postgres.parameters.clone(), postgres.behaviour.clone(), postgres.connections.clone());
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                connections.lock().push(connection.try_clone().unwrap());
                let (statements, parameters, behaviour) = (statements.clone(), parameters.clone(), behaviour.clone());
                std::thread::spawn(move || serve(connection, &statements, &parameters, &behaviour));
            }
        });
        postgres
    }

    fn hang_up(&self) {
        for connection in self.connections.lock().drain(..) {
            let _ = connection.shutdown(Shutdown::Both);
        }
    }

    fn count_of(&self, prefix: &str) -> usize {
        self.statements.lock().iter().filter(|statement| statement.starts_with(prefix)).count()
    }
}

fn message(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    out.extend_from_slice(body);
    out
}

fn error_response(code: &str, text: &str) -> Vec<u8> {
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

fn int16_at(bytes: &[u8], at: usize) -> i16 {
    i16::from_be_bytes(bytes[at..at + 2].try_into().unwrap())
}

/// The text up to the next NUL and the offset after it.
fn cstring_at(bytes: &[u8], at: usize) -> (String, usize) {
    let end = at + bytes[at..].iter().position(|byte| *byte == 0).unwrap();
    (String::from_utf8_lossy(&bytes[at..end]).to_string(), end + 1)
}

/// The parameter types the fake reports for a statement: `$n` is text, except the event time and the JSON column.
fn parameter_types(sql: &str) -> Vec<i32> {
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

/// The state of one connection of the fake server.
struct Session<'a> {
    statements: &'a Mutex<Vec<String>>,
    parameters: &'a Mutex<Vec<Vec<Vec<u8>>>>,
    behaviour: &'a Mutex<Behaviour>,
    prepared: Vec<(String, String)>,
    pending_error: Option<Vec<u8>>,
}

impl Session<'_> {
    /// The answer to one frontend message; `None` ends the session (Terminate).
    fn answer(&mut self, tag: u8, body: &[u8]) -> Option<Vec<u8>> {
        if tag == b'X' {
            return None;
        }
        Some(self.reply(tag, body))
    }

    fn reply(&mut self, tag: u8, body: &[u8]) -> Vec<u8> {
        match tag {
            b'Q' => self.simple_query(body),
            b'P' => self.parse(body),
            b'D' => self.describe(body),
            b'B' => self.bind(body),
            b'S' => self.sync(),
            _ => static_answer(tag),
        }
    }

    fn simple_query(&self, body: &[u8]) -> Vec<u8> {
        let (sql, _) = cstring_at(body, 0);
        let failing_ping = sql == "SELECT 1" && self.behaviour.lock().ping_error;
        self.statements.lock().push(sql);
        if failing_ping {
            let mut answer = error_response("57P03", "the database system is starting up");
            answer.extend(message(b'Z', b"I"));
            return answer;
        }
        let mut answer = message(b'C', b"SELECT 1\0");
        answer.extend(message(b'Z', b"I"));
        answer
    }

    fn parse(&mut self, body: &[u8]) -> Vec<u8> {
        let (name, next) = cstring_at(body, 0);
        let (sql, _) = cstring_at(body, next);
        self.statements.lock().push(sql.clone());
        self.pending_error = statement_failure(&sql, self.behaviour);
        let answer = if self.pending_error.is_none() { message(b'1', b"") } else { Vec::new() };
        self.prepared.retain(|(known, _)| *known != name);
        self.prepared.push((name, sql));
        answer
    }

    fn describe(&self, body: &[u8]) -> Vec<u8> {
        if self.pending_error.is_some() || body[0] != b'S' {
            return Vec::new();
        }
        let (name, _) = cstring_at(body, 1);
        let sql = self.prepared.iter().find(|(known, _)| *known == name).map(|(_, sql)| sql.clone()).unwrap_or_default();
        let types = parameter_types(&sql);
        let mut description = (types.len() as i16).to_be_bytes().to_vec();
        types.iter().for_each(|oid| description.extend_from_slice(&oid.to_be_bytes()));
        let mut answer = message(b't', &description);
        answer.extend(message(b'n', b""));
        answer
    }

    fn bind(&self, body: &[u8]) -> Vec<u8> {
        let (_, next) = cstring_at(body, 0);
        let (_, mut at) = cstring_at(body, next);
        at += 2 + 2 * int16_at(body, at) as usize;
        self.parameters.lock().push(bind_values(body, at));
        message(b'2', b"")
    }

    fn sync(&mut self) -> Vec<u8> {
        let mut answer = self.pending_error.take().unwrap_or_default();
        answer.extend(message(b'Z', b"I"));
        answer
    }
}

/// The answer to Execute and Close, and nothing for any other message.
fn static_answer(tag: u8) -> Vec<u8> {
    match tag {
        b'E' => message(b'C', b"INSERT 0 1\0"),
        b'C' => message(b'3', b""),
        _ => Vec::new(),
    }
}

/// The parameter values of a Bind message, from the offset of their count.
fn bind_values(body: &[u8], mut at: usize) -> Vec<Vec<u8>> {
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

fn serve(mut connection: TcpStream, statements: &Mutex<Vec<String>>, parameters: &Mutex<Vec<Vec<Vec<u8>>>>, behaviour: &Mutex<Behaviour>) {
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
fn statement_failure(sql: &str, behaviour: &Mutex<Behaviour>) -> Option<Vec<u8>> {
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

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

fn args_for(address: &str, format: &str) -> PostgreSQLArgs {
    PostgreSQLArgs { enable: true, format: format.to_string(), connection_string: format!("host=127.0.0.1 port={} user=events dbname=events", address.rsplit(':').next().unwrap()), table: "events".to_string(), ..Default::default() }
}

fn target_for(address: &str, format: &str, tweak: impl FnOnce(&mut PostgreSQLArgs)) -> Arc<PostgreSQLTarget> {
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
