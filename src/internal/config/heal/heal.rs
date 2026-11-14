//! PORT OF go-src/internal/config/heal/heal.go (188 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use crate::pkg::env;

// Compression environment variables
pub const Bitrot: &str = "bitrotscan";
pub const Sleep: &str = "max_sleep";
pub const IOCount: &str = "max_io";
pub const DriveWorkers: &str = "drive_workers";

pub const EnvBitrot: &str = "MINIO_HEAL_BITROTSCAN";
pub const EnvSleep: &str = "MINIO_HEAL_MAX_SLEEP";
pub const EnvIOCount: &str = "MINIO_HEAL_MAX_IO";
pub const EnvDriveWorkers: &str = "MINIO_HEAL_DRIVE_WORKERS";

pub static configMutex: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

// Cached value from Bitrot field (Go: anonymous struct)
#[derive(Clone, Debug, Default)]
pub struct Config_cache {
    // -1: bitrot enabled, 0: bitrot disabled, > 0: bitrot cycle
    // TODO(port): Go time.Duration is signed; kept as signed nanoseconds (i64) here since -1 is a sentinel.
    pub bitrotCycle: i64,
}

// Config represents the heal settings.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Config {
    // Bitrot will perform bitrot scan on local disk when checking objects.
    #[serde(rename = "bitrotscan")]
    pub Bitrot: String,

    // maximum sleep duration between objects to slow down heal operation.
    #[serde(rename = "sleep")]
    pub Sleep: Duration,
    #[serde(rename = "iocount")]
    pub IOCount: i64,

    #[serde(rename = "drive_workers")]
    pub DriveWorkers: i64,

    // Cached value from Bitrot field
    #[serde(skip)]
    pub cache: Config_cache,
}

impl Config {
    // BitrotScanCycle returns the configured cycle for the scanner healing
    // - '-1' for not enabled
    // - '0' for continuous bitrot scanning
    // - '> 0' interval duration between cycles
    // (signed nanoseconds, see Config_cache)
    pub fn BitrotScanCycle(&self) -> i64 {
        let _g = configMutex.read();
        self.cache.bitrotCycle
    }

    // Clone safely the heal configuration
    pub fn Clone(&self) -> (i64, Duration, String) {
        let _g = configMutex.read();
        (self.IOCount, self.Sleep, self.Bitrot.clone())
    }

    // GetWorkers returns the number of workers, -1 is none configured
    pub fn GetWorkers(&self) -> i64 {
        let _g = configMutex.read();
        self.DriveWorkers
    }

    // Update updates opts with nopts
    pub fn Update(&mut self, nopts: Config) {
        let _g = configMutex.write();

        self.Bitrot = nopts.Bitrot.clone();
        self.IOCount = nopts.IOCount;
        self.Sleep = nopts.Sleep;
        self.DriveWorkers = nopts.DriveWorkers;

        self.cache.bitrotCycle = match parseBitrotConfig(&nopts.Bitrot) {
            Ok(v) => v,
            Err(_) => -1,
        };
    }
}

// DefaultKVS - default KV config for heal settings
pub static DefaultKVS: once_cell::sync::Lazy<config::KVS> = once_cell::sync::Lazy::new(|| {
    config::KVS(vec![
        config::KV {
            Key: Bitrot.to_string(),
            Value: config::EnableOff.to_string(),
            ..Default::default()
        },
        config::KV {
            Key: Sleep.to_string(),
            Value: "250ms".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: IOCount.to_string(),
            Value: "100".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: DriveWorkers.to_string(),
            Value: "".to_string(),
            ..Default::default()
        },
    ])
});

pub const minimumBitrotCycleInMonths: i64 = 1;

// Returns signed nanoseconds (Go time.Duration), -1 on error.
pub fn parseBitrotConfig(s: &str) -> Result<i64> {
    // Try to parse as a boolean
    if let Ok(enabled) = config::ParseBool(s) {
        match enabled {
            true => return Ok(0),
            false => return Ok(-1),
        }
    }

    // Try to parse as a number of months
    if !s.ends_with('m') {
        return Err(anyhow!("unknown format"));
    }

    let months: i64 = s.strip_suffix('m').unwrap_or(s).parse::<i64>()?;

    if months < minimumBitrotCycleInMonths {
        return Err(anyhow!("minimum bitrot cycle is {} month(s)", minimumBitrotCycleInMonths));
    }

    Ok(months * 30 * 24 * 3600 * 1_000_000_000)
}

// LookupConfig - lookup config and override with valid environment settings if any.
pub fn LookupConfig(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config::default();
    config::CheckValidKeys(config::HealSubSys, &kvs, &DefaultKVS, &[])?;

    let bitrot = env::Get(EnvBitrot, &kvs.GetWithDefault(Bitrot, &DefaultKVS));
    if let Err(err) = parseBitrotConfig(&bitrot) {
        return Err(anyhow!("'heal:bitrotscan' value invalid: {}", err));
    }

    cfg.Bitrot = bitrot;

    // a negative sleep returns at once, like zero
    cfg.Sleep = match crate::pkg::time::ParseSignedDuration(&env::Get(EnvSleep, &kvs.GetWithDefault(Sleep, &DefaultKVS))) {
        Ok(v) => v.Std(),
        Err(err) => return Err(anyhow!("'heal:max_sleep' value invalid: {}", err)),
    };
    cfg.IOCount = match env::Get(EnvIOCount, &kvs.GetWithDefault(IOCount, &DefaultKVS)).parse::<i64>() {
        Ok(v) => v,
        Err(err) => return Err(anyhow!("'heal:max_io' value invalid: {}", err)),
    };
    let ws = env::Get(EnvDriveWorkers, &kvs.GetWithDefault(DriveWorkers, &DefaultKVS));
    if ws != "" {
        let w: i64 = match ws.parse::<i64>() {
            Ok(v) => v,
            Err(err) => return Err(anyhow!("'heal:drive_workers' value invalid: {}", err)),
        };
        if w < 1 {
            return Err(anyhow!("'heal:drive_workers' value invalid: zero or negative integer unsupported"));
        }
        cfg.DriveWorkers = w;
    } else {
        cfg.DriveWorkers = -1;
    }

    Ok(cfg)
}
