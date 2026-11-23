use crate::cmd::HostPorts;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::AppState;
use s3lite_types::reloc::usage::DeletedObject;
use anyhow::Error;
use crate::cmd::EventArgs;
use s3lite_ports::cmd::ExpirationOptions;
use crate::cmd::ILM_EXPIRY;
use crate::cmd::IlmExpiryReport;
use s3lite_types::reloc::ilm::LC_EVENT_SRC_SCANNER;
use crate::cmd::MAX_DELETE_LIST;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::usage::ObjectToDelete;
use crate::cmd::audit_log_lifecycle;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::is_err_version_not_found;
use s3lite_types::reloc::ilm::new_lifecycle_audit_event;
use crate::cmd::send_event_to;
use crate::internal::event;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use std::collections::HashMap;
use std::sync::Arc;
use super::*;

/// One batch of noncurrent-version expiries of a bucket: the lifecycle events that decided them and where the outcome goes.
pub struct ExpiryBatch<'a> {
    pub app: &'a AppState,

    pub host: HostPorts<'a>,
    pub bucket: &'a str,
    pub events: &'a [lifecycle::Event],
}

impl ExpiryBatch<'_> {
    // Only a completed delete, or one confirmed already absent, is a removal. After a refusal, a quorum, configuration or
    // any other error the version may remain; never announce it as removed. Report it as not done; the next scan
    // re-evaluates it.
    pub fn report_not_done(&self, index: usize, target: &ObjectToDelete, error: &Error) {
        let object_info = ObjectInfo {
            bucket: self.bucket.to_string(),
            name: target.object_name.clone(),
            version_id: target.version_id.clone(),
            ..Default::default()
        };
        let trace_fn = self.app.ilm.lifecycle_sys.trace(object_info.clone());
        let log_id = format!("noncurrent-expiry{}", object_info.name);
        IlmExpiryReport {
            app: self.app,
            ctx: &GLOBAL_CONTEXT,
            object: &object_info,
            event: self.events[index].clone(),
            source: LC_EVENT_SRC_SCANNER,
            log_id: &log_id,
            trace_fn: &|event: &str, metadata: HashMap<String, String>, trace_error: Option<&Error>| trace_fn(event, Some(metadata), trace_error),
        }
        .report_not_done(error);
    }

    /// Audits and announces the removal of one version; `error` is the tolerated error of a version that was already gone.
    pub fn announce_removed(&self, index: usize, deleted: &DeletedObject, error: Option<&Error>) {
        let object_info = ObjectInfo {
            bucket: self.bucket.to_string(),
            name: deleted.object_name.clone(),
            version_id: deleted.version_id.clone(),
            ..Default::default()
        };
        let trace_fn: Arc<dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync> = Arc::from(self.app.ilm.lifecycle_sys.trace(object_info.clone()));
        let tags = new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, self.events[index].clone()).tags();

        // Send audit for the lifecycle delete operation
        audit_log_lifecycle(self.app.host_ports(), &GLOBAL_CONTEXT, object_info, (ILM_EXPIRY, tags), trace_fn);

        let mut event_args = EventArgs {
            event_name: event::OBJECT_REMOVED_DELETE,
            bucket_name: self.bucket.to_string(),
            object: ObjectInfo {
                name: deleted.object_name.clone(),
                version_id: deleted.version_id.clone(),
                ..Default::default()
            },
            user_agent: "Internal: [ILM-Expiry]".to_string(),
            host: self.host.node.local_node_name(),
            ..Default::default()
        };
        if let Some(error) = error {
            event_args.resp_elements = HashMap::from([(
                "error".to_string(),
                format!("failed to delete {}({}), with error {}", deleted.object_name, deleted.version_id, error),
            )]);
        }
        send_event_to(self.app, event_args);
    }

    pub async fn delete_chunk(&self, object_layer: &dyn ObjectLayer, targets: &[ObjectToDelete]) {
        let versioning = self.app.buckets.bucket_versioning_sys.get_value(self.bucket).await.unwrap_or_default();
        let options = ObjectOptions {
            prefix_enabled_fn: Some({
                let versioning = versioning.clone();
                Arc::new(move |prefix: &str| versioning.prefix_enabled(prefix))
            }),
            version_suspended: versioning.suspended(),
            expiration: ExpirationOptions { expire: true, ..Default::default() },
            ..Default::default()
        };
        let (deleted, errs) = object_layer.delete_objects(&GLOBAL_CONTEXT, self.bucket, targets.to_vec(), options).await;
        self.settle(targets, &deleted, &errs);
    }

    /// Reports what the object layer answered for each version of a chunk: a removal, or one that is not done.
    pub fn settle(&self, targets: &[ObjectToDelete], deleted: &[DeletedObject], errs: &[Option<Error>]) {
        for (index, deleted_object) in deleted.iter().enumerate() {
            match errs[index].as_ref() {
                Some(error) if !is_err_object_not_found(error) && !is_err_version_not_found(error) => self.report_not_done(index, &targets[index], error),
                error => self.announce_removed(index, deleted_object, error),
            }
        }
    }
}

pub async fn delete_object_versions(
    app: &AppState,
    object_layer: &dyn ObjectLayer,
    bucket: &str,
    targets: Vec<ObjectToDelete>,
    lc_event: &[lifecycle::Event],
) {
    let batch = ExpiryBatch { host: app.host_ports(), app, bucket, events: lc_event };
    for chunk in targets.chunks(MAX_DELETE_LIST as usize) {
        batch.delete_chunk(object_layer, chunk).await;
    }
}
