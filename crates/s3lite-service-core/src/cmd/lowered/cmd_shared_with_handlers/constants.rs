use s3lite_kernel::domain::kernel::vendor_ident::{Ident, error_code};
use crate::cmd::{
    DailyAllTierStats,
    LocalLockMap, MetricV2, RealtimeMetrics, SRMetricsSummary,
};
use s3lite_types::reloc::usage::AdminError;
use s3lite_metacache::cmd::ListPathOptions;
use s3lite_metacache::cmd::metacache::Metacache;
use crate::internal::config;
use s3lite_grid::internal::grid;
use s3lite_kernel::pkg::env;
use std::sync::{Arc, LazyLock};
use regex::Regex;
use crate::cmd::lowered::cmd_shared_with_handlers::context_bootstrap::is_docker;
use crate::cmd::lowered::cmd_shared_with_handlers::marker_present::is_kubernetes;

// serverDebugLog will enable debug printing
pub static SERVER_DEBUG_LOG: LazyLock<bool> = LazyLock::new(|| env::get_value("_S3LITE_SERVER_DEBUG", config::ENABLE_OFF) == config::ENABLE_ON);

pub const SUB_CLAIM: &str = "sub";

// JWT claim to check the parent user
pub const PARENT_CLAIM: &str = "parent";

// Role Claim key
pub const ROLE_ARN_CLAIM: &str = "roleArn";

// STS revoke type claim key
pub const TOKEN_REVOKE_TYPE_CLAIM: &str = "tokenRevokeType";

/// `/{vendor}/health`, the health endpoints below the reserved bucket path.
pub static HEALTH_CHECK_PATH_PREFIX: Ident = Ident::path("/health");

// sysReservedBucketPath + healthCheckPath

pub const HEALTH_CHECK_LIVENESS_PATH: &str = "/live";

pub static ETAG_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new("\"*?([^\"]*?)\"*?$").unwrap());

pub static GET_LOCKS_RPC: LazyLock<grid::SingleHandler<grid::MSS, LocalLockMap>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, LocalLockMap>(grid::HANDLER_GET_LOCKS, Arc::new(grid::new_mss), Arc::new(LocalLockMap::default)));

pub static GET_METRICS_RPC: LazyLock<grid::SingleHandler<grid::URLValues, grid::JSON<RealtimeMetrics>>> = LazyLock::new(|| grid::new_single_handler::<grid::URLValues, grid::JSON<RealtimeMetrics>>(grid::HANDLER_GET_METRICS, Arc::new(grid::new_url_values), Arc::new(|| ADMIN_TYPES_REALTIME_METRICS.new_json())));

pub static GET_SR_METRICS_RPC: LazyLock<grid::SingleHandler<grid::MSS, SRMetricsSummary>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, SRMetricsSummary>(grid::HANDLER_GET_SR_METRICS, Arc::new(grid::new_mss), Arc::new(SRMetricsSummary::default)));

pub static GET_METACACHE_LISTING_RPC: LazyLock<grid::SingleHandler<ListPathOptions, Metacache>> = LazyLock::new(|| grid::new_single_handler::<ListPathOptions, Metacache>(grid::HANDLER_GET_METACACHE_LISTING, Arc::new(ListPathOptions::default), Arc::new(Metacache::default)));

pub static UPDATE_METACACHE_LISTING_RPC: LazyLock<grid::SingleHandler<Metacache, Metacache>> = LazyLock::new(|| grid::new_single_handler::<Metacache, Metacache>(grid::HANDLER_UPDATE_METACACHE_LISTING, Arc::new(Metacache::default), Arc::new(Metacache::default)));

pub static GET_RESOURCE_METRICS_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::Array<MetricV2>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::Array<MetricV2>>(grid::HANDLER_GET_RESOURCE_METRICS, Arc::new(grid::new_mss), Arc::new(|| AO_METRICS_GROUP.new())));

pub static GET_PEER_METRICS_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::Array<MetricV2>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::Array<MetricV2>>(grid::HANDLER_GET_PEER_METRICS, Arc::new(grid::new_mss), Arc::new(|| AO_METRICS_GROUP.new())));

pub static GET_PEER_BUCKET_METRICS_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::Array<MetricV2>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::Array<MetricV2>>(grid::HANDLER_GET_PEER_BUCKET_METRICS, Arc::new(grid::new_mss), Arc::new(|| AO_METRICS_GROUP.new())));

// Request -> Response RPC calls
pub static GET_LAST_DAY_TIER_STATS_RPC: LazyLock<grid::SingleHandler<grid::MSS, DailyAllTierStats>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, DailyAllTierStats>(grid::HANDLER_GET_LAST_DAY_TIER_STATS, Arc::new(grid::new_mss), Arc::new(DailyAllTierStats::default)));

pub static ADMIN_TYPES_REALTIME_METRICS: LazyLock<Arc<grid::JSONPool<RealtimeMetrics>>> = LazyLock::new(grid::new_json_pool::<RealtimeMetrics>);

// The typed handler definitions whose payload types live in s3lite-types / s3lite-admin-types moved to s3lite-rpc-client
// (cmd::peer_rest_client::part_00_handlers, re-exported through the cmd namespace); the ones below name root-only types.
// Types & Wrappers
pub static AO_METRICS_GROUP: LazyLock<Arc<grid::ArrayOf<MetricV2>>> = LazyLock::new(|| grid::new_array_of(MetricV2::default));

pub static ORCHESTRATED: LazyLock<bool> = LazyLock::new(|| orchestration_present(is_kubernetes(), is_docker));

pub(super) fn orchestration_present(kubernetes: bool, detect_container: fn() -> bool) -> bool {
    kubernetes || detect_container()
}

pub const HEALTH_CHECK_READINESS_PATH: &str = "/ready";

// error returned when remote tier is not found
pub static ERR_TIER_NOT_FOUND: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: error_code("AdminTierNotFound"),
    message: "Specified remote tier was not found".to_string(),
    status_code: 404, // http.StatusNotFound
});

// error returned when remote tier name is not in uppercase
pub static ERR_TIER_NAME_NOT_UPPERCASE: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: error_code("AdminTierNameNotUpperCase"),
    message: "Tier name must be in uppercase".to_string(),
    status_code: 400, // http.StatusBadRequest
});

// error returned when remote tier already exists
pub static ERR_TIER_ALREADY_EXISTS: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: error_code("AdminTierAlreadyExists"),
    message: "Specified remote tier already exists".to_string(),
    status_code: 409, // http.StatusConflict
});

#[cfg(test)]
#[path = "tier_admin_errors_tests.rs"]
mod tier_admin_errors_tests;
