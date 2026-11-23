//! PORT OF go-src/internal/config/api/help.go (120 lines)
#![warn(unused_must_use)]
use crate::internal::config::api::api::{
    API_CLUSTER_DEADLINE, API_CORS_ALLOW_ORIGIN, API_DELETE_CLEANUP_INTERVAL, API_LIST_QUORUM,
    API_OBJECT_MAX_VERSIONS, API_O_DIRECT, API_REMOTE_TRANSPORT_DEADLINE,
    API_REPLICATION_MAX_WORKERS, API_REPLICATION_PRIORITY, API_REQUESTS_MAX, API_ROOT_ACCESS,
    API_STALE_UPLOADS_CLEANUP_INTERVAL, API_STALE_UPLOADS_EXPIRY, API_SYNC_EVENTS,
    API_TRANSITION_WORKERS, DEFAULT_KVS,
};
use base64::Engine as _;
use crate::internal::config;

pub fn default_help_postfix(key: &str) -> String {
    config::default_help_postfix(&DEFAULT_KVS, key)
}

// Help holds configuration keys and their default values for api subsystem.
pub static HELP: std::sync::LazyLock<config::HelpKVS> = std::sync::LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            key: API_REQUESTS_MAX.to_string(),
            description: "set the maximum number of concurrent requests (default: auto)".to_string(),
            optional: true,
            type_: "number".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_CLUSTER_DEADLINE.to_string(),
            description: "set the deadline for cluster readiness check".to_string() + &default_help_postfix(API_CLUSTER_DEADLINE),
            optional: true,
            type_: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_CORS_ALLOW_ORIGIN.to_string(),
            description: "set comma separated list of origins allowed for CORS requests".to_string() + &default_help_postfix(API_CORS_ALLOW_ORIGIN),
            optional: true,
            type_: "csv".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_REMOTE_TRANSPORT_DEADLINE.to_string(),
            description: "set the deadline for API requests on remote transports while proxying between federated instances e.g. \"2h\"".to_string() + &default_help_postfix(API_REMOTE_TRANSPORT_DEADLINE),
            optional: true,
            type_: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_LIST_QUORUM.to_string(),
            description: "set the acceptable quorum expected for list operations e.g. \"optimal\", \"reduced\", \"disk\", \"strict\", \"auto\"".to_string() + &default_help_postfix(API_LIST_QUORUM),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_REPLICATION_PRIORITY.to_string(),
            description: "set replication priority".to_string() + &default_help_postfix(API_REPLICATION_PRIORITY),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_REPLICATION_MAX_WORKERS.to_string(),
            description: "set the maximum number of replication workers".to_string() + &default_help_postfix(API_REPLICATION_MAX_WORKERS),
            optional: true,
            type_: "number".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_TRANSITION_WORKERS.to_string(),
            description: "set the number of transition workers".to_string() + &default_help_postfix(API_TRANSITION_WORKERS),
            optional: true,
            type_: "number".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_STALE_UPLOADS_EXPIRY.to_string(),
            description: "set to expire stale multipart uploads older than this values".to_string() + &default_help_postfix(API_STALE_UPLOADS_EXPIRY),
            optional: true,
            type_: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_STALE_UPLOADS_CLEANUP_INTERVAL.to_string(),
            description: "set to change intervals when stale multipart uploads are expired".to_string() + &default_help_postfix(API_STALE_UPLOADS_CLEANUP_INTERVAL),
            optional: true,
            type_: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_DELETE_CLEANUP_INTERVAL.to_string(),
            description: "set to change intervals when deleted objects are permanently deleted from \".trash\" folder".to_string() + &default_help_postfix(API_DELETE_CLEANUP_INTERVAL),
            optional: true,
            type_: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_O_DIRECT.to_string(),
            description: "set to enable or disable O_DIRECT for writes under special conditions. NOTE: do not disable O_DIRECT without prior testing".to_string() + &default_help_postfix(API_O_DIRECT),
            optional: true,
            type_: "boolean".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_ROOT_ACCESS.to_string(),
            description: "turn 'off' root credential access for all API calls including s3, admin operations".to_string() + &default_help_postfix(API_ROOT_ACCESS),
            optional: true,
            type_: "boolean".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_SYNC_EVENTS.to_string(),
            description: "set to enable synchronous bucket notifications".to_string() + &default_help_postfix(API_SYNC_EVENTS),
            optional: true,
            type_: "boolean".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: API_OBJECT_MAX_VERSIONS.to_string(),
            description: "set max allowed number of versions per object".to_string() + &default_help_postfix(API_OBJECT_MAX_VERSIONS),
            optional: true,
            type_: "number".to_string(),
            ..Default::default()
        },
    ])
});
