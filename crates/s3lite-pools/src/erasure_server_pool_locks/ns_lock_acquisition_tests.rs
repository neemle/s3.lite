//! The taking of several namespace locks as one transaction by a node whose drives are all in memory: the locks of a
//! copy taken together and given back together, the acquisition that names no lock, the name another writer holds and
//! the budget spent on it, the caller that goes away while a blocked name is waited for alone, the name that frees
//! itself while it is waited for alone and the acquisition that goes through afterwards, the read lock of such a name,
//! and the lock of one set over several names that a bulk delete of a local node takes name by name.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool_locks::{NsLockRequest, get_ns_locks};
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::locking::RWLocker;

mod lock_acquisition_cases;

const FIRST: &str = "copy/first.jpg";
const SECOND: &str = "copy/second.jpg";

/// The whole budget of one acquisition; the minimum equals the timeout, so the wait of the test never shrinks.
fn budget(wait: Duration) -> Arc<DynamicTimeout> {
    new_dynamic_timeout(wait, wait)
}

/// The error of a lock or an acquisition that was not granted.
fn refused<T>(result: std::result::Result<T, Error>) -> Error {
    match result {
        Ok(_) => panic!("the lock was granted, though another writer held it"),
        Err(error) => error,
    }
}

/// One object lock of the node, exactly as a copy takes it: a fresh instance per attempt, atomic.
fn object_lock(pools: &Arc<ErasureServerPools>, object: &str, write: bool) -> NsLockRequest<'static> {
    let (pools, bucket, object) = (pools.clone(), WRITABLE_BUCKET.to_string(), object.to_string());
    NsLockRequest { new_lock: Box::new(move || pools.new_object_ns_lock(&bucket, &object)), write, atomic: true }
}

/// The lock of one erasure set over several names, as the bulk delete of a local node takes it: not atomic, because
/// the local backend holds the first name while it waits for the next.
fn set_group_lock(pools: &Arc<ErasureServerPools>, names: &[&str]) -> NsLockRequest<'static> {
    let set = pools.server_pools[0].sets[0].clone();
    let bucket = WRITABLE_BUCKET.to_string();
    let resources: Vec<String> = names.iter().map(|name| name.to_string()).collect();
    NsLockRequest { new_lock: Box::new(move || set.new_ns_lock(&bucket, &resources)), write: true, atomic: false }
}

/// A writer that takes the lock of one name and holds it for the whole test.
async fn hold_write(pools: &Arc<ErasureServerPools>, object: &str) -> (Arc<dyn RWLocker>, LockContext) {
    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, object);
    let held = lock.get_lock(&Ctx::background(), &budget(Duration::from_secs(30))).await.unwrap();
    (lock, held)
}

/// A writer that takes the lock of one name and gives it back after `after`.
async fn writer_for_a_while(pools: &Arc<ErasureServerPools>, object: &str, after: Duration) -> tokio::task::JoinHandle<()> {
    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, object);
    let held = lock.get_lock(&Ctx::background(), &budget(Duration::from_secs(30))).await.unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(after).await;
        lock.unlock_exclusive(held);
    })
}

/// One answer of a scripted lock: how long it takes to give it, and the error it gives (none grants the lock).
type Answer = (Duration, Option<fn() -> Error>);

fn timed_out() -> Error {
    Error::from(OperationTimedOut {})
}

fn canceled() -> Error {
    s3lite_ctx::CtxError::Canceled.into()
}

fn disk_not_found() -> Error {
    StorageError::DiskNotFound.into()
}

/// A lock that answers the n-th request it gets from the script, and the last answer to every later one. The count of
/// requests is shared by every instance a request makes, so a test sees how often the acquisition asked.
struct Scripted {
    asked: Arc<std::sync::atomic::AtomicUsize>,
    script: Arc<Vec<Answer>>,
    on_ask: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Scripted {
    fn answer(&self) -> Result<LockContext> {
        let call = self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(on_ask) = &self.on_ask {
            on_ask();
        }
        let (delay, error) = self.script[call.min(self.script.len() - 1)];
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        match error {
            Some(make) => Err(make()),
            None => Ok(LockContext::default()),
        }
    }
}

#[async_trait::async_trait]
impl RWLocker for Scripted {
    async fn get_lock(&self, _: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        self.answer()
    }
    fn unlock_exclusive(&self, _: LockContext) {}
    async fn get_r_lock(&self, _: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        self.answer()
    }
    fn r_unlock(&self, _: LockContext) {}
}

/// An atomic write lock that answers as the script says, with the count of the requests it got.
fn scripted(script: Vec<Answer>, on_ask: Option<Arc<dyn Fn() + Send + Sync>>) -> (NsLockRequest<'static>, Arc<std::sync::atomic::AtomicUsize>) {
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (counter, script) = (asked.clone(), Arc::new(script));
    let request = NsLockRequest {
        new_lock: Box::new(move || Arc::new(Scripted { asked: counter.clone(), script: script.clone(), on_ask: on_ask.clone() })),
        write: true,
        atomic: true,
    };
    (request, asked)
}

fn asked(counter: &Arc<std::sync::atomic::AtomicUsize>) -> usize {
    counter.load(std::sync::atomic::Ordering::SeqCst)
}
