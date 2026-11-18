//! The Redis target against an in-process server that speaks RESP2 (arrays of bulk strings in, simple strings and integers
//! out): the namespace and the access format, authentication, the type check of an existing key, offline detection, the
//! connection pool and the persistent queue.
//!
//! Not verified against a real Redis: RESP3, TLS, Sentinel and Cluster (the target uses a plain connection to one server).
use crate::common::{clean, dead_addr, ev, is_not_connected, wait_for, TempDir};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::{self, RedisArgs, RedisTarget};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

/// How the fake server answers.
#[derive(Default)]
struct Behaviour {
    /// The answer to `TYPE <key>` (`none` when empty).
    key_type: String,
    /// Answers `-NOAUTH` to everything but AUTH until this password was given.
    password: Option<String>,
    /// Answers `-ERR boom` to `HSET`, `HDEL` and `RPUSH`.
    refuse_writes: bool,
}

struct Redis {
    address: String,
    /// Every command, in arrival order, as its words.
    commands: Arc<Mutex<Vec<Vec<String>>>>,
    behaviour: Arc<Mutex<Behaviour>>,
}

impl Redis {
    fn start() -> Redis {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let redis = Redis { address: listener.local_addr().unwrap().to_string(), commands: Arc::default(), behaviour: Arc::default() };
        let (commands, behaviour) = (redis.commands.clone(), redis.behaviour.clone());
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                let (commands, behaviour) = (commands.clone(), behaviour.clone());
                std::thread::spawn(move || serve(connection, &commands, &behaviour));
            }
        });
        redis
    }

    /// How many connections were opened (every dial names its client).
    fn connections(&self) -> usize {
        self.words_of("CLIENT").iter().filter(|words| words[1].eq_ignore_ascii_case("SETNAME")).count()
    }

    fn words_of(&self, command: &str) -> Vec<Vec<String>> {
        self.commands.lock().iter().filter(|words| words[0].eq_ignore_ascii_case(command)).cloned().collect()
    }
}

/// One RESP2 request: an array of bulk strings.
fn read_command(reader: &mut BufReader<TcpStream>) -> Option<Vec<String>> {
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let count: usize = line.trim_end().strip_prefix('*')?.parse().ok()?;
    let mut words = Vec::new();
    for _ in 0..count {
        line.clear();
        reader.read_line(&mut line).ok()?;
        let length: usize = line.trim_end().strip_prefix('$')?.parse().ok()?;
        let mut word = vec![0_u8; length + 2];
        reader.read_exact(&mut word).ok()?;
        word.truncate(length);
        words.push(String::from_utf8_lossy(&word).to_string());
    }
    Some(words)
}

fn serve(connection: TcpStream, commands: &Mutex<Vec<Vec<String>>>, behaviour: &Mutex<Behaviour>) {
    let Ok(mut writer) = connection.try_clone() else { return };
    let mut reader = BufReader::new(connection);
    let mut authenticated = false;
    while let Some(words) = read_command(&mut reader) {
        commands.lock().push(words.clone());
        let behaviour = behaviour.lock();
        let name = words[0].to_uppercase();
        let answer = match name.as_str() {
            "AUTH" if behaviour.password.as_deref() == words.last().map(String::as_str) => {
                authenticated = true;
                "+OK\r\n".to_string()
            }
            "AUTH" => "-WRONGPASS invalid username-password pair\r\n".to_string(),
            _ if behaviour.password.is_some() && !authenticated => "-NOAUTH Authentication required.\r\n".to_string(),
            "PING" => "+PONG\r\n".to_string(),
            "TYPE" => format!("+{}\r\n", if behaviour.key_type.is_empty() { "none" } else { &behaviour.key_type }),
            "HSET" | "HDEL" | "RPUSH" if behaviour.refuse_writes => "-ERR boom\r\n".to_string(),
            "HSET" | "HDEL" | "RPUSH" => ":1\r\n".to_string(),
            _ => "+OK\r\n".to_string(),
        };
        drop(behaviour);
        if writer.write_all(answer.as_bytes()).is_err() {
            return;
        }
    }
}

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

fn args_for(address: &str, format: &str) -> RedisArgs {
    RedisArgs { enable: true, format: format.to_string(), addr: xnet::parse_host(address).unwrap(), key: "events".to_string(), ..Default::default() }
}

fn target_for(address: &str, format: &str, tweak: impl FnOnce(&mut RedisArgs)) -> Arc<RedisTarget> {
    let mut args = args_for(address, format);
    tweak(&mut args);
    target::new_redis_target("1", args, quiet()).unwrap()
}

#[test]
fn the_namespace_format_keeps_one_hash_field_per_object() {
    let _e = clean();
    let redis = Redis::start();
    let target = target_for(&redis.address, NAMESPACE_FORMAT, |_| {});
    assert_eq!(target.name(), "1:redis");
    assert!(target.store().is_none());
    assert!(target.is_active().unwrap());
    target.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
    let mut removal = ev("photos", "old.png");
    removal.event_name = OBJECT_REMOVED_DELETE;
    target.save(removal).unwrap();
    let set = &redis.words_of("HSET")[0];
    assert_eq!(&set[..3], ["HSET", "events", "photos/holiday pics/cat.png"]);
    let record: serde_json::Value = serde_json::from_str(&set[3]).unwrap();
    assert_eq!(record["Records"][0]["s3"]["object"]["key"], "holiday%20pics/cat.png");
    assert_eq!(redis.words_of("HDEL")[0], ["HDEL", "events", "photos/old.png"]);
    assert!(redis.words_of("CLIENT").iter().any(|words| words[1].eq_ignore_ascii_case("SETNAME") && words[2] == "s3.lite"));
    assert!(redis.connections() >= 1);
}

#[test]
fn the_access_format_appends_to_a_list() {
    let _e = clean();
    let redis = Redis::start();
    let target = target_for(&redis.address, ACCESS_FORMAT, |_| {});
    target.save(ev("photos", "a.png")).unwrap();
    let push = &redis.words_of("RPUSH")[0];
    assert_eq!(&push[..2], ["RPUSH", "events"]);
    let entries: serde_json::Value = serde_json::from_str(&push[2]).unwrap();
    assert_eq!(entries[0]["Event"][0]["s3"]["bucket"]["name"], "photos");
}

#[test]
fn a_key_of_another_type_is_refused_when_the_target_starts() {
    let _e = clean();
    let redis = Redis::start();
    redis.behaviour.lock().key_type = "string".to_string();
    let target = target_for(&redis.address, NAMESPACE_FORMAT, |_| {});
    let error = target.is_active().unwrap_err().to_string();
    assert_eq!(error, "expected type hash does not match with available type string");
    redis.behaviour.lock().key_type = "list".to_string();
    let target = target_for(&redis.address, ACCESS_FORMAT, |_| {});
    assert!(target.is_active().unwrap());
    redis.behaviour.lock().key_type = "hash".to_string();
    let target = target_for(&redis.address, ACCESS_FORMAT, |_| {});
    assert_eq!(target.is_active().unwrap_err().to_string(), "expected type list does not match with available type hash");
}

#[test]
fn the_password_and_the_user_are_sent_with_auth() {
    let _e = clean();
    let redis = Redis::start();
    redis.behaviour.lock().password = Some("s3cret".to_string());
    let target = target_for(&redis.address, NAMESPACE_FORMAT, |args| {
        args.password = "s3cret".to_string();
        args.user = "events".to_string();
    });
    assert!(target.is_active().unwrap());
    assert_eq!(redis.words_of("AUTH")[0], ["AUTH", "events", "s3cret"]);
    let wrong = target_for(&redis.address, NAMESPACE_FORMAT, |args| args.password = "wrong".to_string());
    assert!(wrong.is_active().is_err());
    let without = target_for(&redis.address, NAMESPACE_FORMAT, |_| {});
    assert!(without.is_active().is_err());
}

#[test]
fn a_refused_write_is_an_error_of_the_save() {
    let _e = clean();
    let redis = Redis::start();
    let target = target_for(&redis.address, NAMESPACE_FORMAT, |_| {});
    assert!(target.is_active().unwrap());
    redis.behaviour.lock().refuse_writes = true;
    assert!(target.save(ev("b", "k")).unwrap_err().to_string().contains("boom"));
    let mut removal = ev("b", "k");
    removal.event_name = OBJECT_REMOVED_DELETE;
    assert!(target.save(removal).is_err());
    let access = target_for(&redis.address, ACCESS_FORMAT, |_| {});
    assert!(access.save(ev("b", "k")).is_err());
}

#[test]
fn a_server_nobody_listens_at_is_not_connected() {
    let _e = clean();
    let target = target_for(&dead_addr(), NAMESPACE_FORMAT, |_| {});
    let error = target.is_active().unwrap_err();
    assert!(error.to_string().to_lowercase().contains("refused"), "{error}");
    assert!(target.save(ev("b", "k")).is_err());
    target.close().unwrap();
}

#[test]
fn an_idle_connection_is_reused_and_a_closed_target_refuses_new_ones() {
    let _e = clean();
    let redis = Redis::start();
    let target = target_for(&redis.address, NAMESPACE_FORMAT, |_| {});
    for key in ["a", "b", "c"] {
        target.save(ev("b", key)).unwrap();
    }
    assert!(redis.connections() <= 2, "the initialization and the pool dial, the saves reuse: {}", redis.connections());
    target.close().unwrap();
    let error = target.save(ev("b", "after")).unwrap_err();
    assert!(error.to_string().contains("get on closed pool"), "{error}");
    assert!(!is_not_connected(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_events_are_stored_and_replayed_to_the_server() {
    let _e = clean();
    let redis = Redis::start();
    let directory = TempDir::new("redis");
    let target = target_for(&redis.address, NAMESPACE_FORMAT, |args| args.queue_dir = directory.path());
    assert!(target.store().is_some());
    target.save(ev("b", "queued")).unwrap();
    wait_for("the replay", || !redis.words_of("HSET").is_empty());
    assert_eq!(redis.words_of("HSET")[0][2], "b/queued");
    let missing = s3lite_logger::internal::store::Key { name: "gone".to_string(), extension: s3lite_bucket_rules::internal::event::STORE_EXTENSION.to_string(), item_count: 1, compress: false };
    target.send_from_store(missing).unwrap();
    target.close().unwrap();
}

#[test]
fn a_queue_directory_that_cannot_be_opened_is_an_error() {
    let _e = clean();
    let directory = TempDir::new("redis-file");
    let blocker = directory.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let mut args = args_for("127.0.0.1:1", NAMESPACE_FORMAT);
    args.queue_dir = blocker.to_string_lossy().to_string();
    let error = target::new_redis_target("2", args, quiet()).err().expect("the queue cannot be opened").to_string();
    assert!(error.starts_with("unable to initialize the queue store of Redis `2`"), "{error}");
}
