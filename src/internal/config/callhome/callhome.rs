//! PORT OF go-src/internal/config/callhome/callhome.go (100 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use crate::pkg::env;
use crate::pkg::time::{ParseSignedDuration, SignedDuration};

// Callhome related keys
pub const Enable: &str = "enable";
pub const Frequency: &str = "frequency";

// DefaultKVS - default KV config for subnet settings
pub static DefaultKVS: once_cell::sync::Lazy<config::KVS> = once_cell::sync::Lazy::new(|| {
    config::KVS(vec![
        config::KV {
            Key: Enable.to_string(),
            Value: "off".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: Frequency.to_string(),
            Value: "24h".to_string(),
            ..Default::default()
        },
    ])
});

// callhomeCycleDefault is the default interval between two callhome cycles (24hrs)
pub const callhomeCycleDefault: Duration = Duration::from_secs(24 * 3600);

// Config represents the subnet related configuration
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Config {
    // Flag indicating whether callhome is enabled.
    #[serde(rename = "enable")]
    pub Enable: bool,

    // The interval between callhome cycles
    #[serde(rename = "frequency")]
    pub Frequency: SignedDuration,
}

pub static configLock: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

impl Config {
    // Enabled - indicates if callhome is enabled or not
    pub fn Enabled(&self) -> bool {
        let _g = configLock.read();

        self.Enable
    }

    // FrequencyDur - returns the currently configured callhome frequency
    pub fn FrequencyDur(&self) -> Duration {
        let _g = configLock.read();

        if self.Frequency == SignedDuration::ZERO {
            return callhomeCycleDefault;
        }

        // a negative frequency is a timer that fires at once, as is zero for the std duration
        self.Frequency.Std()
    }

    // Update updates new callhome frequency
    pub fn Update(&mut self, ncfg: Config) {
        let _g = configLock.write();

        self.Enable = ncfg.Enable;
        self.Frequency = ncfg.Frequency;
    }
}

// LookupConfig - lookup config and override with valid environment settings if any.
pub fn LookupConfig(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config::default();
    config::CheckValidKeys(config::CallhomeSubSys, &kvs, &DefaultKVS, &[])?;

    cfg.Enable = env::Get(config::EnvMinIOCallhomeEnable,
        &kvs.GetWithDefault(Enable, &DefaultKVS)) == config::EnableOn;
    cfg.Frequency = ParseSignedDuration(&env::Get(config::EnvMinIOCallhomeFrequency,
        &kvs.GetWithDefault(Frequency, &DefaultKVS)))?;
    Ok(cfg)
}
