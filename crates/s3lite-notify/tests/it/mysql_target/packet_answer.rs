use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{TempDir, clean, dead_addr, ev, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{MySQLArgs, MySQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use crate::mysql_target::behaviour::Behaviour;
use crate::mysql_target::mysql::Mysql;
use crate::mysql_target::reply::Reply;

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

pub(super) fn serve(mut connection: TcpStream, statements: &Mutex<Vec<String>>, parameters: &Mutex<Vec<Vec<Vec<u8>>>>, users: &Mutex<Vec<String>>, behaviour: &Mutex<Behaviour>) {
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

pub(super) fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

pub(super) fn args_for(address: &str, format: &str) -> MySQLArgs {
    MySQLArgs { enable: true, format: format.to_string(), dsn: format!("events:s3cret@tcp({address})/events"), table: "events".to_string(), ..Default::default() }
}

pub(super) fn target_for(address: &str, format: &str, tweak: impl FnOnce(&mut MySQLArgs)) -> Arc<MySQLTarget> {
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
