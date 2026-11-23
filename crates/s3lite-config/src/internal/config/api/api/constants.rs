use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::config;
use crate::pkg::env;
use s3lite_time::{SignedDuration, parse_signed_duration};

// API sub-system constants
pub(crate) const API_REQUESTS_MAX: &str = "requests_max";

pub(crate) const API_CLUSTER_DEADLINE: &str = "cluster_deadline";

pub(crate) const API_CORS_ALLOW_ORIGIN: &str = "cors_allow_origin";

pub(crate) const API_REMOTE_TRANSPORT_DEADLINE: &str = "remote_transport_deadline";

pub(crate) const API_LIST_QUORUM: &str = "list_quorum";

pub(crate) const API_REPLICATION_PRIORITY: &str = "replication_priority";

pub(crate) const API_REPLICATION_MAX_WORKERS: &str = "replication_max_workers";

pub(crate) const API_REPLICATION_MAX_L_WORKERS: &str = "replication_max_lrg_workers";

pub(crate) const API_TRANSITION_WORKERS: &str = "transition_workers";

pub(crate) const API_STALE_UPLOADS_CLEANUP_INTERVAL: &str = "stale_uploads_cleanup_interval";

pub(crate) const API_STALE_UPLOADS_EXPIRY: &str = "stale_uploads_expiry";

pub(crate) const API_MULTIPART_LISTING: &str = "multipart_listing";

pub(crate) const API_DELETE_CLEANUP_INTERVAL: &str = "delete_cleanup_interval";

pub(crate) const API_DISABLE_O_DIRECT: &str = "disable_odirect";

pub(crate) const API_O_DIRECT: &str = "odirect";

pub(crate) const API_GZIP_OBJECTS: &str = "gzip_objects";

pub(crate) const API_ROOT_ACCESS: &str = "root_access";

pub(crate) const API_SYNC_EVENTS: &str = "sync_events";

pub(crate) const API_OBJECT_MAX_VERSIONS: &str = "object_max_versions";

pub(crate) const ENV_API_REQUESTS_MAX: &str = "S3LITE_API_REQUESTS_MAX";

pub(crate) const ENV_API_CLUSTER_DEADLINE: &str = "S3LITE_API_CLUSTER_DEADLINE";

pub(crate) const ENV_API_CORS_ALLOW_ORIGIN: &str = "S3LITE_API_CORS_ALLOW_ORIGIN";

pub(crate) const ENV_API_REMOTE_TRANSPORT_DEADLINE: &str = "S3LITE_API_REMOTE_TRANSPORT_DEADLINE";

pub(crate) const ENV_API_TRANSITION_WORKERS: &str = "S3LITE_API_TRANSITION_WORKERS";

pub(crate) const ENV_API_LIST_QUORUM: &str = "S3LITE_API_LIST_QUORUM";

pub const ENV_API_SECURE_CIPHERS: &str = "S3LITE_API_SECURE_CIPHERS";

// default config.EnableOn
pub(crate) const ENV_API_REPLICATION_PRIORITY: &str = "S3LITE_API_REPLICATION_PRIORITY";

pub(crate) const ENV_API_REPLICATION_MAX_WORKERS: &str = "S3LITE_API_REPLICATION_MAX_WORKERS";

pub(crate) const ENV_API_REPLICATION_MAX_L_WORKERS: &str = "S3LITE_API_REPLICATION_MAX_LRG_WORKERS";

pub(crate) const ENV_API_STALE_UPLOADS_CLEANUP_INTERVAL: &str = "S3LITE_API_STALE_UPLOADS_CLEANUP_INTERVAL";

pub(crate) const ENV_API_STALE_UPLOADS_EXPIRY: &str = "S3LITE_API_STALE_UPLOADS_EXPIRY";

pub(crate) const ENV_API_DELETE_CLEANUP_INTERVAL: &str = "S3LITE_API_DELETE_CLEANUP_INTERVAL";

pub(crate) const ENV_DELETE_CLEANUP_INTERVAL: &str = "S3LITE_DELETE_CLEANUP_INTERVAL";

pub(crate) const ENV_APIO_DIRECT: &str = "S3LITE_API_ODIRECT";

pub(crate) const ENV_API_DISABLE_O_DIRECT: &str = "S3LITE_API_DISABLE_ODIRECT";

pub(crate) const ENV_API_GZIP_OBJECTS: &str = "S3LITE_API_GZIP_OBJECTS";

pub const ENV_API_ROOT_ACCESS: &str = "S3LITE_API_ROOT_ACCESS";

// default config.EnableOn
pub(crate) const ENV_API_SYNC_EVENTS: &str = "S3LITE_API_SYNC_EVENTS";

// default "off"
pub(crate) const ENV_API_OBJECT_MAX_VERSIONS: &str = "S3LITE_API_OBJECT_MAX_VERSIONS";

pub(crate) const ENV_API_OBJECT_MAX_VERSIONS_LEGACY: &str = "_S3LITE_OBJECT_MAX_VERSIONS";

// Deprecated key and ENVs
pub(crate) const API_READY_DEADLINE: &str = "ready_deadline";

pub(crate) const API_REQUESTS_DEADLINE: &str = "requests_deadline";

pub(crate) const API_REPLICATION_WORKERS: &str = "replication_workers";

pub(crate) const API_REPLICATION_FAILED_WORKERS: &str = "replication_failed_workers";

// DefaultKVS - default storage class config
pub static DEFAULT_KVS: std::sync::LazyLock<config::KVS> = std::sync::LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            key: API_REQUESTS_MAX.to_string(),
            value: "0".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_CLUSTER_DEADLINE.to_string(),
            value: "10s".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_CORS_ALLOW_ORIGIN.to_string(),
            value: "*".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_REMOTE_TRANSPORT_DEADLINE.to_string(),
            value: "2h".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_LIST_QUORUM.to_string(),
            value: "strict".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_REPLICATION_PRIORITY.to_string(),
            value: "auto".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_REPLICATION_MAX_WORKERS.to_string(),
            value: "500".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_REPLICATION_MAX_L_WORKERS.to_string(),
            value: "10".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_TRANSITION_WORKERS.to_string(),
            value: "100".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_STALE_UPLOADS_CLEANUP_INTERVAL.to_string(),
            value: "6h".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_STALE_UPLOADS_EXPIRY.to_string(),
            value: "24h".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_DELETE_CLEANUP_INTERVAL.to_string(),
            value: "5m".to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_DISABLE_O_DIRECT.to_string(),
            value: String::new(),
            hidden_if_empty: true,
            ..Default::default()
        },
        config::KV {
            key: API_O_DIRECT.to_string(),
            value: config::ENABLE_ON.to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_GZIP_OBJECTS.to_string(),
            value: config::ENABLE_OFF.to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_ROOT_ACCESS.to_string(),
            value: config::ENABLE_ON.to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_SYNC_EVENTS.to_string(),
            value: config::ENABLE_OFF.to_string(),
            ..Default::default()
        },
        config::KV {
            key: API_OBJECT_MAX_VERSIONS.to_string(),
            value: "9223372036854775807".to_string(),
            ..Default::default()
        },
    ])
});

/// Keys that are tolerated in a stored config but no longer have an effect.
pub(super) const DEPRECATED_KEYS: &[&str] = &[
    API_READY_DEADLINE,
    API_REQUESTS_DEADLINE,
    "extend_list_cache_life",
    API_REPLICATION_WORKERS,
    API_REPLICATION_FAILED_WORKERS,
    "expiry_workers",
    API_MULTIPART_LISTING, // Tolerate the retired key without changing other API settings.
];
