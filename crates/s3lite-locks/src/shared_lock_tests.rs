//! The leader lock a node shares between its users: one background routine takes the lock in the metadata namespace and hands its
//! context to whoever asks; when the lock is lost it is taken again, when the node stops the routine ends.
use crate::object_stub_tests::LockOnlyObjects;
use crate::shared_lock::{merge_context, new_shared_lock, SharedLock};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::{new_dynamic_timeout, DynamicTimeout};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_types::reloc::locking::LockContext;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

/// The namespace lock of the leader: it refuses its first `refusals` requests (no quorum), then grants; it keeps the context of
/// every grant so that a test can lose the lock.
#[derive(Default)]
struct Leader {
    refusals: AtomicUsize,
    requests: AtomicUsize,
    granted: Mutex<Vec<Ctx>>,
}

#[async_trait]
impl RWLocker for Leader {
    async fn get_lock(&self, _ctx: &Ctx, _timeout: &DynamicTimeout) -> Result<LockContext> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        if self.refusals.load(Ordering::SeqCst) > 0 {
            self.refusals.fetch_sub(1, Ordering::SeqCst);
            tokio::task::yield_now().await;
            return Err(anyhow!("no quorum"));
        }
        // the context of a grant belongs to the quorum that holds the lock, not to the caller that asked
        let held = Ctx::background().child();
        self.granted.lock().unwrap().push(held.clone());
        Ok(LockContext { ctx: held, cancel: None })
    }
    fn unlock_exclusive(&self, _lk_ctx: LockContext) {
        unreachable!("the shared lock is never released")
    }
    async fn get_r_lock(&self, _ctx: &Ctx, _timeout: &DynamicTimeout) -> Result<LockContext> {
        unreachable!("the shared lock is a write lock")
    }
    fn r_unlock(&self, _lk_ctx: LockContext) {
        unreachable!("the shared lock is a write lock")
    }
}

fn objects_of(leader: &Arc<Leader>) -> Arc<LockOnlyObjects> {
    Arc::new(LockOnlyObjects { locker: leader.clone(), asked: Mutex::new(Vec::new()) })
}

fn timeout() -> Arc<DynamicTimeout> {
    new_dynamic_timeout(Duration::from_secs(5), Duration::from_secs(1))
}

async fn ended(ctx: &Ctx) {
    tokio::time::timeout(Duration::from_secs(5), ctx.cancelled()).await.expect("the context ends");
}

#[tokio::test]
async fn the_leader_lock_goes_to_whoever_asks_and_is_taken_again_when_the_quorum_loses_it() {
    let leader = Arc::new(Leader::default());
    let objects = objects_of(&leader);
    let node = Ctx::background().child();
    let shared = new_shared_lock(node.clone(), objects.clone(), "leader.lock".to_string(), timeout());

    let caller = Ctx::background().child();
    let first = shared.get_lock(&caller).await;
    assert!(!first.is_cancelled());
    assert_eq!(*objects.asked.lock().unwrap(), vec![format!("{} leader.lock", objects.sys_dirs().meta())], "the lock is a name of the meta volume");

    // the quorum loses the lock: the context handed out ends and the lock is taken again
    leader.granted.lock().unwrap()[0].cancel();
    ended(&first).await;
    let again = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let handed = shared.get_lock(&caller).await;
            if !handed.is_cancelled() {
                return handed;
            }
        }
    })
    .await
    .expect("a context of the new lock is handed out");
    assert_eq!(leader.granted.lock().unwrap().len(), 2);

    // the caller gives up: only its own context ends, the lock stays
    caller.cancel();
    ended(&again).await;
    assert!(!leader.granted.lock().unwrap()[1].is_cancelled());
    // the node stops: the routine of the shared lock ends with it
    node.cancel();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let asked = leader.requests.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(leader.requests.load(Ordering::SeqCst), asked, "the lock is not asked for again");
}

#[tokio::test]
async fn a_lock_that_the_quorum_refuses_is_asked_for_until_it_is_granted() {
    let leader = Arc::new(Leader { refusals: AtomicUsize::new(3), ..Default::default() });
    let shared = new_shared_lock(Ctx::background().child(), objects_of(&leader), "leader.lock".to_string(), timeout());
    let held = shared.get_lock(&Ctx::background()).await;
    assert!(!held.is_cancelled());
    assert_eq!(leader.requests.load(Ordering::SeqCst), 4, "three refusals and the grant");
}

#[tokio::test]
async fn the_routine_ends_with_its_context_whether_it_holds_the_lock_or_not() {
    let leader = Arc::new(Leader::default());
    let (sender, receiver) = mpsc::channel::<LockContext>(1);
    let shared = Arc::new(SharedLock { lock_context: sender, lock_context_rx: Arc::new(tokio::sync::Mutex::new(receiver)), timeout: timeout() });

    // a context that is done before the routine starts: the lock is not asked for
    let done = Ctx::background().child();
    done.cancel();
    shared.background_routine(done, objects_of(&leader), "leader.lock".to_string()).await;
    assert_eq!(leader.requests.load(Ordering::SeqCst), 0);

    // a context that ends while the routine holds the lock
    let node = Ctx::background().child();
    let routine = tokio::spawn({
        let (shared, node, objects) = (shared.clone(), node.clone(), objects_of(&leader));
        async move { shared.background_routine(node, objects, "leader.lock".to_string()).await }
    });
    let held = shared.get_lock(&Ctx::background()).await;
    assert!(!held.is_cancelled());
    node.cancel();
    tokio::time::timeout(Duration::from_secs(5), routine).await.expect("the routine ends").unwrap();
}

#[tokio::test]
async fn a_merged_context_ends_with_either_of_its_parents() {
    let (first, second) = (Ctx::background().child(), Ctx::background().child());
    let by_first = merge_context(&first, &second);
    assert!(!by_first.is_cancelled());
    first.cancel();
    ended(&by_first).await;
    assert!(!second.is_cancelled(), "the other parent is not touched");

    let (third, fourth) = (Ctx::background().child(), Ctx::background().child());
    let by_fourth = merge_context(&third, &fourth);
    fourth.cancel();
    ended(&by_fourth).await;
    assert!(!third.is_cancelled());
}
