use s3lite_service_core::cmd::HostPorts;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use crate::cmd::{
    AppState, EventArgs, ILM_EXPIRY, TierOwnershipError, TierRemoteTuple,
    audit_log_lifecycle, ilm_expiry_event_name,
    schedule_ilm_expiry_replication, send_event_to, transition_log_if,
    with_ilm_expiry_replication,
};
use std::sync::Arc;
use anyhow::{Error, Result};
use s3lite_ports::cmd::{ExpirationOptions, ObjectOptions};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::ilm::LcAuditEvent;
use s3lite_ctx::Ctx;
use crate::lowered::cmd_bucket_lifecycle_enqueue_transition_immediate::ilm_trace_fn::IlmTraceFn;

// The expiry of one transitioned or restored object version.
pub(crate) struct TransitionedExpiry<'a> {
    pub app: &'static AppState,

    pub host: HostPorts<'static>,
    pub ctx: &'a Ctx,
    pub object_api: Arc<dyn ObjectLayer>,
    pub object: &'a ObjectInfo,
    pub audit_event: LcAuditEvent,
    pub trace: IlmTraceFn,
}

impl TransitionedExpiry<'_> {
pub async fn run(&self) -> Result<()> {
        let object = self.object;
        let action = &self.audit_event.event.action;
        let mut options = ObjectOptions {
            versioned: self.app.buckets.bucket_versioning_sys.prefix_enabled(&object.bucket, &object.name).await,
            version_suspended: self.app.buckets.bucket_versioning_sys.prefix_suspended(&object.bucket, &object.name).await,
            expiration: ExpirationOptions { expire: true, ..Default::default() },
            ..Default::default()
        };
        if action.delete_versioned() {
            options.version_id = object.version_id.clone();
        }
        if action.delete_restored() {
            return self.delete_restored_copy(options).await;
        }

        // The targets must see the expiry delete (marker or noncurrent purge) like any other delete.
        with_ilm_expiry_replication(self.app, self.ctx, &mut options, &object.bucket, &object.name);

        // Recheck the lifecycle decision and create the hot-tier tombstone before
        // touching the remote tier. If the lifecycle configuration changed after
        // the scanner queued this task, DeleteObject rejects the stale action while
        // the remote object is still protected.
        let keep_remote = options.version_id.is_empty() &&
            (options.versioned || (options.version_suspended && !object.version_id.is_empty() && object.version_id != NULL_VERSION_ID));

        // Delete the hot-tier namespace first. For a transitioned version this
        // leaves a durable free-version record until the remote delete succeeds;
        // that record is the retry point if the process stops between the two
        // operations.
        let deleted = ObjectLayer::delete_object(&self.object_api, self.ctx, &object.bucket, &object.name, options.clone()).await?;
        schedule_ilm_expiry_replication(self.app, self.ctx, self.object_api.clone(), object, &deleted);

        if !keep_remote && !self.delete_remote_object().await {
            return Ok(()); // The completed local expiry owns a durable free record.
        }
        self.notify_deleted(&options.version_id, &deleted);
        // Send audit for the lifecycle delete operation
        self.audit();
        Ok(())
    }

// Deletes the locally restored copy of the version while leaving its metadata behind. The data on the
    // transitioned tier lies untouched and still accessible.
    //
    // The restored copy belongs to this version, also when it is the
    // latest one (DeleteRestoredAction). Without its version ID the
    // delete applies to the object: a versioned bucket gets a delete
    // marker that hides it, a suspended one strips the null version.
    // An empty version ID is the null version, as callers that read
    // it without the versioning of the bucket leave it.
    pub(crate) async fn delete_restored_copy(&self, mut options: ObjectOptions) -> Result<()> {
        options.version_id = self.object.version_id.clone();
        if options.version_id.is_empty() {
            options.version_id = NULL_VERSION_ID.to_string();
        }
        options.transition.expire_restored = true;
        let result = ObjectLayer::delete_object(&self.object_api, self.ctx, &self.object.bucket, &self.object.name, options).await;
        if result.is_ok() {
            // TODO consider including expiry of restored object to events we
            // notify.
            self.audit();
        }
        result.map(|_| ())
    }

// Deletes the remote object of the version. Returns false when the tier ownership is unavailable.
    pub(crate) async fn delete_remote_object(&self) -> bool {
        let Some(pools) = self.app.infra.pools.clone() else {
            transition_log_if(self.ctx, Err::<(), Error>(anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable)), &[]);
            return false;
        };
        let transitioned = &self.object.transitioned_object;
        let remote = TierRemoteTuple {
            tier: transitioned.tier.clone(),
            object: transitioned.name.clone(),
            version_id: transitioned.version_id.clone(),
        };
        let result = pools.delete_tier_tuple(self.ctx, &self.object.bucket, &self.object.name, remote).await;
        if result.is_err() {
            // The hot delete has already created a durable free record. Keep
            // the expiry successful while the scanner retries remote cleanup;
            // ownership or tier errors must never cause a second remote delete
            // without that record.
            transition_log_if(self.ctx, result, &[]);
        }
        true
    }

// Notifies the object deleted event: name what the delete did, a marker it created or the version it removed.
    pub(crate) fn notify_deleted(&self, requested_version_id: &str, deleted: &ObjectInfo) {
        let event_name = ilm_expiry_event_name(requested_version_id, deleted);
        let mut object_info = ObjectInfo {
            name: self.object.name.clone(),
            version_id: deleted.version_id.clone(),
            delete_marker: deleted.delete_marker,
            ..Default::default()
        };
        if object_info.version_id.is_empty() {
            object_info.version_id = requested_version_id.to_string();
        }
        send_event_to(self.app, EventArgs {
            event_name,
            bucket_name: self.object.bucket.clone(),
            object: object_info,
            user_agent: "Internal: [ILM-Expiry]".to_string(),
            host: self.host.node.local_node_name(),
            ..Default::default()
        });
    }

pub fn audit(&self) {
        audit_log_lifecycle(self.app.host_ports(), self.ctx, self.object.clone(), (ILM_EXPIRY, self.audit_event.tags()), self.trace.clone());
    }
}
