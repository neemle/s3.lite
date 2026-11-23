use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use futures::StreamExt;
use crate::erasure_server_pool_consistency::delete_batch::DeleteBatch;
use crate::erasure_server_pool_consistency::object_lookup::ObjectLookup;
use crate::erasure_server_pool_consistency::pool_batch::PoolBatch;

// ReconciledBatchDelete removes data while retaining each item's authoritative copy until every other pool has
// completed its cleanup.
pub(super) struct ReconciledBatchDelete<'a> {
    pub(super) pools: &'a ErasureServerPools,
    pub(super) ctx: &'a Ctx,
    pub(super) batch: DeleteBatch<'a>,
    pub(super) options: ObjectOptions,
    pub(super) lookups: Vec<ObjectLookup>,
    pub(super) deleted: Vec<DeletedObject>,
    pub(super) errs: Vec<Option<Error>>,
}

impl<'a> ReconciledBatchDelete<'a> {
pub(super) fn new(pools: &'a ErasureServerPools, ctx: &'a Ctx, batch: DeleteBatch<'a>, options: ObjectOptions) -> Self {
        // Preserve the full request identity even if lookup or cleanup fails.
        // The HTTP handler includes replication state in its response-index key.
        let deleted = batch.objects.iter().map(|object| DeletedObject {
            object_name: object.object_name.clone(),
            version_id: object.version_id.clone(),
            replication_state: object.replication_state(),
            ..Default::default()
        }).collect();
        ReconciledBatchDelete { pools, ctx, batch, options, lookups: Vec::new(), deleted, errs: Vec::new() }
    }

pub(super) async fn run(mut self) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        self.look_up_objects().await;
        for primary_pass in [false, true] {
            self.delete_pass(primary_pass).await;
        }
        self.delete_tiered_objects().await;
        (self.deleted, self.errs)
    }

async fn look_up_objects(&mut self) {
        // Owned (index, name, version) tuples: a closure borrowing `&ObjectToDelete` makes the stream's FnMut
        // higher-ranked over the item lifetime, which rustc cannot prove for the enclosing Send future.
        let keys: Vec<(usize, String, String)> = self.batch.objects.iter().enumerate().map(|(index, object)| (index, object.object_name.clone(), object.version_id.clone())).collect();
        let this = &*self;
        // TODO(port): Go uses errgroup.WithNErrs(len(objects)).WithConcurrency(32); emulated with buffer_unordered
        let mut found: Vec<(usize, ObjectLookup)> = futures::stream::iter(keys.into_iter().map(|(index, name, version_id)| async move { (index, this.look_up(&name, version_id).await) })).buffer_unordered(32).collect().await;
        found.sort_by_key(|(index, _)| *index);
        self.errs = found.iter_mut().map(|(_, lookup)| lookup.err.take()).collect();
        self.lookups = found.into_iter().map(|(_, lookup)| lookup).collect();
    }

async fn look_up(&self, name: &str, version_id: String) -> ObjectLookup {
        let options = ObjectOptions { version_id, no_audit_log: true, ..Default::default() };
        match self.pools.object_pool_infos(self.ctx, self.batch.bucket, name, options).await {
            Ok(copies) => ObjectLookup {
                primary: Some(copies[0].index),
                tiered: copies.iter().any(|copy| copy.obj_info.transitioned_object.status == lifecycle::TRANSITION_COMPLETE),
                err: None,
            },
            Err(err) if is_err_object_not_found(&err) || is_err_version_not_found(&err) => ObjectLookup { primary: None, tiered: false, err: None },
            Err(err) if is_err_read_quorum(&err) => {
                let write_quorum = InsufficientWriteQuorum { bucket: self.batch.bucket.to_string(), object: decode_dir_object(name), ..Default::default() };
                ObjectLookup { primary: None, tiered: false, err: Some(Error::new(write_quorum)) }
            }
            Err(err) => ObjectLookup { primary: None, tiered: false, err: Some(err) },
        }
    }

// One pass deletes either from the pools that do not win reads, or from the pool that does. Each pass still
    // uses the set layer's bulk disk I/O and runs pools concurrently. Include apparently absent pools in cleanup:
    // read-quorum absence is not proof that an offline drive holds no remaining copy.
    async fn delete_pass(&mut self, primary_pass: bool) {
        let mut batches = self.plan_pass(primary_pass);
        self.run_pass(&mut batches).await;
        for batch in &mut batches {
            self.merge_pool_batch(batch, primary_pass);
        }
    }

fn plan_pass(&self, primary_pass: bool) -> Vec<PoolBatch> {
        let mut batches: Vec<PoolBatch> = (0..self.pools.server_pools.len()).map(|_| PoolBatch::default()).collect();
        for (index, object) in self.batch.objects.iter().enumerate() {
            if self.errs[index].is_some() || self.lookups[index].tiered {
                continue;
            }
            for pool in self.pools_in_pass(index, primary_pass) {
                batches[pool].objects.push(object.clone());
                batches[pool].indices.push(index);
            }
        }
        batches
    }

fn pools_in_pass(&self, index: usize, primary_pass: bool) -> impl Iterator<Item = usize> + use<> {
        let primary = self.lookups[index].primary;
        (0..self.pools.server_pools.len()).filter(move |pool| (Some(*pool) == primary) == primary_pass)
    }

async fn run_pass(&self, batches: &mut [PoolBatch]) {
        // TODO(port): Go uses errgroup.WithNErrs + group.Go; emulated with join_all
        let results: Vec<(usize, Vec<DeletedObject>, Vec<Option<Error>>)> = futures::future::join_all(self.pools.server_pools.iter().enumerate().filter(|(pool, _)| !batches[*pool].objects.is_empty()).map(|(pool, server_pool)| {
            let objects = &batches[pool].objects;
            let options = self.options.clone();
            async move {
                let (deleted, errs) = server_pool.delete_objects(self.ctx, self.batch.bucket, objects.clone(), options).await;
                (pool, deleted, errs)
            }
        })).await;
        for (pool, deleted, errs) in results {
            batches[pool].deleted = deleted;
            batches[pool].errs = errs;
        }
    }

fn merge_pool_batch(&mut self, batch: &mut PoolBatch, primary_pass: bool) {
        for (position, &index) in batch.indices.iter().enumerate() {
            if self.errs[index].is_some() {
                continue;
            }
            if batch.errs[position].is_some() {
                self.errs[index] = batch.errs[position].take();
            } else if primary_pass || self.lookups[index].primary.is_none() {
                self.deleted[index] = batch.deleted[position].clone();
            }
        }
    }

// Tiered copies can share one remote object, including restored copies.
    // Reuse the existing reconciliation which suppresses premature tier GC.
    // Serializing this uncommon path also keeps duplicate key/version entries
    // in one request from racing their metadata updates under the shared lock.
    async fn delete_tiered_objects(&mut self) {
        let batch = self.batch;
        for (index, object) in batch.objects.iter().enumerate() {
            // Only an object that was found can be tiered, and the passes above set the error of the objects they delete.
            if !self.lookups[index].tiered {
                continue;
            }
            let result = self.pools.delete_object_reconciled(self.ctx, batch.bucket, &object.object_name, self.tiered_delete_options(index, object)).await;
            if let Err(err) = &result
                && s3lite_errkit::has(err, &LifecycleError::LifecycleNotApplicable)
            {
                // A later lifecycle rejection did not commit a local purge. Do
                // not let the worker replicate the request's pending decision.
                self.deleted[index].replication_state = ReplicationState::default();
            }
            match result {
                Err(err) if !is_err_object_not_found(&err) && !is_err_version_not_found(&err) => self.errs[index] = Some(err),
                _ => self.deleted[index].found = true,
            }
        }
    }

fn tiered_delete_options(&self, index: usize, object: &ObjectToDelete) -> ObjectOptions {
        let mut delete_options = self.options.clone();
        delete_options.version_id = object.version_id.clone();
        delete_options.no_lock = true;
        // DeleteObjects already checked ordinary ILM UUID/explicit null
        // versions against all pools. Empty IDs and user deletes have no such
        // authorization; restored-copy expiry uses the single-object path.
        delete_options.expiration.checked_all_pools = self.options.expiration.expire && !object.version_id.is_empty();
        if delete_options.expiration.checked_all_pools {
            delete_options.expiration.approved_protection = self.batch.approved[index].clone();
        }
        delete_options.delete_replication = object.replication_state();
        if let Some(prefix_enabled) = &self.options.prefix_enabled_fn {
            delete_options.versioned = (prefix_enabled)(&object.object_name);
        }
        delete_options
    }
}
