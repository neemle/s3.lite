use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use std::path::Path;

#[cfg(test)]
#[path = "mqtt_args_tests.rs"]
mod tests;

// MQTTArgs - MQTT target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct MQTTArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "broker")]
    pub broker: xnet::URL,
    #[serde(rename = "topic")]
    pub topic: String,
    #[serde(rename = "qos")]
    pub qo_s: u8,
    #[serde(rename = "username")]
    pub user: String,
    #[serde(rename = "password")]
    pub password: String,
    #[serde(rename = "reconnectInterval", with = "s3lite_time::nanos_duration")]
    pub max_reconnect_interval: Duration,
    #[serde(rename = "keepAliveInterval", with = "s3lite_time::nanos_duration")]
    pub keep_alive: Duration,
    #[serde(skip)] // json:"-"
    pub root_c_as: Option<Vec<u8>>, // *x509.CertPool (PEM)
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
}

impl MQTTArgs {
// Validate MQTTArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }
        xnet::parse_url(&self.broker.string())?;
        match self.broker.scheme.as_str() {
            "ws" | "wss" | "tcp" | "ssl" | "tls" | "tcps" => {}
            _ => {
                return Err(anyhow!("unknown protocol in broker address"));
            }
        }
        if self.qo_s > 2 {
            return Err(anyhow!("qos must be 0, 1, or 2"));
        }
        self.validate_keep_alive()?;
        if self.queue_dir != "" {
            if !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }
            if self.qo_s == 0 {
                return Err(anyhow!("qos should be set to 1 or 2 if queueDir is set"));
            }
        }

        Ok(())
    }

    pub(super) fn validate_keep_alive(&self) -> Result<()> {
        let seconds = self.keep_alive.as_secs();
        if !self.keep_alive.is_zero() && !(1..=u64::from(u16::MAX)).contains(&seconds) {
            return Err(anyhow!("keepAliveInterval must be zero or between 1 and 65535 seconds"));
        }
        Ok(())
    }
}
