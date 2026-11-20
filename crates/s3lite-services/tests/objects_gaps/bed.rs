//! What the tests of the object layer share.
use crate::fixture::Cluster;
use s3lite_services::cmd::{ErasureObjects, HealState, PartialOperation};
use std::sync::Arc;

/// The erasure set of a pool of the node (each pool of the test node has one set).
pub fn set_of(cluster: &Cluster, pool: usize) -> Arc<ErasureObjects> {
    cluster.pools().server_pools[pool].sets[0].clone()
}

/// Whether the error, or a cause of it, is a `T`.
pub fn is_a<T: std::error::Error + 'static>(error: &anyhow::Error) -> bool {
    s3lite_errkit::find::<_, T>(error).is_some()
}

/// The operations the set queues for the heal of an object from now on (the queue of the node does not see them).
pub fn heal_queue(heal: &HealState) -> Arc<parking_lot::Mutex<Vec<PartialOperation>>> {
    let queued: Arc<parking_lot::Mutex<Vec<PartialOperation>>> = Arc::default();
    let sink = queued.clone();
    let hook: Box<dyn Fn(PartialOperation) + Send + Sync> = Box::new(move |operation| sink.lock().push(operation));
    heal.mrf_partial_op_hook.store(Some(Arc::new(hook)));
    queued
}

/// A lifecycle configuration that expires the current version of every object and all its versions a day after it was written.
pub const EXPIRE_ALL_VERSIONS: &str = r#"<LifecycleConfiguration><Rule><ID>all</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule></LifecycleConfiguration>"#;

/// The seconds in a day.
pub const DAY: u64 = 24 * 3600;

/// Every drive of the pool refuses to read the metadata of an object, of its latest version (an empty version ID is read with
/// `ReadXl`) and of a named version (`ReadVersion`).
pub fn break_reads(cluster: &Cluster, pool: usize) {
    cluster.break_pool(pool, s3lite_testkit::drive_faults::Op::ReadXl);
    cluster.break_pool(pool, s3lite_testkit::drive_faults::Op::ReadVersion);
}
