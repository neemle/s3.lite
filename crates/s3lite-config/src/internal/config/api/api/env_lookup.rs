use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::config;
use crate::pkg::env;
use s3lite_time::{SignedDuration, parse_signed_duration};
use crate::internal::config::api::api::constants::{API_CLUSTER_DEADLINE, API_CORS_ALLOW_ORIGIN, API_DELETE_CLEANUP_INTERVAL, API_DISABLE_O_DIRECT, API_GZIP_OBJECTS, API_LIST_QUORUM, API_OBJECT_MAX_VERSIONS, API_O_DIRECT, API_REMOTE_TRANSPORT_DEADLINE, API_REPLICATION_MAX_L_WORKERS, API_REPLICATION_MAX_WORKERS, API_REPLICATION_PRIORITY, API_REQUESTS_MAX, API_ROOT_ACCESS, API_STALE_UPLOADS_CLEANUP_INTERVAL, API_STALE_UPLOADS_EXPIRY, API_SYNC_EVENTS, API_TRANSITION_WORKERS, DEFAULT_KVS, DEPRECATED_KEYS, ENV_APIO_DIRECT, ENV_API_CLUSTER_DEADLINE, ENV_API_CORS_ALLOW_ORIGIN, ENV_API_DELETE_CLEANUP_INTERVAL, ENV_API_DISABLE_O_DIRECT, ENV_API_GZIP_OBJECTS, ENV_API_LIST_QUORUM, ENV_API_OBJECT_MAX_VERSIONS, ENV_API_OBJECT_MAX_VERSIONS_LEGACY, ENV_API_REMOTE_TRANSPORT_DEADLINE, ENV_API_REPLICATION_MAX_L_WORKERS, ENV_API_REPLICATION_MAX_WORKERS, ENV_API_REPLICATION_PRIORITY, ENV_API_REQUESTS_MAX, ENV_API_ROOT_ACCESS, ENV_API_STALE_UPLOADS_CLEANUP_INTERVAL, ENV_API_STALE_UPLOADS_EXPIRY, ENV_API_SYNC_EVENTS, ENV_API_TRANSITION_WORKERS, ENV_DELETE_CLEANUP_INTERVAL};
use crate::internal::config::api::api::config::Config;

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
