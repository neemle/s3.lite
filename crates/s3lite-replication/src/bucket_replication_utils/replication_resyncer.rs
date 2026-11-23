use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::bucket_replication_utils::bucket_replication_resync_status::BucketReplicationResyncStatus;

pub struct ReplicationResyncer {
    /// map of bucket to their resync status
    pub status_map: parking_lot::Mutex<HashMap<String, BucketReplicationResyncStatus>>,
    pub worker_size: usize,
    pub cancel_resyncs: parking_lot::Mutex<HashMap<ResyncOpts, Ctx>>,
    pub worker_ch: tokio::sync::mpsc::Sender<()>, // chan struct{} (sender half)
    pub worker_ch_rx: Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<()>>>, // chan struct{} (shared receiver half)
    pub rw_mutex: tokio::sync::RwLock<()>,         // embedded sync.RWMutex guarding statusMap / cancelResyncs
    /// The process state the resync workers run against.
    pub app: &'static AppState,
}
