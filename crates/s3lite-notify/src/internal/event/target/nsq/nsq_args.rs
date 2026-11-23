use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::{event, logger, once, store};
use std::io::{Read, Write};
use std::path::Path;
use crate::internal::event::target::nsq::nsq_args_tls::NSQArgsTLS;

// NSQArgs - NSQ target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NSQArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "nsqdAddress")]
    pub nsqd_address: xnet::Host,
    #[serde(rename = "topic")]
    pub topic: String,
    #[serde(rename = "tls")]
    pub tls: NSQArgsTLS,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
}

impl NSQArgs {
// Validate NSQArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }

        if self.nsqd_address.is_blank() {
            return Err(anyhow!("empty nsqdAddress"));
        }

        if self.topic == "" {
            return Err(anyhow!("empty topic"));
        }
        if self.tls.enable {
            return Err(anyhow!("nsq: TLS to nsqd is not supported, the target speaks plain TCP"));
        }
        if self.queue_dir != ""
            && !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }

        Ok(())
    }
}
