use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;
use crate::internal::event::target::nsq::NSQArgsTLS;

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
