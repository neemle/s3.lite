use crate::*;
use std::sync::atomic::{AtomicU64, Ordering};

// github.com/rcrowley/go-metrics


// replicationMRFCounters are the live (atomically updated, Go: atomic.AddUint64) counters behind
// ReplicationMRFStats; Snapshot() returns the plain-value view.
#[derive(Default)]
pub struct ReplicationMRFCounters {
    pub last_failed_count: AtomicU64,
    pub total_dropped_count: AtomicU64,
    pub total_dropped_bytes: AtomicU64,
}

impl ReplicationMRFCounters {
    pub fn snapshot(&self) -> ReplicationMRFStats {
        ReplicationMRFStats {
            last_failed_count: self.last_failed_count.load(Ordering::SeqCst),
            total_dropped_count: self.total_dropped_count.load(Ordering::SeqCst),
            total_dropped_bytes: self.total_dropped_bytes.load(Ordering::SeqCst),
        }
    }
}
