use s3lite_ctx::Ctx;
use crate::internal::event::target::format::{EventFormat, json_bytes};
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::redis::RedisArgs;
use crate::internal::event::target::redis::RedisAccessEvent;
#[cfg(feature = "redis")]
use crate::internal::event::target::redis::{RedisConn, RedisPool};
#[cfg(feature = "redis")]
use crate::internal::event::target::redis::redis_target_queue::ping_redis;
#[cfg(feature = "redis")]
use crate::internal::event::target::redis::redis_records::RedisRecords;

#[cfg(all(test, feature = "redis"))]
#[path = "redis_target_tests.rs"]
mod tests;

// RedisTarget - Redis target.
#[cfg(feature = "redis")]
pub struct RedisTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: RedisArgs,
    pub pool: Arc<RedisPool<RedisConn>>,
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
        self.pool.get_value().and_then(|mut connection| {
            ping_redis(connection.as_mut())?;
            self.pool.put(connection);
            Ok(())
        }).map_err(not_connected_if_refused)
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
            self.event_command(event_data)?.query::<()>(connection.as_mut())?;
            self.pool.put(connection);
            Ok(())
        }).map_err(not_connected_if_refused)
    }

    fn event_command(&self, event_data: event::Event) -> Result<::redis::Cmd> {
        match EventFormat::parse(&self.args.format)? {
            EventFormat::Namespace => self.namespace_command(event_data),
            EventFormat::Access => {
                let entry = RedisAccessEvent {
                    event_time: event_data.event_time.clone(),
                    event: vec![event_data],
                };
                let mut command = ::redis::cmd("RPUSH");
                command.arg(&self.args.key).arg(json_bytes(&[entry]));
                Ok(command)
            }
        }
    }

    // The namespace format stores one hash field per object.
    fn namespace_command(&self, event_data: event::Event) -> Result<::redis::Cmd> {
        let object = crate::pkg::url::query_unescape(&event_data.s3.object.key)?;
        let key = format!("{}/{object}", event_data.s3.bucket.name);
        if event_data.event_name == event::OBJECT_REMOVED_DELETE {
            let mut command = ::redis::cmd("HDEL");
            command.arg(&self.args.key).arg(&key);
            return Ok(command);
        }
        let mut command = ::redis::cmd("HSET");
        command.arg(&self.args.key).arg(&key).arg(json_bytes(&RedisRecords { records: vec![event_data] }));
        Ok(command)
    }

// SendFromStore - reads an event from store and sends it to redis.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init()
            .and_then(|()| self.check_active())
            .and_then(|()| deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data)))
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
                ping_redis(connection.as_mut())
                    .inspect_err(|ping_err| log_unless_offline(&self.logger_once, &self.id, ping_err))
                    .and_then(|()| self.args.validate_format(connection.as_mut()).inspect_err(|error| (self.logger_once)(&Ctx::background(), Some(error), &self.id().string(), &[])))
            })
            .and_then(|()| self.check_active())
            .map_err(not_connected_if_refused)
    }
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
