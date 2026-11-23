//! PORT OF go-src/internal/config/scanner/scanner.go (202 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use base64::Engine as _;
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::env;

// Compression environment variables
pub(crate) const SPEED: &str = "speed";
pub(crate) const ENV_SPEED: &str = "S3LITE_SCANNER_SPEED";

pub(crate) const IDLE_SPEED: &str = "idle_speed";
pub(crate) const ENV_IDLE_SPEED: &str = "S3LITE_SCANNER_IDLE_SPEED";

pub(crate) const EXCESS_VERSIONS: &str = "alert_excess_versions";
pub(crate) const ENV_EXCESS_VERSIONS: &str = "S3LITE_SCANNER_ALERT_EXCESS_VERSIONS";

pub(crate) const EXCESS_FOLDERS: &str = "alert_excess_folders";
pub(crate) const ENV_EXCESS_FOLDERS: &str = "S3LITE_SCANNER_ALERT_EXCESS_FOLDERS";

// All below are deprecated in October 2022 and
// replaced them with a single speed parameter
pub(crate) const DELAY: &str = "delay";
pub(crate) const MAX_WAIT: &str = "max_wait";
pub(crate) const CYCLE: &str = "cycle";
pub(crate) const ENV_DELAY: &str = "S3LITE_SCANNER_DELAY";
pub(crate) const ENV_CYCLE: &str = "S3LITE_SCANNER_CYCLE";
pub(crate) const ENV_DELAY_LEGACY: &str = "S3LITE_CRAWLER_DELAY";
pub(crate) const ENV_MAX_WAIT: &str = "S3LITE_SCANNER_MAX_WAIT";
pub(crate) const ENV_MAX_WAIT_LEGACY: &str = "S3LITE_CRAWLER_MAX_WAIT";

// Config represents the heal settings.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Config {
    // Delay is the sleep multiplier.
    #[serde(rename = "delay")]
    pub delay: f64,

    // Sleep always or based on incoming S3 requests.
    #[serde(rename = "IdleMode")]
    pub idle_mode: i32, // 0 => on, 1 => off

    // Alert upon this many excess object versions
    #[serde(rename = "ExcessVersions")]
    pub excess_versions: i64, // 100

    // Alert upon this many excess sub-folders per folder in an erasure set.
    #[serde(rename = "ExcessFolders")]
    pub excess_folders: i64, // 50000

    // MaxWait is maximum wait time between operations
    #[serde(rename = "MaxWait")]
    pub max_wait: Duration,
    // Cycle is the time.Duration between each scanner cycles
    #[serde(rename = "Cycle")]
    pub cycle: Duration,
}

// DefaultKVS - default KV config for heal settings
pub static DEFAULT_KVS: LazyLock<config::KVS> = LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            key: SPEED.to_string(),
            value: "default".to_string(),
            ..Default::default()
        },
        config::KV {
            key: IDLE_SPEED.to_string(),
            value: String::new(),
            hidden_if_empty: true,
            ..Default::default()
        },
        config::KV {
            key: EXCESS_VERSIONS.to_string(),
            value: "100".to_string(),
            ..Default::default()
        },
        config::KV {
            key: EXCESS_FOLDERS.to_string(),
            value: "50000".to_string(),
            ..Default::default()
        },
        // Deprecated Oct 2022
        config::KV {
            key: DELAY.to_string(),
            value: String::new(),
            hidden_if_empty: true,
            ..Default::default()
        },
        // Deprecated Oct 2022
        config::KV {
            key: MAX_WAIT.to_string(),
            value: String::new(),
            hidden_if_empty: true,
            ..Default::default()
        },
        // Deprecated Oct 2022
        config::KV {
            key: CYCLE.to_string(),
            value: String::new(),
            hidden_if_empty: true,
            ..Default::default()
        },
    ])
});

// LookupConfig - lookup config and override with valid environment settings if any.
pub fn lookup_config(kvs: &config::KVS) -> Result<Config> {
    let mut cfg = Config {
        excess_versions: 100,
        excess_folders: 50000,
        idle_mode: 0, // Default is on
        ..Default::default()
    };

    config::check_valid_keys(config::SCANNER_SUB_SYS, kvs, &DEFAULT_KVS, &[])?;

    let excess_versions: i64 = env::get_value(ENV_EXCESS_VERSIONS, &kvs.get_with_default(EXCESS_VERSIONS, &DEFAULT_KVS)).parse()?;
    cfg.excess_versions = excess_versions;

    let excess_folders: i64 = env::get_value(ENV_EXCESS_FOLDERS, &kvs.get_with_default(EXCESS_FOLDERS, &DEFAULT_KVS)).parse()?;
    cfg.excess_folders = excess_folders;

    let idle_speed = env::get_value(ENV_IDLE_SPEED, &kvs.get_with_default(IDLE_SPEED, &DEFAULT_KVS));
    cfg.idle_mode = match idle_speed.as_str() {
        "" | config::ENABLE_ON => 0,
        config::ENABLE_OFF => 1,
        _ => return Err(anyhow!("unknown value: '{}'", idle_speed)),
    };

    // Stick to loading deprecated config/env if they are already set, and the Speed value
    // has not been changed from its "default" value, if it has been changed honor new settings.
    if kvs.get_with_default(SPEED, &DEFAULT_KVS) == "default" && kvs.get_value(DELAY) != "" && kvs.get_value(MAX_WAIT) != "" {
        lookup_deprecated_scanner_config(kvs, &mut cfg)?;
    }

    let speed = env::get_value(ENV_SPEED, &kvs.get_with_default(SPEED, &DEFAULT_KVS));
    let Some((delay, max_wait, cycle)) = speed_preset(&speed) else {
        return Err(anyhow!("unknown '{}' value", speed));
    };
    (cfg.delay, cfg.max_wait, cfg.cycle) = (delay, max_wait, cycle);

    Ok(cfg)
}

/// The (delay, max wait, cycle) of a named scanner speed.
fn speed_preset(speed: &str) -> Option<(f64, Duration, Duration)> {
    Some(match speed {
        "fastest" => (0.0, Duration::from_secs(0), Duration::from_secs(1)),
        "fast" => (1.0, Duration::from_millis(100), Duration::from_secs(60)),
        "default" => (2.0, Duration::from_secs(1), Duration::from_secs(60)),
        "slow" => (10.0, Duration::from_secs(15), Duration::from_secs(60)),
        "slowest" => (100.0, Duration::from_secs(15), Duration::from_secs(30 * 60)),
        _ => return None,
    })
}

pub fn lookup_deprecated_scanner_config(kvs: &config::KVS, cfg: &mut Config) -> Result<()> {
    let mut delay = env::get_value(ENV_DELAY_LEGACY, "");
    if delay == "" {
        delay = env::get_value(ENV_DELAY, &kvs.get_with_default(DELAY, &DEFAULT_KVS));
    }
    cfg.delay = delay.parse::<f64>()?;
    let mut max_wait = env::get_value(ENV_MAX_WAIT_LEGACY, "");
    if max_wait == "" {
        max_wait = env::get_value(ENV_MAX_WAIT, &kvs.get_with_default(MAX_WAIT, &DEFAULT_KVS));
    }
    // time.ParseDuration: a negative wait is no wait (the callers compare with zero)
    cfg.max_wait = s3lite_time::parse_signed_duration(&max_wait)?.to_std();
    let mut cycle = env::get_value(ENV_CYCLE, &kvs.get_with_default(CYCLE, &DEFAULT_KVS));
    if cycle == "" {
        cycle = "1m".to_string();
    }
    cfg.cycle = s3lite_time::parse_signed_duration(&cycle)?.to_std();
    Ok(())
}
