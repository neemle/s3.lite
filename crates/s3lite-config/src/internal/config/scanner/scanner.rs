//! PORT OF go-src/internal/config/scanner/scanner.go (202 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::env;

// Compression environment variables
pub const Speed: &str = "speed";
pub const EnvSpeed: &str = "S3LITE_SCANNER_SPEED";

pub const IdleSpeed: &str = "idle_speed";
pub const EnvIdleSpeed: &str = "S3LITE_SCANNER_IDLE_SPEED";

pub const ExcessVersions: &str = "alert_excess_versions";
pub const EnvExcessVersions: &str = "S3LITE_SCANNER_ALERT_EXCESS_VERSIONS";

pub const ExcessFolders: &str = "alert_excess_folders";
pub const EnvExcessFolders: &str = "S3LITE_SCANNER_ALERT_EXCESS_FOLDERS";

// All below are deprecated in October 2022 and
// replaced them with a single speed parameter
pub const Delay: &str = "delay";
pub const MaxWait: &str = "max_wait";
pub const Cycle: &str = "cycle";
pub const EnvDelay: &str = "S3LITE_SCANNER_DELAY";
pub const EnvCycle: &str = "S3LITE_SCANNER_CYCLE";
pub const EnvDelayLegacy: &str = "S3LITE_CRAWLER_DELAY";
pub const EnvMaxWait: &str = "S3LITE_SCANNER_MAX_WAIT";
pub const EnvMaxWaitLegacy: &str = "S3LITE_CRAWLER_MAX_WAIT";

// Config represents the heal settings.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Config {
    // Delay is the sleep multiplier.
    #[serde(rename = "delay")]
    pub Delay: f64,

    // Sleep always or based on incoming S3 requests.
    pub IdleMode: i32, // 0 => on, 1 => off

    // Alert upon this many excess object versions
    pub ExcessVersions: i64, // 100

    // Alert upon this many excess sub-folders per folder in an erasure set.
    pub ExcessFolders: i64, // 50000

    // MaxWait is maximum wait time between operations
    pub MaxWait: Duration,
    // Cycle is the time.Duration between each scanner cycles
    pub Cycle: Duration,
}

// DefaultKVS - default KV config for heal settings
pub static DefaultKVS: LazyLock<config::KVS> = LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            Key: Speed.to_string(),
            Value: "default".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: IdleSpeed.to_string(),
            Value: "".to_string(),
            HiddenIfEmpty: true,
            ..Default::default()
        },
        config::KV {
            Key: ExcessVersions.to_string(),
            Value: "100".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: ExcessFolders.to_string(),
            Value: "50000".to_string(),
            ..Default::default()
        },
        // Deprecated Oct 2022
        config::KV {
            Key: Delay.to_string(),
            Value: "".to_string(),
            HiddenIfEmpty: true,
            ..Default::default()
        },
        // Deprecated Oct 2022
        config::KV {
            Key: MaxWait.to_string(),
            Value: "".to_string(),
            HiddenIfEmpty: true,
            ..Default::default()
        },
        // Deprecated Oct 2022
        config::KV {
            Key: Cycle.to_string(),
            Value: "".to_string(),
            HiddenIfEmpty: true,
            ..Default::default()
        },
    ])
});

// LookupConfig - lookup config and override with valid environment settings if any.
pub fn LookupConfig(kvs: &config::KVS) -> Result<Config> {
    let mut cfg = Config {
        ExcessVersions: 100,
        ExcessFolders: 50000,
        IdleMode: 0, // Default is on
        ..Default::default()
    };

    config::CheckValidKeys(config::ScannerSubSys, kvs, &DefaultKVS, &[])?;

    let excessVersions: i64 = env::Get(EnvExcessVersions, &kvs.GetWithDefault(ExcessVersions, &DefaultKVS)).parse()?;
    cfg.ExcessVersions = excessVersions;

    let excessFolders: i64 = env::Get(EnvExcessFolders, &kvs.GetWithDefault(ExcessFolders, &DefaultKVS)).parse()?;
    cfg.ExcessFolders = excessFolders;

    let idleSpeed = env::Get(EnvIdleSpeed, &kvs.GetWithDefault(IdleSpeed, &DefaultKVS));
    if idleSpeed == "" || idleSpeed == config::EnableOn {
        cfg.IdleMode = 0;
    } else if idleSpeed == config::EnableOff {
        cfg.IdleMode = 1;
    } else {
        return Err(anyhow!("unknown value: '{}'", idleSpeed));
    }

    // Stick to loading deprecated config/env if they are already set, and the Speed value
    // has not been changed from its "default" value, if it has been changed honor new settings.
    if kvs.GetWithDefault(Speed, &DefaultKVS) == "default" {
        if kvs.Get(Delay) != "" && kvs.Get(MaxWait) != "" {
            lookupDeprecatedScannerConfig(kvs, &mut cfg)?;
        }
    }

    let speed = env::Get(EnvSpeed, &kvs.GetWithDefault(Speed, &DefaultKVS));
    match speed.as_str() {
        "fastest" => {
            (cfg.Delay, cfg.MaxWait, cfg.Cycle) = (0.0, Duration::from_secs(0), Duration::from_secs(1));
        }
        "fast" => {
            (cfg.Delay, cfg.MaxWait, cfg.Cycle) = (1.0, Duration::from_millis(100), Duration::from_secs(60));
        }
        "default" => {
            (cfg.Delay, cfg.MaxWait, cfg.Cycle) = (2.0, Duration::from_secs(1), Duration::from_secs(60));
        }
        "slow" => {
            (cfg.Delay, cfg.MaxWait, cfg.Cycle) = (10.0, Duration::from_secs(15), Duration::from_secs(60));
        }
        "slowest" => {
            (cfg.Delay, cfg.MaxWait, cfg.Cycle) = (100.0, Duration::from_secs(15), Duration::from_secs(30 * 60));
        }
        _ => {
            return Err(anyhow!("unknown '{}' value", speed));
        }
    }

    Ok(cfg)
}

pub fn lookupDeprecatedScannerConfig(kvs: &config::KVS, cfg: &mut Config) -> Result<()> {
    let mut delay = env::Get(EnvDelayLegacy, "");
    if delay == "" {
        delay = env::Get(EnvDelay, &kvs.GetWithDefault(Delay, &DefaultKVS));
    }
    cfg.Delay = delay.parse::<f64>()?;
    let mut maxWait = env::Get(EnvMaxWaitLegacy, "");
    if maxWait == "" {
        maxWait = env::Get(EnvMaxWait, &kvs.GetWithDefault(MaxWait, &DefaultKVS));
    }
    // time.ParseDuration: a negative wait is no wait (the callers compare with zero)
    cfg.MaxWait = s3lite_time::parse_signed_duration(&maxWait)?.to_std();
    let mut cycle = env::Get(EnvCycle, &kvs.GetWithDefault(Cycle, &DefaultKVS));
    if cycle == "" {
        cycle = "1m".to_string();
    }
    cfg.Cycle = s3lite_time::parse_signed_duration(&cycle)?.to_std();
    Ok(())
}
