//! PORT OF go-src/internal/config/ilm/ilm.go (83 lines)
#![warn(unused_must_use)]
use crate::internal::config::ilm::help::{
    ENV_ILM_EXPIRATION_WORKERS, ENV_ILM_TRANSITION_WORKERS, EXPIRATION_WORKERS, TRANSITION_WORKERS,
};
use crate::prelude::Result;
use base64::Engine as _;

use std::sync::LazyLock;

use crate::internal::config;
use crate::internal::config::{KV, KVS};
// TODO(port): pkg env crate mapping assumed at crate::pkg::env
use crate::pkg::env;

// DefaultKVS default configuration values for ILM subsystem
pub static DEFAULT_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        KV {
            key: TRANSITION_WORKERS.to_string(),
            value: "100".to_string(),
            ..Default::default()
        },
        KV {
            key: EXPIRATION_WORKERS.to_string(),
            value: "100".to_string(),
            ..Default::default()
        },
    ])
});

// Config represents the different configuration values for ILM subsystem
#[derive(Clone, Default)]
pub struct Config {
    pub transition_workers: i64,
    pub expiration_workers: i64,
}

// Accept stored access-tier settings without re-enabling the retired feature.
pub(crate) static DEPRECATED_KEYS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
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
pub fn lookup_config(kvs: &KVS) -> (Config, Result<()>) {
    let mut cfg = Config {
        transition_workers: 100,
        expiration_workers: 100,
    };

    if let Err(error) = config::check_valid_keys(config::ILM_SUB_SYS, kvs, &DEFAULT_KVS, &DEPRECATED_KEYS) {
        return (cfg, Err(error));
    }

    let tw: i64 = match env::get_value(ENV_ILM_TRANSITION_WORKERS, &kvs.get_with_default(TRANSITION_WORKERS, &DEFAULT_KVS)).parse() {
        Ok(value) => value,
        Err(error) => return (cfg, Err(error.into())),
    };

    let ew: i64 = match env::get_value(ENV_ILM_EXPIRATION_WORKERS, &kvs.get_with_default(EXPIRATION_WORKERS, &DEFAULT_KVS)).parse() {
        Ok(value) => value,
        Err(error) => return (cfg, Err(error.into())),
    };

    cfg.transition_workers = tw;
    cfg.expiration_workers = ew;
    (cfg, Ok(()))
}
