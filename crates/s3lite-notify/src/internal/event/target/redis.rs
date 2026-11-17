//! PORT OF go-src/internal/event/target/redis.go (382 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
pub const RedisFormat: &str = "format";
pub const RedisAddress: &str = "address";
pub const RedisPassword: &str = "password";
pub const RedisUser: &str = "user";
pub const RedisKey: &str = "key";
pub const RedisQueueDir: &str = "queue_dir";
pub const RedisQueueLimit: &str = "queue_limit";

pub const EnvRedisEnable: &str = "S3LITE_NOTIFY_REDIS_ENABLE";
pub const EnvRedisFormat: &str = "S3LITE_NOTIFY_REDIS_FORMAT";
pub const EnvRedisAddress: &str = "S3LITE_NOTIFY_REDIS_ADDRESS";
pub const EnvRedisPassword: &str = "S3LITE_NOTIFY_REDIS_PASSWORD";
pub const EnvRedisUser: &str = "S3LITE_NOTIFY_REDIS_USER";
pub const EnvRedisKey: &str = "S3LITE_NOTIFY_REDIS_KEY";
pub const EnvRedisQueueDir: &str = "S3LITE_NOTIFY_REDIS_QUEUE_DIR";
pub const EnvRedisQueueLimit: &str = "S3LITE_NOTIFY_REDIS_QUEUE_LIMIT";

// RedisArgs - Redis target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct RedisArgs {
    #[serde(rename = "enable")]
    pub Enable: bool,
    #[serde(rename = "format")]
    pub Format: String,
    #[serde(rename = "address")]
    pub Addr: crate::pkg::net::Host,
    #[serde(rename = "password")]
    pub Password: String,
    #[serde(rename = "user")]
    pub User: String,
    #[serde(rename = "key")]
    pub Key: String,
    #[serde(rename = "queueDir")]
    pub QueueDir: String,
    #[serde(rename = "queueLimit")]
    pub QueueLimit: u64,
}

// RedisAccessEvent holds event log data and timestamp
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct RedisAccessEvent {
    pub Event: Vec<event::Event>,
    pub EventTime: String,
}

// TODO(port): redigo redis.Conn / redis.Pool -> `redis` crate; thin aliases kept so the structure matches.
#[cfg(feature = "redis")]
pub type RedisConn = ::redis::Connection;

// redigo redis.Pool: a small idle-connection pool (MaxIdle / IdleTimeout / Dial / TestOnBorrow).
#[cfg(feature = "redis")]
pub struct RedisPool {
    pub MaxIdle: i32,
    pub IdleTimeout: Duration,
    pub Dial: Box<dyn Fn() -> Result<RedisConn> + Send + Sync>,
    pub TestOnBorrow: Box<dyn Fn(&mut RedisConn, SystemTime) -> Result<()> + Send + Sync>,
    idle: std::sync::Mutex<Vec<(RedisConn, SystemTime)>>,
    closed: std::sync::atomic::AtomicBool,
}

#[cfg(feature = "redis")]
impl RedisPool {
    pub fn New(
        maxIdle: i32,
        idleTimeout: Duration,
        dial: Box<dyn Fn() -> Result<RedisConn> + Send + Sync>,
        testOnBorrow: Box<dyn Fn(&mut RedisConn, SystemTime) -> Result<()> + Send + Sync>,
    ) -> RedisPool {
        RedisPool { MaxIdle: maxIdle, IdleTimeout: idleTimeout, Dial: dial, TestOnBorrow: testOnBorrow, idle: Default::default(), closed: Default::default() }
    }

    // Get - returns an idle (health-checked) connection or dials a new one.  Unlike redigo, which hands out a
    // connection that reports the dial error on first use, a dial error is returned right away.
    pub fn Get(&self) -> Result<RedisConn> {
        if self.closed.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(anyhow!("redigo: get on closed pool"));
        }
        loop {
            let cand = self.idle.lock().unwrap().pop();
            let (mut conn, lastUsed) = match cand {
                Some(c) => c,
                None => return (self.Dial)(),
            };
            if self.IdleTimeout > Duration::ZERO && lastUsed + self.IdleTimeout < SystemTime::now() {
                continue; // stale, dropped (closed)
            }
            if (self.TestOnBorrow)(&mut conn, lastUsed).is_ok() {
                return Ok(conn);
            }
        }
    }

    // Put - returns a healthy connection to the pool (redigo conn.Close() on a pooled connection).
    pub fn Put(&self, conn: RedisConn) {
        if self.closed.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let mut idle = self.idle.lock().unwrap();
        if (idle.len() as i32) < self.MaxIdle {
            idle.push((conn, SystemTime::now()));
        }
    }

    pub fn Close(&self) -> Result<()> {
        self.closed.store(true, std::sync::atomic::Ordering::SeqCst);
        self.idle.lock().unwrap().clear();
        Ok(())
    }
}

impl RedisArgs {
    // Validate RedisArgs fields
    pub fn Validate(&self) -> Result<()> {
        if !self.Enable {
            return Ok(());
        }

        if self.Format != "" {
            let f = self.Format.to_lowercase();
            if f != event::NamespaceFormat && f != event::AccessFormat {
                return Err(anyhow!("unrecognized format"));
            }
        }

        if self.Key == "" {
            return Err(anyhow!("empty key"));
        }

        if self.QueueDir != "" {
            if !Path::new(&self.QueueDir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }
        }

        Ok(())
    }
#[cfg(feature = "redis")]

    pub fn validateFormat(&self, c: &mut RedisConn) -> Result<()> {
        let typeAvailable: String = ::redis::cmd("TYPE").arg(&self.Key).query(c)?;

        if typeAvailable != "none" {
            let mut expectedType = "hash";
            if self.Format == event::AccessFormat {
                expectedType = "list";
            }

            if typeAvailable != expectedType {
                return Err(anyhow!("expected type {} does not match with available type {}", expectedType, typeAvailable));
            }
        }

        Ok(())
    }
}

// RedisTarget - Redis target.
#[cfg(feature = "redis")]
pub struct RedisTarget {
    pub initOnce: once::Init,

    pub id: event::TargetID,
    pub args: RedisArgs,
    pub pool: Option<Arc<RedisPool>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub firstPing: std::sync::atomic::AtomicBool,
    pub loggerOnce: logger::LogOnce,
    pub quitCh: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "redis")]
impl RedisTarget {
    // ID - returns target ID.
    pub fn ID(&self) -> event::TargetID {
        self.id.clone()
    }

    // Name - returns the Name of the target.
    pub fn Name(&self) -> String {
        self.ID().String()
    }

    // Store returns any underlying store if set.
    pub fn Store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|s| s as &dyn store::Store<event::Event>)
    }

    // IsActive - Return true if target is up and active
    pub fn IsActive(&self) -> Result<bool> {
        self.init()?;
        self.isActive()
    }

    pub fn isActive(&self) -> Result<bool> {
        let mut conn = self.pool.as_ref().unwrap().Get()?;
        // defer conn.Close() -> Drop

        let pingErr: Result<()> = ::redis::cmd("PING").query::<()>(&mut conn).map_err(|e| e.into());
        if let Err(pingErr) = pingErr {
            if crate::pkg::net::IsConnRefusedErr(&pingErr) {
                return Err(store::StoreError::NotConnected.into());
            }
            return Err(pingErr);
        }
        self.pool.as_ref().unwrap().Put(conn);
        Ok(true)
    }

    // Save - saves the events to the store if questore is configured, which will be replayed when the redis connection is active.
    pub fn Save(&self, eventData: event::Event) -> Result<()> {
        if let Some(st) = &self.store {
            st.Put(eventData)?;
            return Ok(());
        }
        self.init()?;
        self.isActive()?;
        self.send(eventData)
    }

    // send - sends an event to the redis.
    pub fn send(&self, eventData: event::Event) -> Result<()> {
        let mut conn = self.pool.as_ref().unwrap().Get()?;

        if self.args.Format == event::NamespaceFormat {
            let objectName = crate::pkg::url::QueryUnescape(&eventData.S3.Object.Key)?;
            let key = format!("{}{}{}", eventData.S3.Bucket.Name, "/", objectName);

            if eventData.EventName == event::ObjectRemovedDelete {
                ::redis::cmd("HDEL").arg(&self.args.Key).arg(&key).query::<()>(&mut conn)?;
            } else {
                #[derive(Serialize)]
                struct Records { Records: Vec<event::Event> }
                let data = serde_json::to_vec(&Records { Records: vec![eventData.clone()] })?;

                ::redis::cmd("HSET").arg(&self.args.Key).arg(&key).arg(data).query::<()>(&mut conn)?;
            }
        }

        if self.args.Format == event::AccessFormat {
            let data = serde_json::to_vec(&vec![RedisAccessEvent { Event: vec![eventData.clone()], EventTime: eventData.EventTime.clone() }])?;
            ::redis::cmd("RPUSH").arg(&self.args.Key).arg(data).query::<()>(&mut conn)?;
        }

        self.pool.as_ref().unwrap().Put(conn);
        Ok(())
    }

    // SendFromStore - reads an event from store and sends it to redis.
    pub fn SendFromStore(&self, key: store::Key) -> Result<()> {
        self.init()?;

        let mut conn = self.pool.as_ref().unwrap().Get()?;

        let pingErr: Result<()> = ::redis::cmd("PING").query::<()>(&mut conn).map_err(|e| e.into());
        if let Err(pingErr) = pingErr {
            if crate::pkg::net::IsConnRefusedErr(&pingErr) {
                return Err(store::StoreError::NotConnected.into());
            }
            return Err(pingErr);
        }

        if !self.firstPing.load(std::sync::atomic::Ordering::SeqCst) {
            if let Err(err) = self.args.validateFormat(&mut conn) {
                if crate::pkg::net::IsConnRefusedErr(&err) {
                    return Err(store::StoreError::NotConnected.into());
                }
                return Err(err);
            }
            self.firstPing.store(true, std::sync::atomic::Ordering::SeqCst);
        }

        let eventData = match self.store.as_ref().unwrap().Get(&key) {
            Ok(v) => v,
            Err(eErr) => {
                // The last event key in a successful batch will be sent in the channel atmost once by the replayEvents()
                // Such events will not exist and would've been already been sent successfully.
                if crate::pkg::os::IsNotExist(&eErr) {
                    return Ok(());
                }
                return Err(eErr);
            }
        };

        if let Err(err) = self.send(eventData) {
            if crate::pkg::net::IsConnRefusedErr(&err) {
                return Err(store::StoreError::NotConnected.into());
            }
            return Err(err);
        }

        // Delete the event from store.
        self.store.as_ref().unwrap().Del(&key)
    }

    // Close - releases the resources used by the pool.
    pub fn Close(&self) -> Result<()> {
        let _ = self.quitCh.cancel(); // close(target.quitCh)
        if let Some(pool) = &self.pool {
            return pool.Close();
        }
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.initOnce.Do(|| self.initRedis())
    }

    pub fn initRedis(&self) -> Result<()> {
        let mut conn = self.pool.as_ref().unwrap().Get()?;

        let pingErr: Result<()> = ::redis::cmd("PING").query::<()>(&mut conn).map_err(|e| e.into());
        if let Err(pingErr) = pingErr {
            if !crate::pkg::net::IsConnRefusedErr(&pingErr) && !crate::pkg::net::IsConnResetErr(&pingErr) {
                (self.loggerOnce)(&Ctx::background(), Some(&crate::internal::ioutil::OwnedError(&pingErr)), &self.ID().String(), &[]);
            }
            return Err(pingErr);
        }

        if let Err(err) = self.args.validateFormat(&mut conn) {
            (self.loggerOnce)(&Ctx::background(), Some(&crate::internal::ioutil::OwnedError(&err)), &self.ID().String(), &[]);
            return Err(err);
        }

        self.firstPing.store(true, std::sync::atomic::Ordering::SeqCst);

        let yes = self.isActive()?;
        if !yes {
            return Err(store::StoreError::NotConnected.into());
        }

        Ok(())
    }
}

// NewRedisTarget - creates new Redis target.
#[cfg(feature = "redis")]
pub fn NewRedisTarget(id: &str, args: RedisArgs, loggerOnce: logger::LogOnce) -> Result<Arc<RedisTarget>> {
    let mut queueStore: Option<Arc<dyn store::Store<event::Event>>> = None;
    if args.QueueDir != "" {
        let queueDir = Path::new(&args.QueueDir).join(format!("{}{}{}", storePrefix, "-redis-", id));
        let qs = store::NewQueueStore::<event::Event>(&queueDir.to_string_lossy(), args.QueueLimit, event::StoreExtension);
        if let Err(err) = qs.Open() {
            return Err(anyhow!("unable to initialize the queue store of Redis `{}`: {}", id, err));
        }
        queueStore = Some(Arc::new(qs));
    }

    let args2 = args.clone();
    let pool = RedisPool::New(
        3,
        Duration::from_secs(2 * 60),
        Box::new(move || {
            // TODO(port): redis.Dial("tcp", addr)
            let client = ::redis::Client::open(format!("redis://{}", args2.Addr.String()))?;
            let mut conn = client.get_connection()?;

            if args2.Password != "" {
                if args2.User != "" {
                    if let Err(e) = ::redis::cmd("AUTH").arg(&args2.User).arg(&args2.Password).query::<()>(&mut conn) {
                        // conn.Close()
                        return Err(e.into());
                    }
                } else {
                    if let Err(e) = ::redis::cmd("AUTH").arg(&args2.Password).query::<()>(&mut conn) {
                        // conn.Close()
                        return Err(e.into());
                    }
                }
            }

            // Must be done after AUTH
            if let Err(e) = ::redis::cmd("CLIENT").arg("SETNAME").arg("s3.lite").query::<()>(&mut conn) {
                // conn.Close()
                return Err(e.into());
            }

            Ok(conn)
        }),
        Box::new(|c: &mut RedisConn, t: SystemTime| {
            ::redis::cmd("PING").query::<()>(c)?;
            Ok(())
        }),
    );

    let quitCh = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(RedisTarget {
        initOnce: Default::default(),
        id: event::TargetID { ID: id.to_string(), Name: "redis".to_string() },
        args,
        pool: Some(Arc::new(pool)),
        store: queueStore,
        firstPing: std::sync::atomic::AtomicBool::new(false),
        loggerOnce,
        quitCh,
    });

    if target.store.is_some() {
        store::StreamItems(target.store.clone().unwrap(), target.clone(), target.quitCh.clone(), target.loggerOnce.clone());
    }

    Ok(target)
}

#[cfg(feature = "redis")]
impl store::Target for RedisTarget {
    fn Name(&self) -> String {
        RedisTarget::Name(self)
    }
    fn SendFromStore(&self, key: store::Key) -> Result<()> {
        RedisTarget::SendFromStore(self, key)
    }
}

#[cfg(all(test, feature = "redis"))]
mod pool_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};

    // A mock Redis server that answers every command with +PONG.
    fn mockRedis() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = match s {
                    Ok(s) => s,
                    Err(_) => return,
                };
                std::thread::spawn(move || {
                    let mut b = [0u8; 1024];
                    while let Ok(n) = s.read(&mut b) {
                        let cmds = b[..n].iter().filter(|c| **c == 42).count().max(1);
                        if n == 0 || s.write_all("+PONG\r\n".repeat(cmds).as_bytes()).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        port
    }

    #[test]
    fn poolReusesConnections() {
        let port = mockRedis();
        let dials = Arc::new(AtomicUsize::new(0));
        let d = dials.clone();
        let pool = RedisPool::New(
            1,
            Duration::from_secs(60),
            Box::new(move || {
                d.fetch_add(1, Ordering::SeqCst);
                Ok(::redis::Client::open(format!("redis://127.0.0.1:{}", port))?.get_connection()?)
            }),
            Box::new(|c: &mut RedisConn, _t: SystemTime| {
                ::redis::cmd("PING").query::<()>(c)?;
                Ok(())
            }),
        );
        let c = pool.Get().unwrap();
        pool.Put(c);
        let mut c = pool.Get().unwrap(); // idle connection, health-checked with PING
        ::redis::cmd("PING").query::<()>(&mut c).unwrap();
        assert_eq!(dials.load(Ordering::SeqCst), 1);
        pool.Put(c);
        pool.Close().unwrap();
        assert!(pool.Get().is_err());
    }
}
