use std::sync::atomic::{AtomicI64, Ordering};
use s3lite_types::reloc::replication::RunningStat;

// InQueueStats holds queue stats for replication
pub struct InQueueStats {
    pub now_bytes: AtomicI64,
    pub now_count: AtomicI64,
    pub hist_counts: RunningStat,
    pub hist_bytes: RunningStat,
}

impl InQueueStats {
    pub fn update(&self) {
        self.hist_bytes.update(self.now_bytes.load(Ordering::SeqCst) as f64);
        self.hist_counts.update(self.now_count.load(Ordering::SeqCst) as f64);
    }
}
