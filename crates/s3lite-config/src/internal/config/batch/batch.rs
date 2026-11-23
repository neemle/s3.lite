//! PORT OF go-src/internal/config/batch/batch.go (160 lines)
#![warn(unused_must_use)]
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use base64::Engine as _;
use crate::internal::config;
use crate::pkg::env;
use s3lite_time::{parse_signed_duration, SignedDuration};

// Batch job environment variables
pub(crate) const REPLICATION_WORKERS_WAIT: &str = "replication_workers_wait";
pub(crate) const KEY_ROTATION_WORKERS_WAIT: &str = "keyrotation_workers_wait";
pub(crate) const EXPIRATION_WORKERS_WAIT: &str = "expiration_workers_wait";

pub(crate) const ENV_REPLICATION_WORKERS_WAIT: &str = "S3LITE_BATCH_REPLICATION_WORKERS_WAIT";
pub(crate) const ENV_KEY_ROTATION_WORKERS_WAIT: &str = "S3LITE_BATCH_KEYROTATION_WORKERS_WAIT";
pub(crate) const ENV_KEY_EXPIRATION_WORKERS_WAIT: &str = "S3LITE_BATCH_EXPIRATION_WORKERS_WAIT";

// Config represents the batch job settings.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(rename = "replicationWorkersWait")]
    pub replication_workers_wait: Duration,
    #[serde(rename = "keyRotationWorkersWait")]
    pub key_rotation_workers_wait: Duration,
    #[serde(rename = "expirationWorkersWait")]
    pub expiration_workers_wait: Duration,
}

impl Config {
    // ExpirationWait returns the duration for which a batch expiration worker
    // would wait before working on next object.
    pub fn expiration_wait(&self) -> Duration {
        self.expiration_workers_wait
    }

    // ReplicationWait returns the duration for which a batch replication worker
    // would wait before working on next object.
    pub fn replication_wait(&self) -> Duration {
        self.replication_workers_wait
    }

    // KeyRotationWait returns the duration for which a batch key-rotation worker
    // would wait before working on next object.
    pub fn key_rotation_wait(&self) -> Duration {
        self.key_rotation_workers_wait
    }

    // Clone returns a copy of Config value
    pub fn duplicate(&self) -> Config {
        Config {
            replication_workers_wait: self.replication_workers_wait,
            key_rotation_workers_wait: self.key_rotation_workers_wait,
            expiration_workers_wait: self.expiration_workers_wait,
        }
    }

    // Update updates opts with nopts
    pub fn update(&mut self, nopts: Config) {
        self.replication_workers_wait = nopts.replication_workers_wait;
        self.key_rotation_workers_wait = nopts.key_rotation_workers_wait;
        self.expiration_workers_wait = nopts.expiration_workers_wait;
    }
}

// DefaultKVS - default KV config for batch job settings
pub static DEFAULT_KVS: std::sync::LazyLock<config::KVS> = std::sync::LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            key: REPLICATION_WORKERS_WAIT.to_string(),
            value: "0ms".to_string(), // No wait by default between each replication attempts.
            ..Default::default()
        },
        config::KV {
            key: KEY_ROTATION_WORKERS_WAIT.to_string(),
            value: "0ms".to_string(), // No wait by default between each key rotation attempts.
            ..Default::default()
        },
        config::KV {
            key: EXPIRATION_WORKERS_WAIT.to_string(),
            value: "0ms".to_string(), // No wait by default between each expiration attempts.
            ..Default::default()
        },
    ])
});

// LookupConfig - lookup config and override with valid environment settings if any.
pub fn lookup_config(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config::default();
    config::check_valid_keys(config::BATCH_SUB_SYS, &kvs, &DEFAULT_KVS, &[])?;

    cfg.replication_workers_wait = Duration::ZERO;
    cfg.key_rotation_workers_wait = Duration::ZERO;
    cfg.expiration_workers_wait = Duration::ZERO;

    let rduration = parse_signed_duration(&env::get_value(ENV_REPLICATION_WORKERS_WAIT, &kvs.get_with_default(REPLICATION_WORKERS_WAIT, &DEFAULT_KVS)))?;
    if rduration.is_negative() {
        return Err(config::err_invalid_batch_replication_workers_wait(None).into());
    }

    let kduration = parse_signed_duration(&env::get_value(ENV_KEY_ROTATION_WORKERS_WAIT, &kvs.get_with_default(KEY_ROTATION_WORKERS_WAIT, &DEFAULT_KVS)))?;
    if kduration.is_negative() {
        return Err(config::err_invalid_batch_key_rotation_workers_wait(None).into());
    }

    let eduration = parse_signed_duration(&env::get_value(ENV_KEY_EXPIRATION_WORKERS_WAIT, &kvs.get_with_default(EXPIRATION_WORKERS_WAIT, &DEFAULT_KVS)))?;
    if eduration.is_negative() {
        return Err(config::err_invalid_batch_expiration_workers_wait(None).into());
    }

    // (not negative here: the checks above)
    if rduration > SignedDuration::ZERO {
        cfg.replication_workers_wait = rduration.to_std();
    }

    if kduration > SignedDuration::ZERO {
        cfg.key_rotation_workers_wait = kduration.to_std();
    }

    if eduration > SignedDuration::ZERO {
        cfg.expiration_workers_wait = eduration.to_std();
    }

    Ok(cfg)
}
