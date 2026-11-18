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
use super::super::*;
use super::*;
use crate::internal::bucket::replication;
use crate::prelude::*;
use s3lite_ctx::Ctx;

/// ReplicateILMDelete - audit trail of the replication of a delete that a lifecycle expiry made.
pub const ReplicateILMDelete: &str = "replicate:ilm:delete";

/// withILMExpiryReplication makes `DeleteObject` decide, under the object lock, whether the expiry delete of
/// `object` replicates (delete marker or purge of the addressed version).
pub fn withILMExpiryReplication(app: &'static AppState, ctx: &Ctx, opts: &mut ObjectOptions, bucket: &str, object: &str) {
    let (ctx, bucket, object, optsC) = (ctx.clone(), bucket.to_string(), object.to_string(), opts.clone());
    opts.SetEvalMetadataFn(Arc::new(move |oi: ObjectInfo, gerr: Option<Error>| -> futures::future::BoxFuture<'static, (ObjectInfo, ReplicateDecision, Option<Error>)> {
        let (ctx, bucket, object, optsC) = (ctx.clone(), bucket.clone(), object.clone(), optsC.clone());
        Box::pin(async move {
            let target = ObjectToDelete {
                ObjectV: ObjectV { ObjectName: object, VersionID: optsC.VersionID.clone() },
                ..Default::default()
            };
            let dsc = checkReplicateDelete(app, &ctx, &bucket, &target, &oi, &optsC, gerr.as_ref()).await;
            (oi, dsc, None)
        })
    }));
}

/// ilmExpiryReplicationTask is the replication task of an expiry delete, or None when the delete is not pending
/// replication (no rule, a replication request, or the decision was negative).
pub fn ilmExpiryReplicationTask(bucket: &str, object: &str, dobj: &ObjectInfo) -> Option<DeletedObjectReplicationInfo> {
    if dobj.ReplicationStatus != *replication::Pending && dobj.VersionPurgeStatus != *replication::VersionPurgePending {
        return None;
    }
    let isMarker = dobj.DeleteMarker && dobj.VersionPurgeStatus.Empty();
    let (marker, version) = if isMarker { (dobj.VersionID.clone(), String::new()) } else { (String::new(), dobj.VersionID.clone()) };
    Some(DeletedObjectReplicationInfo {
        DeletedObject: DeletedObject {
            ObjectName: object.to_string(),
            VersionID: version,
            DeleteMarkerVersionID: marker,
            DeleteMarkerMTime: DeleteMarkerMTime { Time: Some(dobj.ModTime.clone()) },
            DeleteMarker: dobj.DeleteMarker,
            ReplicationState: dobj.ReplicationState(),
            ..Default::default()
        },
        Bucket: bucket.to_string(),
        EventType: ReplicateILMDelete.to_string(),
        ..Default::default()
    })
}

/// scheduleILMExpiryReplication queues the replicated delete of an expiry that `DeleteObject` marked pending.
pub(crate) fn scheduleILMExpiryReplication(app: &'static AppState, ctx: &Ctx, objAPI: Arc<dyn ObjectLayer>, src: &ObjectInfo, dobj: &ObjectInfo) {
    if let Some(task) = ilmExpiryReplicationTask(&src.Bucket, &src.Name, dobj) {
        scheduleReplicationDelete(&app.repl, ctx, task, objAPI);
    }
}
