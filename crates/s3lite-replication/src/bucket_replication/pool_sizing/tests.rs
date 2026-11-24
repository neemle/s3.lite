use super::PoolSizing;
use crate::*;

#[test]
fn the_sizes_of_a_pool_come_from_the_options_or_the_defaults() {
    let default = PoolSizing::of(&ReplicationPoolOpts::default());
    assert_eq!((default.priority.as_str(), default.max_workers, default.max_l_workers), ("auto", WORKER_MAX_LIMIT, LARGE_WORKER_COUNT));
    let chosen = PoolSizing::of(&ReplicationPoolOpts { priority: "fast".to_string(), max_workers: 7, max_l_workers: 3 });
    assert_eq!((chosen.priority.as_str(), chosen.max_workers, chosen.max_l_workers), ("fast", 7, 3));
    assert!(chosen.workers <= 7 && chosen.failed_workers <= 7);
}
