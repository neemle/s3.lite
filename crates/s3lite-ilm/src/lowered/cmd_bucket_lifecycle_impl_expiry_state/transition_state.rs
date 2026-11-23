use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_service_core::cmd::HostPorts;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::{
    AppState, DailyAllTierStats, LastDayTierStats, transition_log_if, transition_object,
};
use std::sync::Arc;
use anyhow::{Error, anyhow};
use std::collections::HashMap;
use s3lite_types::reloc::ilm::{
    LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD, LC_EVENT_SRC_S3_COPY_OBJECT,
    LC_EVENT_SRC_S3_PUT_OBJECT, LcEventSrc, new_lifecycle_audit_event,
};
use s3lite_types::cmd::{ObjectInfo, is_err_object_not_found, is_err_version_not_found};
use s3lite_types::reloc::usage_cache::TierStats;
use s3lite_rt::supervisor::spawn_supervised;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::lowered::cmd_bucket_lifecycle_impl_expiry_state::transition_task::TransitionTask;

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
