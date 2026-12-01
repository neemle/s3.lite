//! PORT OF go-src/internal/config/heal/heal.go (188 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use crate::internal::config;
use crate::pkg::env;

// Compression environment variables
pub(crate) const BITROT: &str = "bitrotscan";
pub(crate) const SLEEP: &str = "max_sleep";
pub(crate) const IO_COUNT: &str = "max_io";
pub(crate) const DRIVE_WORKERS: &str = "drive_workers";

pub(crate) const ENV_BITROT: &str = "S3LITE_HEAL_BITROTSCAN";
pub(crate) const ENV_SLEEP: &str = "S3LITE_HEAL_MAX_SLEEP";
pub(crate) const ENV_IO_COUNT: &str = "S3LITE_HEAL_MAX_IO";
pub(crate) const ENV_DRIVE_WORKERS: &str = "S3LITE_HEAL_DRIVE_WORKERS";

// Cached value from Bitrot field (Go: anonymous struct)
#[derive(Clone, Debug, Default)]
pub struct ConfigCache {
    // -1: bitrot enabled, 0: bitrot disabled, > 0: bitrot cycle
    // TODO(port): Go time.Duration is signed; kept as signed nanoseconds (i64) here since -1 is a sentinel.
    pub bitrot_cycle: i64,
}

// Config represents the heal settings.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Config {
    // Bitrot will perform bitrot scan on local disk when checking objects.
    #[serde(rename = "bitrotscan")]
    pub bitrot: String,

    // maximum sleep duration between objects to slow down heal operation.
    #[serde(rename = "sleep")]
    pub sleep: Duration,
    #[serde(rename = "iocount")]
    pub io_count: i64,

    #[serde(rename = "drive_workers")]
    pub drive_workers: i64,

    // Cached value from Bitrot field
    #[serde(skip)]
    pub cache: ConfigCache,
}

impl Config {
    // BitrotScanCycle returns the configured cycle for the scanner healing
    // - '-1' for not enabled
    // - '0' for continuous bitrot scanning
    // - '> 0' interval duration between cycles
    // (signed nanoseconds, see Config_cache)
    pub fn bitrot_scan_cycle(&self) -> i64 {
        self.cache.bitrot_cycle
    }

    // Clone safely the heal configuration
    pub fn duplicate(&self) -> (i64, Duration, String) {
        (self.io_count, self.sleep, self.bitrot.clone())
    }

    // GetWorkers returns the number of workers, -1 is none configured
    pub fn get_workers(&self) -> i64 {
        self.drive_workers
    }

    // Update updates opts with nopts
    pub fn update(&mut self, nopts: Config) {
        self.bitrot = nopts.bitrot.clone();
        self.io_count = nopts.io_count;
        self.sleep = nopts.sleep;
        self.drive_workers = nopts.drive_workers;

        self.cache.bitrot_cycle = parse_bitrot_config(&nopts.bitrot).unwrap_or(-1);
    }
}

// DefaultKVS - default KV config for heal settings
pub static DEFAULT_KVS: std::sync::LazyLock<config::KVS> = std::sync::LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            key: BITROT.to_string(),
            value: config::ENABLE_OFF.to_string(),
            ..Default::default()
        },
        config::KV {
            key: SLEEP.to_string(),
            value: "250ms".to_string(),
            ..Default::default()
        },
        config::KV {
            key: IO_COUNT.to_string(),
            value: "100".to_string(),
            ..Default::default()
        },
        config::KV {
            key: DRIVE_WORKERS.to_string(),
            value: String::new(),
            ..Default::default()
        },
    ])
});

pub(crate) const MINIMUM_BITROT_CYCLE_IN_MONTHS: i64 = 1;

// Returns signed nanoseconds (Go time.Duration), -1 on error.
pub fn parse_bitrot_config(text: &str) -> Result<i64> {
    // Try to parse as a boolean
    if let Ok(enabled) = config::parse_bool(text) {
        match enabled {
            true => return Ok(0),
            false => return Ok(-1),
        }
    }

    // Try to parse as a number of months
    if !text.ends_with('m') {
        return Err(anyhow!("unknown format"));
    }

    let months: i64 = text.strip_suffix('m').unwrap_or(text).parse::<i64>()?;

    if months < MINIMUM_BITROT_CYCLE_IN_MONTHS {
        return Err(anyhow!("minimum bitrot cycle is {} month(s)", MINIMUM_BITROT_CYCLE_IN_MONTHS));
    }

    const NANOS_PER_MONTH: i64 = 30 * 24 * 3600 * 1_000_000_000;
    months.checked_mul(NANOS_PER_MONTH)
        .ok_or_else(|| anyhow!("bitrot cycle exceeds the maximum representable duration"))
}

// LookupConfig - lookup config and override with valid environment settings if any.
pub fn lookup_config(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config::default();
    config::check_valid_keys(config::HEAL_SUB_SYS, &kvs, &DEFAULT_KVS, &[])?;

    let bitrot = env::get_value(ENV_BITROT, &kvs.get_with_default(BITROT, &DEFAULT_KVS));
    if let Err(error) = parse_bitrot_config(&bitrot) {
        return Err(anyhow!("'heal:bitrotscan' value invalid: {}", error));
    }

    cfg.bitrot = bitrot;

    // a negative sleep returns at once, like zero
    cfg.sleep = match s3lite_time::parse_signed_duration(&env::get_value(ENV_SLEEP, &kvs.get_with_default(SLEEP, &DEFAULT_KVS))) {
        Ok(value) => value.to_std(),
        Err(error) => return Err(anyhow!("'heal:max_sleep' value invalid: {}", error)),
    };
    cfg.io_count = match env::get_value(ENV_IO_COUNT, &kvs.get_with_default(IO_COUNT, &DEFAULT_KVS)).parse::<i64>() {
        Ok(value) => value,
        Err(error) => return Err(anyhow!("'heal:max_io' value invalid: {}", error)),
    };
    let ws = env::get_value(ENV_DRIVE_WORKERS, &kvs.get_with_default(DRIVE_WORKERS, &DEFAULT_KVS));
    if ws != "" {
        let w: i64 = match ws.parse::<i64>() {
            Ok(value) => value,
            Err(error) => return Err(anyhow!("'heal:drive_workers' value invalid: {}", error)),
        };
        if w < 1 {
            return Err(anyhow!("'heal:drive_workers' value invalid: zero or negative integer unsupported"));
        }
        cfg.drive_workers = w;
    } else {
        cfg.drive_workers = -1;
    }

    Ok(cfg)
}

#[cfg(test)]
#[path = "heal_tests.rs"]
mod tests;
