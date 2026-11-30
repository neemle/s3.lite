//! The execution half of DeleteObjects: the objects that need their own lock (a named version, or the null version of a
//! locked bucket) are deleted one by one with the retention and replication callbacks, the others go to the object layer
//! in bulk; then every result is matched back to the request entry that named the object.
use crate::delete_multi::{failure, Batch, Slot};
use crate::delete_scope::Scope;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{is_all_buckets_not_found, new_obj_sweeper, DeletedObject, DeleteMarkerMTime, ObjectToDelete};
use s3lite_types::cmd::{is_err_object_not_found, is_err_version_not_found, object_info_of_err};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_services::internal::bucket::versioning::Versioning;
use s3s::S3Result;
use std::sync::{Arc, Mutex, PoisonError};

/// The tier sweeper of each entry of the request (only for a deployment with tiers).
pub(crate) type Sweepers = Arc<Mutex<Vec<Option<s3lite_services::cmd::ObjSweeper>>>>;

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
        object.version_id.is_empty() && self.locked && !self.versioning.prefix_enabled(&object.object_name)
    }

    pub(crate) fn options(&self, object: &ObjectToDelete) -> ObjectOptions {
        ObjectOptions {
            version_id: object.version_id.clone(),
            versioned: self.versioning.prefix_enabled(&object.object_name),
            version_suspended: self.versioning.suspended(),
            ..Default::default()
        }
    }

    /// Needs its own delete (with the callbacks), else it goes in the bulk call.
    fn single(&self, object: &ObjectToDelete) -> bool {
        !object.version_id.is_empty() || self.locked_null(object)
    }
}

/// What the object layer answered for one queued object.
#[derive(Default)]
struct Executed {
    deleted: DeletedObject,
    removed_marker_version: Option<String>,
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
        let info = self.cx.info();
        info.set_object_name(object.object_name.clone());
        info.set_version_id(object.version_id.clone());
        let mut opts = self.rules.options(object);
        opts.refuse_locked_overwrite = self.rules.locked_null(object);
        if self.rules.tiered {
            self.track_sweeper(index, object, &opts);
        }
        let scope = Scope::new(&self.cx, &self.bucket, &object.object_name);
        opts.set_eval_retention_bypass_fn(scope.bypass_fn(object));
        opts.set_eval_metadata_fn(scope.batch_metadata_fn(object, &opts, (self.rules.replicate, self.sweepers.clone(), index)));
        let outcome = self.cx.objects.delete_object(&self.cx.ctx, &self.bucket, &object.object_name, opts).await;
        executed(object, outcome)
    }

    fn track_sweeper(&self, index: usize, object: &ObjectToDelete, options: &ObjectOptions) {
        let mut version = object.version_id.clone();
        if version.is_empty() && options.version_suspended {
            version = NULL_VERSION_ID.to_string();
        }
        let mut sweeper = new_obj_sweeper(&self.bucket, &object.object_name);
        sweeper.with_version(&version).with_versioning(options.versioned, options.version_suspended);
        self.sweepers.lock().unwrap_or_else(PoisonError::into_inner)[index] = Some(sweeper);
    }

    async fn delete_bulk(&self, bulk: Vec<(usize, ObjectToDelete)>, done: &mut [Executed]) {
        if bulk.is_empty() {
            return;
        }
        let versioning = self.rules.versioning.clone();
        let options = ObjectOptions {
            prefix_enabled_fn: Some(Arc::new(move |prefix: &str| versioning.prefix_enabled(prefix))),
            version_suspended: self.rules.versioning.suspended(),
            ..Default::default()
        };
        let objects: Vec<ObjectToDelete> = bulk.iter().map(|(_, object)| object.clone()).collect();
        let (deleted, errs) = self.cx.objects.delete_objects(&self.cx.ctx, &self.bucket, objects, options).await;
        for ((pos, _), (deleted, error)) in bulk.iter().zip(deleted.into_iter().zip(errs)) {
            done[*pos] = Executed { deleted, err: error, removed_marker_version: None };
        }
    }

    /// Matches the results to the request entries: a missing key or version counts as deleted, any other error is the
    /// answer of the entry; a request whose objects all name a missing bucket is that error.
    fn settle(&mut self, mut done: Vec<Executed>) -> S3Result<()> {
        let errs: Vec<Option<anyhow::Error>> = done.iter_mut().map(|event| event.err.take()).collect();
        if is_all_buckets_not_found(&errs) {
            let first = errs.into_iter().next().flatten().unwrap_or_else(|| anyhow::anyhow!("bucket not found"));
            return Err(self.cx.fail(&first));
        }
        for (pos, err) in errs.into_iter().enumerate() {
            let (object, first) = &self.queue[pos];
            let slot = match err {
                Some(err) if !(is_err_object_not_found(&err) || is_err_version_not_found(&err)) => self.failed(object, &err),
                _ => Slot::Done {
                    deleted: self.recorded(object, std::mem::take(&mut done[pos].deleted)),
                    removed_marker_version: done[pos].removed_marker_version.take(),
                },
            };
            self.slots[*first] = slot;
        }
        for (index, first) in &self.duplicates {
            self.slots[*index] = self.slots[*first].clone();
        }
        Ok(())
    }

    fn failed(&self, object: &ObjectToDelete, err: &anyhow::Error) -> Slot {
        let api = s3lite_services::cmd::to_api_error(&self.cx.ctx, err);
        Slot::Failed(failure(&api, object, None))
    }

    /// The replication state of the entry is the one decided before the delete (it may have changed under the lock).
    fn recorded(&self, object: &ObjectToDelete, mut deleted: DeletedObject) -> DeletedObject {
        if self.rules.replicate && object.version_id.is_empty() && !self.rules.locked_null(object) {
            deleted.replication_state = object.replication_state();
        }
        deleted
    }
}

/// The deleted-object entry of the object layer's answer; a delete marker is named with its version and time.
fn executed(object: &ObjectToDelete, outcome: anyhow::Result<s3lite_types::cmd::ObjectInfo>) -> Executed {
    let (oi, error) = match outcome {
        Ok(oi) => (oi, None),
        Err(error) => (object_info_of_err(&error).unwrap_or_default(), Some(error)),
    };
    let mut deleted = DeletedObject {
        object_name: object.object_name.clone(),
        version_id: object.version_id.clone(),
        replication_state: oi.replication_state(),
        ..Default::default()
    };
    if object.version_id.is_empty() && oi.delete_marker {
        deleted.delete_marker = true;
        deleted.delete_marker_version_id = oi.version_id.clone();
        deleted.delete_marker_m_time = DeleteMarkerMTime { time: Some(oi.mod_time) };
    }
    // The replication record's marker flag means creation. A removed marker
    // also needs its identity in the S3 response.
    let removed_marker_version = (error.is_none() && !object.version_id.is_empty() && oi.delete_marker)
        .then(|| object.version_id.clone());
    Executed { deleted, removed_marker_version, err: error }
}
