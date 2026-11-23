//! `wire`: the one place where the service shells of the process are constructed (stage S9 of the boot, the Go
//! `initAllSubsystems`). The services are shells until `Init(objAPI)` runs in `AppRunner::run`; the order below is the
//! Go order (a shell may read an earlier one). A service that takes dependencies gets them from `app` here, not from a
//! process-wide accessor inside its constructor: the lane that owns the service edits its own line.
#![warn(unused_must_use)]
use crate::cmd::App;
use s3lite_bucket_rules::domain::bucket_rules::versioning;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_services::cmd::{
    AppState, AuthCtx, AuthPorts, BucketMetadataRefresh, IlmSlots, SrDepsPorts, cfg, install_batch,
    install_heal, install_request_auth, install_site_replication, metacache_of,
    new_bucket_metadata_sys, new_bucket_object_lock_sys_over, new_bucket_quota_sys_over,
    new_bucket_sse_config_sys, new_bucket_target_sys, new_bucket_versioning_sys_over,
    new_event_notifier, new_iam_handle, new_lifecycle_sys_over, new_notification_handle,
    new_policy_sys_over, new_site_resync_metrics, new_tier_config_mgr, new_transition_state,
    total_node_count,
};
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::sse::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_services::cmd::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use std::io::Write as _;
use s3lite_api::internal::bucket::bandwidth;
use s3lite_ctx::Ctx;

/// Creates every service shell of the process state (idempotent for the shells a test may have installed already).
pub(crate) fn wire(app: App, ctx: Ctx) {
    wire_notifications(app);
    wire_bucket_metadata(app);
    wire_cluster_systems(app, &ctx);
    wire_bucket_subsystems(app);
    wire_replication_and_ilm(app);
}

/// Notification peer targets and the event notifier.
fn wire_notifications(app: App) {
    // The listing cache over the host of this state.
    metacache_of(app);

    // Initialize notification peer targets
    *app.notify.notification_sys.write() = Some(new_notification_handle(app.cells.rt.endpoints.read().clone(), app));

    // Create new notification system
    if app.notify.event_notifier.read().is_none() {
        *app.notify.event_notifier.write() = Some(Arc::new(new_event_notifier(&GLOBAL_CONTEXT, app)));
    }
}

/// The bucket metadata system.
fn wire_bucket_metadata(app: App) {
    if app.buckets.bucket_metadata_sys.read().is_none() {
        *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(new_bucket_metadata_sys(app)));
    } else {
        // Reinitialize safely when testing.
        app.buckets.bucket_metadata_sys.read().as_ref().unwrap().reset();
    }
}

/// The bucket bandwidth monitor, the config system and the IAM system.
fn wire_cluster_systems(app: App, ctx: &Ctx) {
    // Create the bucket bandwidth monitor
    *app.repl.bucket_monitor.write() = Some(bandwidth::new_monitor(ctx.to_token(), total_node_count(app.host_ports()) as u64));

    // Create a new config system.

    // Create new IAM system.
    *app.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(app)));

    // The heal queue and the batch job metrics.
    install_heal(app);
    install_batch(&app.batch);
}

/// Policy, lifecycle, encryption, object lock, quota and versioning subsystems.
fn wire_bucket_subsystems(app: App) {
    // Create new policy system.
    *app.buckets.policy_sys.write() = Some(Arc::new(new_policy_sys_over(&app.buckets.bucket_metadata_sys)));

    // Create new lifecycle system.
    app.ilm.set_lifecycle_sys(Arc::from(new_lifecycle_sys_over(&app.buckets.bucket_metadata_sys, &app.tele, app.host_ports())));

    // Create new bucket encryption subsystem
    *app.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*new_bucket_sse_config_sys(&app.buckets.bucket_metadata_sys)));
    install_request_auth(&app.iam);

    // Create new bucket object lock subsystem
    *app.buckets.bucket_object_lock_sys.write() = Some(Arc::new(new_bucket_object_lock_sys_over(&app.buckets.bucket_metadata_sys)));

    // Create new bucket quota subsystem
    *app.buckets.bucket_quota_sys.write() = Some(Arc::new(new_bucket_quota_sys_over(&app.buckets.bucket_metadata_sys, app.buckets.bucket_storage_cache.clone(), &app.infra)));

    // Create new bucket versioning subsystem
    if app.buckets.bucket_versioning_sys.read().is_none() {
        *app.buckets.bucket_versioning_sys.write() = Some(Arc::new(new_bucket_versioning_sys_over(&app.buckets.bucket_metadata_sys, app.host_ports())));
    }
}

/// Bucket targets, the ILM tier configuration, the transition state and the site resync metrics.
fn wire_replication_and_ilm(app: App) {
    // The site replication system reads IAM, config, bucket metadata and notification of this state.
    install_site_replication(app);

    // Create new bucket replication subsystem
    *app.repl.bucket_target_sys.write() = Some(new_bucket_target_sys(GLOBAL_CONTEXT.clone(), app));

    // Create new ILM tier configuration subsystem
    *app.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&app.repl, app.host_ports())));

    app.ilm.set_transition_state(new_transition_state(GLOBAL_CONTEXT.clone(), app));
    *app.repl.site_resync_metrics.write() = Some(new_site_resync_metrics(&app.repl, &app.infra, &GLOBAL_CONTEXT));
}

#[cfg(test)]
mod tests;
