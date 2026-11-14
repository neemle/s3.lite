//! PORT OF go-src/internal/logger/targets.go (286 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;

use crate::internal::logger::target::http;
use crate::internal::logger::target::kafka;
use crate::internal::logger::target::loggertypes as types;

pub use crate::ports::logging::LogSink as Target;

pub struct targetsList {
    // list is guarded by `mu` (sync.RWMutex): the lock wraps the list here.
    pub mu: parking_lot::RwLock<Vec<Arc<dyn Target>>>,
}

pub fn newTargetsList() -> targetsList {
    targetsList { mu: parking_lot::RwLock::new(Vec::new()) }
}

impl targetsList {
    pub fn get(&self) -> Vec<Arc<dyn Target>> {
        let list = self.mu.read();

        list.clone()
    }

    // contains reports whether t is already registered.
    pub fn contains(&self, t: &Arc<dyn Target>) -> bool {
        let list = self.mu.read();

        Self::indexOf(&list, t) >= 0
    }

    // addIfAbsent appends t unless it is already registered.
    // Returns true if t was added.
    pub fn addIfAbsent(&self, t: Arc<dyn Target>) -> bool {
        let mut list = self.mu.write();

        if Self::indexOf(&list, &t) >= 0 {
            return false;
        }
        list.push(t);
        true
    }

    // indexOf must be called with tl.mu held.
    pub fn indexOf(list: &Vec<Arc<dyn Target>>, t: &Arc<dyn Target>) -> isize {
        for (i, existing) in list.iter().enumerate() {
            if Arc::ptr_eq(existing, t) {
                return i as isize;
            }
        }
        -1
    }

    pub fn set(&self, tgts: Vec<Arc<dyn Target>>) {
        let mut list = self.mu.write();

        *list = tgts;
    }
}

// systemTargets is the set of enabled loggers.
pub static systemTargets: Lazy<targetsList> = Lazy::new(newTargetsList);

// auditTargets is the list of enabled audit loggers
pub static auditTargets: Lazy<targetsList> = Lazy::new(newTargetsList);

// This is always set represent /dev/console target
pub static consoleTgt: Lazy<parking_lot::RwLock<Option<Arc<dyn Target>>>> = Lazy::new(|| parking_lot::RwLock::new(None));

// Init may emit logs, so serialize registration without holding the list lock.
pub static systemTargetInitMu: Lazy<tokio::sync::Mutex<()>> = Lazy::new(|| tokio::sync::Mutex::new(()));

// SystemTargets returns active targets.
// Returned slice may not be modified in any way.
pub fn SystemTargets() -> Vec<Arc<dyn Target>> {
    systemTargets.get()
}

// AuditTargets returns active audit targets.
// Returned slice may not be modified in any way.
pub fn AuditTargets() -> Vec<Arc<dyn Target>> {
    auditTargets.get()
}

// CurrentStats returns the current statistics.
pub fn CurrentStats() -> HashMap<String, types::TargetStats> {
    let sys = SystemTargets();
    let audit = AuditTargets();
    let mut res: HashMap<String, types::TargetStats> = HashMap::with_capacity(sys.len() + audit.len());
    let mut cnt: HashMap<String, i64> = HashMap::with_capacity(sys.len() + audit.len());

    // Add system and audit.
    for t in sys.iter() {
        let mut key = t.Type().String().to_lowercase();
        let n = *cnt.get(&key).unwrap_or(&0);
        *cnt.entry(key.clone()).or_insert(0) += 1;
        key = format!("sys_{}_{}", key, n);
        res.insert(key, t.Stats());
    }

    for t in audit.iter() {
        let mut key = t.Type().String().to_lowercase();
        let n = *cnt.get(&key).unwrap_or(&0);
        *cnt.entry(key.clone()).or_insert(0) += 1;
        key = format!("audit_{}_{}", key, n);
        res.insert(key, t.Stats());
    }

    res
}

// AddSystemTarget adds a new logger target to the
// list of enabled loggers. Adding a target that is already
// registered is a no-op, so callers may safely re-register
// long-lived targets such as the console logger.
pub async fn AddSystemTarget(ctx: impl crate::vendor::context::AsCtx, t: Arc<dyn Target>) -> Result<()> {
    let ctx = crate::vendor::context::AsCtx::as_ctx(&ctx);
    let ctx = &ctx;
    let _g = systemTargetInitMu.lock().await;

    if systemTargets.contains(&t) {
        return Ok(());
    }

    t.Init(ctx).await?;

    if t.Type() == types::TargetConsole {
        // consoleTgt.CompareAndSwap(nil, &t)
        let mut c = consoleTgt.write();
        if c.is_none() {
            *c = Some(t.clone());
        }
    }

    systemTargets.addIfAbsent(t);
    Ok(())
}

pub async fn initKafkaTargets(ctx: &Context, cfgMap: &HashMap<String, kafka::Config>) -> (Vec<Arc<dyn Target>>, Vec<Error>) {
    let mut tgts: Vec<Arc<dyn Target>> = Vec::new();
    let mut errs: Vec<Error> = Vec::new();
    for (_, l) in cfgMap.iter() {
        if l.Enabled {
            let t = kafka::New(l.clone());
            tgts.push(t.clone());

            let e = t.Init(ctx).await;
            if let Err(e) = e {
                errs.push(e);
            }
        }
    }
    (tgts, errs)
}

// Split targets into two groups:
//
//	group1 contains all targets of type t
//	group2 contains the remaining targets
pub fn splitTargets(targets: &Vec<Arc<dyn Target>>, t: types::TargetType) -> (Vec<Arc<dyn Target>>, Vec<Arc<dyn Target>>) {
    let mut group1: Vec<Arc<dyn Target>> = Vec::new();
    let mut group2: Vec<Arc<dyn Target>> = Vec::new();
    for target in targets.iter() {
        if target.Type() == t {
            group1.push(target.clone());
        } else {
            group2.push(target.clone());
        }
    }
    (group1, group2)
}

pub fn cancelTargets(targets: &Vec<Arc<dyn Target>>) {
    for target in targets.iter() {
        let target = target.clone();
        std::thread::spawn(move || target.Cancel()); // go target.Cancel()
    }
}

// UpdateHTTPWebhooks swaps system webhook targets with newly loaded ones from the cfg
pub async fn UpdateHTTPWebhooks(ctx: &Context, cfgs: &HashMap<String, http::Config>) -> Vec<Error> {
    updateHTTPTargets(ctx, cfgs, &systemTargets).await
}

// UpdateAuditWebhooks swaps audit webhook targets with newly loaded ones from the cfg
pub async fn UpdateAuditWebhooks(ctx: &Context, cfgs: &HashMap<String, http::Config>) -> Vec<Error> {
    updateHTTPTargets(ctx, cfgs, &auditTargets).await
}

pub async fn updateHTTPTargets(ctx: &Context, cfgs: &HashMap<String, http::Config>, targetsList: &targetsList) -> Vec<Error> {
    let mut errs: Vec<Error> = Vec::new();
    let mut tgts: Vec<Arc<http::Target>> = Vec::new();
    let mut newWebhooks: Vec<Arc<dyn Target>> = Vec::new();
    for (_, cfg) in cfgs.iter() {
        if cfg.Enabled {
            // NOTE(port): Go appends `t` even when http.New returned an error; we skip it here.
            let t = match http::New(cfg.clone()) {
                Ok(t) => t,
                Err(err) => {
                    errs.push(err);
                    continue;
                }
            };
            tgts.push(t.clone());
            newWebhooks.push(t);
        }
    }

    let (oldTargets, others) = splitTargets(&targetsList.get(), types::TargetHTTP);
    newWebhooks.extend(others);

    for i in 0..oldTargets.len() {
        let currentTgt = match oldTargets[i].as_any().downcast_ref::<http::Target>() {
            Some(t) => t,
            None => continue,
        };
        let mut newTgt: Option<Arc<http::Target>>;

        for ii in 0..tgts.len() {
            if currentTgt.Name() == tgts[ii].Name() {
                newTgt = Some(tgts[ii].clone());
                currentTgt.AssignMigrateTarget(tgts[ii].clone());
                http::CreateOrAdjustGlobalBuffer(currentTgt, &tgts[ii]);
                break;
            }
        }
    }

    for t in tgts.iter() {
        let err = t.Init(ctx).await;
        if let Err(err) = err {
            errs.push(err);
        }
    }

    targetsList.set(newWebhooks);

    cancelTargets(&oldTargets);

    errs
}

// UpdateAuditKafkaTargets swaps audit kafka targets with newly loaded ones from the cfg
pub async fn UpdateAuditKafkaTargets(ctx: &Context, cfg: &Config) -> Vec<Error> {
    let (mut newKafkaTgts, errs) = initKafkaTargets(ctx, &cfg.AuditKafka).await;

    // Retain webhook targets
    let (oldKafkaTgts, otherTgts) = splitTargets(&auditTargets.get(), types::TargetKafka);
    newKafkaTgts.extend(otherTgts);
    auditTargets.set(newKafkaTgts);

    cancelTargets(&oldKafkaTgts); // cancel running targets
    errs
}
