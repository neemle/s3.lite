use s3lite_service_core::cmd::BUCKET_TARGETS_FILE;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::cmd::BucketOptions;
use crate::ERR_SR_NOT_ENABLED;
use crate::ERR_SR_NO_RESYNC;
use crate::ERR_SR_PEER_NOT_FOUND;
use crate::ERR_SR_RESYNC_CANCELED;
use crate::ERR_SR_RESYNC_STARTED;
use crate::ERR_SR_RESYNC_TO_SELF;
use s3lite_service_core::cmd::NO_RESYNC;
use s3lite_service_core::cmd::RESYNC_CANCELED;
use s3lite_service_core::cmd::RESYNC_COMPLETED;
use s3lite_service_core::cmd::RESYNC_FAILED;
use s3lite_service_core::cmd::RESYNC_PENDING;
use s3lite_service_core::cmd::RESYNC_STARTED;
use anyhow::Result;
use s3lite_service_core::cmd::ResyncOpts;
use crate::SITE_RESYNC_PREFIX;
use crate::SiteReplicationSys;
use crate::SiteResyncStatus;
use crate::SrPeerInfo;
use crate::SrState;
use anyhow::anyhow;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_service_core::cmd::read_config;
use s3lite_service_core::cmd::save_config;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use s3lite_admin_types as admin_types;

/// One start of the resync of the buckets to a peer; `status` is the new status of the site resync.
struct SiteResyncRun<'run> {
    site: &'run SiteReplicationSys,
    replication: &'run ReplState,
    obj_api: &'run Arc<dyn ObjectLayer>,
    peer: &'run admin_types::PeerInfo,
    status: &'run SiteResyncStatus,
}

impl SiteResyncRun<'_> {
    /// Starts the resync of every bucket; the status lists the buckets that failed to start.
    async fn start_all(&self, buckets: &[BucketInfo]) -> Result<admin_types::SRResyncOpStatus> {
        self.replication.site_resync_metrics.update_state(self.status)?;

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
        if let Err(error) = self.site.deps().buckets.bucket_metadata_sys.get_replication_config(&GLOBAL_CONTEXT, bucket).await {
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
        self.replication.replication_pool.get_value().await.unwrap().resyncer.start(&GLOBAL_CONTEXT, self.obj_api.clone(), resync_options).await.map_err(failure)
    }
}

impl SiteReplicationSys {
    /// getPeerForUpload returns the site replication peer handling this upload. Defaults to local cluster otherwise
    pub async fn get_peer_for_upload(&self, deployment_id: &str) -> (SrPeerInfo, bool) {
        let cluster_info = self.get_cluster_info().await.unwrap_or_default();
        if !cluster_info.enabled {
            return (SrPeerInfo::default(), true);
        }
        match cluster_info.sites.iter().find(|site| site.deployment_id == deployment_id) {
            Some(site) => (SrPeerInfo { peer_info: site.clone(), endpoint_url: url::Url::parse(&site.endpoint).ok() }, site.deployment_id == self.deployment_id()),
            None => (SrPeerInfo::default(), true),
        }
    }

    /// Checks that a resync request names another peer of the setup.
    fn check_resync_peer(&self, state: &SrState, peer: &admin_types::PeerInfo) -> Result<()> {
        if peer.deployment_id == self.deployment_id() {
            return Err(ERR_SR_RESYNC_TO_SELF.clone().into());
        }
        if !state.peers.contains_key(&peer.deployment_id) {
            return Err(ERR_SR_PEER_NOT_FOUND.clone().into());
        }
        Ok(())
    }

    /// Sets the target of a bucket and stores the bucket targets in the bucket metadata.
    async fn save_bucket_target(&self, replication: &ReplState, bucket: &str, target: &admin_types::BucketTarget) -> Result<()> {
        replication.bucket_target_sys.set_target(&GLOBAL_CONTEXT, bucket, target, true).await?;
        let targets = replication.bucket_target_sys.list_bucket_targets(&GLOBAL_CONTEXT, bucket)?;
        let targets_json = serde_json::to_vec(&targets)?;
        self.deps().buckets.bucket_metadata_sys.update(&GLOBAL_CONTEXT, bucket, BUCKET_TARGETS_FILE, targets_json).await?;
        Ok(())
    }

    /// startResync initiates resync of data to peerSite specified. The overall site resync status
    /// is maintained in .minio.sys/buckets/site-replication/resync/<deployment-id.meta>, while collecting
    /// individual bucket resync status in .minio.sys/buckets/<bucket-name>/replication/resync.bin
    pub async fn start_resync(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, peer: admin_types::PeerInfo) -> Result<admin_types::SRResyncOpStatus> {
        let _resync_guard = self.resync_mu.lock();
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Err(ERR_SR_NOT_ENABLED.clone().into());
        }
        // (objAPI == nil check: not applicable, objAPI is a non-null reference)
        self.check_resync_peer(&state, &peer)?;
        let current = replication.site_resync_metrics.site_status(replication, obj_api, &peer.deployment_id).await?;
        if current.status == RESYNC_STARTED {
            return Err(ERR_SR_RESYNC_STARTED.clone().into());
        }
        let buckets = obj_api.list_buckets(&GLOBAL_CONTEXT, BucketOptions::default()).await?;
        let mut status = new_site_resync_status(&peer.deployment_id, &buckets);

        let result = SiteResyncRun { site: self, replication, obj_api, peer: &peer, status: &status }.start_all(&buckets).await;
        // deferred: on error, mark the resync as failed
        if result.is_err() {
            status.status = RESYNC_FAILED;
            let _ = save_site_resync_metadata(&status, obj_api).await; // Go ignores the returned error
            let _ = replication.site_resync_metrics.update_state(&status); // Go ignores the returned error
        }
        result
    }

    /// cancelResync stops an ongoing site level resync for the peer specified.
    pub async fn cancel_resync(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, peer: admin_types::PeerInfo) -> Result<admin_types::SRResyncOpStatus> {
        let _resync_guard = self.resync_mu.lock();
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Err(ERR_SR_NOT_ENABLED.clone().into());
        }
        // (objAPI == nil check: not applicable, objAPI is a non-null reference)
        self.check_resync_peer(&state, &peer)?;
        let mut status = replication.site_resync_metrics.site_status(replication, obj_api, &peer.deployment_id).await?;
        let mut result = admin_types::SRResyncOpStatus {
            status: status.status.string(),
            op_type: "cancel".to_string(),
            resync_id: status.resync_id.clone(),
            ..Default::default()
        };
        check_cancellable(&status)?;
        result.buckets = self.clear_reset_ids(replication, &status.resync_id).await;

        // Configuration errors must not leave active or queued buckets running.
        replication.replication_pool.get_value().await.unwrap().resyncer.cancel_resync_id(&status.resync_id).await;
        status.status = RESYNC_CANCELED;
        status.last_update = utc_now();
        for bucket_status in status.bucket_statuses.values_mut() {
            if *bucket_status == RESYNC_PENDING || *bucket_status == RESYNC_STARTED {
                *bucket_status = RESYNC_CANCELED;
            }
        }
        let _ = replication.site_resync_metrics.update_state(&status); // Go ignores the returned error
        save_site_resync_metadata(&status, obj_api).await?;

        result.status = status.status.string();
        Ok(result)
    }

    /// Clears the reset id of the remote targets that were marked for a resync, to stop the replication; the buckets whose
    /// target could not be cleared.
    async fn clear_reset_ids(&self, replication: &ReplState, resync_id: &str) -> Vec<admin_types::ResyncBucketStatus> {
        let targets = replication.bucket_target_sys.list_targets(&GLOBAL_CONTEXT, "", admin_types::REPLICATION_SERVICE.as_ref());
        let mut failures = Vec::new();
        for target in targets.iter().filter(|target| target.reset_id == resync_id) {
            // get target with credentials
            let mut target_with_credentials = replication.bucket_target_sys.get_remote_bucket_target_by_arn(&GLOBAL_CONTEXT, &target.source_bucket, &target.arn);
            target_with_credentials.reset_id = String::new();
            if let Err(error) = self.save_bucket_target(replication, &target.source_bucket, &target_with_credentials).await {
                failures.push(admin_types::ResyncBucketStatus { err_detail: error.to_string(), bucket: target.source_bucket.clone(), ..Default::default() });
            }
        }
        failures
    }
}

/// Checks that the resync of the status is running and so can be canceled.
fn check_cancellable(status: &SiteResyncStatus) -> Result<()> {
    if status.status == RESYNC_CANCELED {
        return Err(ERR_SR_RESYNC_CANCELED.clone().into());
    }
    if status.status == RESYNC_COMPLETED || status.status == NO_RESYNC {
        return Err(ERR_SR_NO_RESYNC.clone().into());
    }
    Ok(())
}

pub const SITE_RESYNC_META_FORMAT: u16 = 1;
pub const SITE_RESYNC_META_VERSION_V1: u16 = 1;
pub const SITE_RESYNC_META_VERSION: u16 = SITE_RESYNC_META_VERSION_V1;
pub const SITE_RESYNC_SAVE_INTERVAL: Duration = Duration::from_secs(10);

pub fn new_site_resync_status(deployment_id: &str, buckets: &[BucketInfo]) -> SiteResyncStatus {
    let now = utc_now();
    let mut status = SiteResyncStatus {
        version: SITE_RESYNC_META_VERSION as _,
        status: RESYNC_STARTED,
        depl_id: deployment_id.to_string(),
        tot_buckets: buckets.len() as _,
        bucket_statuses: HashMap::new(),
        ..Default::default()
    };
    for bucket_info in buckets.iter() {
        status.bucket_statuses.insert(bucket_info.name.clone(), RESYNC_PENDING);
    }
    status.resync_id = must_get_uuid();
    status.start_time = now;
    status.last_update = now;
    status
}

/// load site resync metadata from disk
pub async fn load_site_resync_metadata(obj_api: &Arc<dyn ObjectLayer>, deployment_id: &str) -> Result<SiteResyncStatus> {
    let mut status = SiteResyncStatus::default();
    let data = read_config(&GLOBAL_CONTEXT, obj_api, &get_sr_resync_file_path(deployment_id)).await?;
    if data.is_empty() {
        // Seems to be empty.
        return Ok(status);
    }
    if data.len() <= 4 {
        return Err(anyhow!("site resync: no data"));
    }
    // Read resync meta header
    let format = u16::from_le_bytes([data[0], data[1]]);
    if format != SITE_RESYNC_META_FORMAT {
        return Err(anyhow!("resyncMeta: unknown format: {format}"));
    }
    let version = u16::from_le_bytes([data[2], data[3]]);
    if version != SITE_RESYNC_META_VERSION {
        return Err(anyhow!("resyncMeta: unknown version: {version}"));
    }
    // OK, parse data.
    status.unmarshal_msg(&data[4..])?;

    if status.version as u16 != SITE_RESYNC_META_VERSION_V1 {
        return Err(anyhow!("unexpected resync meta version: {}", status.version));
    }
    Ok(status)
}

/// save resync status of peer to resync/depl-id.meta
pub async fn save_site_resync_metadata(status: &SiteResyncStatus, object_api: &Arc<dyn ObjectLayer>) -> Result<()> {
    // (objectAPI == nil check: not applicable, objectAPI is a non-null reference)
    let mut data: Vec<u8> = vec![0u8; 4];

    // Initialize the resync meta header.
    data[0..2].copy_from_slice(&SITE_RESYNC_META_FORMAT.to_le_bytes());
    data[2..4].copy_from_slice(&SITE_RESYNC_META_VERSION.to_le_bytes());

    data = status.marshal_msg(data)?;
    save_config(&GLOBAL_CONTEXT, object_api, &get_sr_resync_file_path(&status.depl_id), &data).await
}

pub fn get_sr_resync_file_path(deployment_id: &str) -> String {
    path_join(&[SITE_RESYNC_PREFIX, &format!("{deployment_id}.meta")])
}
