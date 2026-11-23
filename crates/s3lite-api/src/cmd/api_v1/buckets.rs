//! The `/api/v1` routes of the buckets family: bucket settings and replication, tiers, batch jobs, pools and rebalance.
use super::super::rest_kit::{self, routes::RouteTable};
use crate::cmd::list_batch_jobs;
use crate::cmd::admin_router::AdminAPIHandlers;
use crate::cmd::rebalance_admin::rebalance_status;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{AppState, AuthPorts, api, host};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use ::http::Method;

/// A native route handler for a method of the admin handler set (the object layer is required).
macro_rules! n {
    ($app:expr, $api:expr, $name:ident, $name_label:literal) => {{
        let api = $api;
        rest_kit::native_checked($app, concat!("adminAPIHandlers.", $name_label), move |call| Box::pin(async move { api.$name(call).await }))
    }};
}

/// A native route handler that authorizes the caller before it asks for the object layer (`AdminCall::auth_bucket`).
macro_rules! na {
    ($app:expr, $api:expr, $name:ident, $name_label:literal) => {{
        let api = $api;
        rest_kit::native($app, concat!("adminAPIHandlers.", $name_label), move |call| Box::pin(async move { api.$name(call).await }))
    }};
}

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    register_replication(table, app);
    register_tiers(table, app);
    register_batch(table, app);
    register_pools(table, app);
}

// ---- quota, replication and bucket metadata ----

fn register_replication(table: &mut RouteTable, app: &'static AppState) {
    let admin_api = AdminAPIHandlers::of(app);
    table.route(&[Method::GET], "/buckets/{bucket}/quota").native(n!(app, admin_api, get_bucket_quota_config_handler, "GetBucketQuotaConfigHandler"));
    table.route(&[Method::PUT], "/buckets/{bucket}/quota").native(n!(app, admin_api, put_bucket_quota_config_handler, "PutBucketQuotaConfigHandler"));
    table.route(&[Method::GET], "/buckets/{bucket}/replication-targets").native(n!(app, admin_api, list_remote_targets_handler, "ListRemoteTargetsHandler"));
    table.route(&[Method::PUT], "/buckets/{bucket}/replication-targets").native(n!(app, admin_api, set_remote_target_handler, "SetRemoteTargetHandler"));
    table.route(&[Method::DELETE], "/buckets/{bucket}/replication-targets").native(n!(app, admin_api, remove_remote_target_handler, "RemoveRemoteTargetHandler")).queries(&["arn", "{arn:.*}"]);
    table.route(&[Method::POST], "/buckets/{bucket}/replication/diff").native(n!(app, admin_api, replication_diff_handler, "ReplicationDiffHandler")).no_compress();
    table.route(&[Method::GET], "/buckets/{bucket}/replication/mrf").native(n!(app, admin_api, replication_mrf_handler, "ReplicationMRFHandler")).no_compress();
    table.route(&[Method::PUT], "/buckets/{bucket}/replication/reset").native(na!(app, admin_api, reset_bucket_replication_start_handler, "ResetBucketReplicationStartHandler"));
    table.route(&[Method::GET], "/buckets/{bucket}/replication/reset-status").native(na!(app, admin_api, reset_bucket_replication_status_handler, "ResetBucketReplicationStatusHandler"));
    table.route(&[Method::GET], "/buckets/{bucket}/replication/metrics").native(na!(app, admin_api, get_bucket_replication_metrics_handler, "GetBucketReplicationMetricsHandler"));
    table.route(&[Method::GET], "/buckets/{bucket}/replication/check").native(na!(app, admin_api, validate_bucket_replication_creds_handler, "ValidateBucketReplicationCredsHandler"));
    table.route(&[Method::GET], "/bucket-metadata").native(n!(app, admin_api, export_bucket_metadata_handler, "ExportBucketMetadataHandler")).no_compress();
    table.route(&[Method::PUT], "/bucket-metadata").native(n!(app, admin_api, import_bucket_metadata_handler, "ImportBucketMetadataHandler")).no_compress();
}

// ---- tiers, batch jobs, pools and rebalance ----

fn register_tiers(table: &mut RouteTable, app: &'static AppState) {
    let admin_api = AdminAPIHandlers::of(app);
    table.route(&[Method::GET], "/tiers").native(n!(app, admin_api, list_tier_handler, "ListTierHandler"));
    table.route(&[Method::PUT], "/tiers").native(n!(app, admin_api, add_tier_handler, "AddTierHandler"));
    table.route(&[Method::POST], "/tiers/{tier}").native(n!(app, admin_api, edit_tier_handler, "EditTierHandler"));
    table.route(&[Method::DELETE], "/tiers/{tier}").native(n!(app, admin_api, remove_tier_handler, "RemoveTierHandler"));
    table.route(&[Method::GET], "/tiers/{tier}/verify").native(n!(app, admin_api, verify_tier_handler, "VerifyTierHandler"));
    table.route(&[Method::GET], "/tier-stats").native(n!(app, admin_api, tier_stats_handler, "TierStatsHandler"));
}

fn register_batch(table: &mut RouteTable, app: &'static AppState) {
    let admin_api = AdminAPIHandlers::of(app);
    table.route(&[Method::POST], "/batch/jobs").native(n!(app, admin_api, start_batch_job, "StartBatchJob"));
    table.route(&[Method::GET], "/batch/jobs").native(n!(app, admin_api, list_batch_jobs, "ListBatchJobs"));
    table.route(&[Method::GET], "/batch/jobs/{jobId}").native(n!(app, admin_api, describe_batch_job, "DescribeBatchJob"));
    table.route(&[Method::GET], "/batch/jobs/{jobId}/status").native(n!(app, admin_api, batch_job_status, "BatchJobStatus"));
    table.route(&[Method::DELETE], "/batch/jobs/{jobId}").native(n!(app, admin_api, cancel_batch_job, "CancelBatchJob"));
}

/// The pool and rebalance calls exist on erasure setups only.
fn register_pools(table: &mut RouteTable, app: &'static AppState) {
    let host = app.host_ports();
    if !(host.node.is_dist_erasure() || host.node.is_erasure()) {
        return;
    }
    let admin_api = AdminAPIHandlers::of(app);
    table.route(&[Method::GET], "/pools").native(n!(app, admin_api, list_pools, "ListPools"));
    table.route(&[Method::GET], "/pools/{pool}").native(n!(app, admin_api, status_pool, "StatusPool"));
    table.route(&[Method::POST], "/pools/{pool}/decommission").native(n!(app, admin_api, start_decommission, "StartDecommission"));
    table.route(&[Method::DELETE], "/pools/{pool}/decommission").native(n!(app, admin_api, cancel_decommission, "CancelDecommission"));
    table.route(&[Method::POST], "/rebalance").native(n!(app, admin_api, rebalance_start, "RebalanceStart"));
    table.route(&[Method::GET], "/rebalance").native(n!(app, admin_api, rebalance_status, "RebalanceStatus"));
    table.route(&[Method::DELETE], "/rebalance").native(n!(app, admin_api, rebalance_stop, "RebalanceStop"));
}
