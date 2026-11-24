//! The scenarios of the object layer while the names they work on are locked by someone else (for writing, or for reading) and
//! the wait for a lock is short: every request for a lock that is not granted ends its call.
use crate::fixture::{BUCKET, Cluster};
use crate::scenarios::*;
use s3lite_ctx::Ctx;
use s3lite_services::cmd::RWLocker;
use std::sync::Arc;
use std::sync::atomic::Ordering;

const NAMES: [&str; 6] = ["a", "b/c", "gone", "big", "fresh", "missing"];

/// Holds a lock of each name of the scenarios until the scenario that is given ran; the locks the scenarios ask for are
/// refused after 150 ms.
async fn holding(cluster: &Cluster, write: bool, scenario: impl std::future::Future<Output = ()>) {
    let pools = cluster.pools();
    pools.deps.operation_timeout.timeout.store(150_000_000, Ordering::SeqCst);
    pools.deps.delete_operation_timeout.timeout.store(150_000_000, Ordering::SeqCst);
    let ctx = Ctx::background();
    let mut held = Vec::new();
    for name in NAMES {
        let lock = cluster.objects().new_ns_lock(BUCKET, &[name]);
        let granted = if write { lock.get_lock(&ctx, &pools.deps.operation_timeout).await } else { lock.get_r_lock(&ctx, &pools.deps.operation_timeout).await };
        held.push((lock, granted.expect("the lock is free")));
    }
    scenario.await;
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
            for write in [true, false] {
                holding(&cluster, write, async { $( $scenario(&cluster).await; )+ }).await;
            }
            let _: Option<Arc<dyn RWLocker>> = None;
        }
    };
}

locked!(the_reads_and_writes_of_locked_names_end_with_the_lock_refused, writes, reads, data_reads, tagging, deletes, bulk_deletes, metadata_copies, tier_history);
locked!(the_uploads_of_locked_names_end_with_the_lock_refused, uploads, completed_uploads, foreign_uploads, inputs, walks, healing);
