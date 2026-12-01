use crate::prelude::*;
use crate::cmd::{RESYNC_COMPLETED, RESYNC_FAILED};
use crate::cmd::site_replication_types::resync_state::ResyncState;
use crate::cmd::site_replication_types::site_resync_status::SiteResyncStatus;
use s3lite_time::Timestamp;
use tokio::sync::oneshot;

// guarded by siteResyncMetrics.RWMutex
#[derive(Default)]
pub struct SiteResyncMetricsState {
    // resyncStatus maps resync ID to resync status for peer
    pub resync_status: HashMap<String, SiteResyncStatus>,
    // map peer deployment ID to resync ID
    pub peer_resync_map: HashMap<String, ResyncState>,
    pub(super) pending_saves: HashMap<String, PendingSave>,
}

pub(super) struct PendingSave {
    pub(super) resync_id: String,
    pub(super) saved_update: Timestamp,
    pub(super) completion: oneshot::Receiver<()>,
}

impl SiteResyncMetricsState {
    pub(super) fn delete_bucket(&mut self, bucket: &str) {
        for peer in self.peer_resync_map.values() {
            let Some(status) = self.resync_status.get_mut(&peer.resync_id) else { continue };
            if matches!(status.status, RESYNC_COMPLETED | RESYNC_FAILED) {
                continue;
            }
            status.bucket_statuses.remove(bucket);
        }
    }
}
