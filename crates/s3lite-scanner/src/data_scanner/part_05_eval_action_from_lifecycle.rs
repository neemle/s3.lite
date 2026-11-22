use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_service_core::cmd::AuditLogOptions;
use s3lite_service_core::cmd::DeleteAllError;
use s3lite_ports::cmd::DeleteAllResult;
use anyhow::Error;
use s3lite_event_notification::EventArgs;
use s3lite_ports::cmd::ExpirationOptions;
use std::collections::HashMap;
use s3lite_service_core::cmd::ILM_EXPIRY;
use s3lite_api_vocabulary::IlmExpiryReport;
use s3lite_types::reloc::ilm::LcAuditEvent;
use s3lite_types::reloc::ilm::LcEventSrc;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use anyhow::anyhow;
use s3lite_service_core::cmd::audit_log_internal;
use s3lite_api_vocabulary::audit_log_lifecycle;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use crate::expire_transitioned_object;
use crate::ilm_expiry_event_name;
use s3lite_service_core::cmd::ilm_expiry_not_done;
use s3lite_service_core::cmd::ilm_log_once_if;
use s3lite_types::reloc::ilm::new_lifecycle_audit_event;
use s3lite_service_core::cmd::schedule_ilm_expiry_replication;
use s3lite_event_notification::send_event_to;
use s3lite_service_core::cmd::with_ilm_expiry_replication;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_rules::internal::bucket::replication;
use crate::internal::event;
use s3lite_config::pkg::console;



// ilmTraceAdapter adapts LifecycleSys.trace's callback (metadata: Option<map>) to the
// metadata-by-value callback reportILMExpiryNotDone takes.
fn ilm_trace_adapter<'a>(trace_fn: &'a (dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync)) -> impl Fn(&str, HashMap<String, String>, Option<&Error>) + 'a {
    move |event: &str, metadata: HashMap<String, String>, err: Option<&Error>| trace_fn(event, Some(metadata), err)
}


pub async fn apply_expiry_on_transitioned_object(app: &'static AppState, ctx: &Ctx, obj_layer: Arc<dyn ObjectLayer>, object: ObjectInfo, lae: LcAuditEvent) -> bool {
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

type IlmTrace = Arc<dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync>;

pub async fn apply_expiry_on_non_transitioned_objects(app: &'static AppState, ctx: &Ctx, obj_layer: Arc<dyn ObjectLayer>, obj: ObjectInfo, lae: LcAuditEvent) -> bool {
    NonTransitionedExpiry::new(app, ctx, obj_layer, obj, lae).await.run().await
}

// ilmVersionsRemoved is the audit tag with the number of versions that an
// expiry of all versions removed; ilmPartial marks one that began to delete
// and did not finish.
pub const ILM_VERSIONS_REMOVED: &str = "ilm-versions-removed";
pub const ILM_PARTIAL: &str = "ilm-partial";

/// The expiry of an object that is not transitioned: the delete of the object (of all its versions for an expiry of all
/// versions), the audit and the event of it.
struct NonTransitionedExpiry<'a> {
    app: &'static AppState,
    ctx: &'a Ctx,
    obj_layer: Arc<dyn ObjectLayer>,
    obj: ObjectInfo,
    event: lifecycle::Event,
    source: LcEventSrc,
    trace_fn: IlmTrace,
    options: ObjectOptions,
    purge: Arc<parking_lot::Mutex<DeleteAllResult>>,
}

impl<'a> NonTransitionedExpiry<'a> {
    async fn new(app: &'static AppState, ctx: &'a Ctx, obj_layer: Arc<dyn ObjectLayer>, obj: ObjectInfo, audit_event: LcAuditEvent) -> Self {
        let LcAuditEvent { event, source } = audit_event;
        let trace_fn: IlmTrace = Arc::from(app.ilm.lifecycle_sys.trace(obj.clone()));
        let purge = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
        let options = Self::delete_options(app, ctx, &obj, &event, &purge).await;
        Self { app, ctx, obj_layer, obj, event, source, trace_fn, options, purge }
    }

    async fn delete_options(app: &'static AppState, ctx: &Ctx, obj: &ObjectInfo, event: &lifecycle::Event, purge: &Arc<parking_lot::Mutex<DeleteAllResult>>) -> ObjectOptions {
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

    async fn run(self) -> bool {
        let time_ilm = self.app.scanner.scanner_metrics.time_ilm(self.event.action);
        let ok = self.delete().await;
        if ok && self.event.action != lifecycle::NONE_ACTION {
            let num_versions = if self.event.action.delete_all() { self.purge.lock().removed as u64 } else { 1 };
            time_ilm(num_versions);
        }
        ok
    }

    async fn delete(&self) -> bool {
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

    fn log_id(&self) -> String {
        format!("non-transition-expiry{}", self.obj.name)
    }

    /// Assume it is still there, unless it is gone already.
    fn report_failure(&self, error: &Error) {
        let log_id = self.log_id();
        let report = IlmExpiryReport { app: self.app, ctx: self.ctx, object: &self.obj, event: self.event.clone(), source: self.source, log_id: &log_id, trace_fn: &ilm_trace_adapter(&*self.trace_fn) };
        if !report.report_not_done(error) {
            (self.trace_fn)(ILM_EXPIRY, None, None);
        }
    }

    fn notify_deleted(&self, deleted: ObjectInfo) {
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
    fn report_not_completed(&self, purge: &DeleteAllResult, error: Option<Error>) -> bool {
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
    fn report_partial(&self, purge: &DeleteAllResult, error: &Error) {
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






