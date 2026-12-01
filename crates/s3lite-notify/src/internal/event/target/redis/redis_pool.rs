use anyhow::anyhow;
use crate::prelude::Result;
use std::time::{Duration, SystemTime};

#[cfg(all(test, feature = "redis"))]
#[path = "redis_pool_return_tests.rs"]
mod return_tests;

// redigo redis.Pool: a small idle-connection pool (MaxIdle / IdleTimeout / Dial / TestOnBorrow).
#[cfg(feature = "redis")]
pub struct RedisPool<C = ::redis::Connection> {
    pub max_idle: i32,
    pub idle_timeout: Duration,
    pub dial: Box<dyn Fn() -> Result<C> + Send + Sync>,
    pub test_on_borrow: Box<dyn Fn(&mut C, SystemTime) -> Result<()> + Send + Sync>,
    pub(super) idle: std::sync::Mutex<Vec<(C, SystemTime)>>,
    pub(super) closed: std::sync::atomic::AtomicBool,
}

#[cfg(feature = "redis")]
impl<C> RedisPool<C> {
pub fn new(
        max_idle: i32,
        idle_timeout: Duration,
        dial: Box<dyn Fn() -> Result<C> + Send + Sync>,
        test_on_borrow: Box<dyn Fn(&mut C, SystemTime) -> Result<()> + Send + Sync>,
    ) -> Self {
        RedisPool { max_idle: max_idle, idle_timeout: idle_timeout, dial: dial, test_on_borrow: test_on_borrow, idle: Default::default(), closed: Default::default() }
    }

// Get - returns an idle (health-checked) connection or dials a new one.  Unlike redigo, which hands out a
    // connection that reports the dial error on first use, a dial error is returned right away.
    pub fn get_value(&self) -> Result<C> {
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
    pub fn put(&self, connection: C) {
        self.put_with(connection, || self.idle.lock().unwrap());
    }

    fn put_with<'pool>(
        &'pool self,
        connection: C,
        lock_idle: impl FnOnce() -> std::sync::MutexGuard<'pool, Vec<(C, SystemTime)>>,
    ) {
        let mut idle = lock_idle();
        if self.closed.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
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
