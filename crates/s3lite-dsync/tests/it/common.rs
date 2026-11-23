//! In-memory `NetLocker` used by every test: a lock table with read/write holders, optional entry expiry
//! (like the local locker's maintenance), call recording and fault injection per operation.
use async_trait::async_trait;
use anyhow::anyhow;
use s3lite_dsync::{
    DEFAULT_TIMEOUTS, DRWMutex, Dsync, LockArgs, NetLocker, Options, Timeouts, force_unlock,
    locker, new_drw_mutex,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct Holder {
    uid: String,
    write: bool,
    at: Instant,
}

#[derive(Default)]
struct Faults {
    fail: HashSet<&'static str>,
    panics: HashSet<&'static str>,
    delay: Duration,
    ignore_cancel: bool,
}

pub struct MemLocker {
    name: String,
    ttl: Option<Duration>,
    held: Mutex<HashMap<String, Vec<Holder>>>,
    faults: Mutex<Faults>,
    calls: Mutex<Vec<(&'static str, LockArgs)>>,
}

impl MemLocker {
    pub fn new(name: &str) -> Arc<MemLocker> {
        Self::build(name, None)
    }

    /// Entries that were not refreshed for `ttl` disappear (checked lazily on every call).
    pub fn with_ttl(name: &str, ttl: Duration) -> Arc<MemLocker> {
        Self::build(name, Some(ttl))
    }

    fn build(name: &str, ttl: Option<Duration>) -> Arc<MemLocker> {
        Arc::new(MemLocker {
            name: name.to_string(),
            ttl,
            held: Mutex::new(HashMap::new()),
            faults: Mutex::new(Faults::default()),
            calls: Mutex::new(Vec::new()),
        })
    }

    pub fn fail(&self, op: &'static str) {
        self.faults.lock().unwrap().fail.insert(op);
    }

    pub fn heal(&self, op: &'static str) {
        self.faults.lock().unwrap().fail.remove(op);
    }

    pub fn panic_on(&self, op: &'static str) {
        self.faults.lock().unwrap().panics.insert(op);
    }

    pub fn stop_panicking(&self, op: &'static str) {
        self.faults.lock().unwrap().panics.remove(op);
    }

    pub fn set_delay(&self, duration: Duration) {
        self.faults.lock().unwrap().delay = duration;
    }

    /// The locker keeps working on a call whose context was cancelled (like a request already on the wire).
    pub fn ignore_cancel(&self) {
        self.faults.lock().unwrap().ignore_cancel = true;
    }

    pub fn calls(&self, op: &str) -> usize {
        self.calls.lock().unwrap().iter().filter(|(call, _)| *call == op).count()
    }

    pub fn last_args(&self, op: &str) -> Option<LockArgs> {
        self.calls.lock().unwrap().iter().rev().find(|(recorded_op, _)| *recorded_op == op).map(|(_, call)| call.clone())
    }

    /// Number of holders (readers + writers) of `resource` right now, expired entries excluded.
    pub fn holders(&self, resource: &str) -> usize {
        let mut held = self.held.lock().unwrap();
        self.purge(&mut held);
        held.get(resource).map_or(0, std::vec::Vec::len)
    }

    pub fn holder_uids(&self, resource: &str) -> Vec<String> {
        let mut held = self.held.lock().unwrap();
        self.purge(&mut held);
        held.get(resource).map_or(vec![], |holders| holders.iter().map(|x| x.uid.clone()).collect())
    }

    /// Simulates the locker losing every entry of `uid` (restart, expiry).
    pub fn forget(&self, uid: &str) {
        self.remove(uid, None);
    }

    fn purge(&self, map: &mut HashMap<String, Vec<Holder>>) {
        let Some(ttl) = self.ttl else { return };
        let now = Instant::now();
        for hs in map.values_mut() {
            hs.retain(|holder| now.duration_since(holder.at) <= ttl);
        }
    }

    fn remove(&self, uid: &str, write: Option<bool>) -> bool {
        let mut held = self.held.lock().unwrap();
        let mut found = false;
        for hs in held.values_mut() {
            let before = hs.len();
            hs.retain(|item| !(item.uid == uid && write.is_none_or(|w| w == item.write)));
            found |= hs.len() != before;
        }
        found
    }

    fn acquire(&self, args: &LockArgs, write: bool) -> bool {
        let mut held = self.held.lock().unwrap();
        self.purge(&mut held);
        let free = |hs: Option<&Vec<Holder>>| hs.is_none_or(|holder_list| if write { holder_list.is_empty() } else { holder_list.iter().all(|x| !x.write) });
        if !args.resources.iter().all(|resource| free(held.get(resource))) {
            return false;
        }
        for resource in &args.resources {
            held.entry(resource.clone()).or_default().push(Holder { uid: args.uid.clone(), write, at: Instant::now() });
        }
        true
    }

    fn touch(&self, uid: &str) -> bool {
        let mut held = self.held.lock().unwrap();
        self.purge(&mut held);
        let mut found = false;
        for flat_map in held.values_mut().flat_map(|hs| hs.iter_mut()).filter(|flat_map| flat_map.uid == uid) {
            flat_map.at = Instant::now();
            found = true;
        }
        found
    }

    async fn enter(&self, op: &'static str, ctx: &CancellationToken, args: &LockArgs) -> anyhow::Result<()> {
        self.calls.lock().unwrap().push((op, args.clone()));
        let (delay, boom, fail, deaf) = {
            let f = self.faults.lock().unwrap();
            (f.delay, f.panics.contains(op), f.fail.contains(op), f.ignore_cancel)
        };
        if deaf {
            tokio::time::sleep(delay).await;
        } else if !delay.is_zero() {
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                _ = ctx.cancelled() => return Err(anyhow::anyhow!("{}: context canceled", self.name)),
            }
        }
        if boom {
            panic!("locker {} panics in {}", self.name, op);
        }
        if fail {
            return Err(anyhow::anyhow!("{} is offline for {}", self.name, op));
        }
        Ok(())
    }
}

#[async_trait]
impl NetLocker for MemLocker {
    async fn r_lock(&self, ctx: CancellationToken, args: LockArgs) -> anyhow::Result<bool> {
        self.enter("RLock", &ctx, &args).await?;
        Ok(self.acquire(&args, false))
    }

    async fn lock_exclusive(&self, ctx: CancellationToken, args: LockArgs) -> anyhow::Result<bool> {
        self.enter("Lock", &ctx, &args).await?;
        Ok(self.acquire(&args, true))
    }

    async fn r_unlock(&self, ctx: CancellationToken, args: LockArgs) -> anyhow::Result<bool> {
        self.enter("RUnlock", &ctx, &args).await?;
        Ok(self.remove(&args.uid, Some(false)))
    }

    async fn unlock_exclusive(&self, ctx: CancellationToken, args: LockArgs) -> anyhow::Result<bool> {
        self.enter("Unlock", &ctx, &args).await?;
        Ok(self.remove(&args.uid, Some(true)))
    }

    async fn refresh(&self, ctx: CancellationToken, args: LockArgs) -> anyhow::Result<bool> {
        self.enter("Refresh", &ctx, &args).await?;
        Ok(self.touch(&args.uid))
    }

    async fn force_unlock(&self, ctx: CancellationToken, args: LockArgs) -> anyhow::Result<bool> {
        self.enter("ForceUnlock", &ctx, &args).await?;
        Ok(self.remove(&args.uid, None))
    }

    fn string(&self) -> String {
        self.name.clone()
    }

    fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn is_online(&self) -> bool {
        true
    }

    fn is_local(&self) -> bool {
        true
    }
}

pub type Slot = Option<Arc<dyn NetLocker>>;

pub fn lockers(n: usize) -> Vec<Arc<MemLocker>> {
    (0..n).map(|i| MemLocker::new(&format!("node-{i}"))).collect()
}

pub fn lockers_ttl(n: usize, ttl: Duration) -> Vec<Arc<MemLocker>> {
    (0..n).map(|i| MemLocker::with_ttl(&format!("node-{i}"), ttl)).collect()
}

pub fn slots(ls: &[Arc<MemLocker>]) -> Vec<Slot> {
    ls.iter().map(|locker| Some(locker.clone() as Arc<dyn NetLocker>)).collect()
}

pub fn dsync_slots(slots: Vec<Slot>, timeouts: Timeouts) -> Arc<Dsync> {
    Arc::new(Dsync { get_lockers: Arc::new(move || (slots.clone(), "owner-1".to_string())), timeouts: timeouts })
}

pub fn dsync_of(ls: &[Arc<MemLocker>]) -> Arc<Dsync> {
    dsync_slots(slots(ls), DEFAULT_TIMEOUTS)
}

pub fn mutex(ds: &Arc<Dsync>, names: &[&str]) -> DRWMutex {
    new_drw_mutex(ds.clone(), names.iter().map(std::string::ToString::to_string).collect())
}

pub fn within(ms: u64) -> Options {
    Options { timeout: Duration::from_millis(ms), retry_interval: Duration::from_millis(50) }
}

pub fn token() -> CancellationToken {
    CancellationToken::new()
}

/// Lets spawned background work (releases, drains) run: on the paused clock the sleep auto-advances.
pub async fn settle() {
    tokio::time::sleep(Duration::from_secs(2)).await;
}

pub async fn advance(secs: u64) {
    tokio::time::sleep(Duration::from_secs(secs)).await;
}
