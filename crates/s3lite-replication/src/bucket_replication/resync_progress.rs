use crate::*;
use crate::bucket_replication::resync_results::ResyncResults;

/// What a run has started and has to drain: the status it ends with, the workers and their results.
pub(super) struct ResyncProgress {
    pub(super) status: ResyncStatusType,
    pub(super) workers: Vec<Option<tokio::sync::mpsc::Sender<ReplicateObjectInfo>>>,
    pub(super) handles: Vec<tokio::task::JoinHandle<()>>,
    pub(super) results: Option<ResyncResults>,
}
