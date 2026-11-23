use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::s3_client::pkg::set;
use crate::erasure_server_pool_locks::erasure_server_pool_locks_functions::{context_error, get_ns_locks};
use crate::erasure_server_pool_locks::ns_lock_request::NsLockRequest;
use crate::erasure_server_pool_locks::shared_delete_results::SharedDeleteResults;

// SetGroupDelete deletes the members of objects, which all hash to one erasure set, under that set's lock, and
// writes their results. Nothing else writes them.
pub(super) struct SetGroupDelete<'a> {
    pub(super) ctx: &'a Ctx,
    pub(super) bucket: &'a str,
    pub(super) erasure_objects: &'a ErasureObjects,
    pub(super) objects: &'a [ObjectToDelete],
    pub(super) members: &'a [usize],
    pub(super) options: ObjectOptions,
    pub(super) shared: &'a SharedDeleteResults,
    pub(super) timeout: &'a DynamicTimeout,
}

impl SetGroupDelete<'_> {
pub(super) async fn run(self) {
        if let Some(err) = context_error(self.ctx) {
            self.fail(err);
            return;
        }
        let batch: Vec<ObjectToDelete> = self.members.iter().map(|&member| self.objects[member].clone()).collect();
        let mut names = set::new_string_set();
        for object in &batch {
            names.add_entry(object.object_name.clone());
        }
        let resources = names.to_slice();
        let request = NsLockRequest {
            new_lock: Box::new(|| self.erasure_objects.new_ns_lock(self.bucket, &resources)), // TODO(port): variadic NewNSLock(bucket, resources...)
            write: true,
            atomic: self.erasure_objects.ns_mutex.is_dist_erasure || resources.len() == 1,
        };
        let unlock = match get_ns_locks(self.ctx, vec![request], self.timeout).await {
            Ok((_lock_context, unlock)) => unlock,
            Err(err) => {
                self.fail(err);
                return;
            }
        };
        let (deleted, errs) = self.erasure_objects.delete_objects(self.bucket, &batch, self.options.clone()).await;
        unlock();
        self.merge(deleted, errs);
    }

fn fail(&self, err: Error) {
        let err = s3lite_errkit::Shared::new(err);
        let mut results = self.shared.lock();
        for &member in self.members {
            results.1[member] = Some(err.error());
        }
    }

// Merge as the pools loop of DeleteObjects does for one pool.
    fn merge(&self, deleted: Vec<DeletedObject>, mut errs: Vec<Option<Error>>) {
        let mut results = self.shared.lock();
        for (position, &member) in self.members.iter().enumerate() {
            if errs[position].is_none() && deleted[position].found {
                results.0[member] = deleted[position].clone();
                results.1[member] = None;
                continue;
            }
            if results.1[member].is_none() {
                results.0[member] = deleted[position].clone();
                results.1[member] = errs[position].take();
            }
        }
    }
}
