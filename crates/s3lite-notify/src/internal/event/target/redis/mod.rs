//! PORT OF go-src/internal/event/target/redis.go (382 lines)

#![warn(unused_must_use)]

mod constants;
mod redis_args;
mod redis_access_event;
mod redis_conn;
mod redis_pool;
mod redis_target;
mod redis_target_2;
mod redis_records;

pub(crate) use constants::{
    ENV_REDIS_ADDRESS, ENV_REDIS_ENABLE, ENV_REDIS_FORMAT, ENV_REDIS_KEY, ENV_REDIS_PASSWORD,
    ENV_REDIS_QUEUE_DIR, ENV_REDIS_QUEUE_LIMIT, ENV_REDIS_USER, REDIS_ADDRESS, REDIS_FORMAT,
    REDIS_KEY, REDIS_PASSWORD, REDIS_QUEUE_DIR, REDIS_QUEUE_LIMIT, REDIS_USER,
};
pub use redis_args::RedisArgs;
pub(crate) use redis_access_event::RedisAccessEvent;
#[cfg(feature = "redis")]
pub(crate) use redis_conn::RedisConn;
#[cfg(feature = "redis")]
pub use redis_pool::RedisPool;
#[cfg(feature = "redis")]
pub use redis_target::RedisTarget;
#[cfg(feature = "redis")]
pub use redis_target_2::new_redis_target;

#[cfg(feature = "redis")]
use redis_target_2::{ping_redis};
#[cfg(feature = "redis")]
use redis_records::{RedisRecords};
