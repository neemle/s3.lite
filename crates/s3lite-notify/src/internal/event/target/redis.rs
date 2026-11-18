//! PORT OF go-src/internal/event/target/redis.go (382 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;
use crate::internal::event;
use crate::internal::logger;
use crate::internal::once;
use crate::internal::store;
use std::path::Path;

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

// Redis constants
pub const REDIS_FORMAT: &str = "format";
pub const REDIS_ADDRESS: &str = "address";
pub const REDIS_PASSWORD: &str = "password";
pub const REDIS_USER: &str = "user";
pub const REDIS_KEY: &str = "key";
pub const REDIS_QUEUE_DIR: &str = "queue_dir";
pub const REDIS_QUEUE_LIMIT: &str = "queue_limit";

pub const ENV_REDIS_ENABLE: &str = "S3LITE_NOTIFY_REDIS_ENABLE";
pub const ENV_REDIS_FORMAT: &str = "S3LITE_NOTIFY_REDIS_FORMAT";
pub const ENV_REDIS_ADDRESS: &str = "S3LITE_NOTIFY_REDIS_ADDRESS";
pub const ENV_REDIS_PASSWORD: &str = "S3LITE_NOTIFY_REDIS_PASSWORD";
pub const ENV_REDIS_USER: &str = "S3LITE_NOTIFY_REDIS_USER";
pub const ENV_REDIS_KEY: &str = "S3LITE_NOTIFY_REDIS_KEY";
pub const ENV_REDIS_QUEUE_DIR: &str = "S3LITE_NOTIFY_REDIS_QUEUE_DIR";
pub const ENV_REDIS_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_REDIS_QUEUE_LIMIT";

// RedisArgs - Redis target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct RedisArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "format")]
    pub format: String,
    #[serde(rename = "address")]
    pub addr: crate::pkg::net::Host,
    #[serde(rename = "password")]
    pub password: String,
    #[serde(rename = "user")]
    pub user: String,
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
}

// RedisAccessEvent holds event log data and timestamp
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct RedisAccessEvent {
    #[serde(rename = "Event")]
    pub event: Vec<event::Event>,
    #[serde(rename = "EventTime")]
    pub event_time: String,
}

// TODO(port): redigo redis.Conn / redis.Pool -> `redis` crate; thin aliases kept so the structure matches.
#[cfg(feature = "redis")]
pub type RedisConn = ::redis::Connection;

// redigo redis.Pool: a small idle-connection pool (MaxIdle / IdleTimeout / Dial / TestOnBorrow).
#[cfg(feature = "redis")]
pub struct RedisPool {
    pub max_idle: i32,
    pub idle_timeout: Duration,
    pub dial: Box<dyn Fn() -> Result<RedisConn> + Send + Sync>,
    pub test_on_borrow: Box<dyn Fn(&mut RedisConn, SystemTime) -> Result<()> + Send + Sync>,
    idle: std::sync::Mutex<Vec<(RedisConn, SystemTime)>>,
    closed: std::sync::atomic::AtomicBool,
}

#[cfg(feature = "redis")]
impl RedisPool {
    pub fn new(
        max_idle: i32,
        idle_timeout: Duration,
        dial: Box<dyn Fn() -> Result<RedisConn> + Send + Sync>,
        test_on_borrow: Box<dyn Fn(&mut RedisConn, SystemTime) -> Result<()> + Send + Sync>,
    ) -> RedisPool {
        RedisPool { max_idle: max_idle, idle_timeout: idle_timeout, dial: dial, test_on_borrow: test_on_borrow, idle: Default::default(), closed: Default::default() }
    }

    // Get - returns an idle (health-checked) connection or dials a new one.  Unlike redigo, which hands out a
    // connection that reports the dial error on first use, a dial error is returned right away.
    pub fn get_value(&self) -> Result<RedisConn> {
        if self.closed.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(anyhow!("redigo: get on closed pool"));
        }
        loop {
            let cand = self.idle.lock().unwrap().pop();
            let Some((mut connection, last_used)) = cand else { return (self.dial)() };
            if self.idle_timeout > Duration::ZERO && last_used + self.idle_timeout < SystemTime::now() {
                continue; // stale, dropped (closed)
            }
            if (self.test_on_borrow)(&mut connection, last_used).is_ok() {
                return Ok(connection);
            }
        }
    }

    // Put - returns a healthy connection to the pool (redigo conn.Close() on a pooled connection).
    pub fn put(&self, connection: RedisConn) {
        if self.closed.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let mut idle = self.idle.lock().unwrap();
        if (idle.len() as i32) < self.max_idle {
            idle.push((connection, SystemTime::now()));
        }
    }

    pub fn close(&self) -> Result<()> {
        self.closed.store(true, std::sync::atomic::Ordering::SeqCst);
        self.idle.lock().unwrap().clear();
        Ok(())
    }
}

impl RedisArgs {
    // Validate RedisArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }

        if self.format != "" {
            let f = self.format.to_lowercase();
            if f != event::NAMESPACE_FORMAT && f != event::ACCESS_FORMAT {
                return Err(anyhow!("unrecognized format"));
            }
        }

        if self.key == "" {
            return Err(anyhow!("empty key"));
        }

        if self.queue_dir != ""
            && !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }

        Ok(())
    }
#[cfg(feature = "redis")]

    pub fn validate_format(&self, connection: &mut RedisConn) -> Result<()> {
        let type_available: String = ::redis::cmd("TYPE").arg(&self.key).query(connection)?;

        if type_available != "none" {
            let mut expected_type = "hash";
            if self.format == event::ACCESS_FORMAT {
                expected_type = "list";
            }

            if type_available != expected_type {
                return Err(anyhow!("expected type {expected_type} does not match with available type {type_available}"));
            }
        }

        Ok(())
    }
}

// RedisTarget - Redis target.
#[cfg(feature = "redis")]
pub struct RedisTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: RedisArgs,
    pub pool: Option<Arc<RedisPool>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub first_ping: std::sync::atomic::AtomicBool,
    pub logger_once: logger::LogOnce,
    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "redis")]
impl RedisTarget {
    // ID - returns target ID.
    pub fn id(&self) -> event::TargetID {
        self.id.clone()
    }

    // Name - returns the Name of the target.
    pub fn name(&self) -> String {
        self.id().string()
    }

    // Store returns any underlying store if set.
    pub fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|store| store as &dyn store::Store<event::Event>)
    }

    // IsActive - Return true if target is up and active
    pub fn is_active(&self) -> Result<bool> {
        self.init()?;
        self.check_active()
    }

    pub fn check_active(&self) -> Result<bool> {
        let mut connection = self.pool.as_ref().unwrap().get_value()?;
        // defer conn.Close() -> Drop

        not_connected_if_refused(ping_redis(&mut connection))?;
        self.pool.as_ref().unwrap().put(connection);
        Ok(true)
    }

    // Save - saves the events to the store if questore is configured, which will be replayed when the redis connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            state.put(event_data)?;
            return Ok(());
        }
        self.init()?;
        self.check_active()?;
        self.send(event_data)
    }

    // send - sends an event to the redis.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        let mut connection = self.pool.as_ref().unwrap().get_value()?;

        if self.args.format == event::NAMESPACE_FORMAT {
            self.send_namespace(&mut connection, &event_data)?;
        }

        if self.args.format == event::ACCESS_FORMAT {
            let data = serde_json::to_vec(&vec![RedisAccessEvent { event: vec![event_data.clone()], event_time: event_data.event_time }])?;
            ::redis::cmd("RPUSH").arg(&self.args.key).arg(data).query::<()>(&mut connection)?;
        }

        self.pool.as_ref().unwrap().put(connection);
        Ok(())
    }

    // The namespace format: a hash of the objects, the removal of an object deletes its field.
    fn send_namespace(&self, connection: &mut RedisConn, event_data: &event::Event) -> Result<()> {
        let object_name = crate::pkg::url::query_unescape(&event_data.s3.object.key)?;
        let key = format!("{}{}{}", event_data.s3.bucket.name, "/", object_name);

        if event_data.event_name == event::OBJECT_REMOVED_DELETE {
            ::redis::cmd("HDEL").arg(&self.args.key).arg(&key).query::<()>(connection)?;
            return Ok(());
        }
        let data = serde_json::to_vec(&RedisRecords { records: vec![event_data.clone()] })?;

        ::redis::cmd("HSET").arg(&self.args.key).arg(&key).arg(data).query::<()>(connection)?;
        Ok(())
    }

    // SendFromStore - reads an event from store and sends it to redis.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init()?;

        let mut connection = self.pool.as_ref().unwrap().get_value()?;

        not_connected_if_refused(ping_redis(&mut connection))?;

        if !self.first_ping.load(std::sync::atomic::Ordering::SeqCst) {
            not_connected_if_refused(self.args.validate_format(&mut connection))?;
            self.first_ping.store(true, std::sync::atomic::Ordering::SeqCst);
        }

        let queue = self.store.as_ref().unwrap();
        let event_data = match queue.get_value(&key) {
            Ok(value) => value,
            // The last event key in a successful batch will be sent in the channel atmost once by the replayEvents()
            // Such events will not exist and would've been already been sent successfully.
            Err(e_err) if crate::pkg::os::is_not_exist(&e_err) => return Ok(()),
            Err(e_err) => return Err(e_err),
        };

        not_connected_if_refused(self.send(event_data))?;

        // Delete the event from store.
        queue.delete_key(&key)
    }

    // Close - releases the resources used by the pool.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        if let Some(pool) = &self.pool {
            return pool.close();
        }
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_redis())
    }

    pub fn init_redis(&self) -> Result<()> {
        let mut connection = self.pool.as_ref().unwrap().get_value()?;

        if let Err(ping_err) = ping_redis(&mut connection) {
            if !crate::pkg::net::is_conn_refused_err(&ping_err) && !crate::pkg::net::is_conn_reset_err(&ping_err) {
                (self.logger_once)(&Ctx::background(), Some(&ping_err), &self.id().string(), &[]);
            }
            return Err(ping_err);
        }

        if let Err(error) = self.args.validate_format(&mut connection) {
            (self.logger_once)(&Ctx::background(), Some(&error), &self.id().string(), &[]);
            return Err(error);
        }

        self.first_ping.store(true, std::sync::atomic::Ordering::SeqCst);

        let yes = self.check_active()?;
        if !yes {
            return Err(store::StoreError::NotConnected.into());
        }

        Ok(())
    }
}

// NewRedisTarget - creates new Redis target.
#[cfg(feature = "redis")]
pub fn new_redis_target(id: &str, args: RedisArgs, logger_once: logger::LogOnce) -> Result<Arc<RedisTarget>> {
    let queue_store = open_redis_queue_store(id, &args)?;

    let args2 = args.clone();
    let pool = RedisPool::new(
        3,
        Duration::from_mins(2),
        Box::new(move || dial_redis(&args2)),
        Box::new(|connection: &mut RedisConn, _t: SystemTime| {
            ::redis::cmd("PING").query::<()>(connection)?;
            Ok(())
        }),
    );

    let quit_ch = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(RedisTarget {
        init_once: Default::default(),
        id: event::TargetID { id: id.to_string(), name: "redis".to_string() },
        args,
        pool: Some(Arc::new(pool)),
        store: queue_store,
        first_ping: std::sync::atomic::AtomicBool::new(false),
        logger_once,
        quit_ch,
    });

    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}

// The queue store of the target; None when no queue dir is configured.
#[cfg(feature = "redis")]
fn open_redis_queue_store(id: &str, args: &RedisArgs) -> Result<Option<Arc<dyn store::Store<event::Event>>>> {
    if args.queue_dir.is_empty() {
        return Ok(None);
    }
    let queue_dir = Path::new(&args.queue_dir).join(format!("{}{}{}", STORE_PREFIX, "-redis-", id));
    let qs = store::new_queue_store::<event::Event>(&queue_dir.to_string_lossy(), args.queue_limit, event::STORE_EXTENSION);
    if let Err(error) = qs.open() {
        return Err(anyhow!("unable to initialize the queue store of Redis `{id}`: {error}"));
    }
    Ok(Some(Arc::new(qs)))
}

// A new authenticated connection to the server.
#[cfg(feature = "redis")]
fn dial_redis(args: &RedisArgs) -> Result<RedisConn> {
    // TODO(port): redis.Dial("tcp", addr)
    let client = ::redis::Client::open(format!("redis://{}", args.addr.string()))?;
    let mut connection = client.get_connection()?;

    redis_auth(args, &mut connection)?;

    // Must be done after AUTH
    ::redis::cmd("CLIENT").arg("SETNAME").arg("s3.lite").query::<()>(&mut connection)?;

    Ok(connection)
}

#[cfg(feature = "redis")]
fn redis_auth(args: &RedisArgs, connection: &mut RedisConn) -> Result<()> {
    if args.password.is_empty() {
        return Ok(());
    }
    let mut auth = ::redis::cmd("AUTH");
    if !args.user.is_empty() {
        auth.arg(&args.user);
    }
    auth.arg(&args.password).query::<()>(connection)?;
    Ok(())
}

#[cfg(feature = "redis")]
fn ping_redis(connection: &mut RedisConn) -> Result<()> {
    ::redis::cmd("PING").query::<()>(connection)?;
    Ok(())
}

// A refused connection means the target is offline.
#[cfg(feature = "redis")]
fn not_connected_if_refused<T>(result: Result<T>) -> Result<T> {
    result.map_err(|error| if crate::pkg::net::is_conn_refused_err(&error) { store::StoreError::NotConnected.into() } else { error })
}

#[cfg(feature = "redis")]
#[derive(Serialize)]
struct RedisRecords {
    #[serde(rename = "Records")]
    records: Vec<event::Event>,
}

#[cfg(feature = "redis")]
impl store::Target for RedisTarget {
    fn name(&self) -> String {
        RedisTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        RedisTarget::send_from_store(self, key)
    }
}

#[cfg(all(test, feature = "redis"))]
mod pool_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};

    // A mock Redis server that answers every command with +PONG.
    fn mock_redis() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(std::result::Result::ok) {
                std::thread::spawn(move || answer_pong(stream));
            }
        });
        port
    }

    fn answer_pong(mut stream: std::net::TcpStream) {
        let mut buffer = [0u8; 1024];
        while let Ok(n) = stream.read(&mut buffer) {
            let cmds = buffer[..n].iter().filter(|byte| **byte == 42).count().max(1);
            if n == 0 || stream.write_all("+PONG\r\n".repeat(cmds).as_bytes()).is_err() {
                return;
            }
        }
    }

    #[test]
    fn pool_reuses_connections() {
        let port = mock_redis();
        let dials = Arc::new(AtomicUsize::new(0));
        let thread_dials = dials.clone();
        let pool = RedisPool::new(
            1,
            Duration::from_mins(1),
            Box::new(move || {
                thread_dials.fetch_add(1, Ordering::SeqCst);
                Ok(::redis::Client::open(format!("redis://127.0.0.1:{port}"))?.get_connection()?)
            }),
            Box::new(|connection: &mut RedisConn, _t: SystemTime| {
                ::redis::cmd("PING").query::<()>(connection)?;
                Ok(())
            }),
        );
        let connection = pool.get_value().unwrap();
        pool.put(connection);
        let mut connection = pool.get_value().unwrap(); // idle connection, health-checked with PING
        ::redis::cmd("PING").query::<()>(&mut connection).unwrap();
        assert_eq!(dials.load(Ordering::SeqCst), 1);
        pool.put(connection);
        pool.close().unwrap();
        assert!(pool.get_value().is_err());
    }
}
