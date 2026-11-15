//! PORT OF go-src/internal/config/api/help.go (120 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

// Help holds configuration keys and their default values for api subsystem.
pub static Help: once_cell::sync::Lazy<config::HelpKVS> = once_cell::sync::Lazy::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: apiRequestsMax.to_string(),
            Description: "set the maximum number of concurrent requests (default: auto)".to_string(),
            Optional: true,
            Type: "number".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiClusterDeadline.to_string(),
            Description: "set the deadline for cluster readiness check".to_string() + &defaultHelpPostfix(apiClusterDeadline),
            Optional: true,
            Type: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiCorsAllowOrigin.to_string(),
            Description: "set comma separated list of origins allowed for CORS requests".to_string() + &defaultHelpPostfix(apiCorsAllowOrigin),
            Optional: true,
            Type: "csv".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiRemoteTransportDeadline.to_string(),
            Description: "set the deadline for API requests on remote transports while proxying between federated instances e.g. \"2h\"".to_string() + &defaultHelpPostfix(apiRemoteTransportDeadline),
            Optional: true,
            Type: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiListQuorum.to_string(),
            Description: "set the acceptable quorum expected for list operations e.g. \"optimal\", \"reduced\", \"disk\", \"strict\", \"auto\"".to_string() + &defaultHelpPostfix(apiListQuorum),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiReplicationPriority.to_string(),
            Description: "set replication priority".to_string() + &defaultHelpPostfix(apiReplicationPriority),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiReplicationMaxWorkers.to_string(),
            Description: "set the maximum number of replication workers".to_string() + &defaultHelpPostfix(apiReplicationMaxWorkers),
            Optional: true,
            Type: "number".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiTransitionWorkers.to_string(),
            Description: "set the number of transition workers".to_string() + &defaultHelpPostfix(apiTransitionWorkers),
            Optional: true,
            Type: "number".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiStaleUploadsExpiry.to_string(),
            Description: "set to expire stale multipart uploads older than this values".to_string() + &defaultHelpPostfix(apiStaleUploadsExpiry),
            Optional: true,
            Type: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiStaleUploadsCleanupInterval.to_string(),
            Description: "set to change intervals when stale multipart uploads are expired".to_string() + &defaultHelpPostfix(apiStaleUploadsCleanupInterval),
            Optional: true,
            Type: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiDeleteCleanupInterval.to_string(),
            Description: "set to change intervals when deleted objects are permanently deleted from \".trash\" folder".to_string() + &defaultHelpPostfix(apiDeleteCleanupInterval),
            Optional: true,
            Type: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiODirect.to_string(),
            Description: "set to enable or disable O_DIRECT for writes under special conditions. NOTE: do not disable O_DIRECT without prior testing".to_string() + &defaultHelpPostfix(apiODirect),
            Optional: true,
            Type: "boolean".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiRootAccess.to_string(),
            Description: "turn 'off' root credential access for all API calls including s3, admin operations".to_string() + &defaultHelpPostfix(apiRootAccess),
            Optional: true,
            Type: "boolean".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiSyncEvents.to_string(),
            Description: "set to enable synchronous bucket notifications".to_string() + &defaultHelpPostfix(apiSyncEvents),
            Optional: true,
            Type: "boolean".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: apiObjectMaxVersions.to_string(),
            Description: "set max allowed number of versions per object".to_string() + &defaultHelpPostfix(apiObjectMaxVersions),
            Optional: true,
            Type: "number".to_string(),
            ..Default::default()
        },
    ])
});
