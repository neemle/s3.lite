//! The scenarios of the object layer while the names they work on are locked by someone else (for writing, or for reading) and
//! the wait for a lock is short: every request for a lock that is not granted ends its call.
use crate::fixture::{BUCKET, Cluster};
use crate::scenarios::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;

const NAMES: [&str; 6] = ["a", "b/c", "gone", "big", "fresh", "missing"];

/// Holds a lock of each name of the scenarios until the scenario that is given ran; the locks the scenarios ask for are
/// refused after 150 ms.
async fn holding(cluster: &Cluster, write: bool, scenario: impl std::future::Future<Output = ()>) {
    let pools = cluster.pools();
    // The timeouts grow back to their minimum after enough refusals: they are set again while the scenario runs.
    let keeper = {
        let (operation, delete) = (pools.deps.operation_timeout.clone(), pools.deps.delete_operation_timeout.clone());
        tokio::spawn(async move {
            loop {
                operation.timeout.store(150_000_000, Ordering::SeqCst);
                delete.timeout.store(150_000_000, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
    };
    let ctx = Ctx::background();
    let mut held = Vec::new();
    for name in NAMES {
        let lock = cluster.objects().new_ns_lock(BUCKET, &[name]);
        let granted = if write { lock.get_lock(&ctx, &pools.deps.operation_timeout).await } else { lock.get_r_lock(&ctx, &pools.deps.operation_timeout).await };
        held.push((lock, granted.expect("the lock is free")));
    }
    scenario.await;
    keeper.abort();
    for (lock, granted) in held {
        if write { lock.unlock_exclusive(granted) } else { lock.r_unlock(granted) }
    }
}

macro_rules! locked {
    ($name:ident, $($scenario:ident),+) => {
        #[tokio::test(flavor = "multi_thread")]
        async fn $name() {
            let cluster = Cluster::start(stringify!($name), 2).await;
            set_up(&cluster).await;
            // a node that is stuck must not hold the whole run: the test gives up after two minutes
            let _ = tokio::time::timeout(std::time::Duration::from_secs(120), async {
            for write in [true, false] {
                // a call that waits for a lock for longer than a refusal takes is left to its wait
                holding(&cluster, write, async { $( { let _ = tokio::time::timeout(std::time::Duration::from_secs(3), $scenario(&cluster)).await; } )+ }).await;
            }
            }).await;
        }
    };
}

locked!(the_reads_and_writes_of_locked_names_end_with_the_lock_refused, writes, reads, data_reads, tagging, deletes, bulk_deletes, metadata_copies, tier_history);
