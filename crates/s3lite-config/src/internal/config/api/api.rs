//! PORT OF go-src/internal/config/api/api.go (347 lines)
#![warn(unused_must_use)]
use crate::prelude::*;
use crate::internal::config;
use crate::pkg::env;
use s3lite_time::{parse_signed_duration, SignedDuration};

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
pub const ENV_API_SECURE_CIPHERS: &str = "S3LITE_API_SECURE_CIPHERS"; // default config.EnableOn
pub(crate) const ENV_API_REPLICATION_PRIORITY: &str = "S3LITE_API_REPLICATION_PRIORITY";
pub(crate) const ENV_API_REPLICATION_MAX_WORKERS: &str = "S3LITE_API_REPLICATION_MAX_WORKERS";
pub(crate) const ENV_API_REPLICATION_MAX_L_WORKERS: &str = "S3LITE_API_REPLICATION_MAX_LRG_WORKERS";

pub(crate) const ENV_API_STALE_UPLOADS_CLEANUP_INTERVAL: &str = "S3LITE_API_STALE_UPLOADS_CLEANUP_INTERVAL";
pub(crate) const ENV_API_STALE_UPLOADS_EXPIRY: &str = "S3LITE_API_STALE_UPLOADS_EXPIRY";
pub const ENV_API_MULTIPART_LISTING: &str = "S3LITE_API_MULTIPART_LISTING"; // Retired; used only for a startup warning.
pub(crate) const ENV_API_DELETE_CLEANUP_INTERVAL: &str = "S3LITE_API_DELETE_CLEANUP_INTERVAL";
pub(crate) const ENV_DELETE_CLEANUP_INTERVAL: &str = "S3LITE_DELETE_CLEANUP_INTERVAL";
pub(crate) const ENV_APIO_DIRECT: &str = "S3LITE_API_ODIRECT";
pub(crate) const ENV_API_DISABLE_O_DIRECT: &str = "S3LITE_API_DISABLE_ODIRECT";
pub(crate) const ENV_API_GZIP_OBJECTS: &str = "S3LITE_API_GZIP_OBJECTS";
pub const ENV_API_ROOT_ACCESS: &str = "S3LITE_API_ROOT_ACCESS"; // default config.EnableOn
pub(crate) const ENV_API_SYNC_EVENTS: &str = "S3LITE_API_SYNC_EVENTS"; // default "off"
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

// Config storage class configuration
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(rename = "requests_max")]
    pub requests_max: i64,
    #[serde(rename = "cluster_deadline")]
    pub cluster_deadline: SignedDuration,
    #[serde(rename = "cors_allow_origin")]
    pub cors_allow_origin: Vec<String>,
    #[serde(rename = "remote_transport_deadline")]
    pub remote_transport_deadline: SignedDuration,
    #[serde(rename = "list_quorum")]
    pub list_quorum: String,
    #[serde(rename = "replication_priority")]
    pub replication_priority: String,
    #[serde(rename = "replication_max_workers")]
    pub replication_max_workers: i64,
    #[serde(rename = "replication_max_lrg_workers")]
    pub replication_max_l_workers: i64,
    #[serde(rename = "transition_workers")]
    pub transition_workers: i64,
    #[serde(rename = "stale_uploads_cleanup_interval")]
    pub stale_uploads_cleanup_interval: SignedDuration,
    #[serde(rename = "stale_uploads_expiry")]
    pub stale_uploads_expiry: SignedDuration,
    #[serde(rename = "delete_cleanup_interval")]
    pub delete_cleanup_interval: SignedDuration,
    #[serde(rename = "enable_odirect")]
    pub enable_o_direct: bool,
    #[serde(rename = "gzip_objects")]
    pub gzip_objects: bool,
    #[serde(rename = "root_access")]
    pub root_access: bool,
    #[serde(rename = "sync_events")]
    pub sync_events: bool,
    #[serde(rename = "object_max_versions")]
    pub object_max_versions: i64,
}

impl Config {
    // UnmarshalJSON - Validate SS and RRS parity when unmarshalling JSON.
    pub fn unmarshal_json(&mut self, data: &[u8]) -> Result<()> {
        // type Alias Config; aux := &struct{ *Alias }{ Alias: (*Alias)(sCfg) }
        // TODO(port): Go decodes into the existing struct (unset fields keep their values); here unset fields take Default.
        *self = serde_json::from_slice::<Config>(data)?;
        Ok(())
    }
}

/// Keys that are tolerated in a stored config but no longer have an effect.
const DEPRECATED_KEYS: &[&str] = &[
    API_READY_DEADLINE,
    API_REQUESTS_DEADLINE,
    "extend_list_cache_life",
    API_REPLICATION_WORKERS,
    API_REPLICATION_FAILED_WORKERS,
    "expiry_workers",
    API_MULTIPART_LISTING, // Tolerate the retired key without changing other API settings.
];

/// The value of an env var, else the KVS value of the key (its default when unset).
fn env_param(kvs: &config::KVS, env_name: &str, key: &str) -> String {
    env::get_value(env_name, &kvs.get_with_default(key, &DEFAULT_KVS))
}

/// A signed duration from the env var or the KVS.
fn env_duration(kvs: &config::KVS, env_name: &str, key: &str) -> Result<SignedDuration> {
    Ok(parse_signed_duration(&env_param(kvs, env_name, key))?)
}

/// A whole number from the env var or the KVS.
fn env_int(kvs: &config::KVS, env_name: &str, key: &str) -> Result<i64> {
    Ok(env_param(kvs, env_name, key).parse::<i64>()?)
}

// LookupConfig - lookup api config and override with valid environment settings if any.
pub fn lookup_config(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let disable_o_direct = env::get_value(ENV_API_DISABLE_O_DIRECT, &kvs.get_value(API_DISABLE_O_DIRECT)) == config::ENABLE_ON;
    let enable_o_direct = env::get_value(ENV_APIO_DIRECT, &kvs.get_value(API_O_DIRECT)) == config::ENABLE_ON;
    let gzip_objects = env::get_value(ENV_API_GZIP_OBJECTS, &kvs.get_value(API_GZIP_OBJECTS)) == config::ENABLE_ON;
    let root_access = env::get_value(ENV_API_ROOT_ACCESS, &kvs.get_value(API_ROOT_ACCESS)) == config::ENABLE_ON;

    let mut cfg = Config {
        enable_o_direct: enable_o_direct || !disable_o_direct,
        gzip_objects: gzip_objects,
        root_access: root_access,
        ..Default::default()
    };
    cfg.cors_allow_origin = lookup_cors_allow_origin(&kvs)?;

    config::check_valid_keys(config::API_SUB_SYS, &kvs, &DEFAULT_KVS, DEPRECATED_KEYS)?;

    apply_limits(&mut cfg, &kvs)?;
    apply_replication(&mut cfg, &kvs)?;
    apply_cleanup(&mut cfg, &kvs)?;
    cfg.sync_events = env::get_value(ENV_API_SYNC_EVENTS, &kvs.get_value(API_SYNC_EVENTS)) == config::ENABLE_ON;
    cfg.object_max_versions = lookup_object_max_versions(&kvs)?;

    Ok(cfg)
}

/// The allowed CORS origins: the listed ones, or `*` when none is set.
fn lookup_cors_allow_origin(kvs: &config::KVS) -> Result<Vec<String>> {
    let cors_list = env::get_value(ENV_API_CORS_ALLOW_ORIGIN, &kvs.get_value(API_CORS_ALLOW_ORIGIN));
    if cors_list == "" {
        return Ok(vec!["*".to_string()]); // defaults to '*'
    }
    let cors_allow_origin: Vec<String> = cors_list.split(',').map(std::string::ToString::to_string).collect();
    if cors_allow_origin.iter().any(|origin| origin == "") {
        return Err(anyhow!("invalid cors value"));
    }
    Ok(cors_allow_origin)
}

/// Request limits, deadlines and the list quorum.
fn apply_limits(cfg: &mut Config, kvs: &config::KVS) -> Result<()> {
    // Check environment variables parameters
    let requests_max = env_int(kvs, ENV_API_REQUESTS_MAX, API_REQUESTS_MAX)?;
    cfg.requests_max = requests_max;
    if requests_max < 0 {
        return Err(anyhow!("invalid API max requests value"));
    }
    cfg.cluster_deadline = env_duration(kvs, ENV_API_CLUSTER_DEADLINE, API_CLUSTER_DEADLINE)?;
    cfg.remote_transport_deadline = env_duration(kvs, ENV_API_REMOTE_TRANSPORT_DEADLINE, API_REMOTE_TRANSPORT_DEADLINE)?;

    let list_quorum = env_param(kvs, ENV_API_LIST_QUORUM, API_LIST_QUORUM);
    if !matches!(list_quorum.as_str(), "strict" | "optimal" | "reduced" | "disk" | "auto") {
        return Err(anyhow!("invalid value {} for list_quorum: will default to 'strict'", list_quorum));
    }
    cfg.list_quorum = list_quorum;
    Ok(())
}

/// The replication priority, the replication worker counts and the transition workers.
fn apply_replication(cfg: &mut Config, kvs: &config::KVS) -> Result<()> {
    let replication_priority = env_param(kvs, ENV_API_REPLICATION_PRIORITY, API_REPLICATION_PRIORITY);
    if !matches!(replication_priority.as_str(), "slow" | "fast" | "auto") {
        return Err(anyhow!("invalid value {} for replication_priority", replication_priority));
    }
    cfg.replication_priority = replication_priority;
    let replication_max_workers = env_int(kvs, ENV_API_REPLICATION_MAX_WORKERS, API_REPLICATION_MAX_WORKERS)?;
    if replication_max_workers <= 0 || replication_max_workers > 500 {
        return Err(config::err_invalid_replication_workers_value(None)
            .msg("Number of replication workers should be between 1 and 500")
            .into());
    }
    cfg.replication_max_workers = replication_max_workers;

    let replication_max_l_workers = env_int(kvs, ENV_API_REPLICATION_MAX_L_WORKERS, API_REPLICATION_MAX_L_WORKERS)?;
    if replication_max_l_workers <= 0 || replication_max_l_workers > 10 {
        return Err(config::err_invalid_replication_workers_value(None)
            .msg("Number of replication workers for transfers >=128MiB should be between 1 and 10 per node")
            .into());
    }
    cfg.replication_max_l_workers = replication_max_l_workers;

    cfg.transition_workers = env_int(kvs, ENV_API_TRANSITION_WORKERS, API_TRANSITION_WORKERS)?;
    Ok(())
}

/// The delete cleanup and stale upload cleanup intervals.
fn apply_cleanup(cfg: &mut Config, kvs: &config::KVS) -> Result<()> {
    let mut value = env::get_value(ENV_API_DELETE_CLEANUP_INTERVAL, &kvs.get_value(API_DELETE_CLEANUP_INTERVAL));
    if value == "" {
        value = env::get_value(ENV_DELETE_CLEANUP_INTERVAL, &kvs.get_with_default(API_DELETE_CLEANUP_INTERVAL, &DEFAULT_KVS));
    }
    cfg.delete_cleanup_interval = parse_signed_duration(&value)?;
    cfg.stale_uploads_cleanup_interval =
        env_duration(kvs, ENV_API_STALE_UPLOADS_CLEANUP_INTERVAL, API_STALE_UPLOADS_CLEANUP_INTERVAL)?;
    cfg.stale_uploads_expiry = env_duration(kvs, ENV_API_STALE_UPLOADS_EXPIRY, API_STALE_UPLOADS_EXPIRY)?;
    Ok(())
}

/// The maximum number of versions per object (unlimited when unset).
fn lookup_object_max_versions(kvs: &config::KVS) -> Result<i64> {
    let mut max_ver_str = env::get_value(ENV_API_OBJECT_MAX_VERSIONS, "");
    if max_ver_str == "" {
        max_ver_str = env::get_value(ENV_API_OBJECT_MAX_VERSIONS_LEGACY, &kvs.get_value(API_OBJECT_MAX_VERSIONS));
    }
    if max_ver_str == "" {
        return Ok(i64::MAX);
    }
    let max_versions: i64 = max_ver_str.parse::<i64>()?;
    if max_versions <= 0 {
        return Err(anyhow!("invalid object max versions value: {}", max_versions));
    }
    Ok(max_versions)
}
