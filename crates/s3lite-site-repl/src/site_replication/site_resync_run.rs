use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    BucketInfo, GLOBAL_CONTEXT, ObjectLayer, RESYNC_FAILED, RESYNC_STARTED, ReplState,
    ResyncOpts, SiteResyncStatus, admin_types, utc_now,
};
use anyhow::anyhow;
use std::sync::Arc;
use crate::site_replication::SiteReplicationSys;

/// One start of the resync of the buckets to a peer; `status` is the new status of the site resync.
pub(super) struct SiteResyncRun<'run> {
    pub(super) site: &'run SiteReplicationSys,
    pub(super) replication: &'run ReplState,
    pub(super) obj_api: &'run Arc<dyn ObjectLayer>,
    pub(super) peer: &'run admin_types::PeerInfo,
    pub(super) status: &'run SiteResyncStatus,
}

impl SiteResyncRun<'_> {
/// Starts the resync of every bucket; the status lists the buckets that failed to start.
    pub(super) async fn start_all(&self, buckets: &[BucketInfo]) -> Result<admin_types::SRResyncOpStatus> {
        // The status of a resync that starts is `RESYNC_STARTED` (`new_site_resync_status`, the only caller's), and the update of
        // that status only records it in memory: it cannot fail.
        self.replication.site_resync_metrics.update_state(self.status).unwrap_or_default();

        let mut failures = Vec::new();
        for bucket_info in buckets.iter() {
            if let Err(failure) = self.start_bucket(&bucket_info.name).await {
                failures.push(failure);
            }
        }
        let mut result = admin_types::SRResyncOpStatus {
            status: RESYNC_STARTED.string(),
            op_type: "start".to_string(),
            resync_id: self.status.resync_id.clone(),
            buckets: failures,
            ..Default::default()
        };
        if !result.buckets.is_empty() {
            result.err_detail = "partial failure in starting site resync".to_string();
        }
        if !buckets.is_empty() && result.buckets.len() == buckets.len() {
            // TODO(port): Go also returns res alongside this error
            return Err(anyhow!("all buckets resync failed"));
        }
        Ok(result)
    }

async fn start_bucket(&self, bucket: &str) -> std::result::Result<(), admin_types::ResyncBucketStatus> {
        let failure = |error: anyhow::Error| admin_types::ResyncBucketStatus { err_detail: error.to_string(), bucket: bucket.to_string(), ..Default::default() };
        if let Err(error) = self.site.deps().bucket_metadata_sys().get_replication_config(&GLOBAL_CONTEXT, bucket).await {
            return Err(admin_types::ResyncBucketStatus { status: RESYNC_FAILED.string(), ..failure(error) });
        }
        // mark remote target for this deployment with the new reset id
        let target_arn = self.replication.bucket_target_sys.get_remote_arn_for_peer(bucket, self.peer);
        if target_arn.is_empty() {
            return Err(admin_types::ResyncBucketStatus {
                err_detail: format!("no valid remote target found for this peer {} ({})", self.peer.name, self.peer.deployment_id),
                bucket: bucket.to_string(),
                ..Default::default()
            });
        }
        let mut target = self.replication.bucket_target_sys.get_remote_bucket_target_by_arn(&GLOBAL_CONTEXT, bucket, &target_arn);
        target.reset_before_date = utc_now();
        target.reset_id = self.status.resync_id.clone();
        self.site.save_bucket_target(self.replication, bucket, &target).await.map_err(failure)?;
        let resync_options = ResyncOpts { bucket: bucket.to_string(), arn: target_arn, resync_id: self.status.resync_id.clone(), ..Default::default() };
        self.replication.replication_pool.get_value().await.unwrap().start_resync(&GLOBAL_CONTEXT, self.obj_api.clone(), resync_options).await.map_err(failure)
    }
}
