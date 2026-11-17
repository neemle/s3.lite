//! `wire`: the one place where the service shells of the process are constructed (stage S9 of the boot, the Go
//! `initAllSubsystems`). The services are shells until `Init(objAPI)` runs in `AppRunner::run`; the order below is the
//! Go order (a shell may read an earlier one). A service that takes dependencies gets them from `app` here, not from a
//! process-wide accessor inside its constructor: the lane that owns the service edits its own line.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use s3lite_api::internal::bucket::bandwidth;
use s3lite_api::prelude::*;
use s3lite_ctx::Ctx;

/// Creates every service shell of the process state (idempotent for the shells a test may have installed already).
pub fn wire(app: App, ctx: Ctx) {
    wire_notifications(app);
    wire_bucket_metadata(app);
    wire_cluster_systems(app, &ctx);
    wire_bucket_subsystems(app);
    wire_replication_and_ilm(app);
}

/// Notification peer targets and the event notifier.
fn wire_notifications(app: App) {
    // The listing cache over the host of this state.
    metacacheOf(app);

    // Initialize notification peer targets
    *app.notify.notification_sys.write() = Some(Arc::new(NewNotificationSys(app.rt.endpoints.read().clone(), app)));

    // Create new notification system
    if app.notify.event_notifier.read().is_none() {
        *app.notify.event_notifier.write() = Some(Arc::new(NewEventNotifier(&GlobalContext, app)));
    }
}

/// The bucket metadata system.
fn wire_bucket_metadata(app: App) {
    if app.buckets.bucket_metadata_sys.read().is_none() {
        *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(NewBucketMetadataSys(app)));
    } else {
        // Reinitialize safely when testing.
        app.buckets.bucket_metadata_sys.read().as_ref().unwrap().Reset();
    }
}

/// The bucket bandwidth monitor, the config system and the IAM system.
fn wire_cluster_systems(app: App, ctx: &Ctx) {
    // Create the bucket bandwidth monitor
    *app.repl.bucket_monitor.write() = Some(bandwidth::NewMonitor(ctx.to_token(), totalNodeCount(&app.rt) as u64));

    // Create a new config system.
    *app.cfg.config_sys.write() = Some(Arc::new(NewConfigSysWith(app)));

    // Create new IAM system.
    *app.iam.iam_sys.write() = Some(Arc::new(NewIAMSysWith(AuthCtx::of(app))));
}

/// Policy, lifecycle, encryption, object lock, quota and versioning subsystems.
fn wire_bucket_subsystems(app: App) {
    // Create new policy system.
    *app.buckets.policy_sys.write() = Some(Arc::new(NewPolicySysOver(&app.buckets.bucket_metadata_sys)));

    // Create new lifecycle system.
    *app.ilm.lifecycle_sys.write() = Some(Arc::from(NewLifecycleSysOver(&app.buckets.bucket_metadata_sys, &app.tele, &app.rt)));

    // Create new bucket encryption subsystem
    *app.buckets.bucket_sse_config_sys.write() = Some(Arc::from(NewBucketSSEConfigSys(&app.buckets.bucket_metadata_sys)));

    // Create new bucket object lock subsystem
    *app.buckets.bucket_object_lock_sys.write() = Some(Arc::new(NewBucketObjectLockSysOver(&app.buckets.bucket_metadata_sys)));

    // Create new bucket quota subsystem
    *app.buckets.bucket_quota_sys.write() = Some(Arc::new(NewBucketQuotaSysOver(&app.buckets.bucket_metadata_sys, app.buckets.bucket_storage_cache.clone(), &app.infra)));

    // Create new bucket versioning subsystem
    if app.buckets.bucket_versioning_sys.read().is_none() {
        *app.buckets.bucket_versioning_sys.write() = Some(Arc::new(NewBucketVersioningSysOver(&app.buckets.bucket_metadata_sys, &app.rt)));
    }
}

/// Bucket targets, the ILM tier configuration, the transition state and the site resync metrics.
fn wire_replication_and_ilm(app: App) {
    // The site replication system reads IAM, config, bucket metadata and notification of this state.
    app.repl.site_replication_sys.set_deps(SrDeps::of(app));

    // Create new bucket replication subsystem
    *app.repl.bucket_target_sys.write() = Some(NewBucketTargetSys(GlobalContext.clone(), app));

    // Create new ILM tier configuration subsystem
    *app.tiers.tier_config_mgr.write() = Some(Arc::new(NewTierConfigMgr(app)));

    *app.ilm.transition_state.write() = Some(newTransitionState(GlobalContext.clone(), app));
    *app.repl.site_resync_metrics.write() = Some(newSiteResyncMetrics(&app.repl, &app.infra, &GlobalContext));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn wire_fills_the_state_it_is_given_and_not_the_process_state() {
        let state: App = Box::leak(Box::new(AppState::new()));
        assert!(state.iam.iam_sys.read().is_none() && state.buckets.bucket_metadata_sys.read().is_none());

        wire(state, Ctx::background());

        assert!(state.iam.iam_sys.read().is_some());
        assert!(state.buckets.bucket_metadata_sys.read().is_some());
        assert!(state.notify.event_notifier.read().is_some());
        assert!(state.tiers.tier_config_mgr.read().is_some());
        assert!(app().iam.iam_sys.read().is_none(), "the process state stays untouched");
    }
}
