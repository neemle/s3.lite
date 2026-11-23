//! Replication of lifecycle (ILM) expiry deletes (upstream #240).
//!
//! An expiry that creates a delete marker or removes a noncurrent version is a delete like any other: when the
//! bucket replicates deletes, the targets must see it, or they keep data the source already expired. The S3 delete
//! handlers evaluate the decision inside `DeleteObject` (under the object lock, through `EvalMetadataFn`) and queue
//! the replicated delete afterwards; the expiry paths do the same through the two helpers below.
//!
//! No loop with the delete replication path: the decision is skipped for replication requests
//! (`ObjectOptions::ReplicationRequest`), and a replicated delete carries the VersionID of the source marker, so a
//! target that replicates back (active-active) addresses a version the source already holds.
use crate::bucket_replication::part_02_check_replicate_delete::{DeleteCheck, check_replicate_delete};
use crate::bucket_replication::part_08_replicate_object_with_multipart::DeletedObjectReplicationInfo;
use crate::bucket_replication::part_11_proxy_head_to_rep_target::schedule_replication_delete;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::hub_ports::TierLookup;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::replication::ReplicateDecision;
use s3lite_types::reloc::usage::{DeleteMarkerMTime, DeletedObject, ObjectToDelete, ObjectV};
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use crate::internal::bucket::replication;
use s3lite_service_core::prelude::Error;
use std::sync::Arc;
use s3lite_ctx::Ctx;

/// ReplicateILMDelete - audit trail of the replication of a delete that a lifecycle expiry made.
pub const REPLICATE_ILM_DELETE: &str = "replicate:ilm:delete";

/// withILMExpiryReplication makes `DeleteObject` decide, under the object lock, whether the expiry delete of
/// `object` replicates (delete marker or purge of the addressed version).
pub fn with_ilm_expiry_replication_in(app: &'static AppState, ctx: &Ctx, options: &mut ObjectOptions, bucket: &str, object: &str) {
    let (ctx, bucket, object, opts_c) = (ctx.clone(), bucket.to_string(), object.to_string(), options.clone());
    options.set_eval_metadata_fn(Arc::new(move |oi: ObjectInfo, gerr: Option<Error>| -> futures::future::BoxFuture<'static, (ObjectInfo, ReplicateDecision, Option<Error>)> {
        let (ctx, bucket, object, opts_c) = (ctx.clone(), bucket.clone(), object.clone(), opts_c.clone());
        Box::pin(async move {
            let target = ObjectToDelete {
                object_v: ObjectV { object_name: object, version_id: opts_c.version_id.clone() },
                ..Default::default()
            };
            let dsc = check_replicate_delete(app, &ctx, &DeleteCheck { bucket: &bucket, request: &target, version: &oi, options: &opts_c, lookup_error: gerr.as_ref() }).await;
            (oi, dsc, None)
        })
    }));
}

/// ilmExpiryReplicationTask is the replication task of an expiry delete, or None when the delete is not pending
/// replication (no rule, a replication request, or the decision was negative).
pub fn ilm_expiry_replication_task(bucket: &str, object: &str, dobj: &ObjectInfo) -> Option<DeletedObjectReplicationInfo> {
    if dobj.replication_status != *replication::PENDING && dobj.version_purge_status != *replication::VERSION_PURGE_PENDING {
        return None;
    }
    let is_marker = dobj.delete_marker && dobj.version_purge_status.empty();
    let (marker, version) = if is_marker { (dobj.version_id.clone(), String::new()) } else { (String::new(), dobj.version_id.clone()) };
    Some(DeletedObjectReplicationInfo {
        deleted_object: DeletedObject {
            object_name: object.to_string(),
            version_id: version,
            delete_marker_version_id: marker,
            delete_marker_m_time: DeleteMarkerMTime { time: Some(dobj.mod_time.clone()) },
            delete_marker: dobj.delete_marker,
            replication_state: dobj.replication_state(),
            ..Default::default()
        },
        bucket: bucket.to_string(),
        event_type: REPLICATE_ILM_DELETE.to_string(),
        ..Default::default()
    })
}

/// scheduleILMExpiryReplication queues the replicated delete of an expiry that `DeleteObject` marked pending.
pub fn schedule_ilm_expiry_replication_task(app: &'static AppState, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, source: &ObjectInfo, dobj: &ObjectInfo) {
    if let Some(task) = ilm_expiry_replication_task(&source.bucket, &source.name, dobj) {
        schedule_replication_delete(&app.repl, ctx, task, obj_api);
    }
}
