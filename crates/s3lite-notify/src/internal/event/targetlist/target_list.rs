use parking_lot::RwLock as PlRwLock;
use s3lite_bucket_rules::internal::event::{Event, TargetID, TargetIDSet, TargetLookup};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_rt::supervisor::spawn_supervised;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio_util::sync::CancellationToken;
use crate::internal::{logger, store};
use s3lite_ctx::Ctx;
use crate::internal::event::targetlist::constants::MAX_CONCURRENT_ASYNC_SEND;
use crate::internal::event::targetlist::stats::Stats;
use crate::internal::event::targetlist::target_stat::TargetStat;
use crate::internal::event::targetlist::target_stat_snapshot::TargetStatSnapshot;
use crate::internal::event::targetlist::async_event::AsyncEvent;
use crate::internal::event::targetlist::log_target::{log_target_error, run_send_worker};

// TargetList - holds list of targets indexed by target ID.
pub struct TargetList {
    // The number of concurrent async Send calls to all targets
    pub current_send_calls: AtomicI64,
    pub total_events: AtomicI64,
    pub events_skipped: AtomicI64,
    pub events_errors_total: AtomicI64,

    // sync.RWMutex (embedded) guards targets
    pub targets: PlRwLock<HashMap<TargetID, Arc<dyn Target>>>,
    pub(crate) queue: tokio::sync::mpsc::Sender<AsyncEvent>,
    // receiving half of `queue` (Go channel is both); taken by the send workers
    pub(crate) queue_rx: Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<AsyncEvent>>>,
    pub ctx: CancellationToken,

    pub stat_lock: PlRwLock<()>,
    pub(crate) target_stats: PlRwLock<HashMap<TargetID, TargetStatSnapshot>>,
    // the send workers are started once per list (Go: the `startOnce sync.Once` field)
    pub start_once: std::sync::Once,
}

impl TargetList {
pub(crate) fn get_stats_by_target_id(&self, id: &TargetID) -> TargetStatSnapshot {
        let _g = self.stat_lock.read();

        self.target_stats.read().get(id).cloned().unwrap_or_default()
    }

// Changes the counters of one target (a target that has none yet starts from zero) under the statistics lock.
    fn update_stats(&self, id: &TargetID, change: impl FnOnce(&mut TargetStatSnapshot)) {
        let _g = self.stat_lock.write();

        change(self.target_stats.write().entry(id.clone()).or_default());
    }

pub(crate) fn inc_current_send_calls(&self, id: &TargetID) {
        self.update_stats(id, |stats| stats.current_send_calls += 1);
    }

pub(crate) fn dec_current_send_calls(&self, id: &TargetID) {
        self.update_stats(id, |stats| stats.current_send_calls -= 1);
    }

pub(crate) fn inc_failed_events(&self, id: &TargetID) {
        self.update_stats(id, |stats| stats.failed_events += 1);
    }

pub(crate) fn inc_total_events(&self, id: &TargetID) {
        self.update_stats(id, |stats| stats.total_events += 1);
    }
}

impl TargetList {
// Add - adds unique target to target list.
    pub fn add_entry(&self, targets: Vec<Arc<dyn Target>>) -> Result<()> {
        let mut registry = self.targets.write();

        for target in targets {
            if registry.contains_key(&target.id()) {
                return Err(anyhow!("target {} already exists", target.id()));
            }
            registry.insert(target.id(), target);
        }

        Ok(())
    }

// Exists - checks whether target by target ID exists or not.
    pub fn exists(&self, id: &TargetID) -> bool {
        let registry = self.targets.read();

        registry.contains_key(id)
    }
}

impl TargetLookup for TargetList {
    fn exists(&self, id: &TargetID) -> bool {
        TargetList::exists(self, id)
    }
}

impl TargetList {
// Remove - closes and removes targets by given target IDs.
    pub fn remove_entries(&self, target_id_set: &TargetIDSet) {
        let mut registry = self.targets.write();

        for id in target_id_set.iter() {
            if let Some(target) = registry.get(id) {
                let _ = target.close();
                registry.remove(id);
            }
        }
    }
}

impl TargetList {
// Targets - list all targets
    // (Go: nil-receiver safe; use Option<&TargetList> via TargetsOpt if needed)
    pub fn targets(&self) -> Vec<Arc<dyn Target>> {
        let registry = self.targets.read();

        let mut targets: Vec<Arc<dyn Target>> = vec![];
        for tgt in registry.values() {
            targets.push(tgt.clone());
        }

        targets
    }

// List - returns available target IDs.
    pub fn list_all(&self) -> Vec<TargetID> {
        let registry = self.targets.read();

        let mut keys: Vec<TargetID> = vec![];
        for k in registry.keys() {
            keys.push(k.clone());
        }

        keys
    }

pub fn get(&self, id: &TargetID) -> Option<Arc<dyn Target>> {
        let registry = self.targets.read();

        registry.get(id).cloned()
    }

// TargetMap - returns available targets.
    pub fn target_map(&self) -> HashMap<TargetID, Arc<dyn Target>> {
        let registry = self.targets.read();

        let mut ntargets: HashMap<TargetID, Arc<dyn Target>> = HashMap::with_capacity(registry.len());
        // maps.Copy(ntargets, list.targets)
        for (k, target) in registry.iter() {
            ntargets.insert(k.clone(), target.clone());
        }
        ntargets
    }

// Send - sends events to targets identified by target IDs.
    pub fn deliver_entry(&self, event: Event, target_i_dset: TargetIDSet, sync: bool) {
        if sync {
            self.send_sync(event, target_i_dset);
        } else {
            self.send_async(event, target_i_dset);
        }
    }

pub fn send_sync(&self, event: Event, target_i_dset: TargetIDSet) {
        // var wg sync.WaitGroup -> scoped threads join at scope end (wg.Wait())
        std::thread::scope(|wg| {
            for (id, target) in target_i_dset.iter().filter_map(|id| Some((id, self.get(id)?))) {
                let event = &event;
                wg.spawn(move || self.save_to_target(id, target, event));
            }
        });
        self.total_events.fetch_add(1, Ordering::SeqCst);
    }

// Saves one event to one target, counting the call and the failure.
    fn save_to_target(&self, id: &TargetID, target: Arc<dyn Target>, event: &Event) {
        self.current_send_calls.fetch_add(1, Ordering::SeqCst);
        self.inc_current_send_calls(id);
        self.inc_total_events(id);
        // defer list.decCurrentSendCalls(id)
        // defer list.currentSendCalls.Add(-1)
        // defer wg.Done()
        struct Deferred<'a>(&'a TargetList, &'a TargetID);
        impl<'a> Drop for Deferred<'a> {
            fn drop(&mut self) {
                self.0.current_send_calls.fetch_add(-1, Ordering::SeqCst);
                self.0.dec_current_send_calls(self.1);
            }
        }
        let _deferred = Deferred(self, id);

        if let Err(error) = target.save(event.clone()) {
            self.events_errors_total.fetch_add(1, Ordering::SeqCst);
            self.inc_failed_events(id);
            log_target_error(id, &error);
        }
    }

pub(crate) fn send_async(&self, event: Event, target_i_dset: TargetIDSet) {
        // select { case queue <- ...: ; case <-ctx.Done(): ; default: }
        if self.ctx.is_cancelled() {
            self.events_skipped.fetch_add(self.queue_len() as i64, Ordering::SeqCst);
            return;
        }
        if self.queue.try_send(AsyncEvent { ev: event, target_set: target_i_dset.duplicate() }).is_err() {
            self.events_skipped.fetch_add(1, Ordering::SeqCst);
            let error = anyhow!("concurrent target notifications exceeded {MAX_CONCURRENT_ASYNC_SEND}, configured notification target is too slow to accept events for the incoming request rate");
            for id in target_i_dset.iter() {
                log_target_error(id, &error);
            }
        }
    }

// len(list.queue)
    pub(crate) fn queue_len(&self) -> usize {
        MAX_CONCURRENT_ASYNC_SEND - self.queue.capacity()
    }

// Stats returns stats for targets.
    // (Go: nil-receiver returns empty Stats; callers hold Option<&TargetList>)
    pub fn stats(&self) -> Stats {
        let mut snapshot = Stats::default();
        snapshot.current_send_calls = self.current_send_calls.load(Ordering::SeqCst);
        snapshot.events_skipped = self.events_skipped.load(Ordering::SeqCst);
        snapshot.total_events = self.total_events.load(Ordering::SeqCst);
        snapshot.current_queued_calls = self.queue_len() as i64;
        snapshot.events_errors_total = self.events_errors_total.load(Ordering::SeqCst);

        let registry = self.targets.read();
        snapshot.target_stats = HashMap::with_capacity(registry.len());
        for (id, target) in registry.iter() {
            let mut current_queue: usize = 0;
            if let Some(state) = target.store() {
                current_queue = state.length() as usize;
            }
            let stats = self.get_stats_by_target_id(id);
            snapshot.target_stats.insert(id.clone(), TargetStat {
                current_send_calls: stats.current_send_calls,
                current_queue: current_queue,
                failed_events: stats.failed_events,
                total_events: stats.total_events,
            });
        }

        snapshot
    }

pub async fn start_send_workers(self: Arc<Self>, worker_count: usize) {
        // runtime.GOMAXPROCS(0) when the count is zero
        let worker_count = if worker_count == 0 { std::thread::available_parallelism().map_or(1, std::num::NonZero::get) } else { worker_count };
        let workers: Vec<_> = (0..worker_count)
            .map(|_| {
                let list = self.clone();
                spawn_supervised("event target send worker", list.ctx.clone(), move || run_send_worker(list.clone()))
            })
            .collect();
        // wait until every supervised worker has ended for good (restarts included)
        futures::future::join_all(workers).await;
    }
}

impl TargetList {
// Init initialize target send workers.
    pub fn initialize(self: &Arc<Self>, workers: usize) -> Arc<Self> {
        self.start_once.call_once(|| {
            tokio::spawn(self.clone().start_send_workers(workers));
        });
        self.clone()
    }
}
