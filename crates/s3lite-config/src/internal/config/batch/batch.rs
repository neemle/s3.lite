//! PORT OF go-src/internal/config/batch/batch.go (160 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use crate::pkg::env;
use s3lite_time::{parse_signed_duration, SignedDuration};

// Batch job environment variables
pub const ReplicationWorkersWait: &str = "replication_workers_wait";
pub const KeyRotationWorkersWait: &str = "keyrotation_workers_wait";
pub const ExpirationWorkersWait: &str = "expiration_workers_wait";

pub const EnvReplicationWorkersWait: &str = "MINIO_BATCH_REPLICATION_WORKERS_WAIT";
pub const EnvKeyRotationWorkersWait: &str = "MINIO_BATCH_KEYROTATION_WORKERS_WAIT";
pub const EnvKeyExpirationWorkersWait: &str = "MINIO_BATCH_EXPIRATION_WORKERS_WAIT";

pub static configMu: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

// Config represents the batch job settings.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(rename = "replicationWorkersWait")]
    pub ReplicationWorkersWait: Duration,
    #[serde(rename = "keyRotationWorkersWait")]
    pub KeyRotationWorkersWait: Duration,
    #[serde(rename = "expirationWorkersWait")]
    pub ExpirationWorkersWait: Duration,
}

impl Config {
    // ExpirationWait returns the duration for which a batch expiration worker
    // would wait before working on next object.
    pub fn ExpirationWait(&self) -> Duration {
        let _g = configMu.read();

        self.ExpirationWorkersWait
    }

    // ReplicationWait returns the duration for which a batch replication worker
    // would wait before working on next object.
    pub fn ReplicationWait(&self) -> Duration {
        let _g = configMu.read();

        self.ReplicationWorkersWait
    }

    // KeyRotationWait returns the duration for which a batch key-rotation worker
    // would wait before working on next object.
    pub fn KeyRotationWait(&self) -> Duration {
        let _g = configMu.read();

        self.KeyRotationWorkersWait
    }

    // Clone returns a copy of Config value
    pub fn Clone(&self) -> Config {
        let _g = configMu.read();

        Config {
            ReplicationWorkersWait: self.ReplicationWorkersWait,
            KeyRotationWorkersWait: self.KeyRotationWorkersWait,
            ExpirationWorkersWait: self.ExpirationWorkersWait,
        }
    }

    // Update updates opts with nopts
    pub fn Update(&mut self, nopts: Config) {
        let _g = configMu.write();

        self.ReplicationWorkersWait = nopts.ReplicationWorkersWait;
        self.KeyRotationWorkersWait = nopts.KeyRotationWorkersWait;
        self.ExpirationWorkersWait = nopts.ExpirationWorkersWait;
    }
}

// DefaultKVS - default KV config for batch job settings
pub static DefaultKVS: once_cell::sync::Lazy<config::KVS> = once_cell::sync::Lazy::new(|| {
    config::KVS(vec![
        config::KV {
            Key: ReplicationWorkersWait.to_string(),
            Value: "0ms".to_string(), // No wait by default between each replication attempts.
            ..Default::default()
        },
        config::KV {
            Key: KeyRotationWorkersWait.to_string(),
            Value: "0ms".to_string(), // No wait by default between each key rotation attempts.
            ..Default::default()
        },
        config::KV {
            Key: ExpirationWorkersWait.to_string(),
            Value: "0ms".to_string(), // No wait by default between each expiration attempts.
            ..Default::default()
        },
    ])
});

// LookupConfig - lookup config and override with valid environment settings if any.
pub fn LookupConfig(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config::default();
    config::CheckValidKeys(config::BatchSubSys, &kvs, &DefaultKVS, &[])?;

    cfg.ReplicationWorkersWait = Duration::ZERO;
    cfg.KeyRotationWorkersWait = Duration::ZERO;
    cfg.ExpirationWorkersWait = Duration::ZERO;

    let rduration = parse_signed_duration(&env::Get(EnvReplicationWorkersWait, &kvs.GetWithDefault(ReplicationWorkersWait, &DefaultKVS)))?;
    if rduration.is_negative() {
        return Err(config::ErrInvalidBatchReplicationWorkersWait(None).into());
    }

    let kduration = parse_signed_duration(&env::Get(EnvKeyRotationWorkersWait, &kvs.GetWithDefault(KeyRotationWorkersWait, &DefaultKVS)))?;
    if kduration.is_negative() {
        return Err(config::ErrInvalidBatchKeyRotationWorkersWait(None).into());
    }

    let eduration = parse_signed_duration(&env::Get(EnvKeyExpirationWorkersWait, &kvs.GetWithDefault(ExpirationWorkersWait, &DefaultKVS)))?;
    if eduration.is_negative() {
        return Err(config::ErrInvalidBatchExpirationWorkersWait(None).into());
    }

    // (not negative here: the checks above)
    if rduration > SignedDuration::ZERO {
        cfg.ReplicationWorkersWait = rduration.to_std();
    }

    if kduration > SignedDuration::ZERO {
        cfg.KeyRotationWorkersWait = kduration.to_std();
    }

    if eduration > SignedDuration::ZERO {
        cfg.ExpirationWorkersWait = eduration.to_std();
    }

    Ok(cfg)
}
