//! Items lowered out of `cmd/data_scanner/part_05_eval_action_from_lifecycle` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::IlmState;
use crate::cmd::APPLY_ACTIONS_LOG_PREFIX;
use crate::cmd::AppState;
use std::sync::Arc;
use crate::cmd::AuditLogOptions;
use crate::cmd::DeleteAllError;
use s3lite_ports::cmd::DeleteAllResult;
use std::time::Duration;
use anyhow::Error;
use crate::cmd::EventArgs;
use s3lite_ports::cmd::ExpirationOptions;
use std::collections::HashMap;
use crate::cmd::ILM_EXPIRY;
use crate::cmd::IlmExpiryReport;
use s3lite_types::reloc::ilm::LcAuditEvent;
use s3lite_types::reloc::ilm::LcEventSrc;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::usage_cache::ReplTargetSizeSummary;
use crate::cmd::SERVER_DEBUG_LOG;
use crate::cmd::ScannerItem;
use s3lite_types::reloc::usage_cache::SizeSummary;
use anyhow::anyhow;
use crate::cmd::audit_log_internal;
use crate::cmd::audit_log_lifecycle;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use crate::cmd::enforce_retention_for_deletion;
use crate::cmd::enqueue_replication_heal;
use crate::cmd::expire_transitioned_object;
use crate::cmd::ilm_expiry_event_name;
use crate::cmd::ilm_expiry_not_done;
use crate::cmd::ilm_log_once_if;
use s3lite_types::reloc::ilm::new_lifecycle_audit_event;
use crate::cmd::schedule_ilm_expiry_replication;
use crate::cmd::send_event_to;
use crate::cmd::with_ilm_expiry_replication;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_rules::internal::bucket::replication;
use crate::internal::event;
use s3lite_config::pkg::console;

pub async fn eval_action_from_lifecycle(ctx: &Ctx, lc: lifecycle::Lifecycle, lr: lock::Retention, rcfg: Option<&replication::Config>, object: ObjectInfo) -> lifecycle::Event {
    let event = lc.evaluate(&object.to_lifecycle_opts());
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

/// Whether the expiry of a version is not applied: a version without ID, one held by the object lock, or one that
/// the replication still has to purge.
pub(crate) fn version_expiry_blocked(ctx: &Ctx, lr: &lock::Retention, rcfg: Option<&replication::Config>, object: &ObjectInfo) -> bool {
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
pub(crate) fn ilm_trace_adapter<'a>(trace_fn: &'a (dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync)) -> impl Fn(&str, HashMap<String, String>, Option<&Error>) + 'a {
    move |event: &str, metadata: HashMap<String, String>, err: Option<&Error>| trace_fn(event, Some(metadata), err)
}

pub(crate) fn apply_transition_rule(ilm: &IlmState, event: lifecycle::Event, source: LcEventSrc, object: ObjectInfo) -> bool {
    if object.delete_marker || object.is_dir {
        return false;
    }
    if let Some(ts) = ilm.transition_state.read().as_ref() {
        ts.queue_transition_task(object, event, source);
    }
    true
}

pub(crate) async fn apply_expiry_on_transitioned_object(app: &'static AppState, ctx: &Ctx, obj_layer: Arc<dyn ObjectLayer>, object: ObjectInfo, lae: LcAuditEvent) -> bool {
    let mut object = object;
    let (lc_event, src) = (lae.event.clone(), lae.source);
    let time_ilm = app.scanner.scanner_metrics.time_ilm(lc_event.action);
    if let Err(error) = expire_transitioned_object(app, ctx, obj_layer, &mut object, lae).await {
        let log_id = format!("transition-expiry{}", object.name);
        let trace_fn = app.ilm.lifecycle_sys.trace(object.clone());
        IlmExpiryReport { app, ctx, object: &object, event: lc_event.clone(), source: src, log_id: &log_id, trace_fn: &ilm_trace_adapter(&*trace_fn) }.report_not_done(&error);
        return false;
    }
    time_ilm(1);

    // Notification already sent in *expireTransitionedObject*, just return 'true' here.
    true
}

pub(crate) type IlmTrace = Arc<dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync>;

pub(crate) async fn apply_expiry_on_non_transitioned_objects(app: &'static AppState, ctx: &Ctx, obj_layer: Arc<dyn ObjectLayer>, obj: ObjectInfo, lae: LcAuditEvent) -> bool {
    NonTransitionedExpiry::new(app, ctx, obj_layer, obj, lae).await.run().await
}

// ilmVersionsRemoved is the audit tag with the number of versions that an
// expiry of all versions removed; ilmPartial marks one that began to delete
// and did not finish.
pub(crate) const ILM_VERSIONS_REMOVED: &str = "ilm-versions-removed";

pub(crate) const ILM_PARTIAL: &str = "ilm-partial";

/// The expiry of an object that is not transitioned: the delete of the object (of all its versions for an expiry of all
/// versions), the audit and the event of it.
pub(crate) struct NonTransitionedExpiry<'a> {
    pub app: &'static AppState,
    pub ctx: &'a Ctx,
    pub obj_layer: Arc<dyn ObjectLayer>,
    pub obj: ObjectInfo,
    pub event: lifecycle::Event,
    pub source: LcEventSrc,
    pub trace_fn: IlmTrace,
    pub options: ObjectOptions,
    pub purge: Arc<parking_lot::Mutex<DeleteAllResult>>,
}

impl<'a> NonTransitionedExpiry<'a> {
    pub async fn new(app: &'static AppState, ctx: &'a Ctx, obj_layer: Arc<dyn ObjectLayer>, obj: ObjectInfo, audit_event: LcAuditEvent) -> Self {
        let LcAuditEvent { event, source } = audit_event;
        let trace_fn: IlmTrace = Arc::from(app.ilm.lifecycle_sys.trace(obj.clone()));
        let purge = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
        let options = Self::delete_options(app, ctx, &obj, &event, &purge).await;
        Self { app, ctx, obj_layer, obj, event, source, trace_fn, options, purge }
    }

    pub(crate) async fn delete_options(app: &'static AppState, ctx: &Ctx, obj: &ObjectInfo, event: &lifecycle::Event, purge: &Arc<parking_lot::Mutex<DeleteAllResult>>) -> ObjectOptions {
        let expiration = ExpirationOptions { expire: true, ..Default::default() };
        // Purge every version of exactly this key, by version ID and under the
        // object lock, after the pools approved it on the versions they hold;
        // see erasureServerPools.deleteAllVersions.
        if event.action.delete_all() {
            return ObjectOptions { expiration, delete_all_versions: true, delete_all_result: Some(purge.clone()), ..Default::default() };
        }
        let mut options = ObjectOptions { expiration, ..Default::default() };
        if event.action.delete_versioned() {
            options.version_id = obj.version_id.clone();
        }
        options.versioned = app.buckets.bucket_versioning_sys.prefix_enabled(&obj.bucket, &obj.name).await;
        options.version_suspended = app.buckets.bucket_versioning_sys.prefix_suspended(&obj.bucket, &obj.name).await;
        // The targets must see an expiry delete (marker or noncurrent purge) like any other delete.
        with_ilm_expiry_replication(app, ctx, &mut options, &obj.bucket, &encode_dir_object(&obj.name));
        options
    }

    pub async fn run(self) -> bool {
        let time_ilm = self.app.scanner.scanner_metrics.time_ilm(self.event.action);
        let ok = self.delete().await;
        if ok && self.event.action != lifecycle::NONE_ACTION {
            let num_versions = if self.event.action.delete_all() { self.purge.lock().removed as u64 } else { 1 };
            time_ilm(num_versions);
        }
        ok
    }

    pub async fn delete(&self) -> bool {
        let deleted = ObjectLayer::delete_object(&self.obj_layer, self.ctx, &self.obj.bucket, &encode_dir_object(&self.obj.name), self.options.clone()).await;
        if self.event.action.delete_all() && (deleted.is_err() || self.purge.lock().removed == 0) {
            let purged = self.purge.lock().clone();
            return self.report_not_completed(&purged, deleted.err());
        }
        match deleted {
            Ok(deleted) => {
                self.notify_deleted(deleted);
                true
            }
            Err(error) => {
                self.report_failure(&error);
                false
            }
        }
    }

    pub(crate) fn log_id(&self) -> String {
        format!("non-transition-expiry{}", self.obj.name)
    }

    /// Assume it is still there, unless it is gone already.
    pub(crate) fn report_failure(&self, error: &Error) {
        let log_id = self.log_id();
        let report = IlmExpiryReport { app: self.app, ctx: self.ctx, object: &self.obj, event: self.event.clone(), source: self.source, log_id: &log_id, trace_fn: &ilm_trace_adapter(&*self.trace_fn) };
        if !report.report_not_done(error) {
            (self.trace_fn)(ILM_EXPIRY, None, None);
        }
    }

    pub(crate) fn notify_deleted(&self, deleted: ObjectInfo) {
        schedule_ilm_expiry_replication(self.app, self.ctx, self.obj_layer.clone(), &self.obj, &deleted);
        let deleted = if deleted.name.is_empty() { self.obj.clone() } else { deleted };

        let mut tags = new_lifecycle_audit_event(self.source, self.event.clone()).tags();
        tags.insert("version-id".to_string(), deleted.version_id.clone());
        if self.event.action.delete_all() {
            tags.insert(ILM_VERSIONS_REMOVED.to_string(), self.purge.lock().removed.to_string());
        }
        // Send audit for the lifecycle delete operation
        audit_log_lifecycle(&self.app.rt, self.ctx, deleted.clone(), (ILM_EXPIRY, tags), self.trace_fn.clone());

        let event_name = match self.event.action {
            lifecycle::DELETE_ALL_VERSIONS_ACTION => event::OBJECT_REMOVED_DELETE_ALL_VERSIONS,
            lifecycle::DEL_MARKER_DELETE_ALL_VERSIONS_ACTION => event::ILM_DEL_MARKER_EXPIRATION_DELETE,
            _ => ilm_expiry_event_name(&self.options.version_id, &deleted),
        };
        // Notify object deleted event.
        send_event_to(self.app, EventArgs {
            event_name,
            bucket_name: deleted.bucket.clone(),
            object: deleted,
            user_agent: "Internal: [ILM-Expiry]".to_string(),
            host: self.app.rt.local_node_name.read().clone(),
            ..Default::default()
        });
    }

    // deleteAllNotCompleted reports an expiry of all versions of obj that did
    // not remove them all. A purge that had nothing to remove, or that failed
    // before it deleted anything, reports what a rejected expiry does. One that
    // failed or stopped after it began to delete is audited as partial, with the
    // versions it removed, but sends no removal event: the key is still there.
    //
    // Each is counted and traced with its reason, as reportILMExpiryNotDone
    // reports other expiries. A refusal because a version is in a remote tier is
    // also logged, since it lasts until such versions can be purged.
    pub(crate) fn report_not_completed(&self, purge: &DeleteAllResult, error: Option<Error>) -> bool {
        let Some(error) = error else {
            // there was nothing to remove
            (self.trace_fn)(ILM_EXPIRY, None, None);
            return false;
        };
        if purge.started {
            self.report_partial(purge, &error);
            return false;
        }
        if s3lite_errkit::has(&error, &DeleteAllError::DeleteAllTiered) {
            // Kept until tiered versions can be purged; see deleteAllVersions.
            ilm_log_once_if(self.ctx, anyhow!("ILM expiry of all versions of {}/{} refused: a version is in a remote tier, and a purge of all versions does not remove tiered versions yet", self.obj.bucket, self.obj.name), &self.log_id(), &[]);
        }
        self.report_failure(&error);
        false
    }

    /// An expiry of all versions that failed or stopped after it began to delete.
    pub(crate) fn report_partial(&self, purge: &DeleteAllResult, error: &Error) {
        let (reason, _) = ilm_expiry_not_done(Some(error));
        self.app.ilm.ilm_incomplete.add(&reason);
        let mut tags = new_lifecycle_audit_event(self.source, self.event.clone()).tags();
        tags.insert("version-id".to_string(), purge.latest.version_id.clone());
        tags.insert(ILM_VERSIONS_REMOVED.to_string(), purge.removed.to_string());
        tags.insert(ILM_PARTIAL.to_string(), "true".to_string());
        tags.insert("ilm-incomplete-reason".to_string(), reason.clone());
        audit_log_internal(
            &self.app.rt,
            self.ctx,
            AuditLogOptions {
                event: ILM_EXPIRY.to_string(),
                api_name: "ILMExpiry".to_string(),
                bucket: self.obj.bucket.clone(),
                object: self.obj.name.clone(),
                version_id: purge.latest.version_id.clone(),
                error: error.to_string(),
                tags: tags.clone(),
                ..Default::default()
            },
        );
        tags.insert("result".to_string(), "partial".to_string());
        tags.insert("reason".to_string(), reason);
        (self.trace_fn)(ILM_EXPIRY, Some(tags), Some(error));
        if s3lite_errkit::has(error, &DeleteAllError::DeleteAllBudget) {
            return; // a long history; the next expiry continues
        }
        // Assume it is still there.
        ilm_log_once_if(self.ctx, anyhow!("ILM expiry of all versions of {}/{} stopped after it removed {}: {}", self.obj.bucket, self.obj.name, purge.removed, error), &self.log_id(), &[]);
    }
}

// Apply object, object version, restored object or restored object version action on the given object
pub fn apply_expiry_rule(ilm: &IlmState, event: lifecycle::Event, source: LcEventSrc, object: ObjectInfo) {
    if let Some(es) = ilm.expiry_state.read().as_ref() {
        es.enqueue_by_days(object, event, source);
    }
}

impl ScannerItem {
    // objectPath returns the prefix and object name.
    pub(crate) fn object_path(&self) -> String {
        path_join(&[&self.prefix, &self.object_name])
    }

    // healReplication will heal a scanned item that has failed replication.
    pub(crate) async fn heal_replication(&self, app: &'static AppState, ctx: &Ctx, object_info: ObjectInfo, summary: &mut SizeSummary) {
        if object_info.version_id.is_empty() || self.replication.config.is_none() {
            return;
        }
        let healed = enqueue_replication_heal(app, ctx, object_info.clone(), self.replication.clone(), 0).await;
        if object_info.delete_marker || !object_info.version_purge_status.empty() {
            return;
        }

        for (arn, status) in healed.target_statuses.iter() {
            let mut target_summary = summary.repl_target_stats.get(arn).cloned().unwrap_or_default();
            count_replication_status(status, object_info.size, &mut target_summary, summary);
            summary.repl_target_stats.insert(arn.clone(), target_summary);
        }

        if object_info.replication_status == *replication::REPLICA {
            summary.replica_size += object_info.size;
            summary.replica_count += 1;
        }
    }
}

/// Counts an object of the given size in the replication status of a target, both for the target and for the total.
pub(crate) fn count_replication_status(status: &replication::StatusType, size: i64, target_summary: &mut ReplTargetSizeSummary, summary: &mut SizeSummary) {
    if *status == *replication::PENDING {
        target_summary.pending_count += 1;
        target_summary.pending_size += size;
        summary.pending_count += 1;
        summary.pending_size += size;
    } else if *status == *replication::FAILED {
        target_summary.failed_size += size;
        target_summary.failed_count += 1;
        summary.failed_size += size;
        summary.failed_count += 1;
    } else if *status == *replication::COMPLETED || *status == *replication::COMPLETED_LEGACY {
        target_summary.replicated_size += size;
        target_summary.replicated_count += 1;
        summary.replicated_size += size;
        summary.replicated_count += 1;
    }
}

pub struct DynamicSleeper {
    pub mu: parking_lot::RwLock<DynamicSleeperInner>,

    // isScanner should be set when this is used by the scanner
    // to record metrics.
    pub is_scanner: bool,
}

pub struct DynamicSleeperInner {
    // Sleep factor
    pub factor: f64,

    // maximum sleep cap,
    // set to <= 0 to disable.
    pub max_sleep: Duration,

    // Don't sleep at all, if time taken is below this value.
    // This is to avoid too small costly sleeps.
    pub min_sleep: Duration,

    // cycle will be closed
    pub cycle: Arc<tokio::sync::Notify>,
}

// newDynamicSleeper
pub fn new_dynamic_sleeper(factor: f64, max_wait: Duration, is_scanner: bool) -> Arc<DynamicSleeper> {
    Arc::new(DynamicSleeper {
        mu: parking_lot::RwLock::new(DynamicSleeperInner {
            factor: factor,
            cycle: Arc::new(tokio::sync::Notify::new()),
            max_sleep: max_wait,
            min_sleep: Duration::from_micros(100),
        }),
        is_scanner: is_scanner,
    })
}
