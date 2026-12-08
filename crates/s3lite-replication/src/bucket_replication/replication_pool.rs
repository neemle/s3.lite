use crate::*;
use crate::prelude::*;
use crate::internal::ioutil as xioutil;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicI32, AtomicU64, AtomicUsize, Ordering};
use s3lite_rt::supervisor::spawn_supervised;
use crate::bucket_replication::constants::{MRF_MAX_ENTRIES, MRF_QUEUE_INTERVAL, MRF_WORKER_AUTO_DEFAULT, WORKER_AUTO_DEFAULT};
use crate::bucket_replication::replication_replicate::replicate_delete;
use crate::bucket_replication::target_replication::{capped, replicate_object, workers_of_priority};
use crate::bucket_replication::target_resync::newresyncer;
use crate::bucket_replication::deleted_object_replication_info::DeletedObjectReplicationInfo;
use crate::bucket_replication::replication_worker_operation::ReplicationWorkerOperation;
use crate::bucket_replication::shared_queue::SharedQueue;
use crate::bucket_replication::worker_kind::WorkerKind;
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::repl_worker_rx::ReplWorkerRx;

/// ReplicationPool describes replication pool
// Rust shape notes: the reference channels are tokio mpsc (Sender kept in the field, shared Receiver behind an
// async Mutex when several workers consume it); fields guarded by `mu` / atomics in the reference use interior
// mutability here.
pub struct ReplicationPool {
    /// The pool itself, for the narrow ports that take `&self` and spawn routines that own the pool.
    pub me: std::sync::Weak<ReplicationPool>,
    // atomic ops:
    pub active_workers: Arc<AtomicI32>,
    pub active_lrg_workers: Arc<AtomicI32>,
    pub active_mrf_workers: Arc<AtomicI32>,

    pub obj_layer: Arc<dyn ObjectLayer>,
    pub ctx: Ctx,
    pub priority: parking_lot::RwLock<String>,
    pub max_workers: AtomicUsize,
    pub max_l_workers: AtomicUsize,
    pub stats: Arc<ReplicationStats>,
    /// The process state this pool works against: replication targets and stats, bucket config, the local drives its
    /// MRF is persisted through, the leader lock, the node name.
    pub app: &'static AppState,

    pub mu: parking_lot::RwLock<()>,
    pub mrf_mu: tokio::sync::Mutex<()>,
    pub resyncer: Arc<ReplicationResyncer>,

    // workers:
    pub workers: parking_lot::RwLock<Vec<tokio::sync::mpsc::Sender<Box<dyn ReplicationWorkerOperation>>>>,
    pub lrgworkers: parking_lot::RwLock<Vec<tokio::sync::mpsc::Sender<Box<dyn ReplicationWorkerOperation>>>>,

    // mrf:
    pub mrf_worker_kill: SharedQueue<()>,
    pub mrf_replica: SharedQueue<Box<dyn ReplicationWorkerOperation>>,
    pub mrf_save: SharedQueue<MRFReplicateEntry>,
    pub mrf_stop: SharedQueue<()>,
    pub mrf_worker_size: AtomicUsize,
    /// The number of failed objects that is saved at once, before the save interval is over.
    pub mrf_max_entries: AtomicUsize,
    /// The time between two looks at the saved failed objects.
    pub mrf_queue_interval: AtomicU64,
}

impl ReplicationPool {
    pub(super) fn new(ctx: Ctx, object_layer: Arc<dyn ObjectLayer>, sizing: &PoolSizing, stats: Arc<ReplicationStats>, app: &'static AppState, me: std::sync::Weak<ReplicationPool>) -> Self {
        Self {
            me,
            active_workers: Arc::new(AtomicI32::new(0)),
            active_lrg_workers: Arc::new(AtomicI32::new(0)),
            active_mrf_workers: Arc::new(AtomicI32::new(0)),
            workers: parking_lot::RwLock::new(Vec::with_capacity(sizing.workers)),
            lrgworkers: parking_lot::RwLock::new(Vec::with_capacity(sizing.max_l_workers)),
            mrf_replica: SharedQueue::new(100000),
            mrf_worker_kill: SharedQueue::new(std::cmp::max(sizing.failed_workers, 1)),
            resyncer: Arc::new(newresyncer(app)),
            mrf_save: SharedQueue::new(100000),
            mrf_stop: SharedQueue::new(1),
            ctx,
            obj_layer: object_layer,
            stats,
            app,
            priority: parking_lot::RwLock::new(sizing.priority.clone()),
            max_workers: AtomicUsize::new(sizing.max_workers),
            max_l_workers: AtomicUsize::new(sizing.max_l_workers),
            mu: parking_lot::RwLock::new(()),
            mrf_mu: tokio::sync::Mutex::new(()),
            mrf_worker_size: AtomicUsize::new(0),
            mrf_max_entries: AtomicUsize::new(MRF_MAX_ENTRIES),
            mrf_queue_interval: AtomicU64::new(MRF_QUEUE_INTERVAL.as_millis() as u64),
        }
    }

    /// AddMRFWorker adds a pending/failed replication worker to handle requests that could not be queued
    /// to the other workers
    pub async fn add_mrf_worker(self: Arc<Self>) {
        let (input, tracker) = (self.mrf_replica.receiver.clone(), self.active_mrf_workers.clone());
        self.run_worker(WorkerKind::Mrf, input, tracker).await;
    }

    /// Takes the tasks of the queue one by one, until the pool is canceled, the queue is closed or (for a worker of the
    /// failed objects) the worker is told to stop. The tracker counts the tasks that are running.
    pub(super) async fn run_worker(self: Arc<Self>, kind: WorkerKind, input: ReplWorkerRx, tracker: Arc<AtomicI32>) {
        loop {
            let kill = self.mrf_worker_kill.receiver.clone();
            let task = tokio::select! {
                _ = self.ctx.cancelled() => return,
                task = async { input.lock().await.recv().await } => task,
                _ = async { if kind == WorkerKind::Mrf { kill.lock().await.recv().await } else { std::future::pending().await } } => return,
            };
            let Some(task) = task else { return };
            self.run_task(kind, &*task, &tracker).await;
        }
    }

    pub(super) async fn run_task(&self, kind: WorkerKind, task: &dyn ReplicationWorkerOperation, tracker: &AtomicI32) {
        if let Some(info) = task.as_any().downcast_ref::<ReplicateObjectInfo>() {
            tracker.fetch_add(1, Ordering::SeqCst);
            self.stats.inc_q(&info.bucket, info.size, info.delete_marker, info.op_type);
            replicate_object(self.app, &self.ctx, info.clone(), self.obj_layer.clone()).await;
            self.stats.dec_q(&info.bucket, info.size, info.delete_marker, info.op_type);
            tracker.fetch_add(-1, Ordering::SeqCst);
        } else if kind != WorkerKind::Mrf
            && let Some(info) = task.as_any().downcast_ref::<DeletedObjectReplicationInfo>()
        {
            tracker.fetch_add(1, Ordering::SeqCst);
            // The large workers do not count the deletes in the queue statistics.
            let counted = kind == WorkerKind::Standard;
            if counted {
                self.stats.inc_q(&info.bucket, 0, true, info.op_type);
            }
            replicate_delete(self.app, &self.ctx, info.clone(), self.obj_layer.clone()).await;
            if counted {
                self.stats.dec_q(&info.bucket, 0, true, info.op_type);
            }
            tracker.fetch_add(-1, Ordering::SeqCst);
        } else {
            let (message, tag) = kind.unknown_task();
            bug_log_if(&self.ctx, anyhow!("{message}"), &[tag]);
        }
    }

    /// ResizeLrgWorkers sets replication workers pool for large transfers(>=128MiB) to new size.
    /// checkOld can be set to an expected value.
    /// If the worker count changed
    pub fn resize_lrg_workers(self: &Arc<Self>, size: usize, check_old: usize) {
        self.resize_pool(WorkerKind::Large, size, check_old);
    }

    /// ActiveWorkers returns the number of active workers handling replication traffic.
    pub fn active_workers(&self) -> usize {
        self.active_workers.load(Ordering::SeqCst) as usize
    }

    /// ActiveMRFWorkers returns the number of active workers handling replication failures.
    pub fn active_mrf_workers(&self) -> usize {
        self.active_mrf_workers.load(Ordering::SeqCst) as usize
    }

    /// ActiveLrgWorkers returns the number of active workers handling traffic > 128MiB object size.
    pub fn active_lrg_workers(&self) -> usize {
        self.active_lrg_workers.load(Ordering::SeqCst) as usize
    }

    /// ResizeWorkers sets replication workers pool to new size.
    /// checkOld can be set to an expected value.
    /// If the worker count changed
    pub fn resize_workers(self: &Arc<Self>, size: usize, check_old: usize) {
        self.resize_pool(WorkerKind::Standard, size, check_old);
    }

    /// Sets the number of workers of the regular or of the large queue.
    pub(super) fn resize_pool(self: &Arc<Self>, kind: WorkerKind, size: usize, check_old: usize) {
        let _mu = self.mu.write();
        let (queues, capacity, tracker, name) = if kind == WorkerKind::Large {
            (&self.lrgworkers, 100000, &self.active_lrg_workers, "replication large worker")
        } else {
            (&self.workers, 10000, &self.active_workers, "replication worker")
        };
        let mut queues = queues.write();

        if (check_old > 0 && queues.len() != check_old) || size == queues.len() || size < 1 {
            // Either already satisfied or worker count changed while we waited for the lock.
            return;
        }
        while queues.len() < size {
            let queue = SharedQueue::new(capacity);
            queues.push(queue.sender);
            let (receiver, tracker, pool) = (queue.receiver, tracker.clone(), self.clone());
            spawn_supervised(name, self.ctx.to_token(), move || pool.clone().run_worker(kind, receiver.clone(), tracker.clone()));
        }
        while queues.len() > size {
            let worker = queues.pop().unwrap();
            xioutil::safe_close(Some(worker));
        }
    }

    /// ResizeWorkerPriority sets replication failed workers pool size
    pub fn resize_worker_priority(self: &Arc<Self>, pri: &str, max_workers: usize, max_l_workers: usize) {
        let (workers, mrf_workers) = {
            let _mu = self.mu.write();
            *self.priority.write() = pri.to_string();
            self.max_workers.store(max_workers, Ordering::SeqCst);
            self.workers_of_priority(pri, max_workers)
        };
        self.resize_workers(workers, 0);
        self.resize_failed_workers(mrf_workers);
        self.resize_lrg_workers(if max_l_workers == 0 { LARGE_WORKER_COUNT } else { max_l_workers }, 0);
    }

    /// The worker counts (regular, failed objects) of a priority. With the automatic priority they grow by one from
    /// the current counts.
    pub(super) fn workers_of_priority(&self, priority: &str, max_workers: usize) -> (usize, usize) {
        let (mut workers, mut mrf_workers) = workers_of_priority(priority);
        if !matches!(priority, "fast" | "slow") {
            let current = self.workers.read().len();
            if current < WORKER_AUTO_DEFAULT {
                workers = std::cmp::min(current + 1, WORKER_AUTO_DEFAULT);
            }
            let current_mrf = self.mrf_worker_size.load(Ordering::SeqCst);
            if current_mrf < MRF_WORKER_AUTO_DEFAULT {
                mrf_workers = std::cmp::min(current_mrf + 1, MRF_WORKER_AUTO_DEFAULT);
            }
        }
        (capped(workers, max_workers), capped(mrf_workers, max_workers))
    }

    /// ResizeFailedWorkers sets replication failed workers pool size
    pub fn resize_failed_workers(self: &Arc<Self>, n: usize) {
        let _mu = self.mu.write();

        while self.mrf_worker_size.load(Ordering::SeqCst) < n {
            self.mrf_worker_size.fetch_add(1, Ordering::SeqCst);
            let pool = self.clone();
            spawn_supervised("replication MRF worker", self.ctx.to_token(), move || pool.clone().add_mrf_worker());
        }
        while self.mrf_worker_size.load(Ordering::SeqCst) > n {
            self.mrf_worker_size.fetch_sub(1, Ordering::SeqCst);
            let pool = self.clone();
            tokio::spawn(async move { let _ = pool.mrf_worker_kill.sender.send(()).await; });
        }
    }
}
