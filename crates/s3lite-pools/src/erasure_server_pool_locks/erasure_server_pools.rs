use crate::prelude::*;
use crate::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_locks::erasure_server_pool_locks_functions::get_ns_locks;
use crate::erasure_server_pool_locks::lock_entry::LockEntry;
use crate::erasure_server_pool_locks::ns_lock_request::NsLockRequest;
use crate::erasure_server_pool_locks::constants::DELETE_SET_GROUPS_DEFAULT;
use crate::erasure_server_pool_locks::shared_delete_results::SharedDeleteResults;
use crate::erasure_server_pool_locks::set_group_delete::SetGroupDelete;
use crate::erasure_server_pool_locks::sets_delete::SetsDelete;

// Object lock domains.
//
// Every erasure set has its own lockers, one per host among its drives, and a
// distributed lock is granted by a majority of them. Two locks of one name
// exclude each other only when they ask the same lockers. In a single pool the
// writers (PutObject, multipart commit, PutObjectPart, tags, retention, legal
// hold, metadata, restore, transition, heal) lock in the set an object hashes
// to. The pools layer locks an object, and its upload IDs, in the same set, so
// that a pool whose sets use different hosts still has one lock per object.
// With several pools every object write takes the pools lock instead, which
// these helpers then return unchanged.
//
// Generic NewNSLock keeps one stable domain for names that are not objects:
// bucket and IAM metadata locks, format and leader coordination, and the
// /[replicate]/ serializer.

impl ErasureServerPools {
// NewObjectNSLock returns the lock of one object in the lock domain that its
    // writes use: in a single pool the object's own erasure set, otherwise the
    // pools lock. Directory objects are named as storage names them.
    pub fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        let mut object = object.to_string();
        if self.single_pool() {
            object = encode_dir_object(&object);
        }
        self.object_ns_lock(bucket, &object, &object)
    }

// uploadIDNSLock returns the guard of one upload ID. It is chosen by the
    // upload's object, as PutObjectPart locks it in that object's set; the name
    // locked stays object/uploadID.
    pub fn upload_idns_lock(&self, bucket: &str, object: &str, upload_id: &str) -> Arc<dyn RWLocker> {
        self.object_ns_lock(bucket, object, &path_join(&[object, upload_id]))
    }

// objectNSLock returns the lock of resource, a name owned by object, in the
    // lock domain of object.
    pub fn object_ns_lock(&self, bucket: &str, object: &str, resource: &str) -> Arc<dyn RWLocker> {
        if self.single_pool() {
            return self.server_pools[0].get_hashed_set(&encode_dir_object(object)).new_ns_lock(bucket, resource);
        }
        self.new_ns_lock(bucket, resource)
    }
}

impl ErasureServerPools {
// lockObjects takes the locks of several objects, such as the source and
    // destination of a copy, before any of them is read. A name that appears twice
    // gets one lock, a write lock if either asks for one. The locks are taken in
    // one order, by lock domain and then by bucket and object, and transactionally
    // (see getNSLocks), so that two copies in opposite directions, or an operation
    // that orders its locks differently, cannot hold each other forever. The
    // returned context ends when any of the locks is lost; the returned function
    // releases them all.
    pub async fn lock_objects(&self, ctx: &Ctx, requests: Vec<ObjectLockRequest>) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        let ns_locks: Vec<NsLockRequest> = self.lock_entries(requests).into_iter().map(|entry| {
            let (bucket, object) = (entry.object_lock_request.bucket.clone(), entry.object_lock_request.object.clone());
            NsLockRequest {
                new_lock: Box::new(move || self.new_object_ns_lock(&bucket, &object)),
                write: entry.object_lock_request.write,
                atomic: true,
            }
        }).collect();
        get_ns_locks(ctx, ns_locks, &self.deps.operation_timeout).await
    }

// The distinct locks of the requests, in the order in which they are taken.
    fn lock_entries(&self, requests: Vec<ObjectLockRequest>) -> Vec<LockEntry> {
        let split_domains = self.single_pool() && !self.server_pools[0].shares_local_ns_lock();
        let mut entries: Vec<LockEntry> = Vec::with_capacity(requests.len());
        for mut request in requests {
            request.object = encode_dir_object(&request.object);
            let domain = if split_domains { self.server_pools[0].get_hashed_set_index(&request.object) as i64 } else { 0 };
            let resource = path_join(&[&request.bucket, &request.object]);
            if let Some(existing) = entries.iter_mut().find(|entry| entry.domain == domain && entry.resource == resource) {
                existing.object_lock_request.write = existing.object_lock_request.write || request.write;
                continue;
            }
            entries.push(LockEntry { object_lock_request: request, domain, resource });
        }
        entries.sort_by(|left, right| left.domain.cmp(&right.domain).then_with(|| left.resource.cmp(&right.resource)));
        entries
    }
}

impl ErasureServerPools {
// deleteObjectsInSets is the bulk delete of a single pool whose sets do not
    // share one lock table. The names are grouped by the set they hash to, the
    // lock domain of their writers. The groups run concurrently, up to
    // deleteSetGroupsLimit at a time, as the sets of one bulk delete did before;
    // each takes its set's lock over all of its names in one acquisition, deletes
    // its sub-batch, and releases the lock. A group holds only its own set's lock
    // and waits for no other, so the groups cannot hold each other.
    //
    // Each group's lock is taken in the request's context. A group whose lock
    // cannot be taken fails as a whole and the other groups still run; a group
    // that starts after the request was canceled fails without storage work.
    // Each result is written only by the group of its object and keeps its
    // position in objects. Replication, events and auditing stay with the
    // callers, on the merged results.
    pub async fn delete_objects_in_sets(&self, ctx: &Ctx, request: SetsDelete<'_>, deleted: &mut Vec<DeletedObject>, errs: &mut Vec<Option<Error>>) {
        let pool = &self.server_pools[0];
        let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
        for (position, object) in request.objects.iter().enumerate() {
            let index = pool.get_hashed_set_index(&object.object_name) as usize;
            groups.entry(index).or_default().push(position);
        }
        let mut order: Vec<usize> = groups.keys().copied().collect();
        order.sort();

        // Each result is written only by the group of its object: the shared
        // slices are guarded by a mutex that is held only to write.
        let shared: SharedDeleteResults = parking_lot::Mutex::new((std::mem::take(deleted), std::mem::take(errs)));
        let semaphore = tokio::sync::Semaphore::new(std::cmp::min(order.len(), DELETE_SET_GROUPS_DEFAULT as usize));
        futures::future::join_all(order.iter().map(|index| {
            let group = SetGroupDelete {
                ctx,
                bucket: request.bucket,
                erasure_objects: &pool.sets[*index],
                objects: request.objects,
                members: &groups[index],
                options: request.options.clone(),
                shared: &shared,
                timeout: request.timeout,
            };
            let semaphore = &semaphore;
            async move {
                let _permit = semaphore.acquire().await.unwrap();
                group.run().await;
            }
        })).await;
        (*deleted, *errs) = shared.into_inner();
    }
}
