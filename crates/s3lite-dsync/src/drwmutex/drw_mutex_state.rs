use tokio_util::sync::CancellationToken;

// State protected by DRWMutex.state (Go: fields writeLocks, readLocks, cancelRefresh guarded by `m sync.Mutex`).
pub(crate) struct DRWMutexState {
    pub write_locks: Vec<String>, // Array of nodes that granted a write lock
    pub read_locks: Vec<String>,  // Array of array of nodes that granted reader locks
    pub cancel_refresh: Option<CancellationToken>, // context.CancelFunc
}
