//! PORT OF go-src/internal/event/target/redis.go (382 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use crate::internal::event::target::format;
use crate::internal::event::target::format::{EventFormat, json_bytes};
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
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
pub(crate) const REDIS_FORMAT: &str = "format";
pub(crate) const REDIS_ADDRESS: &str = "address";
pub(crate) const REDIS_PASSWORD: &str = "password";
pub(crate) const REDIS_USER: &str = "user";
pub(crate) const REDIS_KEY: &str = "key";
pub(crate) const REDIS_QUEUE_DIR: &str = "queue_dir";
pub(crate) const REDIS_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const ENV_REDIS_ENABLE: &str = "S3LITE_NOTIFY_REDIS_ENABLE";
pub(crate) const ENV_REDIS_FORMAT: &str = "S3LITE_NOTIFY_REDIS_FORMAT";
pub(crate) const ENV_REDIS_ADDRESS: &str = "S3LITE_NOTIFY_REDIS_ADDRESS";
pub(crate) const ENV_REDIS_PASSWORD: &str = "S3LITE_NOTIFY_REDIS_PASSWORD";
pub(crate) const ENV_REDIS_USER: &str = "S3LITE_NOTIFY_REDIS_USER";
pub(crate) const ENV_REDIS_KEY: &str = "S3LITE_NOTIFY_REDIS_KEY";
pub(crate) const ENV_REDIS_QUEUE_DIR: &str = "S3LITE_NOTIFY_REDIS_QUEUE_DIR";
pub(crate) const ENV_REDIS_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_REDIS_QUEUE_LIMIT";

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
pub(crate) struct RedisAccessEvent {
    #[serde(rename = "Event")]
    pub event: Vec<event::Event>,
    #[serde(rename = "EventTime")]
    pub event_time: String,
}

// TODO(port): redigo redis.Conn / redis.Pool -> `redis` crate; thin aliases kept so the structure matches.
#[cfg(feature = "redis")]
pub(crate) type RedisConn = ::redis::Connection;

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

        EventFormat::parse(&self.format)?;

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

    pub(crate) fn validate_format(&self, connection: &mut RedisConn) -> Result<()> {
        ::redis::cmd("TYPE").arg(&self.key).query::<String>(connection).map_err(Error::from).and_then(|type_available| {
            if type_available == "none" {
                return Ok(());
            }
            EventFormat::parse(&self.format).and_then(|format| {
                let expected_type = match format {
                    EventFormat::Namespace => "hash",
                    EventFormat::Access => "list",
                };
                if type_available == expected_type {
                    Ok(())
                } else {
                    Err(anyhow!("expected type {expected_type} does not match with available type {type_available}"))
                }
            })
        })
    }
}

// RedisTarget - Redis target.
#[cfg(feature = "redis")]
pub struct RedisTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: RedisArgs,
    pub pool: Arc<RedisPool>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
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
        self.init().and_then(|()| self.check_active()).map(|()| true)
    }

    pub fn check_active(&self) -> Result<()> {
        // defer conn.Close() -> Drop
        self.pool.get_value().and_then(|mut connection| ping_redis(&mut connection).map_err(not_connected_if_refused).map(|()| self.pool.put(connection)))
    }

    // Save - saves the events to the store if questore is configured, which will be replayed when the redis connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            return state.put(event_data).map(|_key| ());
        }
        self.init().and_then(|()| self.check_active()).and_then(|()| self.send(event_data))
    }

    // send - sends an event to the redis.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        self.pool.get_value().and_then(|mut connection| {
            EventFormat::parse(&self.args.format).and_then(|format| match format {
                EventFormat::Namespace => self.send_namespace(&mut connection, &event_data),
                EventFormat::Access => ::redis::cmd("RPUSH")
                    .arg(&self.args.key)
                    .arg(json_bytes(&vec![RedisAccessEvent { event: vec![event_data.clone()], event_time: event_data.event_time }]))
                    .query::<()>(&mut connection)
                    .map_err(Error::from),
            })
            .map(|()| self.pool.put(connection))
        })
    }

    // The namespace format: a hash of the objects, the removal of an object deletes its field.
    fn send_namespace(&self, connection: &mut RedisConn, event_data: &event::Event) -> Result<()> {
        crate::pkg::url::query_unescape(&event_data.s3.object.key).and_then(|object_name| {
            let key = format!("{}{}{}", event_data.s3.bucket.name, "/", object_name);
            if event_data.event_name == event::OBJECT_REMOVED_DELETE {
                return ::redis::cmd("HDEL").arg(&self.args.key).arg(&key).query::<()>(connection).map_err(Error::from);
            }
            let data = json_bytes(&RedisRecords { records: vec![event_data.clone()] });
            ::redis::cmd("HSET").arg(&self.args.key).arg(&key).arg(data).query::<()>(connection).map_err(Error::from)
        })
    }

    // SendFromStore - reads an event from store and sends it to redis.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init()
            .and_then(|()| self.check_active())
            .and_then(|()| deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data).map_err(not_connected_if_refused)))
    }

    // Close - releases the resources used by the pool.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        self.pool.close()
    }

    pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_redis())
    }

    pub(crate) fn init_redis(&self) -> Result<()> {
        self.pool
            .get_value()
            .and_then(|mut connection| {
                ping_redis(&mut connection)
                    .inspect_err(|ping_err| log_unless_offline(&self.logger_once, &self.id, ping_err))
                    .and_then(|()| self.args.validate_format(&mut connection).inspect_err(|error| (self.logger_once)(&Ctx::background(), Some(error), &self.id().string(), &[])))
            })
            .and_then(|()| self.check_active())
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
        Box::new(|connection: &mut RedisConn, _t: SystemTime| ping_redis(connection)),
    );

    let quit_ch = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(RedisTarget {
        init_once: Default::default(),
        id: event::TargetID { id: id.to_string(), name: "redis".to_string() },
        args,
        pool: Arc::new(pool),
        store: queue_store,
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
    ::redis::Client::open(format!("redis://{}", args.addr.string())).and_then(|client| client.get_connection()).map_err(Error::from).and_then(|mut connection| {
        redis_auth(args, &mut connection)
            // Must be done after AUTH
            .and_then(|()| ::redis::cmd("CLIENT").arg("SETNAME").arg("s3.lite").query::<()>(&mut connection).map_err(Error::from))
            .map(|()| connection)
    })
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
    auth.arg(&args.password).query::<()>(connection).map_err(Error::from)
}

#[cfg(feature = "redis")]
fn ping_redis(connection: &mut RedisConn) -> Result<()> {
    ::redis::cmd("PING").query::<()>(connection).map_err(Error::from)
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
