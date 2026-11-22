//! Items lowered out of `cmd/data_scanner_metric` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::cmd::RuntimeState;
use s3lite_types::domain::types::AccElem;
use crate::cmd::AppState;
use std::sync::Arc;
use s3lite_types::reloc::usage_cache::CurrentScannerCycle;
use std::time::Duration;
use std::collections::HashMap;
use s3lite_xl_storage::cmd::LockedLastMinuteLatency;
use crate::cmd::ScannerMetric::ScannerMetricApplyAll;
use crate::cmd::ScannerMetric::ScannerMetricApplyNonCurrent;
use crate::cmd::ScannerMetric::ScannerMetricApplyVersion;
use crate::cmd::ScannerMetric::ScannerMetricCheckMissing;
use crate::cmd::ScannerMetric::ScannerMetricCheckReplication;
use crate::cmd::ScannerMetric::ScannerMetricCleanAbandoned;
use crate::cmd::ScannerMetric::ScannerMetricCompactFolder;
use crate::cmd::ScannerMetric::ScannerMetricHealAbandonedObject;
use crate::cmd::ScannerMetric::ScannerMetricHealAbandonedVersion;
use crate::cmd::ScannerMetric::ScannerMetricHealCheck;
use crate::cmd::ScannerMetric::ScannerMetricILM;
use crate::cmd::ScannerMetric::ScannerMetricLast;
use crate::cmd::ScannerMetric::ScannerMetricLastRealtime;
use crate::cmd::ScannerMetric::ScannerMetricReadMetadata;
use crate::cmd::ScannerMetric::ScannerMetricSaveUsage;
use crate::cmd::ScannerMetric::ScannerMetricScanBucketDrive;
use crate::cmd::ScannerMetric::ScannerMetricScanCycle;
use crate::cmd::ScannerMetric::ScannerMetricScanFolder;
use crate::cmd::ScannerMetric::ScannerMetricScanObject;
use crate::cmd::ScannerMetric::ScannerMetricStartTrace;
use crate::cmd::ScannerMetric::ScannerMetricTierObjSweep;
use crate::cmd::ScannerMetric::ScannerMetricYield;
use crate::cmd::scanner_trace;
use s3lite_time::Timestamp;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::lifecycle;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
#[repr(u8)]
pub enum ScannerMetric {
    // START Realtime metrics, that only to records
    // last minute latencies and total operation count.
    ScannerMetricReadMetadata = 0,
    ScannerMetricCheckMissing,
    ScannerMetricSaveUsage,
    ScannerMetricApplyAll,
    ScannerMetricApplyVersion,
    ScannerMetricTierObjSweep,
    ScannerMetricHealCheck,
    ScannerMetricILM,
    ScannerMetricCheckReplication,
    ScannerMetricYield,
    ScannerMetricCleanAbandoned,
    ScannerMetricApplyNonCurrent,
    ScannerMetricHealAbandonedVersion,

    // START Trace metrics:
    ScannerMetricStartTrace,
    ScannerMetricScanObject, // Scan object. All operations included.
    ScannerMetricHealAbandonedObject,

    // END realtime metrics:
    ScannerMetricLastRealtime,

    // Trace only metrics:
    ScannerMetricScanFolder,      // Scan a folder on disk, recursively.
    ScannerMetricScanCycle,       // Full cycle, cluster global
    ScannerMetricScanBucketDrive, // Single bucket on one drive
    ScannerMetricCompactFolder,   // Folder compacted.

    // Must be last:
    ScannerMetricLast,
}

impl ScannerMetric {
    /// Every metric that has a counter, in the order of the discriminants.
    pub(crate) const ALL: [ScannerMetric; ScannerMetricLast as usize] = [
        ScannerMetricReadMetadata,
        ScannerMetricCheckMissing,
        ScannerMetricSaveUsage,
        ScannerMetricApplyAll,
        ScannerMetricApplyVersion,
        ScannerMetricTierObjSweep,
        ScannerMetricHealCheck,
        ScannerMetricILM,
        ScannerMetricCheckReplication,
        ScannerMetricYield,
        ScannerMetricCleanAbandoned,
        ScannerMetricApplyNonCurrent,
        ScannerMetricHealAbandonedVersion,
        ScannerMetricStartTrace,
        ScannerMetricScanObject,
        ScannerMetricHealAbandonedObject,
        ScannerMetricLastRealtime,
        ScannerMetricScanFolder,
        ScannerMetricScanCycle,
        ScannerMetricScanBucketDrive,
        ScannerMetricCompactFolder,
    ];
}

#[derive(Default)]
pub struct ScannerMetrics {
    // All fields must be accessed atomically and aligned.
    pub operations: [AtomicU64; ScannerMetricLast as usize],
    pub latency: [LockedLastMinuteLatency; ScannerMetricLastRealtime as usize],

    // actions records actions performed.
    pub actions: [AtomicU64; lifecycle::ACTION_COUNT.0 as usize],
    pub actions_latency: [LockedLastMinuteLatency; lifecycle::ACTION_COUNT.0 as usize],

    // currentPaths contains (string,*currentPathTracker) for each disk processing.
    // Alignment not required.
    pub current_paths: parking_lot::Mutex<HashMap<String, Arc<CurrentPathTracker>>>, // sync.Map

    pub cycle_info_mu: parking_lot::Mutex<()>,
    pub cycle_info: parking_lot::Mutex<Option<CurrentScannerCycle>>,
}

impl ScannerMetrics {
    /// log scanner action.
    /// Use for s > scannerMetricStartTrace
    pub(crate) fn log<'a>(&'a self, app: &'a AppState, metric: ScannerMetric, paths: &[&str]) -> Box<dyn FnOnce(HashMap<String, String>) + Send + 'a> {
        let start_time = Timestamp::now();
        let start_instant = std::time::Instant::now();
        let paths: Vec<String> = paths.iter().map(std::string::ToString::to_string).collect();
        Box::new(move |custom: HashMap<String, String>| {
            let duration = start_instant.elapsed();

            self.operations[metric as usize].fetch_add(1, Ordering::SeqCst);
            if metric < ScannerMetricLastRealtime {
                self.latency[metric as usize].add(duration);
            }

            if metric > ScannerMetricStartTrace && app.tele.trace.num_subscribers(admin_types::TRACE_SCANNER) > 0 {
                let mut info = scanner_trace(metric, start_time.into(), duration, &paths.join(" "), custom);
                info.node_name = app.rt.local_node_name.read().to_string();
                app.tele.trace.publish(info);
            }
        })
    }

    /// time n scanner actions.
    /// Use for s < scannerMetricLastRealtime
    pub(crate) fn time_n<'a>(&'a self, metric: ScannerMetric) -> Box<dyn FnOnce(i32) + Send + 'a> {
        let start_instant = std::time::Instant::now();
        Box::new(move |n: i32| {
            let duration = start_instant.elapsed();

            self.operations[metric as usize].fetch_add(n as u64, Ordering::SeqCst);
            if metric < ScannerMetricLastRealtime {
                self.latency[metric as usize].add(duration);
            }
        })
    }

    /// time a scanner action.
    /// Use for s < scannerMetricLastRealtime
    pub(crate) fn time<'a>(&'a self, metric: ScannerMetric) -> Box<dyn FnOnce() + Send + 'a> {
        let start_instant = std::time::Instant::now();
        Box::new(move || {
            let duration = start_instant.elapsed();

            self.operations[metric as usize].fetch_add(1, Ordering::SeqCst);
            if metric < ScannerMetricLastRealtime {
                self.latency[metric as usize].add(duration);
            }
        })
    }

    /// timeSize add time and size of a scanner action.
    /// Use for s < scannerMetricLastRealtime
    pub(crate) fn time_size<'a>(&'a self, metric: ScannerMetric) -> Box<dyn FnOnce(i32) + Send + 'a> {
        let start_instant = std::time::Instant::now();
        Box::new(move |size: i32| {
            let duration = start_instant.elapsed();

            self.operations[metric as usize].fetch_add(1, Ordering::SeqCst);
            if metric < ScannerMetricLastRealtime {
                self.latency[metric as usize].add_size(duration, size as i64);
            }
        })
    }

    /// incTime will increment time on metric s with a specific duration.
    /// Use for s < scannerMetricLastRealtime
    pub(crate) fn inc_time(&self, metric: ScannerMetric, duration: Duration) {
        self.operations[metric as usize].fetch_add(1, Ordering::SeqCst);
        if metric < ScannerMetricLastRealtime {
            self.latency[metric as usize].add(duration);
        }
    }

    /// timeILM times an ILM action.
    /// lifecycle.NoneAction is ignored.
    /// Use for s < scannerMetricLastRealtime
    pub(crate) fn time_ilm<'a>(&'a self, action: lifecycle::Action) -> Box<dyn FnOnce(u64) + Send + 'a> {
        if action == lifecycle::NONE_ACTION || action >= lifecycle::ACTION_COUNT {
            return Box::new(|_: u64| {});
        }
        let start_instant = std::time::Instant::now();
        Box::new(move |versions: u64| {
            let duration = start_instant.elapsed();
            self.actions[action.0 as usize].fetch_add(versions, Ordering::SeqCst);
            self.actions_latency[action.0 as usize].add(duration);
        })
    }
}

pub struct CurrentPathTracker {
    pub name: arc_swap::ArcSwap<String>, // contains atomically accessed *string
}

impl ScannerMetrics {
    /// currentPathUpdater provides a lightweight update function for keeping track of
    /// current objects for each disk.
    /// Returns a function that can be used to update the current object
    /// and a function to call to when processing finished.
    pub(crate) fn current_path_updater<'a>(&'a self, disk: &str, initial: &str) -> (Box<dyn Fn(&str) + Send + Sync + 'a>, Box<dyn Fn() + Send + Sync + 'a>) {
        let tracker = Arc::new(CurrentPathTracker {
            name: arc_swap::ArcSwap::from_pointee(initial.to_string()),
        });

        self.current_paths.lock().insert(disk.to_string(), tracker.clone());
        let disk = disk.to_string();
        (
            Box::new(move |path: &str| {
                tracker.name.store(Arc::new(path.to_string()));
            }),
            Box::new(move || {
                self.current_paths.lock().remove(&disk);
            }),
        )
    }

    /// getCurrentPaths returns the paths currently being processed.
    pub(crate) fn get_current_paths(&self, runtime: &RuntimeState) -> Vec<String> {
        let mut res: Vec<String> = Vec::new();
        let prefix = format!("{}/", runtime.local_node_name.read());
        for (name, object) in self.current_paths.lock().iter() {
            // We are a bit paranoid, but better miss an entry than crash.
            let strptr = object.name.load_full();
            res.push(path_join(&[&prefix, name, &strptr]));
        }
        res
    }

    /// activeDrives returns the number of currently active disks.
    /// (since this is concurrent it may not be 100% reliable)
    pub fn active_drives(&self) -> i32 {
        let mut i = 0;
        for _ in self.current_paths.lock().iter() {
            i += 1;
        }
        i
    }

    /// lifetime returns the lifetime count of the specified metric.
    pub fn lifetime(&self, metric: ScannerMetric) -> u64 {
        if metric >= ScannerMetricLast {
            return 0;
        }
        
        self.operations[metric as usize].load(Ordering::SeqCst)
    }

    /// lastMinute returns the last minute statistics of a metric.
    /// m should be < scannerMetricLastRealtime
    pub(crate) fn last_minute(&self, metric: ScannerMetric) -> AccElem {
        if metric >= ScannerMetricLastRealtime {
            return AccElem::default();
        }
        
        self.latency[metric as usize].total()
    }

    /// lifetimeActions returns the lifetime count of the specified ilm metric.
    pub(crate) fn lifetime_actions(&self, action: lifecycle::Action) -> u64 {
        if action == lifecycle::NONE_ACTION || action >= lifecycle::ACTION_COUNT {
            return 0;
        }
        
        self.actions[action.0 as usize].load(Ordering::SeqCst)
    }

    /// lastMinuteActions returns the last minute statistics of an ilm metric.
    pub(crate) fn last_minute_actions(&self, action: lifecycle::Action) -> AccElem {
        if action == lifecycle::NONE_ACTION || action >= lifecycle::ACTION_COUNT {
            return AccElem::default();
        }
        
        self.actions_latency[action.0 as usize].total()
    }

    /// setCycle updates the current cycle metrics.
    pub(crate) fn set_cycle(&self, cycle: Option<&CurrentScannerCycle>) {
        let cycle: Option<CurrentScannerCycle> = cycle.cloned();
        let _g = self.cycle_info_mu.lock();
        *self.cycle_info.lock() = cycle;
    }

    /// getCycle returns the current cycle metrics.
    /// If not nil, the returned value can safely be modified.
    pub(crate) fn get_cycle(&self) -> Option<CurrentScannerCycle> {
        let _g = self.cycle_info_mu.lock();
        (*self.cycle_info.lock()).as_ref().map(|ci| ci.clone())
    }

    pub fn report(&self, runtime: &RuntimeState) -> admin_types::ScannerMetrics {
        let mut metrics = admin_types::ScannerMetrics::default();
        if let Some(cycle) = &self.get_cycle() {
            metrics.current_cycle = cycle.current;
            metrics.cycles_completed_at = cycle.cycle_completed.clone();
            metrics.current_started = cycle.started;
        }
        metrics.collected_at = Timestamp::now();
        metrics.active_paths = self.get_current_paths(runtime);
        metrics.life_time_ops = self.life_time_operations();
        metrics.last_minute.actions = self.last_minute_operations();
        metrics.life_time_ilm = self.life_time_lifecycle_actions();
        if !metrics.life_time_ilm.is_empty() {
            metrics.last_minute.ilm = self.last_minute_lifecycle_actions(metrics.life_time_ilm.len());
        }
        metrics
    }

    pub(crate) fn life_time_operations(&self) -> HashMap<String, u64> {
        let mut operations = HashMap::with_capacity(ScannerMetricLast as usize);
        for metric in ScannerMetric::ALL {
            let count = self.operations[metric as usize].load(Ordering::SeqCst);
            if count > 0 {
                operations.insert(metric.string(), count);
            }
        }
        operations
    }

    pub(crate) fn last_minute_operations(&self) -> HashMap<String, admin_types::TimedAction> {
        let mut actions = HashMap::with_capacity(ScannerMetricLastRealtime as usize);
        for metric in ScannerMetric::ALL.into_iter().take(ScannerMetricLastRealtime as usize) {
            let last_minute = self.last_minute(metric);
            if last_minute.n > 0 {
                actions.insert(metric.string(), last_minute.as_timed_action());
            }
        }
        actions
    }

    pub(crate) fn life_time_lifecycle_actions(&self) -> HashMap<String, u64> {
        let mut actions = HashMap::new();
        let mut action = lifecycle::Action(lifecycle::NONE_ACTION.0 + 1);
        while action < lifecycle::ACTION_COUNT {
            let count = self.actions[action.0 as usize].load(Ordering::SeqCst);
            if count > 0 {
                actions.insert(action.string(), count);
            }
            action = lifecycle::Action(action.0 + 1);
        }
        actions
    }

    pub(crate) fn last_minute_lifecycle_actions(&self, capacity: usize) -> HashMap<String, admin_types::TimedAction> {
        let mut actions = HashMap::with_capacity(capacity);
        let mut action = lifecycle::Action(lifecycle::NONE_ACTION.0 + 1);
        while action < lifecycle::ACTION_COUNT {
            let last_minute = self.last_minute_actions(action);
            if last_minute.n > 0 {
                actions.insert(action.string(), admin_types::TimedAction { count: last_minute.n as u64, acc_time: last_minute.total as u64, ..Default::default() });
            }
            action = lifecycle::Action(action.0 + 1);
        }
        actions
    }
}
