//! PORT OF go-src/internal/config/api/api.go (347 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use crate::pkg::env;
use s3lite_time::{parse_signed_duration, SignedDuration};

// API sub-system constants
pub const apiRequestsMax: &str = "requests_max";
pub const apiClusterDeadline: &str = "cluster_deadline";
pub const apiCorsAllowOrigin: &str = "cors_allow_origin";
pub const apiRemoteTransportDeadline: &str = "remote_transport_deadline";
pub const apiListQuorum: &str = "list_quorum";
pub const apiReplicationPriority: &str = "replication_priority";
pub const apiReplicationMaxWorkers: &str = "replication_max_workers";
pub const apiReplicationMaxLWorkers: &str = "replication_max_lrg_workers";

pub const apiTransitionWorkers: &str = "transition_workers";
pub const apiStaleUploadsCleanupInterval: &str = "stale_uploads_cleanup_interval";
pub const apiStaleUploadsExpiry: &str = "stale_uploads_expiry";
pub const apiMultipartListing: &str = "multipart_listing";
pub const apiDeleteCleanupInterval: &str = "delete_cleanup_interval";
pub const apiDisableODirect: &str = "disable_odirect";
pub const apiODirect: &str = "odirect";
pub const apiGzipObjects: &str = "gzip_objects";
pub const apiRootAccess: &str = "root_access";
pub const apiSyncEvents: &str = "sync_events";
pub const apiObjectMaxVersions: &str = "object_max_versions";

pub const EnvAPIRequestsMax: &str = "S3LITE_API_REQUESTS_MAX";
pub const EnvAPIRequestsDeadline: &str = "S3LITE_API_REQUESTS_DEADLINE";
pub const EnvAPIClusterDeadline: &str = "S3LITE_API_CLUSTER_DEADLINE";
pub const EnvAPICorsAllowOrigin: &str = "S3LITE_API_CORS_ALLOW_ORIGIN";
pub const EnvAPIRemoteTransportDeadline: &str = "S3LITE_API_REMOTE_TRANSPORT_DEADLINE";
pub const EnvAPITransitionWorkers: &str = "S3LITE_API_TRANSITION_WORKERS";
pub const EnvAPIListQuorum: &str = "S3LITE_API_LIST_QUORUM";
pub const EnvAPISecureCiphers: &str = "S3LITE_API_SECURE_CIPHERS"; // default config.EnableOn
pub const EnvAPIReplicationPriority: &str = "S3LITE_API_REPLICATION_PRIORITY";
pub const EnvAPIReplicationMaxWorkers: &str = "S3LITE_API_REPLICATION_MAX_WORKERS";
pub const EnvAPIReplicationMaxLWorkers: &str = "S3LITE_API_REPLICATION_MAX_LRG_WORKERS";

pub const EnvAPIStaleUploadsCleanupInterval: &str = "S3LITE_API_STALE_UPLOADS_CLEANUP_INTERVAL";
pub const EnvAPIStaleUploadsExpiry: &str = "S3LITE_API_STALE_UPLOADS_EXPIRY";
pub const EnvAPIMultipartListing: &str = "S3LITE_API_MULTIPART_LISTING"; // Retired; used only for a startup warning.
pub const EnvAPIDeleteCleanupInterval: &str = "S3LITE_API_DELETE_CLEANUP_INTERVAL";
pub const EnvDeleteCleanupInterval: &str = "S3LITE_DELETE_CLEANUP_INTERVAL";
pub const EnvAPIODirect: &str = "S3LITE_API_ODIRECT";
pub const EnvAPIDisableODirect: &str = "S3LITE_API_DISABLE_ODIRECT";
pub const EnvAPIGzipObjects: &str = "S3LITE_API_GZIP_OBJECTS";
pub const EnvAPIRootAccess: &str = "S3LITE_API_ROOT_ACCESS"; // default config.EnableOn
pub const EnvAPISyncEvents: &str = "S3LITE_API_SYNC_EVENTS"; // default "off"
pub const EnvAPIObjectMaxVersions: &str = "S3LITE_API_OBJECT_MAX_VERSIONS";
pub const EnvAPIObjectMaxVersionsLegacy: &str = "_S3LITE_OBJECT_MAX_VERSIONS";

// Deprecated key and ENVs
pub const apiReadyDeadline: &str = "ready_deadline";
pub const apiRequestsDeadline: &str = "requests_deadline";
pub const apiReplicationWorkers: &str = "replication_workers";
pub const apiReplicationFailedWorkers: &str = "replication_failed_workers";

// DefaultKVS - default storage class config
pub static DefaultKVS: once_cell::sync::Lazy<config::KVS> = once_cell::sync::Lazy::new(|| {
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
            Value: "".to_string(),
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

// LookupConfig - lookup api config and override with valid environment settings if any.
pub fn LookupConfig(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg: Config;
    let deprecatedKeys: Vec<&str> = vec![
        apiReadyDeadline,
        apiRequestsDeadline,
        "extend_list_cache_life",
        apiReplicationWorkers,
        apiReplicationFailedWorkers,
        "expiry_workers",
        apiMultipartListing, // Tolerate the retired key without changing other API settings.
    ];

    let disableODirect = env::Get(EnvAPIDisableODirect, &kvs.Get(apiDisableODirect)) == config::EnableOn;
    let enableODirect = env::Get(EnvAPIODirect, &kvs.Get(apiODirect)) == config::EnableOn;
    let gzipObjects = env::Get(EnvAPIGzipObjects, &kvs.Get(apiGzipObjects)) == config::EnableOn;
    let rootAccess = env::Get(EnvAPIRootAccess, &kvs.Get(apiRootAccess)) == config::EnableOn;

    cfg = Config {
        EnableODirect: enableODirect || !disableODirect,
        GzipObjects: gzipObjects,
        RootAccess: rootAccess,
        ..Default::default()
    };

    let corsAllowOrigin: Vec<String>;
    let corsList = env::Get(EnvAPICorsAllowOrigin, &kvs.Get(apiCorsAllowOrigin));
    if corsList == "" {
        corsAllowOrigin = vec!["*".to_string()]; // defaults to '*'
    } else {
        corsAllowOrigin = corsList.split(',').map(|s| s.to_string()).collect();
        if corsAllowOrigin.iter().any(|s| s == "") {
            return Err(anyhow!("invalid cors value"));
        }
    }
    cfg.CorsAllowOrigin = corsAllowOrigin;

    config::CheckValidKeys(config::APISubSys, &kvs, &DefaultKVS, &deprecatedKeys)?;

    // Check environment variables parameters
    let requestsMax: i64 = env::Get(EnvAPIRequestsMax, &kvs.GetWithDefault(apiRequestsMax, &DefaultKVS)).parse::<i64>()?;

    cfg.RequestsMax = requestsMax;
    if requestsMax < 0 {
        return Err(anyhow!("invalid API max requests value"));
    }

    let clusterDeadline = parse_signed_duration(&env::Get(EnvAPIClusterDeadline, &kvs.GetWithDefault(apiClusterDeadline, &DefaultKVS)))?;
    cfg.ClusterDeadline = clusterDeadline;

    let remoteTransportDeadline = parse_signed_duration(&env::Get(EnvAPIRemoteTransportDeadline, &kvs.GetWithDefault(apiRemoteTransportDeadline, &DefaultKVS)))?;
    cfg.RemoteTransportDeadline = remoteTransportDeadline;

    let listQuorum = env::Get(EnvAPIListQuorum, &kvs.GetWithDefault(apiListQuorum, &DefaultKVS));
    match listQuorum.as_str() {
        "strict" | "optimal" | "reduced" | "disk" | "auto" => {}
        _ => {
            return Err(anyhow!("invalid value {} for list_quorum: will default to 'strict'", listQuorum));
        }
    }
    cfg.ListQuorum = listQuorum;

    let replicationPriority = env::Get(EnvAPIReplicationPriority, &kvs.GetWithDefault(apiReplicationPriority, &DefaultKVS));
    match replicationPriority.as_str() {
        "slow" | "fast" | "auto" => {}
        _ => {
            return Err(anyhow!("invalid value {} for replication_priority", replicationPriority));
        }
    }
    cfg.ReplicationPriority = replicationPriority;
    let replicationMaxWorkers: i64 = env::Get(EnvAPIReplicationMaxWorkers, &kvs.GetWithDefault(apiReplicationMaxWorkers, &DefaultKVS)).parse::<i64>()?;
    if replicationMaxWorkers <= 0 || replicationMaxWorkers > 500 {
        return Err(config::ErrInvalidReplicationWorkersValue(None).Msg("Number of replication workers should be between 1 and 500").into());
    }
    cfg.ReplicationMaxWorkers = replicationMaxWorkers;

    let replicationMaxLWorkers: i64 = env::Get(EnvAPIReplicationMaxLWorkers, &kvs.GetWithDefault(apiReplicationMaxLWorkers, &DefaultKVS)).parse::<i64>()?;
    if replicationMaxLWorkers <= 0 || replicationMaxLWorkers > 10 {
        return Err(config::ErrInvalidReplicationWorkersValue(None).Msg("Number of replication workers for transfers >=128MiB should be between 1 and 10 per node").into());
    }

    cfg.ReplicationMaxLWorkers = replicationMaxLWorkers;

    let transitionWorkers: i64 = env::Get(EnvAPITransitionWorkers, &kvs.GetWithDefault(apiTransitionWorkers, &DefaultKVS)).parse::<i64>()?;
    cfg.TransitionWorkers = transitionWorkers;

    let mut v = env::Get(EnvAPIDeleteCleanupInterval, &kvs.Get(apiDeleteCleanupInterval));
    if v == "" {
        v = env::Get(EnvDeleteCleanupInterval, &kvs.GetWithDefault(apiDeleteCleanupInterval, &DefaultKVS));
    }

    let deleteCleanupInterval = parse_signed_duration(&v)?;
    cfg.DeleteCleanupInterval = deleteCleanupInterval;

    let staleUploadsCleanupInterval = parse_signed_duration(&env::Get(EnvAPIStaleUploadsCleanupInterval, &kvs.GetWithDefault(apiStaleUploadsCleanupInterval, &DefaultKVS)))?;
    cfg.StaleUploadsCleanupInterval = staleUploadsCleanupInterval;

    let staleUploadsExpiry = parse_signed_duration(&env::Get(EnvAPIStaleUploadsExpiry, &kvs.GetWithDefault(apiStaleUploadsExpiry, &DefaultKVS)))?;
    cfg.StaleUploadsExpiry = staleUploadsExpiry;

    cfg.SyncEvents = env::Get(EnvAPISyncEvents, &kvs.Get(apiSyncEvents)) == config::EnableOn;

    let mut maxVerStr = env::Get(EnvAPIObjectMaxVersions, "");
    if maxVerStr == "" {
        maxVerStr = env::Get(EnvAPIObjectMaxVersionsLegacy, &kvs.Get(apiObjectMaxVersions));
    }
    if maxVerStr != "" {
        let maxVersions: i64 = maxVerStr.parse::<i64>()?;
        if maxVersions <= 0 {
            return Err(anyhow!("invalid object max versions value: {}", maxVersions));
        }
        cfg.ObjectMaxVersions = maxVersions;
    } else {
        cfg.ObjectMaxVersions = i64::MAX;
    }

    Ok(cfg)
}
