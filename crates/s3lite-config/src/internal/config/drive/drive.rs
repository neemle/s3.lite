//! PORT OF go-src/internal/config/drive/drive.go (110 lines)
#![warn(unused_must_use)]
use crate::internal::config::drive::help::MAX_TIMEOUT;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use base64::Engine as _;
use crate::internal::config;
use crate::pkg::env;

// Drive specific timeout environment variables
pub(crate) const ENV_MAX_DRIVE_TIMEOUT: &str = "S3LITE_DRIVE_MAX_TIMEOUT";
pub(crate) const ENV_MAX_DRIVE_TIMEOUT_LEGACY: &str = "_S3LITE_DRIVE_MAX_TIMEOUT";
pub(crate) const ENV_MAX_DISK_TIMEOUT_LEGACY: &str = "_S3LITE_DISK_MAX_TIMEOUT";

// DefaultKVS - default KVS for drive
pub static DEFAULT_KVS: std::sync::LazyLock<config::KVS> = std::sync::LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            key: MAX_TIMEOUT.to_string(),
            value: "30s".to_string(),
            ..Default::default()
        },
    ])
});

// Config represents the drive related configuration
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Config {
    // MaxTimeout - maximum timeout for a drive operation
    #[serde(rename = "maxTimeout")]
    pub max_timeout: Duration,
}

impl Config {
    // Update - updates the config with latest values
    pub fn update(&mut self, updated: Config) -> Result<()> {
        self.max_timeout = get_max_timeout(updated.max_timeout);
        Ok(())
    }

    // GetMaxTimeout - returns the per call drive operation timeout
    pub fn get_max_timeout(&self) -> Duration {
        self.get_op_timeout()
    }

    // GetOPTimeout - returns the per call drive operation timeout
    pub fn get_op_timeout(&self) -> Duration {
        get_max_timeout(self.max_timeout)
    }
}

// LookupConfig - lookup config and override with valid environment settings if any.
pub fn lookup_config(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config {
        max_timeout: Duration::from_secs(30),
    };
    config::check_valid_keys(config::DRIVE_SUB_SYS, &kvs, &DEFAULT_KVS, &[])?;

    // if not set. Get default value from environment
    let timeout_text = env::get_value(ENV_MAX_DRIVE_TIMEOUT, &env::get_value(ENV_MAX_DRIVE_TIMEOUT_LEGACY, &env::get_value(ENV_MAX_DISK_TIMEOUT_LEGACY, &kvs.get_with_default(MAX_TIMEOUT, &DEFAULT_KVS))));
    if timeout_text == "" {
        cfg.max_timeout = Duration::from_secs(30);
    } else {
        let dur = s3lite_time::parse_duration(&timeout_text).unwrap_or(Duration::ZERO);
        if dur < Duration::from_secs(1) {
            cfg.max_timeout = Duration::from_secs(30);
        } else {
            cfg.max_timeout = get_max_timeout(dur);
        }
    }
    Ok(cfg)
}

pub fn get_max_timeout(timeout: Duration) -> Duration {
    if timeout > Duration::from_secs(1) {
        return timeout;
    }
    // get default value
    let timeout_text = env::get_value(ENV_MAX_DRIVE_TIMEOUT_LEGACY, &env::get_value(ENV_MAX_DISK_TIMEOUT_LEGACY, ""));
    if timeout_text == "" {
        return Duration::from_secs(30);
    }
    let dur = s3lite_time::parse_duration(&timeout_text).unwrap_or(Duration::ZERO);
    if dur < Duration::from_secs(1) {
        return Duration::from_secs(30);
    }
    dur
}
