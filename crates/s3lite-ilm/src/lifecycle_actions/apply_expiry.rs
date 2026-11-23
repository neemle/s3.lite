use crate::ilm_ports::IlmSlots;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::{
    AppState, IlmExpiryReport, IlmState,
    SERVER_DEBUG_LOG, enforce_retention_for_deletion,
    expire_transitioned_object,
};
use std::sync::Arc;
use anyhow::Error;
use std::collections::HashMap;
use s3lite_types::reloc::ilm::{LcAuditEvent, LcEventSrc};
use s3lite_types::cmd::ObjectInfo;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::{lifecycle, replication};
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_config::pkg::console;
use crate::lifecycle_actions::non_transitioned_expiry::NonTransitionedExpiry;
use crate::lifecycle_actions::constants::APPLY_ACTIONS_LOG_PREFIX;

pub async fn eval_action_from_lifecycle(ctx: &Ctx, lc: lifecycle::Lifecycle, lr: lock::Retention, rcfg: Option<&replication::Config>, object: ObjectInfo) -> lifecycle::Event {
    eval_action_from_lifecycle_at(ctx, lc, lr, rcfg, object, s3lite_time::Timestamp::now()).await
}

/// The lifecycle event of an object at the instant `now` (a caller that holds a clock passes its own).
pub async fn eval_action_from_lifecycle_at(ctx: &Ctx, lc: lifecycle::Lifecycle, lr: lock::Retention, rcfg: Option<&replication::Config>, object: ObjectInfo, now: s3lite_time::Timestamp) -> lifecycle::Event {
    let event = lc.eval(&object.to_lifecycle_opts(), now, 0);
    if *SERVER_DEBUG_LOG {
        console::debugf(&format!("{} lifecycle: Secondary scan: {:?}
", *APPLY_ACTIONS_LOG_PREFIX, event.action));
    }

    let blocked = match event.action {
        // Skip if bucket has object locking enabled; To prevent the
        // possibility of violating an object retention on one of the
        // noncurrent versions of this object.
        lifecycle::DELETE_ALL_VERSIONS_ACTION | lifecycle::DEL_MARKER_DELETE_ALL_VERSIONS_ACTION => lr.lock_enabled,
        lifecycle::DELETE_VERSION_ACTION | lifecycle::DELETE_RESTORED_VERSION_ACTION => version_expiry_blocked(ctx, &lr, rcfg, &object),
        _ => false,
    };
    if blocked {
        return lifecycle::Event { action: lifecycle::NONE_ACTION, ..Default::default() };
    }
    event
}

pub async fn apply_expiry_on_transitioned_object(app: &'static AppState, ctx: &Ctx, obj_layer: Arc<dyn ObjectLayer>, object: ObjectInfo, lae: LcAuditEvent) -> bool {
    let mut object = object;
    let (lc_event, src) = (lae.event.clone(), lae.source);
    let time_ilm = app.scanner.scanner_metrics.time_ilm(lc_event.action);
    if let Err(error) = expire_transitioned_object(app, ctx, obj_layer, &mut object, lae).await {
        let log_id = format!("transition-expiry{}", object.name);
        let trace_fn = app.ilm.lifecycle_sys().trace(object.clone());
        IlmExpiryReport { app, ctx, object: &object, event: lc_event.clone(), source: src, log_id: &log_id, trace_fn: &ilm_trace_adapter(&*trace_fn) }.report_not_done(&error);
        return false;
    }
    time_ilm(1);

    // Notification already sent in *expireTransitionedObject*, just return 'true' here.
    true
}

pub async fn apply_expiry_on_non_transitioned_objects(app: &'static AppState, ctx: &Ctx, obj_layer: Arc<dyn ObjectLayer>, obj: ObjectInfo, lae: LcAuditEvent) -> bool {
    NonTransitionedExpiry::new(app, ctx, obj_layer, obj, lae).await.run().await
}

/// Whether the expiry of a version is not applied: a version without ID, one held by the object lock, or one that
/// the replication still has to purge.
pub fn version_expiry_blocked(ctx: &Ctx, lr: &lock::Retention, rcfg: Option<&replication::Config>, object: &ObjectInfo) -> bool {
    // Defensive code, should never happen
    if object.version_id.is_empty() {
        return true;
    }
    if lr.lock_enabled && enforce_retention_for_deletion(ctx, object) {
        if *SERVER_DEBUG_LOG {
            console::debugf(&format!("{} lifecycle: {} v({}) is locked, not deleting
", *APPLY_ACTIONS_LOG_PREFIX, object.name, object.version_id));
        }
        return true;
    }
    rcfg.is_some_and(|config| !object.version_purge_status.empty() && config.has_active_rules(&object.name, true))
}

// ilmTraceAdapter adapts LifecycleSys.trace's callback (metadata: Option<map>) to the
// metadata-by-value callback reportILMExpiryNotDone takes.
pub fn ilm_trace_adapter<'a>(trace_fn: &'a (dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync)) -> impl Fn(&str, HashMap<String, String>, Option<&Error>) + 'a {
    move |event: &str, metadata: HashMap<String, String>, err: Option<&Error>| trace_fn(event, Some(metadata), err)
}

// Apply object, object version, restored object or restored object version action on the given object
pub fn apply_expiry_rule(ilm: &IlmState, event: lifecycle::Event, source: LcEventSrc, object: ObjectInfo) {
    if let Some(es) = ilm.expiry_state_now() {
        es.enqueue_by_days(object, event, source);
    }
}

pub fn apply_transition_rule(ilm: &IlmState, event: lifecycle::Event, source: LcEventSrc, object: ObjectInfo) -> bool {
    if object.delete_marker || object.is_dir {
        return false;
    }
    if let Some(ts) = ilm.transition_state_now() {
        ts.queue_transition_task(object, event, source);
    }
    true
}
