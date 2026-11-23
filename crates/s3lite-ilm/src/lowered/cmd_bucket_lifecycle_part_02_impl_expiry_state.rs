//! Items lowered out of `cmd/bucket_lifecycle/part_02_impl_expiry_state` so that the crates form a DAG (services split, phase A).

use s3lite_service_core::cmd::HostPorts;
use crate::ilm_ports::IlmSlots;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::AppState;
use std::sync::Arc;
use crate::cmd::DailyAllTierStats;
use anyhow::Error;
use crate::cmd::ExpiryOp;
use crate::cmd::ExpiryOpMsg;
use crate::cmd::ExpiryState;
use crate::cmd::ExpiryTask;
use crate::cmd::FreeVersionTask;
use std::collections::HashMap;
use crate::cmd::ILM_FREE_VERSION_DELETE;
use crate::cmd::Jentry;
use s3lite_types::reloc::ilm::LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD;
use s3lite_types::reloc::ilm::LC_EVENT_SRC_S3_COPY_OBJECT;
use s3lite_types::reloc::ilm::LC_EVENT_SRC_S3_PUT_OBJECT;
use crate::cmd::LastDayTierStats;
use s3lite_types::reloc::ilm::LcEventSrc;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::usage::ObjectToDelete;
use crate::cmd::TierOwnershipError;
use crate::cmd::TierRemoteTuple;
use s3lite_types::reloc::usage_cache::TierStats;
use anyhow::anyhow;
use crate::cmd::apply_expiry_on_non_transitioned_objects;
use crate::cmd::apply_expiry_on_transitioned_object;
use crate::cmd::audit_log_lifecycle;
use crate::cmd::bug_log_if;
use crate::cmd::delete_object_versions;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::is_err_version_not_found;
use s3lite_types::reloc::ilm::new_lifecycle_audit_event;
use crate::cmd::transition_log_if;
use crate::cmd::transition_object;
use s3lite_rt::supervisor::spawn_supervised;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_kernel::domain::kernel::net as xnet;

impl ExpiryState {
    pub fn get_worker_ch(&self, hash: u64) -> Option<mpsc::Sender<ExpiryOpMsg>> {
        let workers = self.workers.read().clone().filter(|workers| !workers.is_empty())?;
        Some(workers[(hash % (workers.len() as u64)) as usize].clone())
    }

    pub fn resize_workers(self: &Arc<Self>, worker_count: i32) {
        let worker_count = if worker_count == 0 { 100 } else { worker_count };

        // Lock to avoid multiple resizes to happen at the same time.
        let _guard = self.mu.write();
        // Copy to new array.
        let mut workers: Vec<mpsc::Sender<ExpiryOpMsg>> = self.workers.read().as_deref().cloned().unwrap_or_default();

        if worker_count < 1 || worker_count as usize == workers.len() {
            return;
        }

        while workers.len() < worker_count as usize {
            workers.push(self.spawn_worker());
        }

        while workers.len() > worker_count as usize {
            let worker = workers.pop().unwrap();
            let _ = worker.try_send(None); // worker <- expiryOp(nil)
            self.stats.workers.fetch_add(-1, Ordering::SeqCst);
        }
        // Atomically replace workers.
        *self.workers.write() = Some(Arc::new(workers));
    }

    // Starts a worker and returns the sender of its queue.
    pub(crate) fn spawn_worker(self: &Arc<Self>) -> mpsc::Sender<ExpiryOpMsg> {
        let (sender, receiver) = mpsc::channel::<ExpiryOpMsg>(10000);
        let (state, receiver) = (self.clone(), Arc::new(tokio::sync::Mutex::new(receiver)));
        spawn_supervised("ILM expiry worker", self.ctx.to_token(), move || state.clone().worker(receiver.clone()));
        self.stats.workers.fetch_add(1, Ordering::SeqCst);
        sender
    }

    // Worker handles 4 types of expiration tasks.
    // 1. Expiry of objects, includes regular and transitioned objects
    // 2. Expiry of noncurrent versions due to NewerNoncurrentVersions
    // 3. Expiry of free-versions, for remote objects of transitioned object which have been expired since.
    // 4. Expiry of remote objects corresponding to objects in a
    // non-versioned/version suspended buckets
    pub(crate) async fn worker(self: Arc<Self>, input: Arc<tokio::sync::Mutex<mpsc::Receiver<ExpiryOpMsg>>>) {
        loop {
            tokio::select! {
                _ = self.ctx.cancelled() => {
                    return;
                }
                message = async { input.lock().await.recv().await } => {
                    // A closed queue, or ResizeWorkers signaling worker to quit
                    let Some(Some(operation)) = message else { return };
                    self.run_operation(operation.as_ref()).await;
                }
            }
        }
    }

    pub(crate) async fn run_operation(&self, operation: &dyn ExpiryOp) {
        let operation_any = operation.as_any();
        if let Some(task) = operation_any.downcast_ref::<ExpiryTask>() {
            self.expire_object(task).await;
        } else if let Some(task) = operation_any.downcast_ref::<NoncurrentVersionsTask>() {
            delete_object_versions(self.app, &*self.obj_api, &task.bucket, task.versions.clone(), &task.events).await;
        } else if let Some(entry) = operation_any.downcast_ref::<Jentry>() {
            self.delete_tier_object(entry).await;
        } else if let Some(task) = operation_any.downcast_ref::<FreeVersionTask>() {
            self.delete_free_version(task).await;
        } else {
            bug_log_if(&self.ctx, anyhow!("Invalid work type - {operation:?}"), &[]);
        }
    }

    pub(crate) async fn expire_object(&self, task: &ExpiryTask) {
        let audit_event = new_lifecycle_audit_event(task.src, task.event.clone());
        if task.obj_info.transitioned_object.status.is_empty() {
            apply_expiry_on_non_transitioned_objects(self.app, &self.ctx, self.obj_api.clone(), task.obj_info.clone(), audit_event).await;
        } else {
            apply_expiry_on_transitioned_object(self.app, &self.ctx, self.obj_api.clone(), task.obj_info.clone(), audit_event).await;
        }
    }

    // Deletes the remote object of a tier journal entry.
    pub(crate) async fn delete_tier_object(&self, entry: &Jentry) {
        let Some(pools) = self.app.infra.pools.clone() else {
            transition_log_if(&self.ctx, Err::<(), Error>(anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable)), &[]);
            return;
        };
        let remote = TierRemoteTuple {
            tier: entry.tier_name.clone(),
            object: entry.remote_object.clone(),
            version_id: entry.remote_version_id.clone(),
        };
        transition_log_if(&self.ctx, pools.delete_tier_tuple(&self.ctx, &entry.bucket, &entry.object, remote).await, &[]);
    }

    // Deletes the remote object of an expired free version.
    pub(crate) async fn delete_free_version(&self, task: &FreeVersionTask) {
        let object = &task.object_info;
        let trace = self.app.ilm.lifecycle_sys().trace(object.clone());
        if !object.transitioned_object.free_version {
            // nothing to be done
            return;
        }
        let Some(pools) = self.app.infra.pools.clone() else {
            let unavailable = || anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable);
            transition_log_if(&self.ctx, Err::<(), Error>(unavailable()), &[]);
            trace(ILM_FREE_VERSION_DELETE, None, Some(&unavailable()));
            return;
        };

        // Check ownership, remove the remote object, and remove only the
        // matching free record while the object lock is held.
        let remote = TierRemoteTuple {
            tier: object.transitioned_object.tier.clone(),
            object: object.transitioned_object.name.clone(),
            version_id: object.transitioned_object.version_id.clone(),
        };
        match pools.delete_tier_tuple(&self.ctx, &object.bucket, &object.name, remote).await {
            Ok(_) => audit_log_lifecycle(HostPorts::of(self.app), &self.ctx, object.clone(), (ILM_FREE_VERSION_DELETE, HashMap::new()), Arc::from(trace)),
            // An object that is gone already needs no deletion.
            Err(error) if is_err_version_not_found(&error) || is_err_object_not_found(&error) => {}
            Err(error) => {
                transition_log_if(&self.ctx, &error, &[]);
                trace(ILM_FREE_VERSION_DELETE, None, Some(&error));
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NoncurrentVersionsTask {
    pub bucket: String,
    pub versions: Vec<ObjectToDelete>,
    pub events: Vec<lifecycle::Event>,
}

#[derive(Debug, Clone, Default)]
pub struct TransitionTask {
    pub obj_info: ObjectInfo,
    pub src: LcEventSrc,
    pub event: lifecycle::Event,
}

pub struct TransitionState {
    pub transition_ch: mpsc::Sender<TransitionTask>,
    pub transition_ch_rx: Arc<tokio::sync::Mutex<mpsc::Receiver<TransitionTask>>>,

    pub ctx: Ctx,
    pub obj_api: parking_lot::RwLock<Option<Arc<dyn ObjectLayer>>>,
    pub mu: parking_lot::Mutex<()>,
    pub num_workers: AtomicI32,
    pub kill_ch: mpsc::UnboundedSender<()>,
    pub kill_ch_rx: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<()>>>,

    pub active_tasks: AtomicI64,
    pub missed_immediate_tasks: AtomicI64,

    pub last_day_mu: parking_lot::RwLock<()>,
    pub last_day_stats: parking_lot::Mutex<HashMap<String, LastDayTierStats>>,
    // The state the transitions read (configuration, bucket systems, tiers, scanner metrics).
    pub app: &'static AppState,
    pub host: HostPorts<'static>,
}

impl TransitionState {
    pub fn queue_transition_task(&self, object_info: ObjectInfo, event: lifecycle::Event, source: LcEventSrc) {
        let task = TransitionTask { obj_info: object_info, event, src: source };
        if self.ctx.is_cancelled() {
        } else if self.transition_ch.try_send(task).is_err()
            && (source == LC_EVENT_SRC_S3_PUT_OBJECT || source == LC_EVENT_SRC_S3_COPY_OBJECT || source == LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD) {
                // Update missed immediate tasks only for incoming requests.
                self.missed_immediate_tasks.fetch_add(1, Ordering::SeqCst);
            }
    }
}

impl TransitionState {
    // Init initializes t with given objAPI and instantiates the configured number
    // of transition workers.
    pub fn initialize(self: &Arc<Self>, obj_api: Arc<dyn ObjectLayer>) {
        let mut worker_count = self.host.api.snapshot().get_transition_workers();
        // Prefer ilm.transition_workers over now deprecated api.transition_workers
        let ilm_workers = self.app.ilm.ilm_config.get_transition_workers();
        if ilm_workers > 0 {
            worker_count = ilm_workers as isize;
        }
        let _guard = self.mu.lock();

        *self.obj_api.write() = Some(obj_api);
        self.resize_workers(worker_count as i32);
    }

    // PendingTasks returns the number of ILM transition tasks waiting for a worker
    // goroutine.
    pub fn pending_tasks(&self) -> usize {
        self.transition_ch.max_capacity() - self.transition_ch.capacity()
    }

    // ActiveTasks returns the number of active (ongoing) ILM transition tasks.
    pub fn active_tasks(&self) -> i64 {
        self.active_tasks.load(Ordering::SeqCst)
    }

    // MissedImmediateTasks returns the number of tasks - deferred to scanner due
    // to tasks channel being backlogged.
    pub fn missed_immediate_tasks(&self) -> i64 {
        self.missed_immediate_tasks.load(Ordering::SeqCst)
    }

    // worker waits for transition tasks
    pub(crate) async fn worker(self: Arc<Self>, object_api: Arc<dyn ObjectLayer>) {
        loop {
            let kill_rx = self.kill_ch_rx.clone();
            let ch_rx = self.transition_ch_rx.clone();
            tokio::select! {
                _ = async { kill_rx.lock().await.recv().await } => {
                    return;
                }
                _ = self.ctx.cancelled() => {
                    return;
                }
                Some(task) = async { ch_rx.lock().await.recv().await } => {
                    self.active_tasks.fetch_add(1, Ordering::SeqCst);
                    self.run_task(object_api.clone(), &task).await;
                    self.active_tasks.fetch_add(-1, Ordering::SeqCst);
                }
            }
        }
    }

    pub(crate) async fn run_task(&self, object_api: Arc<dyn ObjectLayer>, task: &TransitionTask) {
        let audit_event = new_lifecycle_audit_event(task.src, task.event.clone());
        match transition_object(self.app, &self.ctx, object_api, &task.obj_info, audit_event).await {
            Ok(()) => self.record_transitioned(task),
            Err(error) => self.log_transition_failure(task, &error),
        }
    }

    pub(crate) fn record_transitioned(&self, task: &TransitionTask) {
        let mut tier_stats = TierStats {
            total_size: task.obj_info.size as u64,
            num_versions: 1,
            ..Default::default()
        };
        if task.obj_info.is_latest {
            tier_stats.num_objects = 1;
        }
        self.add_last_day_stats(&task.event.storage_class, tier_stats);
    }

    // A vanished object or a lost connection to the tier is no failure worth a log entry.
    pub(crate) fn log_transition_failure(&self, task: &TransitionTask, error: &Error) {
        let expected = is_err_version_not_found(error)
            || is_err_object_not_found(error)
            || xnet::is_network_or_host_down(error, false)
            || error.to_string().contains("use of closed network connection");
        if expected {
            return;
        }
        let failure = anyhow!("Transition to {} failed for {}/{} version:{} with {}",
            task.event.storage_class, task.obj_info.bucket, task.obj_info.name, task.obj_info.version_id, error);
        transition_log_if(&self.ctx, Err::<(), Error>(failure), &[]);
    }

    pub fn add_last_day_stats(&self, tier: &str, tier_stats: TierStats) {
        let _guard = self.last_day_mu.write();
        self.last_day_stats.lock().entry(tier.to_string()).or_default().add_stats(tier_stats);
    }

    pub fn get_daily_all_tier_stats(&self) -> DailyAllTierStats {
        let _guard = self.last_day_mu.read();
        DailyAllTierStats(self.last_day_stats.lock().clone())
    }

    // UpdateWorkers at the end of this function leaves n goroutines waiting for
    // transition tasks
    pub fn update_workers(self: &Arc<Self>, worker_count: i32) {
        let _guard = self.mu.lock();
        if self.obj_api.read().is_none() { // Init hasn't been called yet.
            return;
        }
        self.resize_workers(worker_count);
    }

    pub fn resize_workers(self: &Arc<Self>, worker_count: i32) {
        let worker_count = if worker_count == 0 { 100 } else { worker_count };

        while self.num_workers.load(Ordering::SeqCst) < worker_count {
            let state = self.clone();
            let obj_api = self.obj_api.read().clone().unwrap();
            spawn_supervised("ILM transition worker", self.ctx.to_token(), move || {
                state.clone().worker(obj_api.clone())
            });
            self.num_workers.fetch_add(1, Ordering::SeqCst);
        }

        while self.num_workers.load(Ordering::SeqCst) > worker_count {
            let kill_ch = self.kill_ch.clone();
            tokio::spawn(async move { let _ = kill_ch.send(()); });
            self.num_workers.fetch_add(-1, Ordering::SeqCst);
        }
    }
}
