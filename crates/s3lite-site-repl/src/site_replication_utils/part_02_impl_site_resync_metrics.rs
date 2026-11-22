
use std::sync::Arc;
use s3lite_etcd::cmd::ConfigError;
use crate::ERR_SR_NOT_ENABLED;
use crate::ERR_SR_NO_RESYNC;
use anyhow::Result;
use crate::SiteResyncMetrics;
use crate::SiteResyncStatus;
use s3lite_service_core::cmd::TargetReplicationResyncStatus;
use crate::load_site_resync_metadata;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
impl SiteResyncMetrics {
    // update resync metrics per object
    pub fn update_metric(&self, replication: &ReplState, target_status: &TargetReplicationResyncStatus, resync_id: &str) {
        if !replication.site_replication_sys.is_enabled() {
            return;
        }
        let mut state = self.rw_mutex.write(); // defer sm.Unlock()
        let status = state.resync_status.entry(resync_id.to_string()).or_default();
        if target_status.replicated_count > 0 {
            status.replicated_count += 1;
            status.replicated_size += target_status.replicated_size;
        } else {
            status.failed_count += 1;
            status.failed_size += target_status.failed_size;
        }
        status.bucket = target_status.bucket.clone();
        status.object = target_status.object.clone();
        status.last_update = utc_now();
    }

    // Status returns current in-memory resync status for this deployment
    pub fn status(&self, deployment_id: &str) -> Result<SiteResyncStatus> {
        let state = self.rw_mutex.read(); // defer sm.RUnlock()
        state
            .peer_resync_map
            .get(deployment_id)
            .and_then(|resync_state| state.resync_status.get(&resync_state.resync_id))
            .cloned()
            .ok_or_else(|| ERR_SR_NO_RESYNC.clone().into())
    }

    // Status returns latest resync status for this deployment
    pub async fn site_status(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, deployment_id: &str) -> Result<SiteResyncStatus> {
        if !replication.site_replication_sys.is_enabled() {
            return Err(ERR_SR_NOT_ENABLED.clone().into());
        }
        // check in-memory status
        if let Ok(status) = self.status(deployment_id) {
            return Ok(status);
        }
        // check disk resync status
        match load_site_resync_metadata(obj_api, deployment_id).await {
            Err(error) if error.to_string() == ConfigError::NotFound.to_string() => Ok(SiteResyncStatus::default()),
            loaded => loaded,
        }
    }
}
