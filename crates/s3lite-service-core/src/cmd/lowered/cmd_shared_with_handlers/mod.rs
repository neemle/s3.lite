//! Items lowered out of `cmd/shared_with_handlers` so that the crates form a DAG (services split, phase A).

mod context_bootstrap;
mod marker_present;
mod constants;
mod boot_trace;
mod user_agent;
mod peer_locks;
mod pool_op_error;

pub use context_bootstrap::{
    bg_context, bootstrap_trace, bootstrap_trace_msg, canonicalize_e_tag, check_disk_fatal_errs,
    config_retriable_errors, context_canceled, copy_rewrites_object_data,
    get_storage_via_endpoint, get_token_signing_key, get_user_agent, is_docker,
    is_remote_tagging_not_found, multipart_checksum_type, new_http_server_of, parse_request_token,
};
pub use marker_present::{
    bosh_marker_present, container_marker_present, get_helm_version, is_bosh, is_dcos,
    is_kubernetes, is_pcf_tile, is_source_build, srv_version_to_release_time,
};
pub use constants::{
    ADMIN_TYPES_REALTIME_METRICS, AO_METRICS_GROUP, ERR_TIER_ALREADY_EXISTS,
    ERR_TIER_NAME_NOT_UPPERCASE, ERR_TIER_NOT_FOUND, ETAG_REGEX, GET_LAST_DAY_TIER_STATS_RPC,
    GET_LOCKS_RPC, GET_METACACHE_LISTING_RPC, GET_METRICS_RPC, GET_PEER_BUCKET_METRICS_RPC,
    GET_PEER_METRICS_RPC, GET_RESOURCE_METRICS_RPC, GET_SR_METRICS_RPC,
    HEALTH_CHECK_LIVENESS_PATH, HEALTH_CHECK_PATH_PREFIX, HEALTH_CHECK_READINESS_PATH,
    ORCHESTRATED, PARENT_CLAIM, ROLE_ARN_CLAIM, SERVER_DEBUG_LOG, SUB_CLAIM,
    TOKEN_REVOKE_TYPE_CLAIM, UPDATE_METACACHE_LISTING_RPC,
};
pub use boot_trace::BootTrace;
pub use user_agent::UserAgent;
pub use peer_locks::PeerLocks;
pub use pool_op_error::PoolOpError;

#[cfg(test)]
mod gap_tests;
