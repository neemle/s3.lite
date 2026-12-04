use s3lite_logger::internal::store::Store;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use crate::internal::{event, logger, store};
use std::path::Path;
use crate::internal::event::target::redis::RedisArgs;
#[cfg(feature = "redis")]
use crate::internal::event::target::redis::RedisConn;
#[cfg(feature = "redis")]
use crate::internal::event::target::redis::RedisPool;
#[cfg(feature = "redis")]
use crate::internal::event::target::redis::RedisTarget;

#[cfg(all(test, feature = "redis"))]
#[path = "redis_dial_tests.rs"]
mod tests;

// NewRedisTarget - creates new Redis target.
#[cfg(feature = "redis")]
pub fn new_redis_target(id: &str, args: RedisArgs, logger_once: logger::LogOnce) -> Result<Arc<RedisTarget>> {
    let queue_store = open_redis_queue_store(id, &args)?;

    let args2 = args.clone();
    let pool = RedisPool::new(
        3,
        Duration::from_mins(2),
        Box::new(move || dial_redis(&args2)),
        Box::new(|connection: &mut RedisConn, _t: SystemTime| ping_redis(connection.as_mut())),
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
    dial_redis_with(args, s3lite_notify_adapters::redis::connect)
}

#[cfg(feature = "redis")]
fn dial_redis_with(args: &RedisArgs, connect: impl FnOnce(&str) -> Result<RedisConn>) -> Result<RedisConn> {
    dial_connection(args, Box::new(connect))
}

// One instance for every connect function, so the authentication rules are measured and tested as one function.
#[cfg(feature = "redis")]
fn dial_connection(args: &RedisArgs, connect: Box<dyn FnOnce(&str) -> Result<RedisConn> + '_>) -> Result<RedisConn> {
    let mut connection = connect(&args.addr.string())?;
    redis_auth(args, connection.as_mut())?;
    // Set the client name only after authentication.
    ::redis::cmd("CLIENT").arg("SETNAME").arg("s3.lite").query::<()>(connection.as_mut())?;
    Ok(connection)
}

#[cfg(feature = "redis")]
fn redis_auth(args: &RedisArgs, connection: &mut dyn ::redis::ConnectionLike) -> Result<()> {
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
pub(super) fn ping_redis(connection: &mut dyn ::redis::ConnectionLike) -> Result<()> {
    ::redis::cmd("PING").query::<()>(connection).map_err(Error::from)
}
