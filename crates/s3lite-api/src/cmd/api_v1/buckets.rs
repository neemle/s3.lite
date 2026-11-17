//! The `/api/v1` routes of the buckets family: bucket settings and replication, tiers, batch jobs, pools and rebalance.
use super::super::rest_kit::{self, routes::RouteTable};
use super::super::*;
use ::http::Method;
use std::sync::atomic::Ordering;

/// A native route handler for a method of the admin handler set (the object layer is required).
macro_rules! n {
    ($app:expr, $api:expr, $name:ident) => {{
        let api = $api;
        rest_kit::native_checked($app, concat!("adminAPIHandlers.", stringify!($name)), move |c| Box::pin(async move { api.$name(c).await }))
    }};
}

/// A native route handler that authorizes the caller before it asks for the object layer (`AdminCall::auth_bucket`).
macro_rules! na {
    ($app:expr, $api:expr, $name:ident) => {{
        let api = $api;
        rest_kit::native($app, concat!("adminAPIHandlers.", stringify!($name)), move |c| Box::pin(async move { api.$name(c).await }))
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
    let adminAPI = adminAPIHandlers { app };
    table.route(&[Method::GET], "/buckets/{bucket}/quota").native(n!(app, adminAPI, GetBucketQuotaConfigHandler));
    table.route(&[Method::PUT], "/buckets/{bucket}/quota").native(n!(app, adminAPI, PutBucketQuotaConfigHandler));
    table.route(&[Method::GET], "/buckets/{bucket}/replication-targets").native(n!(app, adminAPI, ListRemoteTargetsHandler));
    table.route(&[Method::PUT], "/buckets/{bucket}/replication-targets").native(n!(app, adminAPI, SetRemoteTargetHandler));
    table.route(&[Method::DELETE], "/buckets/{bucket}/replication-targets").native(n!(app, adminAPI, RemoveRemoteTargetHandler)).queries(&["arn", "{arn:.*}"]);
    table.route(&[Method::POST], "/buckets/{bucket}/replication/diff").native(n!(app, adminAPI, ReplicationDiffHandler)).no_compress();
    table.route(&[Method::GET], "/buckets/{bucket}/replication/mrf").native(n!(app, adminAPI, ReplicationMRFHandler)).no_compress();
    table.route(&[Method::PUT], "/buckets/{bucket}/replication/reset").native(na!(app, adminAPI, ResetBucketReplicationStartHandler));
    table.route(&[Method::GET], "/buckets/{bucket}/replication/reset-status").native(na!(app, adminAPI, ResetBucketReplicationStatusHandler));
    table.route(&[Method::GET], "/buckets/{bucket}/replication/metrics").native(na!(app, adminAPI, GetBucketReplicationMetricsHandler));
    table.route(&[Method::GET], "/buckets/{bucket}/replication/check").native(na!(app, adminAPI, ValidateBucketReplicationCredsHandler));
    table.route(&[Method::GET], "/bucket-metadata").native(n!(app, adminAPI, ExportBucketMetadataHandler)).no_compress();
    table.route(&[Method::PUT], "/bucket-metadata").native(n!(app, adminAPI, ImportBucketMetadataHandler)).no_compress();
}

// ---- tiers, batch jobs, pools and rebalance ----

fn register_tiers(table: &mut RouteTable, app: &'static AppState) {
    let adminAPI = adminAPIHandlers { app };
    table.route(&[Method::GET], "/tiers").native(n!(app, adminAPI, ListTierHandler));
    table.route(&[Method::PUT], "/tiers").native(n!(app, adminAPI, AddTierHandler));
    table.route(&[Method::POST], "/tiers/{tier}").native(n!(app, adminAPI, EditTierHandler));
    table.route(&[Method::DELETE], "/tiers/{tier}").native(n!(app, adminAPI, RemoveTierHandler));
    table.route(&[Method::GET], "/tiers/{tier}/verify").native(n!(app, adminAPI, VerifyTierHandler));
    table.route(&[Method::GET], "/tier-stats").native(n!(app, adminAPI, TierStatsHandler));
}

fn register_batch(table: &mut RouteTable, app: &'static AppState) {
    let adminAPI = adminAPIHandlers { app };
    table.route(&[Method::POST], "/batch/jobs").native(n!(app, adminAPI, StartBatchJob));
    table.route(&[Method::GET], "/batch/jobs").native(n!(app, adminAPI, ListBatchJobs));
    table.route(&[Method::GET], "/batch/jobs/{jobId}").native(n!(app, adminAPI, DescribeBatchJob));
    table.route(&[Method::GET], "/batch/jobs/{jobId}/status").native(n!(app, adminAPI, BatchJobStatus));
    table.route(&[Method::DELETE], "/batch/jobs/{jobId}").native(n!(app, adminAPI, CancelBatchJob));
}

/// The pool and rebalance calls exist on erasure setups only.
fn register_pools(table: &mut RouteTable, app: &'static AppState) {
    if !(app.rt.is_dist_erasure.load(Ordering::SeqCst) || app.rt.is_erasure.load(Ordering::SeqCst)) {
        return;
    }
    let adminAPI = adminAPIHandlers { app };
    table.route(&[Method::GET], "/pools").native(n!(app, adminAPI, ListPools));
    table.route(&[Method::GET], "/pools/{pool}").native(n!(app, adminAPI, StatusPool));
    table.route(&[Method::POST], "/pools/{pool}/decommission").native(n!(app, adminAPI, StartDecommission));
    table.route(&[Method::DELETE], "/pools/{pool}/decommission").native(n!(app, adminAPI, CancelDecommission));
    table.route(&[Method::POST], "/rebalance").native(n!(app, adminAPI, RebalanceStart));
    table.route(&[Method::GET], "/rebalance").native(n!(app, adminAPI, RebalanceStatus));
    table.route(&[Method::DELETE], "/rebalance").native(n!(app, adminAPI, RebalanceStop));
}
