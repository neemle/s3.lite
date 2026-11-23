use crate::internal::event::target::amqp::amqp_uri_2::de_amqp_uri;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, is_offline_error, not_connected_if_refused};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use std::path::Path;
use std::str::FromStr;
use crate::internal::event::target::amqp::AmqpURI;
#[cfg(not(feature = "amqp"))]
use crate::internal::event::target::amqp::amqp_uri_2::validate_amqp_url_without_client;

// AMQPArgs - AMQP target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct AMQPArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "url", deserialize_with = "de_amqp_uri")]
    pub url: AmqpURI,
    #[serde(rename = "exchange")]
    pub exchange: String,
    #[serde(rename = "routingKey")]
    pub routing_key: String,
    #[serde(rename = "exchangeType")]
    pub exchange_type: String,
    #[serde(rename = "deliveryMode")]
    pub delivery_mode: u8,
    #[serde(rename = "mandatory")]
    pub mandatory: bool,
    #[serde(rename = "immediate")]
    pub immediate: bool,
    #[serde(rename = "durable")]
    pub durable: bool,
    #[serde(rename = "internal")]
    pub internal: bool,
    #[serde(rename = "noWait")]
    pub no_wait: bool,
    #[serde(rename = "autoDeleted")]
    pub auto_deleted: bool,
    #[serde(rename = "publisherConfirms")]
    pub publisher_confirms: bool,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
}

impl AMQPArgs {
// Validate AMQP arguments
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }
        // amqp091.ParseURI(a.URL.String())
        #[cfg(feature = "amqp")]
        lapin::uri::AMQPUri::from_str(&self.url).map_err(|error| anyhow!("{error}"))?;
        #[cfg(not(feature = "amqp"))]
        validate_amqp_url_without_client(&self.url)?;
        if self.queue_dir != ""
            && !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }

        Ok(())
    }
}
