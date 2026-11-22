//! The MySQL target against an in-process server that speaks the client/server protocol by hand (handshake v10, OK and
//! error packets, text result sets for the settings queries, prepared statements): table creation, the namespace and the
//! access format, the DSN forms, a refused login, a lost connection and the persistent queue.
//!
//! Not verified against a real MySQL: authentication plugins (the fake accepts any scramble), TLS, the SQL itself and
//! how a real server types the parameters.
use crate::common::{clean, dead_addr, ev, wait_for, TempDir};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::{self, MySQLArgs, MySQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;

#[derive(Default)]
struct Behaviour {
    /// `SELECT 1 FROM <table>` fails with "table does not exist" until a CREATE TABLE ran.
    table_missing: bool,
    /// Executing an INSERT or DELETE fails with this text.
    statement_error: Option<String>,
    /// The login is refused.
    refuse_login: bool,
}

struct Mysql {
    address: String,
    /// The text of every prepared statement and every query.
    statements: Arc<Mutex<Vec<String>>>,
    /// The string parameters of every execution.
    parameters: Arc<Mutex<Vec<Vec<Vec<u8>>>>>,
    /// The user name of every login.
    users: Arc<Mutex<Vec<String>>>,
    behaviour: Arc<Mutex<Behaviour>>,
    connections: Arc<Mutex<Vec<TcpStream>>>,
}

impl Mysql {
    fn start() -> Mysql {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mysql = Mysql {
            address: listener.local_addr().unwrap().to_string(),
            statements: Arc::default(),
            parameters: Arc::default(),
            users: Arc::default(),
            behaviour: Arc::default(),
            connections: Arc::default(),
        };
        let shared = (mysql.statements.clone(), mysql.parameters.clone(), mysql.users.clone(), mysql.behaviour.clone(), mysql.connections.clone());
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                shared.4.lock().push(connection.try_clone().unwrap());
                let (statements, parameters, users, behaviour) = (shared.0.clone(), shared.1.clone(), shared.2.clone(), shared.3.clone());
                std::thread::spawn(move || serve(connection, &statements, &parameters, &users, &behaviour));
            }
        });
        mysql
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

fn packet(sequence: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = (payload.len() as u32).to_le_bytes()[..3].to_vec();
    out.push(sequence);
    out.extend_from_slice(payload);
    out
}

fn read_packet(connection: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut header = [0_u8; 4];
    connection.read_exact(&mut header).ok()?;
    let mut payload = vec![0_u8; u32::from_le_bytes([header[0], header[1], header[2], 0]) as usize];
    connection.read_exact(&mut payload).ok()?;
    Some((header[3], payload))
}

fn ok_packet() -> Vec<u8> {
    vec![0x00, 0, 0, 0x02, 0, 0, 0]
}

fn eof_packet() -> Vec<u8> {
    vec![0xfe, 0, 0, 0x02, 0]
}

fn error_packet(code: u16, text: &str) -> Vec<u8> {
    let mut out = vec![0xff];
    out.extend_from_slice(&code.to_le_bytes());
    out.extend_from_slice(b"#HY000");
    out.extend_from_slice(text.as_bytes());
    out
}

fn lenenc_string(text: &str) -> Vec<u8> {
    let mut out = vec![text.len() as u8];
    out.extend_from_slice(text.as_bytes());
    out
}

fn column_definition(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for part in ["def", "", "", "", name, ""] {
        out.extend(lenenc_string(part));
    }
    out.push(0x0c);
    out.extend_from_slice(&45_u16.to_le_bytes());
    out.extend_from_slice(&255_u32.to_le_bytes());
    out.push(0xfd);
    out.extend_from_slice(&[0, 0, 0, 0, 0]);
    out
}

fn greeting() -> Vec<u8> {
    let mut out = vec![10];
    out.extend_from_slice(b"8.0.30-fake\0");
    out.extend_from_slice(&1_u32.to_le_bytes());
    out.extend_from_slice(b"abcdefgh\0");
    out.extend_from_slice(&0xa20d_u16.to_le_bytes());
    out.push(45);
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&0x0008_u16.to_le_bytes());
    out.push(21);
    out.extend_from_slice(&[0; 10]);
    out.extend_from_slice(b"ijklmnopqrst\0");
    out.extend_from_slice(b"mysql_native_password\0");
    out
}

/// The user name in a handshake response: after the capabilities, the packet size, the charset and 23 reserved bytes.
fn user_of(response: &[u8]) -> String {
    let rest = &response[32..];
    String::from_utf8_lossy(&rest[..rest.iter().position(|byte| *byte == 0).unwrap()]).to_string()
}

fn read_lenenc_string(bytes: &[u8], at: usize) -> (Vec<u8>, usize) {
    let (length, start) = match bytes[at] {
        0xfc => (u16::from_le_bytes([bytes[at + 1], bytes[at + 2]]) as usize, at + 3),
        first => (first as usize, at + 1),
    };
    (bytes[start..start + length].to_vec(), start + length)
}

/// The string parameters of a COM_STMT_EXECUTE for a statement with `count` parameters.
fn execute_parameters(payload: &[u8], count: usize) -> Vec<Vec<u8>> {
    if count == 0 {
        return Vec::new();
    }
    let bitmap = count.div_ceil(8);
    let mut at = 1 + 4 + 1 + 4 + bitmap + 1 + 2 * count;
    let mut values = Vec::new();
    for _ in 0..count {
        let (value, next) = read_lenenc_string(payload, at);
        values.push(value);
        at = next;
    }
    values
}

/// What the fake server does after one command packet.
enum Reply {
    Quit,
    Skip,
    Send(Vec<u8>),
}

fn answer_query(payload: &[u8], statements: &Mutex<Vec<String>>) -> Vec<u8> {
    let mut answer = Vec::new();
    let sql = String::from_utf8_lossy(&payload[1..]).to_string();
    statements.lock().push(sql);
    for (sequence, part) in [column_definition("v"), eof_packet(), lenenc_string("67108864"), eof_packet()].iter().enumerate() {
        answer.extend(packet(sequence as u8 + 2, part));
    }
    answer.splice(0..0, packet(1, &[1]));
    answer
}

/// The answer of a successful COM_STMT_PREPARE: the statement head, then the parameter definitions.
fn prepare_success(count: usize, statement_id: usize) -> Vec<u8> {
    let mut answer = Vec::new();
    let mut head = vec![0x00];
    head.extend_from_slice(&(statement_id as u32).to_le_bytes());
    head.extend_from_slice(&0_u16.to_le_bytes());
    head.extend_from_slice(&(count as u16).to_le_bytes());
    head.extend_from_slice(&[0, 0, 0]);
    answer.extend(packet(1, &head));
    for index in 0..count {
        answer.extend(packet(index as u8 + 2, &column_definition("?")));
    }
    if count > 0 {
        answer.extend(packet(count as u8 + 2, &eof_packet()));
    }
    answer
}

fn answer_prepare(payload: &[u8], statements: &Mutex<Vec<String>>, behaviour: &Mutex<Behaviour>, prepared: &mut Vec<usize>) -> Vec<u8> {
    let sql = String::from_utf8_lossy(&payload[1..]).to_string();
    statements.lock().push(sql.clone());
    let count = sql.matches('?').count();
    if sql.starts_with("SELECT 1 FROM") && behaviour.lock().table_missing {
        return packet(1, &error_packet(1146, "Table doesn't exist"));
    }
    prepared.push(count);
    let answer = prepare_success(count, prepared.len());
    if sql.starts_with("CREATE TABLE") {
        behaviour.lock().table_missing = false;
    }
    answer
}

fn answer_execute(payload: &[u8], parameters: &Mutex<Vec<Vec<Vec<u8>>>>, behaviour: &Mutex<Behaviour>, prepared: &[usize]) -> Vec<u8> {
    let statement = u32::from_le_bytes(payload[1..5].try_into().unwrap()) as usize;
    let count = prepared.get(statement - 1).copied().unwrap_or(0);
    parameters.lock().push(execute_parameters(payload, count));
    let refusal = behaviour.lock().statement_error.clone();
    let failing = count > 0 && refusal.is_some();
    packet(1, &if failing { error_packet(1105, &refusal.unwrap_or_default()) } else { ok_packet() })
}

fn reply_to(payload: &[u8], statements: &Mutex<Vec<String>>, parameters: &Mutex<Vec<Vec<Vec<u8>>>>, behaviour: &Mutex<Behaviour>, prepared: &mut Vec<usize>) -> Reply {
    match payload[0] {
        0x01 => Reply::Quit,
        0x03 => Reply::Send(answer_query(payload, statements)),
        0x16 => Reply::Send(answer_prepare(payload, statements, behaviour, prepared)),
        0x17 => Reply::Send(answer_execute(payload, parameters, behaviour, prepared)),
        0x19 => Reply::Skip,
        _ => Reply::Send(packet(1, &ok_packet())),
    }
}

/// The greeting, the handshake response and the login verdict; `false` when the connection broke on the way.
fn handshake(connection: &mut TcpStream, users: &Mutex<Vec<String>>, behaviour: &Mutex<Behaviour>) -> bool {
    if connection.write_all(&packet(0, &greeting())).is_err() {
        return false;
    }
    let Some((_, response)) = read_packet(connection) else { return false };
    users.lock().push(user_of(&response));
    let login = if behaviour.lock().refuse_login { error_packet(1045, "Access denied") } else { ok_packet() };
    connection.write_all(&packet(2, &login)).is_ok()
}

fn serve(mut connection: TcpStream, statements: &Mutex<Vec<String>>, parameters: &Mutex<Vec<Vec<Vec<u8>>>>, users: &Mutex<Vec<String>>, behaviour: &Mutex<Behaviour>) {
    if !handshake(&mut connection, users, behaviour) {
        return;
    }
    let mut prepared: Vec<usize> = Vec::new();
    while let Some((_, payload)) = read_packet(&mut connection) {
        let answer = match reply_to(&payload, statements, parameters, behaviour, &mut prepared) {
            Reply::Quit => return,
            Reply::Skip => continue,
            Reply::Send(answer) => answer,
        };
        if connection.write_all(&answer).is_err() {
            return;
        }
    }
}

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

fn args_for(address: &str, format: &str) -> MySQLArgs {
    MySQLArgs { enable: true, format: format.to_string(), dsn: format!("events:s3cret@tcp({address})/events"), table: "events".to_string(), ..Default::default() }
}

fn target_for(address: &str, format: &str, tweak: impl FnOnce(&mut MySQLArgs)) -> Arc<MySQLTarget> {
    let mut args = args_for(address, format);
    tweak(&mut args);
    target::new_my_sql_target("1", args, quiet()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_namespace_format_upserts_and_deletes_rows_by_object_key() {
    let _e = clean();
    let mysql = Mysql::start();
    let target = target_for(&mysql.address, NAMESPACE_FORMAT, |args| args.max_open_connections = 3);
    assert_eq!(target.name(), "1:mysql");
    assert!(target.store().is_none());
    assert!(target.is_active().unwrap());
    target.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
    let mut removal = ev("photos", "old.png");
    removal.event_name = OBJECT_REMOVED_DELETE;
    target.save(removal).unwrap();
    assert_eq!(mysql.count_of("INSERT INTO events (key_name, value)"), 1);
    assert_eq!(mysql.count_of("DELETE FROM events"), 1);
    let parameters = mysql.parameters.lock().clone();
    let upsert = parameters.iter().find(|values| values.len() == 2).unwrap();
    assert_eq!(upsert[0], b"photos/holiday pics/cat.png");
    assert!(String::from_utf8_lossy(&upsert[1]).contains("\"Records\""));
    assert!(parameters.iter().any(|values| values == &vec![b"photos/old.png".to_vec()]));
    assert_eq!(mysql.users.lock()[0], "events");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_access_format_inserts_a_row_per_event() {
    let _e = clean();
    let mysql = Mysql::start();
    let target = target_for(&mysql.address, "Access", |_| {});
    let mut event = ev("photos", "a.png");
    event.event_time = "2024-01-02T03:04:05.678Z".to_string();
    target.save(event).unwrap();
    assert_eq!(mysql.count_of("INSERT INTO events (event_time, event_data)"), 1);
    let parameters = mysql.parameters.lock().clone();
    assert_eq!(String::from_utf8_lossy(&parameters.last().unwrap()[0]), "2024-01-02 03:04:05.678000");
    let mut broken = ev("photos", "b.png");
    broken.event_time = "yesterday".to_string();
    assert!(target.save(broken).is_err());
    target.close().unwrap();
}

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
