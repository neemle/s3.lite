//! PORT OF go-src/internal/config/api/api.go (347 lines)
#![warn(unused_must_use)]
use crate::prelude::*;
use crate::internal::config;
use crate::pkg::env;
use s3lite_time::{parse_signed_duration, SignedDuration};

// API sub-system constants
pub(crate) const apiRequestsMax: &str = "requests_max";
pub(crate) const apiClusterDeadline: &str = "cluster_deadline";
pub(crate) const apiCorsAllowOrigin: &str = "cors_allow_origin";
pub(crate) const apiRemoteTransportDeadline: &str = "remote_transport_deadline";
pub(crate) const apiListQuorum: &str = "list_quorum";
pub(crate) const apiReplicationPriority: &str = "replication_priority";
pub(crate) const apiReplicationMaxWorkers: &str = "replication_max_workers";
pub(crate) const apiReplicationMaxLWorkers: &str = "replication_max_lrg_workers";

pub(crate) const apiTransitionWorkers: &str = "transition_workers";
pub(crate) const apiStaleUploadsCleanupInterval: &str = "stale_uploads_cleanup_interval";
pub(crate) const apiStaleUploadsExpiry: &str = "stale_uploads_expiry";
pub(crate) const apiMultipartListing: &str = "multipart_listing";
pub(crate) const apiDeleteCleanupInterval: &str = "delete_cleanup_interval";
pub(crate) const apiDisableODirect: &str = "disable_odirect";
pub(crate) const apiODirect: &str = "odirect";
pub(crate) const apiGzipObjects: &str = "gzip_objects";
pub(crate) const apiRootAccess: &str = "root_access";
pub(crate) const apiSyncEvents: &str = "sync_events";
pub(crate) const apiObjectMaxVersions: &str = "object_max_versions";

pub(crate) const EnvAPIRequestsMax: &str = "S3LITE_API_REQUESTS_MAX";
pub(crate) const EnvAPIClusterDeadline: &str = "S3LITE_API_CLUSTER_DEADLINE";
pub(crate) const EnvAPICorsAllowOrigin: &str = "S3LITE_API_CORS_ALLOW_ORIGIN";
pub(crate) const EnvAPIRemoteTransportDeadline: &str = "S3LITE_API_REMOTE_TRANSPORT_DEADLINE";
pub(crate) const EnvAPITransitionWorkers: &str = "S3LITE_API_TRANSITION_WORKERS";
pub(crate) const EnvAPIListQuorum: &str = "S3LITE_API_LIST_QUORUM";
pub const EnvAPISecureCiphers: &str = "S3LITE_API_SECURE_CIPHERS"; // default config.EnableOn
pub(crate) const EnvAPIReplicationPriority: &str = "S3LITE_API_REPLICATION_PRIORITY";
pub(crate) const EnvAPIReplicationMaxWorkers: &str = "S3LITE_API_REPLICATION_MAX_WORKERS";
pub(crate) const EnvAPIReplicationMaxLWorkers: &str = "S3LITE_API_REPLICATION_MAX_LRG_WORKERS";

pub(crate) const EnvAPIStaleUploadsCleanupInterval: &str = "S3LITE_API_STALE_UPLOADS_CLEANUP_INTERVAL";
pub(crate) const EnvAPIStaleUploadsExpiry: &str = "S3LITE_API_STALE_UPLOADS_EXPIRY";
pub const EnvAPIMultipartListing: &str = "S3LITE_API_MULTIPART_LISTING"; // Retired; used only for a startup warning.
pub(crate) const EnvAPIDeleteCleanupInterval: &str = "S3LITE_API_DELETE_CLEANUP_INTERVAL";
pub(crate) const EnvDeleteCleanupInterval: &str = "S3LITE_DELETE_CLEANUP_INTERVAL";
pub(crate) const EnvAPIODirect: &str = "S3LITE_API_ODIRECT";
pub(crate) const EnvAPIDisableODirect: &str = "S3LITE_API_DISABLE_ODIRECT";
pub(crate) const EnvAPIGzipObjects: &str = "S3LITE_API_GZIP_OBJECTS";
pub const EnvAPIRootAccess: &str = "S3LITE_API_ROOT_ACCESS"; // default config.EnableOn
pub(crate) const EnvAPISyncEvents: &str = "S3LITE_API_SYNC_EVENTS"; // default "off"
pub(crate) const EnvAPIObjectMaxVersions: &str = "S3LITE_API_OBJECT_MAX_VERSIONS";
pub(crate) const EnvAPIObjectMaxVersionsLegacy: &str = "_S3LITE_OBJECT_MAX_VERSIONS";

// Deprecated key and ENVs
pub(crate) const apiReadyDeadline: &str = "ready_deadline";
pub(crate) const apiRequestsDeadline: &str = "requests_deadline";
pub(crate) const apiReplicationWorkers: &str = "replication_workers";
pub(crate) const apiReplicationFailedWorkers: &str = "replication_failed_workers";

// DefaultKVS - default storage class config
pub static DefaultKVS: std::sync::LazyLock<config::KVS> = std::sync::LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            Key: apiRequestsMax.to_string(),
            Value: "0".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiClusterDeadline.to_string(),
            Value: "10s".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiCorsAllowOrigin.to_string(),
            Value: "*".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiRemoteTransportDeadline.to_string(),
            Value: "2h".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiListQuorum.to_string(),
            Value: "strict".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiReplicationPriority.to_string(),
            Value: "auto".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiReplicationMaxWorkers.to_string(),
            Value: "500".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiReplicationMaxLWorkers.to_string(),
            Value: "10".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiTransitionWorkers.to_string(),
            Value: "100".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiStaleUploadsCleanupInterval.to_string(),
            Value: "6h".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiStaleUploadsExpiry.to_string(),
            Value: "24h".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiDeleteCleanupInterval.to_string(),
            Value: "5m".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiDisableODirect.to_string(),
            Value: String::new(),
            HiddenIfEmpty: true,
            ..Default::default()
        },
        config::KV {
            Key: apiODirect.to_string(),
            Value: config::EnableOn.to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiGzipObjects.to_string(),
            Value: config::EnableOff.to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiRootAccess.to_string(),
            Value: config::EnableOn.to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiSyncEvents.to_string(),
            Value: config::EnableOff.to_string(),
            ..Default::default()
        },
        config::KV {
            Key: apiObjectMaxVersions.to_string(),
            Value: "9223372036854775807".to_string(),
            ..Default::default()
        },
    ])
});

// Config storage class configuration
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(rename = "requests_max")]
    pub RequestsMax: i64,
    #[serde(rename = "cluster_deadline")]
    pub ClusterDeadline: SignedDuration,
    #[serde(rename = "cors_allow_origin")]
    pub CorsAllowOrigin: Vec<String>,
    #[serde(rename = "remote_transport_deadline")]
    pub RemoteTransportDeadline: SignedDuration,
    #[serde(rename = "list_quorum")]
    pub ListQuorum: String,
    #[serde(rename = "replication_priority")]
    pub ReplicationPriority: String,
    #[serde(rename = "replication_max_workers")]
    pub ReplicationMaxWorkers: i64,
    #[serde(rename = "replication_max_lrg_workers")]
    pub ReplicationMaxLWorkers: i64,
    #[serde(rename = "transition_workers")]
    pub TransitionWorkers: i64,
    #[serde(rename = "stale_uploads_cleanup_interval")]
    pub StaleUploadsCleanupInterval: SignedDuration,
    #[serde(rename = "stale_uploads_expiry")]
    pub StaleUploadsExpiry: SignedDuration,
    #[serde(rename = "delete_cleanup_interval")]
    pub DeleteCleanupInterval: SignedDuration,
    #[serde(rename = "enable_odirect")]
    pub EnableODirect: bool,
    #[serde(rename = "gzip_objects")]
    pub GzipObjects: bool,
    #[serde(rename = "root_access")]
    pub RootAccess: bool,
    #[serde(rename = "sync_events")]
    pub SyncEvents: bool,
    #[serde(rename = "object_max_versions")]
    pub ObjectMaxVersions: i64,
}

impl Config {
    // UnmarshalJSON - Validate SS and RRS parity when unmarshalling JSON.
    pub fn UnmarshalJSON(&mut self, data: &[u8]) -> Result<()> {
        // type Alias Config; aux := &struct{ *Alias }{ Alias: (*Alias)(sCfg) }
        // TODO(port): Go decodes into the existing struct (unset fields keep their values); here unset fields take Default.
        *self = serde_json::from_slice::<Config>(data)?;
        Ok(())
    }
}

/// Keys that are tolerated in a stored config but no longer have an effect.
const deprecatedKeys: &[&str] = &[
    apiReadyDeadline,
    apiRequestsDeadline,
    "extend_list_cache_life",
    apiReplicationWorkers,
    apiReplicationFailedWorkers,
    "expiry_workers",
    apiMultipartListing, // Tolerate the retired key without changing other API settings.
];

/// The value of an env var, else the KVS value of the key (its default when unset).
fn envParam(kvs: &config::KVS, envName: &str, key: &str) -> String {
    env::Get(envName, &kvs.GetWithDefault(key, &DefaultKVS))
}

/// A signed duration from the env var or the KVS.
fn envDuration(kvs: &config::KVS, envName: &str, key: &str) -> Result<SignedDuration> {
    Ok(parse_signed_duration(&envParam(kvs, envName, key))?)
}

/// A whole number from the env var or the KVS.
fn envInt(kvs: &config::KVS, envName: &str, key: &str) -> Result<i64> {
    Ok(envParam(kvs, envName, key).parse::<i64>()?)
}

// LookupConfig - lookup api config and override with valid environment settings if any.
pub fn LookupConfig(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let disableODirect = env::Get(EnvAPIDisableODirect, &kvs.Get(apiDisableODirect)) == config::EnableOn;
    let enableODirect = env::Get(EnvAPIODirect, &kvs.Get(apiODirect)) == config::EnableOn;
    let gzipObjects = env::Get(EnvAPIGzipObjects, &kvs.Get(apiGzipObjects)) == config::EnableOn;
    let rootAccess = env::Get(EnvAPIRootAccess, &kvs.Get(apiRootAccess)) == config::EnableOn;

    let mut cfg = Config {
        EnableODirect: enableODirect || !disableODirect,
        GzipObjects: gzipObjects,
        RootAccess: rootAccess,
        ..Default::default()
    };
    cfg.CorsAllowOrigin = lookupCorsAllowOrigin(&kvs)?;

    config::CheckValidKeys(config::APISubSys, &kvs, &DefaultKVS, deprecatedKeys)?;

    applyLimits(&mut cfg, &kvs)?;
    applyReplication(&mut cfg, &kvs)?;
    applyCleanup(&mut cfg, &kvs)?;
    cfg.SyncEvents = env::Get(EnvAPISyncEvents, &kvs.Get(apiSyncEvents)) == config::EnableOn;
    cfg.ObjectMaxVersions = lookupObjectMaxVersions(&kvs)?;

    Ok(cfg)
}

/// The allowed CORS origins: the listed ones, or `*` when none is set.
fn lookupCorsAllowOrigin(kvs: &config::KVS) -> Result<Vec<String>> {
    let corsList = env::Get(EnvAPICorsAllowOrigin, &kvs.Get(apiCorsAllowOrigin));
    if corsList == "" {
        return Ok(vec!["*".to_string()]); // defaults to '*'
    }
    let corsAllowOrigin: Vec<String> = corsList.split(',').map(std::string::ToString::to_string).collect();
    if corsAllowOrigin.iter().any(|s| s == "") {
        return Err(anyhow!("invalid cors value"));
    }
    Ok(corsAllowOrigin)
}

/// Request limits, deadlines and the list quorum.
fn applyLimits(cfg: &mut Config, kvs: &config::KVS) -> Result<()> {
    // Check environment variables parameters
    let requestsMax = envInt(kvs, EnvAPIRequestsMax, apiRequestsMax)?;
    cfg.RequestsMax = requestsMax;
    if requestsMax < 0 {
        return Err(anyhow!("invalid API max requests value"));
    }
    cfg.ClusterDeadline = envDuration(kvs, EnvAPIClusterDeadline, apiClusterDeadline)?;
    cfg.RemoteTransportDeadline = envDuration(kvs, EnvAPIRemoteTransportDeadline, apiRemoteTransportDeadline)?;

    let listQuorum = envParam(kvs, EnvAPIListQuorum, apiListQuorum);
    if !matches!(listQuorum.as_str(), "strict" | "optimal" | "reduced" | "disk" | "auto") {
        return Err(anyhow!("invalid value {} for list_quorum: will default to 'strict'", listQuorum));
    }
    cfg.ListQuorum = listQuorum;
    Ok(())
}

/// The replication priority, the replication worker counts and the transition workers.
fn applyReplication(cfg: &mut Config, kvs: &config::KVS) -> Result<()> {
    let replicationPriority = envParam(kvs, EnvAPIReplicationPriority, apiReplicationPriority);
    if !matches!(replicationPriority.as_str(), "slow" | "fast" | "auto") {
        return Err(anyhow!("invalid value {} for replication_priority", replicationPriority));
    }
    cfg.ReplicationPriority = replicationPriority;
    let replicationMaxWorkers = envInt(kvs, EnvAPIReplicationMaxWorkers, apiReplicationMaxWorkers)?;
    if replicationMaxWorkers <= 0 || replicationMaxWorkers > 500 {
        return Err(config::ErrInvalidReplicationWorkersValue(None)
            .Msg("Number of replication workers should be between 1 and 500")
            .into());
    }
    cfg.ReplicationMaxWorkers = replicationMaxWorkers;

    let replicationMaxLWorkers = envInt(kvs, EnvAPIReplicationMaxLWorkers, apiReplicationMaxLWorkers)?;
    if replicationMaxLWorkers <= 0 || replicationMaxLWorkers > 10 {
        return Err(config::ErrInvalidReplicationWorkersValue(None)
            .Msg("Number of replication workers for transfers >=128MiB should be between 1 and 10 per node")
            .into());
    }
    cfg.ReplicationMaxLWorkers = replicationMaxLWorkers;

    cfg.TransitionWorkers = envInt(kvs, EnvAPITransitionWorkers, apiTransitionWorkers)?;
    Ok(())
}

/// The delete cleanup and stale upload cleanup intervals.
fn applyCleanup(cfg: &mut Config, kvs: &config::KVS) -> Result<()> {
    let mut v = env::Get(EnvAPIDeleteCleanupInterval, &kvs.Get(apiDeleteCleanupInterval));
    if v == "" {
        v = env::Get(EnvDeleteCleanupInterval, &kvs.GetWithDefault(apiDeleteCleanupInterval, &DefaultKVS));
    }
    cfg.DeleteCleanupInterval = parse_signed_duration(&v)?;
    cfg.StaleUploadsCleanupInterval =
        envDuration(kvs, EnvAPIStaleUploadsCleanupInterval, apiStaleUploadsCleanupInterval)?;
    cfg.StaleUploadsExpiry = envDuration(kvs, EnvAPIStaleUploadsExpiry, apiStaleUploadsExpiry)?;
    Ok(())
}

/// The maximum number of versions per object (unlimited when unset).
fn lookupObjectMaxVersions(kvs: &config::KVS) -> Result<i64> {
    let mut maxVerStr = env::Get(EnvAPIObjectMaxVersions, "");
    if maxVerStr == "" {
        maxVerStr = env::Get(EnvAPIObjectMaxVersionsLegacy, &kvs.Get(apiObjectMaxVersions));
    }
    if maxVerStr == "" {
        return Ok(i64::MAX);
    }
    let maxVersions: i64 = maxVerStr.parse::<i64>()?;
    if maxVersions <= 0 {
        return Err(anyhow!("invalid object max versions value: {}", maxVersions));
    }
    Ok(maxVersions)
}
