//! PORT OF go-src/internal/logger/targets.go (286 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;

use super::target::loggertypes as types;

// Target is the entity that we will receive
// a single log entry and Send it to the log target
//
//	e.g. Send the log to a http server
#[async_trait::async_trait]
pub trait LogSink: Send + Sync {
    fn String(&self) -> String;
    fn Endpoint(&self) -> String;
    fn Stats(&self) -> types::TargetStats;
    async fn Init(&self, ctx: &Context) -> Result<()>;
    fn IsOnline(&self, ctx: &Context) -> bool;
    fn Cancel(&self);
    fn Send(&self, ctx: &Context, entry: &dyn std::any::Any) -> Result<()>;
    fn Type(&self) -> types::TargetType;
    // as_any - needed for the `.(*http.Target)` type assertion in updateHTTPTargets
    fn as_any(&self) -> &dyn std::any::Any;
}

pub use LogSink as Target;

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
