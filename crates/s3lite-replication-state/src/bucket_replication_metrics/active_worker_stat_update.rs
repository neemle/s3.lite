use crate::*;
use s3lite_types::reloc::replication::ActiveWorkerStat;

/// `update` reads the replication pool (a global), so it is an extension of `ActiveWorkerStat`, which lives in
/// `s3lite-types`; the pure part is `ActiveWorkerStat::update_from`.
pub trait ActiveWorkerStatUpdate {
    /// update curr and max workers;
    fn update(&mut self, replication: &ReplState);
}

impl ActiveWorkerStatUpdate for ActiveWorkerStat {
    fn update(&mut self, replication: &ReplState) {
        let curr = replication.replication_pool.get_non_blocking().map_or(0, |pool| pool.active_workers() as i32);
        self.update_from(curr);
    }
}
