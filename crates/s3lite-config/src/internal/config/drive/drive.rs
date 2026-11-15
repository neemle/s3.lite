//! PORT OF go-src/internal/config/drive/drive.go (110 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use crate::pkg::env;

// Drive specific timeout environment variables
pub const EnvMaxDriveTimeout: &str = "MINIO_DRIVE_MAX_TIMEOUT";
pub const EnvMaxDriveTimeoutLegacy: &str = "_MINIO_DRIVE_MAX_TIMEOUT";
pub const EnvMaxDiskTimeoutLegacy: &str = "_MINIO_DISK_MAX_TIMEOUT";

// DefaultKVS - default KVS for drive
pub static DefaultKVS: once_cell::sync::Lazy<config::KVS> = once_cell::sync::Lazy::new(|| {
    config::KVS(vec![
        config::KV {
            Key: MaxTimeout.to_string(),
            Value: "30s".to_string(),
            ..Default::default()
        },
    ])
});

pub static configLk: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

// Config represents the subnet related configuration
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Config {
    // MaxTimeout - maximum timeout for a drive operation
    #[serde(rename = "maxTimeout")]
    pub MaxTimeout: Duration,
}

impl Config {
    // Update - updates the config with latest values
    pub fn Update(&mut self, updated: Config) -> Result<()> {
        let _g = configLk.write();
        self.MaxTimeout = getMaxTimeout(updated.MaxTimeout);
        Ok(())
    }

    // GetMaxTimeout - returns the per call drive operation timeout
    pub fn GetMaxTimeout(&self) -> Duration {
        self.GetOPTimeout()
    }

    // GetOPTimeout - returns the per call drive operation timeout
    pub fn GetOPTimeout(&self) -> Duration {
        let _g = configLk.read();

        getMaxTimeout(self.MaxTimeout)
    }
}

// LookupConfig - lookup config and override with valid environment settings if any.
pub fn LookupConfig(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config {
        MaxTimeout: Duration::from_secs(30),
    };
    config::CheckValidKeys(config::DriveSubSys, &kvs, &DefaultKVS, &[])?;

    // if not set. Get default value from environment
    let d = env::Get(EnvMaxDriveTimeout, &env::Get(EnvMaxDriveTimeoutLegacy, &env::Get(EnvMaxDiskTimeoutLegacy, &kvs.GetWithDefault(MaxTimeout, &DefaultKVS))));
    if d == "" {
        cfg.MaxTimeout = Duration::from_secs(30);
    } else {
        let dur = crate::pkg::time::ParseDuration(&d).unwrap_or(Duration::ZERO);
        if dur < Duration::from_secs(1) {
            cfg.MaxTimeout = Duration::from_secs(30);
        } else {
            cfg.MaxTimeout = getMaxTimeout(dur);
        }
    }
    Ok(cfg)
}

pub fn getMaxTimeout(t: Duration) -> Duration {
    if t > Duration::from_secs(1) {
        return t;
    }
    // get default value
    let d = env::Get(EnvMaxDriveTimeoutLegacy, &env::Get(EnvMaxDiskTimeoutLegacy, ""));
    if d == "" {
        return Duration::from_secs(30);
    }
    let dur = crate::pkg::time::ParseDuration(&d).unwrap_or(Duration::ZERO);
    if dur < Duration::from_secs(1) {
        return Duration::from_secs(30);
    }
    dur
}
