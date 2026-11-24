use crate::ilm_ports::IlmSlots;
use crate::cmd::HostPorts;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::{
    AppState, AuditLogOptions, DeleteAllError, EventArgs, ILM_EXPIRY, IlmExpiryReport, audit_log_internal, audit_log_lifecycle, ilm_expiry_event_name, ilm_expiry_not_done, ilm_log_once_if,
    schedule_ilm_expiry_replication, send_event_to, with_ilm_expiry_replication,
};
use std::sync::Arc;
use s3lite_ports::cmd::{DeleteAllResult, ExpirationOptions, ObjectOptions};
use anyhow::{Error, anyhow};
use s3lite_types::reloc::ilm::{LcAuditEvent, LcEventSrc, new_lifecycle_audit_event};
use s3lite_types::cmd::ObjectInfo;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::internal::event;
use crate::lifecycle_actions::apply_expiry::ilm_trace_adapter;
use crate::lifecycle_actions::constants::{ILM_PARTIAL, ILM_VERSIONS_REMOVED};
use crate::lifecycle_actions::ilm_trace::IlmTrace;

/// The expiry of an object that is not transitioned: the delete of the object (of all its versions for an expiry of all
/// versions), the audit and the event of it.
pub struct NonTransitionedExpiry<'a> {
    pub app: &'static AppState,

    pub host: HostPorts<'static>,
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
        let trace_fn: IlmTrace = Arc::from(app.ilm.lifecycle_sys().trace(obj.clone()));
        let purge = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
        let options = Self::delete_options(app, ctx, &obj, &event, &purge).await;
        Self { app, host: app.host_ports(), ctx, obj_layer, obj, event, source, trace_fn, options, purge }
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
        if ok & (self.event.action != lifecycle::NONE_ACTION) {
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
        audit_log_lifecycle(self.app.host_ports(), self.ctx, deleted.clone(), (ILM_EXPIRY, tags), self.trace_fn.clone());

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
            host: self.host.node.local_node_name(),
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
        // Kept until tiered versions can be purged; see deleteAllVersions.
        s3lite_errkit::has(&error, &DeleteAllError::DeleteAllTiered).then(|| {
            ilm_log_once_if(self.ctx, anyhow!("ILM expiry of all versions of {}/{} refused: a version is in a remote tier, and a purge of all versions does not remove tiered versions yet", self.obj.bucket, self.obj.name), &self.log_id(), &[]);
        });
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
            self.app.host_ports(),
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
        // A long history (the budget is spent) is not logged: the next expiry continues. Otherwise assume it is still there.
        (!s3lite_errkit::has(error, &DeleteAllError::DeleteAllBudget)).then(|| {
            ilm_log_once_if(self.ctx, anyhow!("ILM expiry of all versions of {}/{} stopped after it removed {}: {}", self.obj.bucket, self.obj.name, purge.removed, error), &self.log_id(), &[]);
        });
    }
}
