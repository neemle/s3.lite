use crate::*;
use crate::bucket_replication::target_replication::{capped, workers_of_priority};

/// The sizes of the pool of a priority.
pub(super) struct PoolSizing {
    pub(super) workers: usize,
    pub(super) failed_workers: usize,
    pub(super) max_workers: usize,
    pub(super) max_l_workers: usize,
    pub(super) priority: String,
}

impl PoolSizing {
    pub(super) fn of(options: &ReplicationPoolOpts) -> Self {
        let priority = if options.priority.is_empty() { "auto".to_string() } else { options.priority.clone() };
        let max_workers = if options.max_workers > 0 { options.max_workers as usize } else { WORKER_MAX_LIMIT };
        let max_l_workers = if options.max_l_workers > 0 { options.max_l_workers as usize } else { LARGE_WORKER_COUNT };
        let (workers, failed_workers) = workers_of_priority(&priority);
        Self { workers: capped(workers, max_workers), failed_workers: capped(failed_workers, max_workers), max_workers, max_l_workers, priority }
    }
}

#[cfg(test)]
mod tests;
