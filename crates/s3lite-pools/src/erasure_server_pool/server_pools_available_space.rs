use crate::erasure_server_pool::pool_available_space::PoolAvailableSpace;

// The space that each pool offers for a write.
pub struct ServerPoolsAvailableSpace(pub Vec<PoolAvailableSpace>);

impl ServerPoolsAvailableSpace {
// TotalAvailable - total available space
    pub fn total_available(&self) -> u64 {
        self.0.iter().map(|pool| pool.available).sum()
    }

// FilterMaxUsed will filter out any pools that has used percent bigger than max,
    // unless all have that, in which case all are preserved.
    pub fn filter_max_used(&mut self, max_used: i32) {
        if self.0.len() <= 1 {
            // Nothing to do.
            return;
        }
        let below_max = |pool: &PoolAvailableSpace| pool.available > 0 && pool.max_used_pct < max_used;
        if !self.0.iter().any(below_max) {
            // All above limit.
            // Do not modify
            return;
        }

        // Remove entries that are above.
        for pool in self.0.iter_mut().filter(|pool| !below_max(pool)) {
            pool.available = 0;
        }
    }

// The pool whose range of the available space contains the choice, which is below the total available space.
    pub fn pool_at(&self, choose: u64) -> i32 {
        let mut counted = 0u64;
        let reached = self.0.iter().find(|pool| {
            counted += pool.available;
            counted > choose
        });
        reached.expect("a choice below the total is inside the range of a pool").index as i32
    }
}
