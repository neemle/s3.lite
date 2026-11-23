use crate::prelude::*;
use crate::*;

/// Methods of `ErasureSets` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureSetsErasureServerPoolLocks1 {
    // sharesLocalNSLock reports whether every set of the pool uses one local lock
    // table, as a single node does: there all sets are one lock domain.
    fn shares_local_ns_lock(&self) -> bool;
}

impl ErasureSetsErasureServerPoolLocks1 for ErasureSets {
    // sharesLocalNSLock reports whether every set of the pool uses one local lock
    // table, as a single node does: there all sets are one lock domain.
    fn shares_local_ns_lock(&self) -> bool {
        let first = &self.sets[0].ns_mutex;
        !first.is_dist_erasure && self.sets[1..].iter().all(|set| Arc::ptr_eq(&set.ns_mutex, first))
    }
}
