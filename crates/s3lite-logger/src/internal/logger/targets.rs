//! PORT OF go-src/internal/logger/targets.go (286 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use crate::prelude::*;

use std::sync::LazyLock;

use super::target::loggertypes as types;

// Target is the entity that we will receive
// a single log entry and Send it to the log target
//
//	e.g. Send the log to a http server
#[async_trait::async_trait]
pub trait LogSink: Send + Sync {
    fn string(&self) -> String;
    fn endpoint(&self) -> String;
    fn stats(&self) -> types::TargetStats;
    async fn initialize(&self, ctx: &Ctx) -> Result<()>;
    fn is_online(&self, ctx: &Ctx) -> bool;
    fn cancel(&self);
    fn deliver_entry(&self, ctx: &Ctx, entry: &dyn std::any::Any) -> Result<()>;
    fn type_(&self) -> types::TargetType;
    // as_any - needed for the `.(*http.Target)` type assertion in updateHTTPTargets
    fn as_any(&self) -> &dyn std::any::Any;
}

pub use LogSink as Target;

pub struct TargetsList {
    // list is guarded by `mu` (sync.RWMutex): the lock wraps the list here.
    pub mu: parking_lot::RwLock<Vec<Arc<dyn Target>>>,
}

pub fn new_targets_list() -> TargetsList {
    TargetsList { mu: parking_lot::RwLock::new(Vec::new()) }
}

impl TargetsList {
    pub fn get(&self) -> Vec<Arc<dyn Target>> {
        let list = self.mu.read();

        list.clone()
    }

    // contains reports whether t is already registered.
    pub fn contains(&self, target: &Arc<dyn Target>) -> bool {
        let list = self.mu.read();

        Self::index_of(&list, target) >= 0
    }

    // addIfAbsent appends t unless it is already registered.
    // Returns true if t was added.
    pub fn add_if_absent(&self, target: Arc<dyn Target>) -> bool {
        let mut list = self.mu.write();

        if Self::index_of(&list, &target) >= 0 {
            return false;
        }
        list.push(target);
        true
    }

    // indexOf must be called with tl.mu held.
    pub fn index_of(list: &Vec<Arc<dyn Target>>, target: &Arc<dyn Target>) -> isize {
        for (i, existing) in list.iter().enumerate() {
            if Arc::ptr_eq(existing, target) {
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
pub static SYSTEM_TARGETS: LazyLock<TargetsList> = LazyLock::new(new_targets_list);

// auditTargets is the list of enabled audit loggers
pub static AUDIT_TARGETS: LazyLock<TargetsList> = LazyLock::new(new_targets_list);

// This is always set represent /dev/console target
pub static CONSOLE_TGT: LazyLock<parking_lot::RwLock<Option<Arc<dyn Target>>>> = LazyLock::new(|| parking_lot::RwLock::new(None));

// Init may emit logs, so serialize registration without holding the list lock.
pub(crate) static SYSTEM_TARGET_INIT_MU: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

// SystemTargets returns active targets.
// Returned slice may not be modified in any way.
pub fn system_targets() -> Vec<Arc<dyn Target>> {
    SYSTEM_TARGETS.get()
}

// AuditTargets returns active audit targets.
// Returned slice may not be modified in any way.
pub fn audit_targets() -> Vec<Arc<dyn Target>> {
    AUDIT_TARGETS.get()
}

// CurrentStats returns the current statistics.
pub fn current_stats() -> HashMap<String, types::TargetStats> {
    let sys = system_targets();
    let audit = audit_targets();
    let mut res: HashMap<String, types::TargetStats> = HashMap::with_capacity(sys.len() + audit.len());
    let mut count: HashMap<String, i64> = HashMap::with_capacity(sys.len() + audit.len());

    // Add system and audit.
    for target in sys.iter() {
        let mut key = target.type_().string().to_lowercase();
        let n = *count.get(&key).unwrap_or(&0);
        *count.entry(key.clone()).or_insert(0) += 1;
        key = format!("sys_{key}_{n}");
        res.insert(key, target.stats());
    }

    for target in audit.iter() {
        let mut key = target.type_().string().to_lowercase();
        let n = *count.get(&key).unwrap_or(&0);
        *count.entry(key.clone()).or_insert(0) += 1;
        key = format!("audit_{key}_{n}");
        res.insert(key, target.stats());
    }

    res
}

// AddSystemTarget adds a new logger target to the
// list of enabled loggers. Adding a target that is already
// registered is a no-op, so callers may safely re-register
// long-lived targets such as the console logger.
pub async fn add_system_target(ctx: &Ctx, target: Arc<dyn Target>) -> Result<()> {
    let _g = SYSTEM_TARGET_INIT_MU.lock().await;

    if SYSTEM_TARGETS.contains(&target) {
        return Ok(());
    }

    target.initialize(ctx).await?;

    if target.type_() == types::TARGET_CONSOLE {
        // consoleTgt.CompareAndSwap(nil, &t)
        let mut console_target = CONSOLE_TGT.write();
        if console_target.is_none() {
            *console_target = Some(target.clone());
        }
    }

    SYSTEM_TARGETS.add_if_absent(target);
    Ok(())
}

// Split targets into two groups:
//
//	group1 contains all targets of type t
//	group2 contains the remaining targets
pub fn split_targets(targets: &Vec<Arc<dyn Target>>, target_type: types::TargetType) -> (Vec<Arc<dyn Target>>, Vec<Arc<dyn Target>>) {
    let mut group1: Vec<Arc<dyn Target>> = Vec::new();
    let mut group2: Vec<Arc<dyn Target>> = Vec::new();
    for target in targets.iter() {
        if target.type_() == target_type {
            group1.push(target.clone());
        } else {
            group2.push(target.clone());
        }
    }
    (group1, group2)
}

pub fn cancel_targets(targets: &Vec<Arc<dyn Target>>) {
    for target in targets.iter() {
        let target = target.clone();
        std::thread::spawn(move || target.cancel()); // go target.Cancel()
    }
}
