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
    pub(crate) fn from_u8(i: u8) -> scannerMetric {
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
    pub(crate) currentPaths: parking_lot::Mutex<HashMap<String, Arc<currentPathTracker>>>, // sync.Map

    pub cycleInfoMu: parking_lot::Mutex<()>,
    pub cycleInfo: parking_lot::Mutex<Option<currentScannerCycle>>,
}


impl scannerMetrics {
    /// log scanner action.
    /// Use for s > scannerMetricStartTrace
    pub fn log<'a>(&'a self, app: &'a AppState, s: scannerMetric, paths: &[&str]) -> Box<dyn FnOnce(HashMap<String, String>) + Send + 'a> {
        let p = self;
        let startTime = Timestamp::now();
        let startInstant = std::time::Instant::now();
        let paths: Vec<String> = paths.iter().map(std::string::ToString::to_string).collect();
        Box::new(move |custom: HashMap<String, String>| {
            let duration = startInstant.elapsed();

            p.operations[s as usize].fetch_add(1, Ordering::SeqCst);
            if s < scannerMetricLastRealtime {
                p.latency[s as usize].add(duration);
            }

            if s > scannerMetricStartTrace && app.tele.trace.NumSubscribers(admin_types::TraceScanner) > 0 {
                let mut info = scannerTrace(s, startTime.into(), duration, &paths.join(" "), custom);
                info.NodeName = app.rt.local_node_name.read().to_string();
                app.tele.trace.Publish(info);
            }
        })
    }

    /// time n scanner actions.
    /// Use for s < scannerMetricLastRealtime
    pub(crate) fn timeN<'a>(&'a self, s: scannerMetric) -> Box<dyn FnOnce(i32) + Send + 'a> {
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
    pub(crate) fn timeSize<'a>(&'a self, s: scannerMetric) -> Box<dyn FnOnce(i32) + Send + 'a> {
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
    pub(crate) fn timeILM<'a>(&'a self, a: lifecycle::Action) -> Box<dyn FnOnce(u64) + Send + 'a> {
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

pub(crate) struct currentPathTracker {
    pub name: arc_swap::ArcSwap<String>, // contains atomically accessed *string
}

impl scannerMetrics {
    /// currentPathUpdater provides a lightweight update function for keeping track of
    /// current objects for each disk.
    /// Returns a function that can be used to update the current object
    /// and a function to call to when processing finished.
    pub(crate) fn currentPathUpdater<'a>(&'a self, disk: &str, initial: &str) -> (Box<dyn Fn(&str) + Send + Sync + 'a>, Box<dyn Fn() + Send + Sync + 'a>) {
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
    pub(crate) fn getCurrentPaths(&self, rt: &RuntimeState) -> Vec<String> {
        let p = self;
        let mut res: Vec<String> = Vec::new();
        let prefix = format!("{}/", rt.local_node_name.read());
        for (name, obj) in p.currentPaths.lock().iter() {
            // We are a bit paranoid, but better miss an entry than crash.
            let strptr = obj.name.load_full();
            res.push(pathJoin(&[&prefix, name, &strptr]));
        }
        res
    }

    /// activeDrives returns the number of currently active disks.
    /// (since this is concurrent it may not be 100% reliable)
    pub(crate) fn activeDrives(&self) -> i32 {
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
        
        p.operations[m as usize].load(Ordering::SeqCst)
    }

    /// lastMinute returns the last minute statistics of a metric.
    /// m should be < scannerMetricLastRealtime
    pub fn lastMinute(&self, m: scannerMetric) -> AccElem {
        let p = self;
        if m >= scannerMetricLastRealtime {
            return AccElem::default();
        }
        
        p.latency[m as usize].total()
    }

    /// lifetimeActions returns the lifetime count of the specified ilm metric.
    pub(crate) fn lifetimeActions(&self, a: lifecycle::Action) -> u64 {
        let p = self;
        if a == lifecycle::NoneAction || a >= lifecycle::ActionCount {
            return 0;
        }
        
        p.actions[a.0 as usize].load(Ordering::SeqCst)
    }

    /// lastMinuteActions returns the last minute statistics of an ilm metric.
    pub(crate) fn lastMinuteActions(&self, a: lifecycle::Action) -> AccElem {
        let p = self;
        if a == lifecycle::NoneAction || a >= lifecycle::ActionCount {
            return AccElem::default();
        }
        
        p.actionsLatency[a.0 as usize].total()
    }

    /// setCycle updates the current cycle metrics.
    pub(crate) fn setCycle(&self, c: Option<&currentScannerCycle>) {
        let p = self;
        let c: Option<currentScannerCycle> = c.cloned();
        let _g = p.cycleInfoMu.lock();
        *p.cycleInfo.lock() = c;
    }

    /// getCycle returns the current cycle metrics.
    /// If not nil, the returned value can safely be modified.
    pub(crate) fn getCycle(&self) -> Option<currentScannerCycle> {
        let p = self;
        let _g = p.cycleInfoMu.lock();
        (*p.cycleInfo.lock()).as_ref().map(|ci| ci.clone())
    }

    pub fn report(&self, rt: &RuntimeState) -> admin_types::ScannerMetrics {
        let p = self;
        let mut m = admin_types::ScannerMetrics::default();
        let cycle = p.getCycle();
        if let Some(cycle) = &cycle {
            m.CurrentCycle = cycle.current;
            m.CyclesCompletedAt = cycle.cycleCompleted.clone();
            m.CurrentStarted = cycle.started;
        }
        m.CollectedAt = Timestamp::now();
        m.ActivePaths = p.getCurrentPaths(rt);
        m.LifeTimeOps = HashMap::with_capacity(scannerMetricLast as usize);
        for i in 0..(scannerMetricLast as u8) {
            let i = scannerMetric::from_u8(i);
            let n = p.operations[i as usize].load(Ordering::SeqCst);
            if n > 0 {
                m.LifeTimeOps.insert(i.String(), n);
            }
        }
        if m.LifeTimeOps.is_empty() {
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
        if m.LastMinute.Actions.is_empty() {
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
        if m.LifeTimeILM.is_empty() {
            m.LifeTimeILM = HashMap::new(); // nil
        }

        if !m.LifeTimeILM.is_empty() {
            m.LastMinute.ILM = HashMap::with_capacity(m.LifeTimeILM.len());
            let mut i = lifecycle::Action(lifecycle::NoneAction.0 + 1);
            while i < lifecycle::ActionCount {
                let lm = p.lastMinuteActions(i);
                if lm.N > 0 {
                    m.LastMinute.ILM.insert(i.String(), admin_types::TimedAction { Count: lm.N as u64, AccTime: lm.Total as u64, ..Default::default() });
                }
                i = lifecycle::Action(i.0 + 1);
            }
            if m.LastMinute.ILM.is_empty() {
                m.LastMinute.ILM = HashMap::new(); // nil
            }
        }
        m
    }
}
