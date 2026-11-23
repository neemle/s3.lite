use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::{EventFormat, json_bytes};
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use crate::internal::{event, logger, once, store};
use std::path::Path;
#[cfg(feature = "redis")]
use crate::internal::event::target::redis::redis_conn::RedisConn;

// redigo redis.Pool: a small idle-connection pool (MaxIdle / IdleTimeout / Dial / TestOnBorrow).
#[cfg(feature = "redis")]
pub struct RedisPool {
    pub max_idle: i32,
    pub idle_timeout: Duration,
    pub dial: Box<dyn Fn() -> Result<RedisConn> + Send + Sync>,
    pub test_on_borrow: Box<dyn Fn(&mut RedisConn, SystemTime) -> Result<()> + Send + Sync>,
    pub(super) idle: std::sync::Mutex<Vec<(RedisConn, SystemTime)>>,
    pub(super) closed: std::sync::atomic::AtomicBool,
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
