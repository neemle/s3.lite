//! The execution half of DeleteObjects: the objects that need their own lock (a named version, or the null version of a
//! locked bucket) are deleted one by one with the retention and replication callbacks, the others go to the object layer
//! in bulk; then every result is matched back to the request entry that named the object.
use crate::delete_multi::{failure, Batch, Slot};
use crate::delete_scope::Scope;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{isAllBucketsNotFound, newObjSweeper, DeletedObject, DeleteMarkerMTime, ObjectToDelete};
use s3lite_services::internal::logger;
use s3lite_types::cmd::{isErrObjectNotFound, isErrVersionNotFound, objectInfoOfErr};
use s3lite_types::reloc::xl_consts::nullVersionID;
use s3lite_services::internal::bucket::versioning::Versioning;
use s3s::S3Result;
use std::sync::{Arc, Mutex, PoisonError};

/// The tier sweeper of each entry of the request (only for a deployment with tiers).
pub(crate) type Sweepers = Arc<Mutex<Vec<Option<s3lite_services::cmd::objSweeper>>>>;

/// The bucket configuration the deletes depend on.
pub(crate) struct Rules {
    pub versioning: Arc<Versioning>,
    /// Object lock is enabled on the bucket.
    pub locked: bool,
    /// Some object of the request matches a replication rule.
    pub replicate: bool,
    pub tiered: bool,
}

impl Rules {
    /// The null version delete of a locked bucket that does not version the prefix: it must not replace a locked version.
    pub(crate) fn locked_null(&self, object: &ObjectToDelete) -> bool {
        object.VersionID.is_empty() && self.locked && !self.versioning.PrefixEnabled(&object.ObjectName)
    }

    pub(crate) fn options(&self, object: &ObjectToDelete) -> ObjectOptions {
        ObjectOptions {
            VersionID: object.VersionID.clone(),
            Versioned: self.versioning.PrefixEnabled(&object.ObjectName),
            VersionSuspended: self.versioning.Suspended(),
            ..Default::default()
        }
    }

    /// Needs its own delete (with the callbacks), else it goes in the bulk call.
    fn single(&self, object: &ObjectToDelete) -> bool {
        !object.VersionID.is_empty() || self.locked_null(object)
    }
}

/// What the object layer answered for one queued object.
#[derive(Default)]
struct Executed {
    deleted: DeletedObject,
    err: Option<anyhow::Error>,
}

impl Batch {
    /// Deletes the queue and settles every request entry with its result.
    pub(crate) async fn execute(&mut self) -> S3Result<()> {
        self.cx.ctx = self.cx.ctx.without_cancel(); // no timeouts and cancellation
        let mut done: Vec<Executed> = self.queue.iter().map(|_| Executed::default()).collect();
        let mut bulk: Vec<(usize, ObjectToDelete)> = Vec::new();
        for (pos, (object, index)) in self.queue.iter().enumerate() {
            if self.rules.single(object) {
                done[pos] = self.delete_one(object, *index).await;
            } else {
                bulk.push((pos, object.clone()));
            }
        }
        self.delete_bulk(bulk, &mut done).await;
        self.settle(done)
    }

    /// One object with its own callbacks: the retention check and the replication decision run under the object lock.
    async fn delete_one(&self, object: &ObjectToDelete, index: usize) -> Executed {
        if let Some(info) = logger::GetReqInfo(&self.cx.ctx) {
            info.set_object_name(object.ObjectName.clone());
            info.set_version_id(object.VersionID.clone());
        }
        let mut opts = self.rules.options(object);
        opts.RefuseLockedOverwrite = self.rules.locked_null(object);
        if self.rules.tiered {
            self.track_sweeper(index, object, &opts);
        }
        let scope = Scope::new(&self.cx, &self.bucket, &object.ObjectName);
        opts.SetEvalRetentionBypassFn(scope.bypass_fn(object));
        opts.SetEvalMetadataFn(scope.batch_metadata_fn(object, &opts, (self.rules.replicate, self.sweepers.clone(), index)));
        let outcome = self.cx.objects.DeleteObject(&self.cx.ctx, &self.bucket, &object.ObjectName, opts).await;
        executed(object, outcome)
    }

    fn track_sweeper(&self, index: usize, object: &ObjectToDelete, opts: &ObjectOptions) {
        let mut version = object.VersionID.clone();
        if version.is_empty() && opts.VersionSuspended {
            version = nullVersionID.to_string();
        }
        let mut sweeper = newObjSweeper(&self.bucket, &object.ObjectName);
        sweeper.WithVersion(&version).WithVersioning(opts.Versioned, opts.VersionSuspended);
        self.sweepers.lock().unwrap_or_else(PoisonError::into_inner)[index] = Some(sweeper);
    }

    async fn delete_bulk(&self, bulk: Vec<(usize, ObjectToDelete)>, done: &mut [Executed]) {
        if bulk.is_empty() {
            return;
        }
        let versioning = self.rules.versioning.clone();
        let opts = ObjectOptions {
            PrefixEnabledFn: Some(Arc::new(move |prefix: &str| versioning.PrefixEnabled(prefix))),
            VersionSuspended: self.rules.versioning.Suspended(),
            ..Default::default()
        };
        let objects: Vec<ObjectToDelete> = bulk.iter().map(|(_, o)| o.clone()).collect();
        let (deleted, errs) = self.cx.objects.DeleteObjects(&self.cx.ctx, &self.bucket, objects, opts).await;
        for ((pos, _), (deleted, err)) in bulk.iter().zip(deleted.into_iter().zip(errs)) {
            done[*pos] = Executed { deleted, err };
        }
    }

    /// Matches the results to the request entries: a missing key or version counts as deleted, any other error is the
    /// answer of the entry; a request whose objects all name a missing bucket is that error.
    fn settle(&mut self, mut done: Vec<Executed>) -> S3Result<()> {
        let errs: Vec<Option<anyhow::Error>> = done.iter_mut().map(|e| e.err.take()).collect();
        if isAllBucketsNotFound(&errs) {
            let first = errs.into_iter().next().flatten().unwrap_or_else(|| anyhow::anyhow!("bucket not found"));
            return Err(self.cx.fail(&first));
        }
        for (pos, err) in errs.into_iter().enumerate() {
            let (object, first) = &self.queue[pos];
            let slot = match err {
                Some(err) if !(isErrObjectNotFound(&err) || isErrVersionNotFound(&err)) => self.failed(object, &err),
                _ => Slot::Done(self.recorded(object, std::mem::take(&mut done[pos].deleted))),
            };
            self.slots[*first] = slot;
        }
        for (index, first) in &self.duplicates {
            self.slots[*index] = self.slots[*first].clone();
        }
        Ok(())
    }

    fn failed(&self, object: &ObjectToDelete, err: &anyhow::Error) -> Slot {
        let api = s3lite_services::cmd::toAPIError(&self.cx.ctx, err);
        Slot::Failed(failure(&api, object, None))
    }

    /// The replication state of the entry is the one decided before the delete (it may have changed under the lock).
    fn recorded(&self, object: &ObjectToDelete, mut deleted: DeletedObject) -> DeletedObject {
        if self.rules.replicate && object.VersionID.is_empty() && !self.rules.locked_null(object) {
            deleted.ReplicationState = object.ReplicationState();
        }
        deleted
    }
}

/// The deleted-object entry of the object layer's answer; a delete marker is named with its version and time.
fn executed(object: &ObjectToDelete, outcome: anyhow::Result<s3lite_types::cmd::ObjectInfo>) -> Executed {
    let (oi, err) = match outcome {
        Ok(oi) => (oi, None),
        Err(e) => (objectInfoOfErr(&e).unwrap_or_default(), Some(e)),
    };
    let mut deleted = DeletedObject {
        ObjectName: object.ObjectName.clone(),
        VersionID: object.VersionID.clone(),
        ReplicationState: oi.ReplicationState(),
        ..Default::default()
    };
    if object.VersionID.is_empty() && oi.DeleteMarker {
        deleted.DeleteMarker = true;
        deleted.DeleteMarkerVersionID = oi.VersionID.clone();
        deleted.DeleteMarkerMTime = DeleteMarkerMTime { Time: Some(oi.ModTime) };
    }
    Executed { deleted, err }
}
