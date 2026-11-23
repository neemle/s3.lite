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
use crate::internal::event::target::redis::redis_args::RedisArgs;
use crate::internal::event::target::redis::redis_access_event::RedisAccessEvent;
#[cfg(feature = "redis")]
use crate::internal::event::target::redis::redis_conn::RedisConn;
#[cfg(feature = "redis")]
use crate::internal::event::target::redis::redis_pool::RedisPool;
#[cfg(feature = "redis")]
use crate::internal::event::target::redis::redis_target_2::ping_redis;
#[cfg(feature = "redis")]
use crate::internal::event::target::redis::redis_records::RedisRecords;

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

#[cfg(feature = "redis")]
impl store::Target for RedisTarget {
    fn name(&self) -> String {
        RedisTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        RedisTarget::send_from_store(self, key)
    }
}
