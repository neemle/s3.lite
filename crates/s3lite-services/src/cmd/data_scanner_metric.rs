//! PORT OF go-src/cmd/data-scanner-metric.go (344 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};
use once_cell::sync::Lazy;
use crate::madmin;
use crate::internal::bucket::lifecycle;

// go:generate stringer -type=scannerMetric -trimprefix=scannerMetric $GOFILE

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
#[repr(u8)]
pub enum scannerMetric {
    // START Realtime metrics, that only to records
    // last minute latencies and total operation count.
    scannerMetricReadMetadata = 0,
    scannerMetricCheckMissing,
    scannerMetricSaveUsage,
    scannerMetricApplyAll,
    scannerMetricApplyVersion,
    scannerMetricTierObjSweep,
    scannerMetricHealCheck,
    scannerMetricILM,
    scannerMetricCheckReplication,
    scannerMetricYield,
    scannerMetricCleanAbandoned,
    scannerMetricApplyNonCurrent,
    scannerMetricHealAbandonedVersion,

    // START Trace metrics:
    scannerMetricStartTrace,
    scannerMetricScanObject, // Scan object. All operations included.
    scannerMetricHealAbandonedObject,

    // END realtime metrics:
    scannerMetricLastRealtime,

    // Trace only metrics:
    scannerMetricScanFolder,      // Scan a folder on disk, recursively.
    scannerMetricScanCycle,       // Full cycle, cluster global
    scannerMetricScanBucketDrive, // Single bucket on one drive
    scannerMetricCompactFolder,   // Folder compacted.

    // Must be last:
    scannerMetricLast,
}
pub use scannerMetric::*;

impl scannerMetric {
    // helper for Go's `for i := range scannerMetricLast` (values are contiguous u8 discriminants)
    pub fn from_u8(i: u8) -> scannerMetric {
        assert!(i <= scannerMetricLast as u8);
        // SAFETY: discriminants are contiguous 0..=scannerMetricLast
        unsafe { std::mem::transmute::<u8, scannerMetric>(i) }
    }
}

#[derive(Default)]
pub struct scannerMetrics {
    // All fields must be accessed atomically and aligned.
    pub operations: [AtomicU64; scannerMetricLast as usize],
    pub latency: [lockedLastMinuteLatency; scannerMetricLastRealtime as usize],

    // actions records actions performed.
    pub actions: [AtomicU64; lifecycle::ActionCount.0 as usize],
    pub actionsLatency: [lockedLastMinuteLatency; lifecycle::ActionCount.0 as usize],

    // currentPaths contains (string,*currentPathTracker) for each disk processing.
    // Alignment not required.
    pub currentPaths: parking_lot::Mutex<HashMap<String, Arc<currentPathTracker>>>, // sync.Map

    pub cycleInfoMu: parking_lot::Mutex<()>,
    pub cycleInfo: parking_lot::Mutex<Option<currentScannerCycle>>,
}

pub static globalScannerMetrics: Lazy<scannerMetrics> = Lazy::new(|| scannerMetrics::default());

impl scannerMetrics {
    /// log scanner action.
    /// Use for s > scannerMetricStartTrace
    pub fn log<'a>(&'a self, s: scannerMetric, paths: &[&str]) -> Box<dyn FnOnce(HashMap<String, String>) + Send + 'a> {
        let p = self;
        let startTime = Timestamp::now();
        let startInstant = std::time::Instant::now();
        let paths: Vec<String> = paths.iter().map(|s| s.to_string()).collect();
        Box::new(move |custom: HashMap<String, String>| {
            let duration = startInstant.elapsed();

            p.operations[s as usize].fetch_add(1, Ordering::SeqCst);
            if s < scannerMetricLastRealtime {
                p.latency[s as usize].add(duration);
            }

            if s > scannerMetricStartTrace && app().tele.trace.NumSubscribers(madmin::TraceScanner) > 0 {
                app().tele.trace.Publish(scannerTrace(s, startTime.into(), duration, &paths.join(" "), custom));
            }
        })
    }

    /// time n scanner actions.
    /// Use for s < scannerMetricLastRealtime
    pub fn timeN<'a>(&'a self, s: scannerMetric) -> Box<dyn FnOnce(i32) + Send + 'a> {
        let p = self;
        let startInstant = std::time::Instant::now();
        Box::new(move |n: i32| {
            let duration = startInstant.elapsed();

            p.operations[s as usize].fetch_add(n as u64, Ordering::SeqCst);
            if s < scannerMetricLastRealtime {
                p.latency[s as usize].add(duration);
            }
        })
    }

    /// time a scanner action.
    /// Use for s < scannerMetricLastRealtime
    pub fn time<'a>(&'a self, s: scannerMetric) -> Box<dyn FnOnce() + Send + 'a> {
        let p = self;
        let startInstant = std::time::Instant::now();
        Box::new(move || {
            let duration = startInstant.elapsed();

            p.operations[s as usize].fetch_add(1, Ordering::SeqCst);
            if s < scannerMetricLastRealtime {
                p.latency[s as usize].add(duration);
            }
        })
    }

    /// timeSize add time and size of a scanner action.
    /// Use for s < scannerMetricLastRealtime
    pub fn timeSize<'a>(&'a self, s: scannerMetric) -> Box<dyn FnOnce(i32) + Send + 'a> {
        let p = self;
        let startInstant = std::time::Instant::now();
        Box::new(move |sz: i32| {
            let duration = startInstant.elapsed();

            p.operations[s as usize].fetch_add(1, Ordering::SeqCst);
            if s < scannerMetricLastRealtime {
                p.latency[s as usize].addSize(duration, sz as i64);
            }
        })
    }

    /// incTime will increment time on metric s with a specific duration.
    /// Use for s < scannerMetricLastRealtime
    pub fn incTime(&self, s: scannerMetric, d: Duration) {
        let p = self;
        p.operations[s as usize].fetch_add(1, Ordering::SeqCst);
        if s < scannerMetricLastRealtime {
            p.latency[s as usize].add(d);
        }
    }

    /// timeILM times an ILM action.
    /// lifecycle.NoneAction is ignored.
    /// Use for s < scannerMetricLastRealtime
    pub fn timeILM<'a>(&'a self, a: lifecycle::Action) -> Box<dyn FnOnce(u64) + Send + 'a> {
        let p = self;
        if a == lifecycle::NoneAction || a >= lifecycle::ActionCount {
            return Box::new(|_: u64| {});
        }
        let startInstant = std::time::Instant::now();
        Box::new(move |versions: u64| {
            let duration = startInstant.elapsed();
            p.actions[a.0 as usize].fetch_add(versions, Ordering::SeqCst);
            p.actionsLatency[a.0 as usize].add(duration);
        })
    }
}

pub struct currentPathTracker {
    pub name: arc_swap::ArcSwap<String>, // contains atomically accessed *string
}

impl scannerMetrics {
    /// currentPathUpdater provides a lightweight update function for keeping track of
    /// current objects for each disk.
    /// Returns a function that can be used to update the current object
    /// and a function to call to when processing finished.
    pub fn currentPathUpdater<'a>(&'a self, disk: &str, initial: &str) -> (Box<dyn Fn(&str) + Send + Sync + 'a>, Box<dyn Fn() + Send + Sync + 'a>) {
        let p = self;
        let tracker = Arc::new(currentPathTracker {
            name: arc_swap::ArcSwap::from_pointee(initial.to_string()),
        });

        p.currentPaths.lock().insert(disk.to_string(), tracker.clone());
        let disk = disk.to_string();
        (
            Box::new(move |path: &str| {
                tracker.name.store(Arc::new(path.to_string()));
            }),
            Box::new(move || {
                p.currentPaths.lock().remove(&disk);
            }),
        )
    }

    /// getCurrentPaths returns the paths currently being processed.
    pub fn getCurrentPaths(&self) -> Vec<String> {
        let p = self;
        let mut res: Vec<String> = Vec::new();
        let prefix = format!("{}/", app().rt.local_node_name.read());
        for (name, obj) in p.currentPaths.lock().iter() {
            // We are a bit paranoid, but better miss an entry than crash.
            let strptr = obj.name.load_full();
            res.push(pathJoin(&[&prefix, name, &strptr]));
        }
        res
    }

    /// activeDrives returns the number of currently active disks.
    /// (since this is concurrent it may not be 100% reliable)
    pub fn activeDrives(&self) -> i32 {
        let p = self;
        let mut i = 0;
        for _ in p.currentPaths.lock().iter() {
            i += 1;
        }
        i
    }

    /// lifetime returns the lifetime count of the specified metric.
    pub fn lifetime(&self, m: scannerMetric) -> u64 {
        let p = self;
        if m >= scannerMetricLast {
            return 0;
        }
        let val = p.operations[m as usize].load(Ordering::SeqCst);
        val
    }

    /// lastMinute returns the last minute statistics of a metric.
    /// m should be < scannerMetricLastRealtime
    pub fn lastMinute(&self, m: scannerMetric) -> AccElem {
        let p = self;
        if m >= scannerMetricLastRealtime {
            return AccElem::default();
        }
        let val = p.latency[m as usize].total();
        val
    }

    /// lifetimeActions returns the lifetime count of the specified ilm metric.
    pub fn lifetimeActions(&self, a: lifecycle::Action) -> u64 {
        let p = self;
        if a == lifecycle::NoneAction || a >= lifecycle::ActionCount {
            return 0;
        }
        let val = p.actions[a.0 as usize].load(Ordering::SeqCst);
        val
    }

    /// lastMinuteActions returns the last minute statistics of an ilm metric.
    pub fn lastMinuteActions(&self, a: lifecycle::Action) -> AccElem {
        let p = self;
        if a == lifecycle::NoneAction || a >= lifecycle::ActionCount {
            return AccElem::default();
        }
        let val = p.actionsLatency[a.0 as usize].total();
        val
    }

    /// setCycle updates the current cycle metrics.
    pub fn setCycle(&self, c: Option<&currentScannerCycle>) {
        let p = self;
        let c: Option<currentScannerCycle> = c.map(|c| c.clone());
        let _g = p.cycleInfoMu.lock();
        *p.cycleInfo.lock() = c;
    }

    /// getCycle returns the current cycle metrics.
    /// If not nil, the returned value can safely be modified.
    pub fn getCycle(&self) -> Option<currentScannerCycle> {
        let p = self;
        let _g = p.cycleInfoMu.lock();
        match &*p.cycleInfo.lock() {
            None => None,
            Some(ci) => Some(ci.clone()),
        }
    }

    pub fn report(&self) -> madmin::ScannerMetrics {
        let p = self;
        let mut m = madmin::ScannerMetrics::default();
        let cycle = p.getCycle();
        if let Some(cycle) = &cycle {
            m.CurrentCycle = cycle.current;
            m.CyclesCompletedAt = cycle.cycleCompleted.clone();
            m.CurrentStarted = cycle.started;
        }
        m.CollectedAt = Timestamp::now();
        m.ActivePaths = p.getCurrentPaths();
        m.LifeTimeOps = HashMap::with_capacity(scannerMetricLast as usize);
        for i in 0..(scannerMetricLast as u8) {
            let i = scannerMetric::from_u8(i);
            let n = p.operations[i as usize].load(Ordering::SeqCst);
            if n > 0 {
                m.LifeTimeOps.insert(i.String(), n);
            }
        }
        if m.LifeTimeOps.len() == 0 {
            m.LifeTimeOps = HashMap::new(); // nil
        }

        m.LastMinute.Actions = HashMap::with_capacity(scannerMetricLastRealtime as usize);
        for i in 0..(scannerMetricLastRealtime as u8) {
            let i = scannerMetric::from_u8(i);
            let lm = p.lastMinute(i);
            if lm.N > 0 {
                m.LastMinute.Actions.insert(i.String(), lm.asTimedAction());
            }
        }
        if m.LastMinute.Actions.len() == 0 {
            m.LastMinute.Actions = HashMap::new(); // nil
        }

        // ILM
        m.LifeTimeILM = HashMap::new();
        let mut i = lifecycle::Action(lifecycle::NoneAction.0 + 1);
        while i < lifecycle::ActionCount {
            let n = p.actions[i.0 as usize].load(Ordering::SeqCst);
            if n > 0 {
                m.LifeTimeILM.insert(i.String(), n);
            }
            i = lifecycle::Action(i.0 + 1);
        }
        if m.LifeTimeILM.len() == 0 {
            m.LifeTimeILM = HashMap::new(); // nil
        }

        if m.LifeTimeILM.len() > 0 {
            m.LastMinute.ILM = HashMap::with_capacity(m.LifeTimeILM.len());
            let mut i = lifecycle::Action(lifecycle::NoneAction.0 + 1);
            while i < lifecycle::ActionCount {
                let lm = p.lastMinuteActions(i);
                if lm.N > 0 {
                    m.LastMinute.ILM.insert(i.String(), madmin::TimedAction { Count: lm.N as u64, AccTime: lm.Total as u64, ..Default::default() });
                }
                i = lifecycle::Action(i.0 + 1);
            }
            if m.LastMinute.ILM.len() == 0 {
                m.LastMinute.ILM = HashMap::new(); // nil
            }
        }
        m
    }
}
