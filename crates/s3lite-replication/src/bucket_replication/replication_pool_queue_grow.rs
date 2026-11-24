use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::internal::logger;
use s3lite_types::reloc::replication::MIN_LARGE_OBJ_SIZE;
use std::sync::atomic::Ordering;
use s3lite_rt::supervisor::spawn_supervised;
use crate::bucket_replication::constants::MRF_WORKER_MAX_LIMIT;
use crate::bucket_replication::resync_replication::{is_resumable, load_bucket_resync_metadata};
use crate::bucket_replication::deleted_object_replication_info::DeletedObjectReplicationInfo;
use crate::bucket_replication::replication_pool::ReplicationPool;
use crate::bucket_replication::queue_kind::QueueKind;
use crate::bucket_replication::worker_sender::WorkerSender;

impl ReplicationPool {
    /// getWorkerCh gets a worker channel deterministically based on bucket and object names.
    /// Must be able to grab read lock from p.
    pub fn get_worker_ch(&self, bucket: &str, object: &str, _sz: i64) -> Option<WorkerSender> {
        let hash = xxhash_rust::xxh3::xxh3_64(format!("{bucket}{object}").as_bytes());
        let _mu = self.mu.read();
        let workers = self.workers.read();
        if workers.is_empty() {
            return None;
        }
        Some(workers[(hash % workers.len() as u64) as usize].clone())
    }

    pub fn queue_replica_task(self: &Arc<Self>, ri: ReplicateObjectInfo) {
        // (Go: `if p == nil { return }`; the Singleton Get() hands back a live pool here)
        // if object is large, queue it to a static set of large workers
        if ri.size >= MIN_LARGE_OBJ_SIZE {
            self.queue_large_replica_task(ri);
            return;
        }

        let (channel, heal_channel) = if ri.op_type == replication::HEAL_REPLICATION_TYPE || ri.op_type == replication::EXISTING_OBJECT_REPLICATION_TYPE {
            (Some(self.mrf_replica.sender.clone()), self.get_worker_ch(&ri.bucket, &ri.name, ri.size))
        } else {
            (self.get_worker_ch(&ri.bucket, &ri.name, ri.size), None)
        };
        // a heal channel exists only next to the channel of the failed objects, so no channel means none at all
        if channel.is_none() {
            return;
        }

        // select { case <-p.ctx.Done(): case healCh <- ri: case ch <- ri: default: ... }
        if self.ctx.err().is_some() {
            return;
        }
        let sent = [&heal_channel, &channel].into_iter().flatten().any(|candidate| candidate.try_send(Box::new(ri.clone())).is_ok());
        if !sent {
            self.queue_mrf_save(ri.to_mrf_entry());
            self.handle_full_queue(QueueKind::Replicas);
        }
    }

    /// Queues a large object to the static set of large workers.
    pub(super) fn queue_large_replica_task(self: &Arc<Self>, ri: ReplicateObjectInfo) {
        let hash = xxhash_rust::xxh3::xxh3_64(format!("{}{}", ri.bucket, ri.name).as_bytes());
        // select { case <-ctx.Done(): case ch <- ri: default: }
        if self.ctx.err().is_some() {
            return;
        }
        let sent = {
            let lrgworkers = self.lrgworkers.read();
            lrgworkers[(hash % lrgworkers.len() as u64) as usize].try_send(Box::new(ri.clone()))
        };
        if sent.is_err() {
            self.queue_mrf_save(ri.to_mrf_entry());
            self.grow_large_workers();
        }
    }

    pub(super) fn grow_large_workers(self: &Arc<Self>) {
        let (max_l_workers, existing) = {
            let _mu = self.mu.read();
            (self.max_l_workers.load(Ordering::SeqCst), self.lrgworkers.read().len())
        };
        let max_l_workers = std::cmp::min(max_l_workers, LARGE_WORKER_COUNT);
        if self.active_lrg_workers() < max_l_workers {
            let workers = std::cmp::min(existing + 1, max_l_workers);
            self.resize_lrg_workers(workers, existing);
        }
    }

    /// A queue could not take a task: warns when the priority keeps the workers as they are, grows them otherwise.
    pub(super) fn handle_full_queue(self: &Arc<Self>, kind: QueueKind) {
        let (priority, max_workers) = {
            let _mu = self.mu.read();
            (self.priority.read().clone(), self.max_workers.load(Ordering::SeqCst))
        };
        let incoming = if kind == QueueKind::Replicas { "traffic" } else { "deletes" };
        match priority.as_str() {
            "fast" => {
                repl_log_once_if(&GLOBAL_CONTEXT, anyhow!("Unable to keep up with incoming {incoming}"), REPLICATION_SUBSYSTEM.as_ref(), &[logger::WARNING_KIND]);
            }
            "slow" => {
                repl_log_once_if(&GLOBAL_CONTEXT, anyhow!("Unable to keep up with incoming {incoming} - we recommend increasing replication priority with `mc admin config set api replication_priority=auto`"), REPLICATION_SUBSYSTEM.as_ref(), &[logger::WARNING_KIND]);
            }
            _ => self.grow_workers(kind, max_workers),
        }
    }

    pub(super) fn grow_workers(self: &Arc<Self>, kind: QueueKind, max_workers: usize) {
        let max_workers = std::cmp::min(max_workers, WORKER_MAX_LIMIT);
        if self.active_workers() < max_workers {
            let (workers, existing) = {
                let _mu = self.mu.read();
                let existing = self.workers.read().len();
                (std::cmp::min(existing + 1, max_workers), existing)
            };
            self.resize_workers(workers, existing);
        }
        if kind == QueueKind::Deletes {
            return;
        }
        let max_mrf_workers = std::cmp::min(max_workers, MRF_WORKER_MAX_LIMIT);
        if self.active_mrf_workers() < max_mrf_workers {
            let workers = {
                let _mu = self.mu.read();
                std::cmp::min(self.mrf_worker_size.load(Ordering::SeqCst) + 1, max_mrf_workers)
            };
            self.resize_failed_workers(workers);
        }
    }
}

impl ReplicationPool {
    pub fn queue_replica_delete_task(self: &Arc<Self>, mut doi: DeletedObjectReplicationInfo) {
        // (Go: `if p == nil { return }`)
        // switch doi.OpType { case HealReplicationType, ExistingObjectReplicationType: fallthrough; default: }
        let channel = self.get_worker_ch(&doi.bucket, &doi.deleted_object.object_name, 0);

        // select { case <-p.ctx.Done(): case ch <- doi: default: ... }
        if self.ctx.err().is_some() {
            return;
        }
        if channel.is_some_and(|candidate| candidate.try_send(Box::new(doi.clone())).is_ok()) {
            return;
        }
        doi.retry_count += 1;
        self.queue_mrf_save(doi.to_mrf_entry());
        self.handle_full_queue(QueueKind::Deletes);
    }
}

impl ReplicationPool {
    /// delete resync metadata from replication resync state in memory
    pub async fn delete_resync_metadata(&self, _ctx: &Ctx, bucket: &str) {
        // (Go: `if p == nil { return }`)
        {
            let _g = self.resyncer.rw_mutex.write().await;
            self.resyncer.status_map.lock().remove(bucket);
        }

        self.app.repl.site_resync_metrics.delete_bucket(&self.app.repl, bucket);
    }

    /// initResync - initializes bucket replication resync for all buckets.
    pub fn init_resync(self: &Arc<Self>, ctx: &Ctx, buckets: Vec<String>, obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        let replication_pool = self;
        let Some(obj_api) = obj_api else {
            return Err(anyhow::Error::new(PeerError::ServerNotInitialized));
        };
        // Load bucket metadata sys in background
        let (replication_pool, routine_ctx) = (replication_pool.clone(), ctx.clone());
        spawn_supervised("replication resync", ctx.to_token(), move || {
            let (replication_pool, routine_ctx, buckets, obj_api) = (replication_pool.clone(), routine_ctx.clone(), buckets.clone(), obj_api.clone());
            async move { replication_pool.start_resync_routine(&routine_ctx, buckets, obj_api).await }
        });
        Ok(())
    }

    pub async fn start_resync_routine(self: &Arc<Self>, ctx: &Ctx, buckets: Vec<String>, obj_api: Arc<dyn ObjectLayer>) {
        // The load never fails (a bucket it cannot read is skipped), so there is nothing to retry: it runs once and
        // the routine then lives until the context ends.
        self.load_resync(ctx, &buckets, obj_api).await;
        ctx.cancelled().await;
    }

    /// Loads bucket replication resync statuses into memory.
    pub async fn load_resync(self: &Arc<Self>, ctx: &Ctx, buckets: &[String], obj_api: Arc<dyn ObjectLayer>) {
        // Make sure only one node running resync on the cluster.
        let ctx = self.app.infra.leader_lock.get_lock(ctx).await;
        let cancel = ctx.clone();
        let mut workers: Vec<tokio::task::JoinHandle<()>> = Vec::new();
        // Keep the merged leader context alive until every resumed run exits.
        // (defer workers.Wait() / defer cancel(): run after the loop below)

        for bucket in buckets {
            let Some(targets) = self.resync_targets(&ctx, bucket, obj_api.clone()).await else {
                continue;
            };
            for (arn, state) in targets.iter().filter(|(_, state)| is_resumable(state)) {
                let options = ResyncOpts { bucket: bucket.clone(), arn: arn.clone(), resync_id: state.resync_id.clone(), resync_before: state.resync_before_date };
                workers.push(self.spawn_resync(&ctx, obj_api.clone(), options));
            }
        }
        for worker in workers.drain(..) {
            let _ = worker.await;
        }
        cancel.cancel();
    }

    /// The resync status of the targets of a bucket: the in-memory status, or the one of the disk when there is none.
    pub(super) async fn resync_targets(&self, ctx: &Ctx, bucket: &str, obj_api: Arc<dyn ObjectLayer>) -> Option<HashMap<String, TargetReplicationResyncStatus>> {
        let mut metadata = match load_bucket_resync_metadata(ctx, bucket, obj_api).await {
            Ok(metadata) => metadata,
            Err(error) => {
                if !s3lite_errkit::has(&error, &StorageError::VolumeNotFound) {
                    repl_log_if(ctx, error, &[]);
                }
                return None;
            }
        };
        let _g = self.resyncer.rw_mutex.write().await;
        let current = self.resyncer.status_map.lock().get(bucket).cloned();
        match current {
            // A concurrent start/cancel is newer than the disk snapshot.
            Some(current) => metadata = current,
            None => {
                self.resyncer.status_map.lock().insert(bucket.to_string(), metadata.clone());
            }
        }
        Some(metadata.clone_tgt_stats())
    }

    pub(super) fn spawn_resync(&self, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, options: ResyncOpts) -> tokio::task::JoinHandle<()> {
        let (resyncer, ctx) = (self.resyncer.clone(), ctx.clone());
        tokio::spawn(async move { resyncer.resync_bucket(&ctx, obj_api, true, options).await })
    }
}
