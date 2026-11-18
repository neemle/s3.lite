//! PORT OF go-src/cmd/data-scanner-metric.go (344 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};
use crate::admin_types;
use crate::internal::bucket::lifecycle;

// go:generate stringer -type=scannerMetric -trimprefix=scannerMetric $GOFILE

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
pub use ScannerMetric::*;

impl ScannerMetric {
    // helper for Go's `for i := range scannerMetricLast` (values are contiguous u8 discriminants)
    pub(crate) fn from_u8(i: u8) -> ScannerMetric {
        assert!(i <= ScannerMetricLast as u8);
        // SAFETY: discriminants are contiguous 0..=scannerMetricLast
        unsafe { std::mem::transmute::<u8, ScannerMetric>(i) }
    }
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
    pub(crate) current_paths: parking_lot::Mutex<HashMap<String, Arc<CurrentPathTracker>>>, // sync.Map

    pub cycle_info_mu: parking_lot::Mutex<()>,
    pub cycle_info: parking_lot::Mutex<Option<CurrentScannerCycle>>,
}


impl ScannerMetrics {
    /// log scanner action.
    /// Use for s > scannerMetricStartTrace
    pub fn log<'a>(&'a self, app: &'a AppState, s: ScannerMetric, paths: &[&str]) -> Box<dyn FnOnce(HashMap<String, String>) + Send + 'a> {
        let p = self;
        let start_time = Timestamp::now();
        let start_instant = std::time::Instant::now();
        let paths: Vec<String> = paths.iter().map(std::string::ToString::to_string).collect();
        Box::new(move |custom: HashMap<String, String>| {
            let duration = start_instant.elapsed();

            p.operations[s as usize].fetch_add(1, Ordering::SeqCst);
            if s < ScannerMetricLastRealtime {
                p.latency[s as usize].add(duration);
            }

            if s > ScannerMetricStartTrace && app.tele.trace.num_subscribers(admin_types::TRACE_SCANNER) > 0 {
                let mut info = scanner_trace(s, start_time.into(), duration, &paths.join(" "), custom);
                info.node_name = app.rt.local_node_name.read().to_string();
                app.tele.trace.publish(info);
            }
        })
    }

    /// time n scanner actions.
    /// Use for s < scannerMetricLastRealtime
    pub(crate) fn time_n<'a>(&'a self, s: ScannerMetric) -> Box<dyn FnOnce(i32) + Send + 'a> {
        let p = self;
        let start_instant = std::time::Instant::now();
        Box::new(move |n: i32| {
            let duration = start_instant.elapsed();

            p.operations[s as usize].fetch_add(n as u64, Ordering::SeqCst);
            if s < ScannerMetricLastRealtime {
                p.latency[s as usize].add(duration);
            }
        })
    }

    /// time a scanner action.
    /// Use for s < scannerMetricLastRealtime
    pub fn time<'a>(&'a self, s: ScannerMetric) -> Box<dyn FnOnce() + Send + 'a> {
        let p = self;
        let start_instant = std::time::Instant::now();
        Box::new(move || {
            let duration = start_instant.elapsed();

            p.operations[s as usize].fetch_add(1, Ordering::SeqCst);
            if s < ScannerMetricLastRealtime {
                p.latency[s as usize].add(duration);
            }
        })
    }

    /// timeSize add time and size of a scanner action.
    /// Use for s < scannerMetricLastRealtime
    pub(crate) fn time_size<'a>(&'a self, s: ScannerMetric) -> Box<dyn FnOnce(i32) + Send + 'a> {
        let p = self;
        let start_instant = std::time::Instant::now();
        Box::new(move |size: i32| {
            let duration = start_instant.elapsed();

            p.operations[s as usize].fetch_add(1, Ordering::SeqCst);
            if s < ScannerMetricLastRealtime {
                p.latency[s as usize].add_size(duration, size as i64);
            }
        })
    }

    /// incTime will increment time on metric s with a specific duration.
    /// Use for s < scannerMetricLastRealtime
    pub fn inc_time(&self, s: ScannerMetric, d: Duration) {
        let p = self;
        p.operations[s as usize].fetch_add(1, Ordering::SeqCst);
        if s < ScannerMetricLastRealtime {
            p.latency[s as usize].add(d);
        }
    }

    /// timeILM times an ILM action.
    /// lifecycle.NoneAction is ignored.
    /// Use for s < scannerMetricLastRealtime
    pub(crate) fn time_ilm<'a>(&'a self, a: lifecycle::Action) -> Box<dyn FnOnce(u64) + Send + 'a> {
        let p = self;
        if a == lifecycle::NONE_ACTION || a >= lifecycle::ACTION_COUNT {
            return Box::new(|_: u64| {});
        }
        let start_instant = std::time::Instant::now();
        Box::new(move |versions: u64| {
            let duration = start_instant.elapsed();
            p.actions[a.0 as usize].fetch_add(versions, Ordering::SeqCst);
            p.actions_latency[a.0 as usize].add(duration);
        })
    }
}

pub(crate) struct CurrentPathTracker {
    pub name: arc_swap::ArcSwap<String>, // contains atomically accessed *string
}

impl ScannerMetrics {
    /// currentPathUpdater provides a lightweight update function for keeping track of
    /// current objects for each disk.
    /// Returns a function that can be used to update the current object
    /// and a function to call to when processing finished.
    pub(crate) fn current_path_updater<'a>(&'a self, disk: &str, initial: &str) -> (Box<dyn Fn(&str) + Send + Sync + 'a>, Box<dyn Fn() + Send + Sync + 'a>) {
        let p = self;
        let tracker = Arc::new(CurrentPathTracker {
            name: arc_swap::ArcSwap::from_pointee(initial.to_string()),
        });

        p.current_paths.lock().insert(disk.to_string(), tracker.clone());
        let disk = disk.to_string();
        (
            Box::new(move |path: &str| {
                tracker.name.store(Arc::new(path.to_string()));
            }),
            Box::new(move || {
                p.current_paths.lock().remove(&disk);
            }),
        )
    }

    /// getCurrentPaths returns the paths currently being processed.
    pub(crate) fn get_current_paths(&self, runtime: &RuntimeState) -> Vec<String> {
        let p = self;
        let mut res: Vec<String> = Vec::new();
        let prefix = format!("{}/", runtime.local_node_name.read());
        for (name, object) in p.current_paths.lock().iter() {
            // We are a bit paranoid, but better miss an entry than crash.
            let strptr = object.name.load_full();
            res.push(path_join(&[&prefix, name, &strptr]));
        }
        res
    }

    /// activeDrives returns the number of currently active disks.
    /// (since this is concurrent it may not be 100% reliable)
    pub(crate) fn active_drives(&self) -> i32 {
        let p = self;
        let mut i = 0;
        for _ in p.current_paths.lock().iter() {
            i += 1;
        }
        i
    }

    /// lifetime returns the lifetime count of the specified metric.
    pub fn lifetime(&self, m: ScannerMetric) -> u64 {
        let p = self;
        if m >= ScannerMetricLast {
            return 0;
        }
        
        p.operations[m as usize].load(Ordering::SeqCst)
    }

    /// lastMinute returns the last minute statistics of a metric.
    /// m should be < scannerMetricLastRealtime
    pub fn last_minute(&self, m: ScannerMetric) -> AccElem {
        let p = self;
        if m >= ScannerMetricLastRealtime {
            return AccElem::default();
        }
        
        p.latency[m as usize].total()
    }

    /// lifetimeActions returns the lifetime count of the specified ilm metric.
    pub(crate) fn lifetime_actions(&self, a: lifecycle::Action) -> u64 {
        let p = self;
        if a == lifecycle::NONE_ACTION || a >= lifecycle::ACTION_COUNT {
            return 0;
        }
        
        p.actions[a.0 as usize].load(Ordering::SeqCst)
    }

    /// lastMinuteActions returns the last minute statistics of an ilm metric.
    pub(crate) fn last_minute_actions(&self, a: lifecycle::Action) -> AccElem {
        let p = self;
        if a == lifecycle::NONE_ACTION || a >= lifecycle::ACTION_COUNT {
            return AccElem::default();
        }
        
        p.actions_latency[a.0 as usize].total()
    }

    /// setCycle updates the current cycle metrics.
    pub(crate) fn set_cycle(&self, c: Option<&CurrentScannerCycle>) {
        let p = self;
        let c: Option<CurrentScannerCycle> = c.cloned();
        let _g = p.cycle_info_mu.lock();
        *p.cycle_info.lock() = c;
    }

    /// getCycle returns the current cycle metrics.
    /// If not nil, the returned value can safely be modified.
    pub(crate) fn get_cycle(&self) -> Option<CurrentScannerCycle> {
        let p = self;
        let _g = p.cycle_info_mu.lock();
        (*p.cycle_info.lock()).as_ref().map(|ci| ci.clone())
    }

    pub fn report(&self, runtime: &RuntimeState) -> admin_types::ScannerMetrics {
        let p = self;
        let mut m = admin_types::ScannerMetrics::default();
        let cycle = p.get_cycle();
        if let Some(cycle) = &cycle {
            m.current_cycle = cycle.current;
            m.cycles_completed_at = cycle.cycle_completed.clone();
            m.current_started = cycle.started;
        }
        m.collected_at = Timestamp::now();
        m.active_paths = p.get_current_paths(runtime);
        m.life_time_ops = HashMap::with_capacity(ScannerMetricLast as usize);
        for i in 0..(ScannerMetricLast as u8) {
            let i = ScannerMetric::from_u8(i);
            let n = p.operations[i as usize].load(Ordering::SeqCst);
            if n > 0 {
                m.life_time_ops.insert(i.string(), n);
            }
        }
        if m.life_time_ops.is_empty() {
            m.life_time_ops = HashMap::new(); // nil
        }

        m.last_minute.actions = HashMap::with_capacity(ScannerMetricLastRealtime as usize);
        for i in 0..(ScannerMetricLastRealtime as u8) {
            let i = ScannerMetric::from_u8(i);
            let lm = p.last_minute(i);
            if lm.n > 0 {
                m.last_minute.actions.insert(i.string(), lm.as_timed_action());
            }
        }
        if m.last_minute.actions.is_empty() {
            m.last_minute.actions = HashMap::new(); // nil
        }

        // ILM
        m.life_time_ilm = HashMap::new();
        let mut i = lifecycle::Action(lifecycle::NONE_ACTION.0 + 1);
        while i < lifecycle::ACTION_COUNT {
            let n = p.actions[i.0 as usize].load(Ordering::SeqCst);
            if n > 0 {
                m.life_time_ilm.insert(i.string(), n);
            }
            i = lifecycle::Action(i.0 + 1);
        }
        if m.life_time_ilm.is_empty() {
            m.life_time_ilm = HashMap::new(); // nil
        }

        if !m.life_time_ilm.is_empty() {
            m.last_minute.ilm = HashMap::with_capacity(m.life_time_ilm.len());
            let mut i = lifecycle::Action(lifecycle::NONE_ACTION.0 + 1);
            while i < lifecycle::ACTION_COUNT {
                let lm = p.last_minute_actions(i);
                if lm.n > 0 {
                    m.last_minute.ilm.insert(i.string(), admin_types::TimedAction { count: lm.n as u64, acc_time: lm.total as u64, ..Default::default() });
                }
                i = lifecycle::Action(i.0 + 1);
            }
            if m.last_minute.ilm.is_empty() {
                m.last_minute.ilm = HashMap::new(); // nil
            }
        }
        m
    }
}
