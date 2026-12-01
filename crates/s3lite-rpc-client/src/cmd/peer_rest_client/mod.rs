//! PORT OF go-src/cmd/peer-rest-client.go (847 lines)

#![warn(unused_must_use)]

mod constants;
mod peer_rest;
mod peer_rest_client;
mod peer_rest_client_load_reload;
mod peer_rest_client_monitor_drive;
mod peer_reach_error;
mod peer_request;
mod binary_release;
#[cfg(test)]
mod netperf_tests;
#[cfg(test)]
mod grid_tests;
#[cfg(test)]
mod rest_tests;
#[cfg(test)]
mod stream_tests;

pub use constants::{
    ADMIN_TYPES_BG_HEAL_STATE, ADMIN_TYPES_CP_US, ADMIN_TYPES_HEAL_RESULT_ITEM,
    ADMIN_TYPES_MEM_INFO, ADMIN_TYPES_NET_INFO, ADMIN_TYPES_OS_INFO, ADMIN_TYPES_PARTITIONS,
    ADMIN_TYPES_PROC_INFO, ADMIN_TYPES_SERVER_PROPERTIES, ADMIN_TYPES_STORAGE_INFO,
    ADMIN_TYPES_SYS_CONFIG, ADMIN_TYPES_SYS_ERRORS, ADMIN_TYPES_SYS_SERVICES, AO_BUCKET_INFO,
    CLEANUP_UPLOAD_ID_CACHE_META_RPC, CONSOLE_LOG_RPC, DELETE_BUCKET_METADATA_RPC,
    DELETE_BUCKET_RPC, DELETE_POLICY_RPC, DELETE_SVC_ACT_RPC, DELETE_USER_RPC,
    GET_ALL_BUCKET_STATS_RPC, GET_BACKGROUND_HEAL_STATUS_RPC, GET_BANDWIDTH_RPC,
    GET_BUCKET_STATS_RPC, GET_CP_US_HANDLER, GET_MEM_INFO_RPC, GET_NET_INFO_RPC, GET_OS_INFO_RPC,
    GET_PARTITIONS_RPC, GET_PROC_INFO_RPC, GET_SYS_CONFIG_RPC, GET_SYS_ERRORS_RPC,
    GET_SYS_SERVICES_RPC, HEAD_BUCKET_RPC, HEAL_BUCKET_RPC, LIST_BUCKETS_RPC,
    LOAD_BUCKET_METADATA_RPC, LOAD_GROUP_RPC, LOAD_POLICY_MAPPING_RPC, LOAD_POLICY_RPC,
    LOAD_REBALANCE_META_RPC, LOAD_SVC_ACT_RPC, LOAD_TRANSITION_TIER_CONFIG_RPC, LOAD_USER_RPC,
    LOCAL_STORAGE_INFO_RPC, MAKE_BUCKET_RPC, RELOAD_POOL_META_RPC,
    RELOAD_SITE_REPLICATION_CONFIG_RPC, RESTORE_CAPABILITY_RPC, SERVER_INFO_RPC,
    SIGNAL_SERVICE_RPC, STOP_REBALANCE_RPC,
};
pub use peer_rest::{as_requester, new_peer_rest_client, new_peer_rest_clients, pause_before_retry, peer_wait_for_http_response};
pub use peer_rest_client::PeerRESTClient;
pub use peer_reach_error::PeerReachError;
pub use peer_request::PeerRequest;
pub use binary_release::BinaryRelease;

