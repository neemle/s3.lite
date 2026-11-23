use crate::prelude::*;
use crate::bucket_replication::replication_worker_operation::ReplicationWorkerOperation;

/// Receiver of one worker queue, shared between the restarts of a supervised worker.
pub type ReplWorkerRx = Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<Box<dyn ReplicationWorkerOperation>>>>;
