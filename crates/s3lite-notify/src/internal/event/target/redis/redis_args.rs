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
