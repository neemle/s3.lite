use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use futures::future::join_all;
use crate::s3_client::pkg::set;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::delete_marker::deletes_data;
use crate::erasure_server_pool::data_deletes::DataDeletes;
use crate::erasure_server_pool::pool_batch::PoolBatch;

// BulkDelete deletes the objects of one bucket in all pools.
pub(super) struct BulkDelete<'a> {
    pub(super) pools: &'a ErasureServerPools,
    pub(super) ctx: Ctx,
    pub(super) bucket: &'a str,
    pub(super) objects: Vec<ObjectToDelete>,
    pub(super) options: ObjectOptions,
    pub(super) deleted: Vec<DeletedObject>,
    pub(super) errs: Vec<Option<Error>>,
}

impl BulkDelete<'_> {
fn fail_all(&mut self, err: Error) {
        let shared = s3lite_errkit::Shared::new(err);
        for slot in &mut self.errs {
            *slot = Some(shared.error());
        }
    }

pub(super) async fn run(mut self) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        if self.options.delete_all_versions {
            for slot in &mut self.errs {
                *slot = Some(err_delete_all_unsupported());
            }
            return (self.deleted, self.errs);
        }
        let names = self.check_names();

        // A name that fails the check keeps its error and goes no further. Joined
        // to the bucket it can name a path in another bucket or in the meta
        // bucket, so it is not locked, looked up or sent to a drive. The other
        // names are deleted as a request of their own: everything below sees only
        // names that passed.
        if self.errs.iter().any(std::option::Option::is_some) {
            self.delete_valid_names().await;
        } else if self.pools.single_pool() && !self.pools.server_pools[0].shares_local_ns_lock() {
            self.delete_by_sets().await;
        } else {
            self.delete_with_bulk_lock(&names).await;
        }
        (self.deleted, self.errs)
    }

// A single pool locks each name in the set its writers lock it in, one
    // set at a time. A single node keeps one lock table for all sets, so it
    // keeps the one bulk lock: its local lock takes the names one by
    // one and holds the earlier names while it waits.
    async fn delete_by_sets(&mut self) {
        let request = SetsDelete { bucket: self.bucket, objects: &self.objects, options: self.options.clone(), timeout: &self.pools.deps.operation_timeout };
        self.pools.delete_objects_in_sets(&self.ctx, request, &mut self.deleted, &mut self.errs).await;
        self.decode_names();
    }

// Acquire a bulk write lock across 'objects'
    async fn delete_with_bulk_lock(&mut self, names: &set::StringSet) {
        let name_slice = names.to_slice();
        let name_refs: Vec<&str> = name_slice.iter().map(std::string::String::as_str).collect();
        let multi_delete_lock = self.pools.new_ns_lock(self.bucket, &name_refs);
        let lkctx = match multi_delete_lock.get_lock(&self.ctx, &self.pools.deps.operation_timeout).await {
            Ok(lkctx) => lkctx,
            Err(err) => {
                self.fail_all(err);
                return;
            }
        };
        self.ctx = lkctx.context();
        self.delete_locked().await;
        self.decode_names();
        multi_delete_lock.unlock_exclusive(lkctx); // defer multiDeleteLock.Unlock(lkctx)
    }

// Encodes the names, validates them, and prepares the result of each object. Returns the names.
    fn check_names(&mut self) -> set::StringSet {
        let mut names = set::new_string_set();
        for (index, object) in self.objects.iter_mut().enumerate() {
            object.object_name = encode_dir_object(&object.object_name);
            self.deleted[index] = DeletedObject {
                object_name: decode_dir_object(&object.object_name),
                version_id: object.version_id.clone(),
                replication_state: object.replication_state(),
                ..Default::default()
            };

            self.errs[index] = check_del_obj_args(&self.ctx, self.pools.sys(), self.bucket, &object.object_name).err();
            names.add_entry(&object.object_name);
        }
        names
    }

fn decode_names(&mut self) {
        for deleted in &mut self.deleted {
            deleted.object_name = decode_dir_object(&deleted.object_name);
        }
    }

// Deletes the names that passed the check as a request of their own.
    async fn delete_valid_names(&mut self) {
        let positions: Vec<usize> = (0..self.objects.len()).filter(|&index| self.errs[index].is_none()).collect();
        if positions.is_empty() {
            return;
        }
        let valid: Vec<ObjectToDelete> = positions.iter().map(|&index| self.objects[index].clone()).collect();
        let (deleted, errs) = Box::pin(self.pools.delete_objects(&self.ctx, self.bucket, valid, self.options.clone())).await;
        for (&position, (deleted, err)) in positions.iter().zip(deleted.into_iter().zip(errs)) {
            self.deleted[position] = deleted;
            self.errs[position] = err;
        }
    }

// Deletes under the lock of all names.
    async fn delete_locked(&mut self) {
        let batch = if self.pools.single_pool() { PoolBatch { objects: self.objects.clone(), positions: (0..self.objects.len()).collect() } } else { self.split_data_deletes().await };
        let pool_count = self.pools.server_pools.len();
        let mut deleted_by_pool: Vec<Vec<DeletedObject>> = vec![Vec::new(); pool_count];
        let mut errs_by_pool: Vec<Vec<Option<Error>>> = (0..pool_count).map(|_| Vec::new()).collect();

        if !batch.objects.is_empty() {
            // errgroup.WithNErrs(len(z.serverPools)).WithConcurrency(len(z.serverPools))
            let futs = self.pools.server_pools.iter().map(|pool| pool.delete_objects(&self.ctx, self.bucket, batch.objects.clone(), self.options.clone()));
            let results = join_all(futs).await; // wait to check all the pools.
            for (pool, (deleted, errs)) in results.into_iter().enumerate() {
                deleted_by_pool[pool] = deleted;
                errs_by_pool[pool] = errs;
            }
        }

        for member in 0..batch.objects.len() {
            self.merge_pool_results(batch.positions[member], member, &deleted_by_pool, &mut errs_by_pool);
        }
    }

// Takes the result of the object from the first pool that deleted it; otherwise the first error.
    fn merge_pool_results(&mut self, position: usize, member: usize, deleted_by_pool: &[Vec<DeletedObject>], errs_by_pool: &mut [Vec<Option<Error>>]) {
        for (deleted, errs) in deleted_by_pool.iter().zip(errs_by_pool.iter_mut()) {
            if errs[member].is_none() && deleted[member].found {
                // A fast exit when the object is found and removed
                self.deleted[position] = deleted[member].clone();
                self.errs[position] = None;
                return;
            }
            if self.errs[position].is_none() {
                // No error related to this object is found, assign this pool result
                // whether it is nil because there is no object found or because of
                // some other errors such erasure quorum errors.
                self.deleted[position] = deleted[member].clone();
                self.errs[position] = errs[member].take();
            }
        }
    }

// Removing data needs the same authoritative-copy protection as a single
    // DELETE. An online-drive preflight cannot protect against later I/O errors.
    // Keep marker creation after data removal, including when the same request
    // explicitly removes a null version and creates its replacement marker.
    // Deletes the data of the objects that remove data, and returns the markers.
    async fn split_data_deletes(&mut self) -> PoolBatch {
        let mut markers = PoolBatch { objects: Vec::with_capacity(self.objects.len()), positions: Vec::with_capacity(self.objects.len()) };
        let mut data = DataDeletes::default();
        let mut ilm: HashMap<String, LifecycleAllPools> = HashMap::new();
        for position in 0..self.objects.len() {
            self.classify(position, &mut ilm, &mut markers, &mut data).await;
        }
        if !data.objects.is_empty() {
            self.delete_data(&data).await;
        }
        markers
    }

// Puts the object with the markers or the data deletes, or fails it.
    async fn classify(&mut self, position: usize, ilm: &mut HashMap<String, LifecycleAllPools>, markers: &mut PoolBatch, data: &mut DataDeletes) {
        if self.errs[position].is_some() {
            return;
        }
        let object = self.objects[position].clone();
        let protection = match self.approve_ilm_expiry(&object, ilm).await {
            Ok(protection) => protection,
            Err(err) => {
                self.deleted[position] = DeletedObject { object_name: object.object_name.clone(), version_id: object.version_id.clone(), ..Default::default() };
                self.errs[position] = Some(err);
                return;
            }
        };
        if !deletes_data(&object, &self.options) {
            markers.objects.push(object);
            markers.positions.push(position);
        } else if self.pools.copy_without_delete_quorum(&self.ctx, self.bucket, &object.object_name, &object.version_id).await {
            self.errs[position] = Some(InsufficientWriteQuorum::default().into());
        } else {
            data.objects.push(object);
            data.positions.push(position);
            data.approved.push(protection);
        }
    }

// A version that ILM expires is checked with the versions of
    // its object in all pools, see checkExpiryAllPools. When the
    // expiry no longer applies, nothing is deleted and nothing is
    // left to replicate. Returns the Object Lock state it was approved with.
    async fn approve_ilm_expiry(&self, object: &ObjectToDelete, ilm: &mut HashMap<String, LifecycleAllPools>) -> Result<ObjectLockState> {
        let version_options = ObjectOptions { expiration: self.options.expiration.clone(), version_id: object.version_id.clone(), ..Default::default() };
        if object.version_id.is_empty() || !self.pools.expiry_needs_all_pools(&version_options) {
            return Ok(ObjectLockState::default());
        }
        if !ilm.contains_key(&object.object_name) {
            ilm.insert(object.object_name.clone(), LifecycleAllPools::load(self.pools, &self.ctx, self.bucket, &object.object_name).await);
        }
        let all = &ilm[&object.object_name];
        all.expiry_applies(self.bucket, &object.object_name, &version_options)?;
        Ok(all.protection(&object.version_id))
    }

async fn delete_data(&mut self, data: &DataDeletes) {
        let batch = DeleteBatch { bucket: self.bucket, objects: &data.objects, approved: &data.approved };
        let (deleted, errs) = self.pools.delete_objects_reconciled(&self.ctx, batch, self.options.clone()).await;
        for (&position, (deleted, err)) in data.positions.iter().zip(deleted.into_iter().zip(errs)) {
            self.deleted[position] = deleted;
            self.errs[position] = err;
        }
    }
}
