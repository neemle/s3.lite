//! The options of the replication worker pool as the API configuration states them.

/// Priority and worker limits of the replication pool.
#[derive(Debug, Clone, Default)]
pub struct ReplicationPoolOpts {
    pub priority: String,
    pub max_workers: i32,
    pub max_l_workers: i32,
}

/// LargeWorkerCount is default number of workers assigned to large uploads ( >= 128MiB)
pub const LARGE_WORKER_COUNT: usize = 10;

/// WorkerMaxLimit max number of workers per node for "fast" mode
pub const WORKER_MAX_LIMIT: usize = 500;
