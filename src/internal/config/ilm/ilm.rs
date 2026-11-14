//! PORT OF go-src/internal/config/ilm/ilm.go (83 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;

use crate::internal::config;
use crate::internal::config::{KV, KVS};
// TODO(port): silo-pkg env crate mapping assumed at crate::pkg::env
use crate::pkg::env;

// DefaultKVS default configuration values for ILM subsystem
pub static DefaultKVS: Lazy<KVS> = Lazy::new(|| {
    KVS(vec![
        KV {
            Key: transitionWorkers.to_string(),
            Value: "100".to_string(),
            ..Default::default()
        },
        KV {
            Key: expirationWorkers.to_string(),
            Value: "100".to_string(),
            ..Default::default()
        },
    ])
});

// Config represents the different configuration values for ILM subsystem
#[derive(Clone, Default)]
pub struct Config {
    pub TransitionWorkers: i64,
    pub ExpirationWorkers: i64,
}

// Accept stored access-tier settings without re-enabling the retired feature.
pub static deprecatedKeys: Lazy<Vec<&'static str>> = Lazy::new(|| {
    vec![
        "access_tiering",
        "access_pools",
        "access_max_size",
        "access_promote_watermark",
        "access_bin_width",
        "access_bins",
        "access_flush",
        "access_min_residency",
        "access_workers",
        "access_max_tracked",
    ]
});

// LookupConfig - lookup ilm config and override with valid environment settings if any.
pub fn LookupConfig(kvs: &KVS) -> (Config, Result<()>) {
    let mut cfg = Config {
        TransitionWorkers: 100,
        ExpirationWorkers: 100,
    };

    if let Err(err) = config::CheckValidKeys(config::ILMSubSys, kvs, &DefaultKVS, &deprecatedKeys) {
        return (cfg, Err(err));
    }

    let tw: i64 = match env::Get(EnvILMTransitionWorkers, &kvs.GetWithDefault(transitionWorkers, &DefaultKVS)).parse() {
        Ok(v) => v,
        Err(err) => return (cfg, Err(err.into())),
    };

    let ew: i64 = match env::Get(EnvILMExpirationWorkers, &kvs.GetWithDefault(expirationWorkers, &DefaultKVS)).parse() {
        Ok(v) => v,
        Err(err) => return (cfg, Err(err.into())),
    };

    cfg.TransitionWorkers = tw;
    cfg.ExpirationWorkers = ew;
    (cfg, Ok(()))
}
