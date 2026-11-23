use crate::prelude::*;
use crate::cmd::site_replication_types::resync_state::ResyncState;
use crate::cmd::site_replication_types::site_resync_status::SiteResyncStatus;

// guarded by siteResyncMetrics.RWMutex
#[derive(Default)]
pub struct SiteResyncMetricsState {
    // resyncStatus maps resync ID to resync status for peer
    pub resync_status: HashMap<String, SiteResyncStatus>,
    // map peer deployment ID to resync ID
    pub peer_resync_map: HashMap<String, ResyncState>,
}
