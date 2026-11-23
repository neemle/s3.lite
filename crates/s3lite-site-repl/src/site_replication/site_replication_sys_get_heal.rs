use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use s3lite_iam::IamStoreSlots;
use crate::{
    BUCKET_TARGETS_FILE, BucketOptions, ERR_SR_NOT_ENABLED, ERR_SR_PEER_NOT_FOUND,
    GLOBAL_CONTEXT, IamReplicationItem, ObjectLayer, RESYNC_CANCELED, RESYNC_FAILED,
    RESYNC_PENDING, RESYNC_STARTED, ReplState, ReplicationItemBuilder, SrPeerInfo, SrState,
    admin_types, deletion_replication_items, save_site_resync_metadata, utc_now,
};
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use futures::FutureExt;
use s3lite_time::Timestamp;
use crate::site_replication::SiteReplicationSys;
use std::sync::atomic::Ordering;
use crate::site_replication::equal_site::{add_peer_metrics, check_cancellable, new_site_resync_status};
use crate::site_replication::constants::{ERR_SR_RESYNC_STARTED, ERR_SR_RESYNC_TO_SELF};
use crate::site_replication::site_resync_run::SiteResyncRun;
use crate::site_replication::peer_replay::PeerReplay;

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
    pub(super) fn check_resync_peer(&self, state: &SrState, peer: &admin_types::PeerInfo) -> Result<()> {
        if peer.deployment_id == self.deployment_id() {
            return Err(ERR_SR_RESYNC_TO_SELF.clone().into());
        }
        if !state.peers.contains_key(&peer.deployment_id) {
            return Err(ERR_SR_PEER_NOT_FOUND.clone().into());
        }
        Ok(())
    }

/// Sets the target of a bucket and stores the bucket targets in the bucket metadata.
    pub(super) async fn save_bucket_target(&self, replication: &ReplState, bucket: &str, target: &admin_types::BucketTarget) -> Result<()> {
        replication.bucket_target_sys.set_target(&GLOBAL_CONTEXT, bucket, target, true).await?;
        let targets = replication.bucket_target_sys.list_bucket_targets(&GLOBAL_CONTEXT, bucket)?;
        let targets_json = serde_json::to_vec(&targets)?;
        self.deps().bucket_metadata_sys().update(&GLOBAL_CONTEXT, bucket, BUCKET_TARGETS_FILE, targets_json).await?;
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
        replication.replication_pool.get_value().await.unwrap().cancel_resync_id(&status.resync_id).await;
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
    pub(super) async fn clear_reset_ids(&self, replication: &ReplState, resync_id: &str) -> Vec<admin_types::ResyncBucketStatus> {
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

impl SiteReplicationSys {
pub fn get_depl_id_for_endpoint(&self, endpoint: &str) -> Result<String> {
        if endpoint.is_empty() {
            return Err(anyhow!("no deployment id found for endpoint {endpoint}"));
        }
        let _read_guard = self.r_lock();
        if !*self.enabled.read() {
            return Err(ERR_SR_NOT_ENABLED.clone().into());
        }
        self.state
            .read()
            .peers
            .values()
            .find(|peer| endpoint == peer.endpoint)
            .map(|peer| peer.deployment_id.clone())
            .ok_or_else(|| anyhow!("no deployment id found for endpoint {endpoint}"))
    }

pub async fn get_site_metrics(&self) -> Result<admin_types::SRMetricsSummary> {
        if !self.is_enabled() {
            return Err(ERR_SR_NOT_ENABLED.clone().into());
        }
        let peer_metrics = self.deps().notification_sys().get_cluster_site_metrics(&GLOBAL_CONTEXT).await;
        let mut summary = admin_types::SRMetricsSummary::default();
        summary.metrics = crate::admin_types::gomap::GoMap::make();

        for peer in peer_metrics.iter() {
            add_peer_metrics(&mut summary, peer);
        }
        summary.uptime = utc_now().timestamp() - chrono::DateTime::<chrono::Utc>::from(*self.deps().app.life.boot_time).timestamp();
        Ok(summary)
    }
}

impl SiteReplicationSys {
pub async fn replication_item(&self, ctx: &Ctx, item: admin_types::SRIAMItem) -> (IamReplicationItem, Result<()>) {
        let store = self.deps().iam.store();
        ReplicationItemBuilder::new(ctx, store, &item).build().await
    }
}

impl SiteReplicationSys {
pub async fn heal_iam_deletions(&self, ctx: &Ctx) -> Result<()> {
        let started = Timestamp::now();
        // TODO(port): Go uses a deferred closure to record metrics on every return; emulated by running body in an inner async block
        let outcome = self.heal_iam_deletions_inner(ctx).await;
        self.iam_revision_metrics.heal_duration_millis.store(started.elapsed().as_millis() as i64, Ordering::SeqCst);
        if outcome.is_err() {
            self.iam_revision_metrics.heal_failures.fetch_add(1, Ordering::SeqCst);
        } else {
            self.iam_revision_metrics.heal_last_success.store(Timestamp::now().unix(), Ordering::SeqCst);
        }
        outcome
    }

pub async fn heal_iam_deletions_inner(&self, _ctx: &Ctx) -> Result<()> {
        let deps = self.deps();
        let _heal_guard = self.iam_heal_mu.lock().await;
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }
        let snapshot = deps.iam.store().revision_index().snapshot();
        let items = deletion_replication_items(deps.iam, &snapshot);
        if items.is_empty() {
            return Ok(());
        }
        self.iam_revision_progress.lock().retain(|peer_id, _| state.peers.contains_key(peer_id));
        let site = self;
        let state_ref = &state;
        let items_ref = &items;
        let snapshot_ref = &snapshot;
        let converged = state.conc_do(deps.repl, None, Box::new(move |peer_id: String, _peer: admin_types::PeerInfo| async move {
            let client = state_ref.get_site_client(deps, &peer_id)?;
            PeerReplay { site, peer_id: &peer_id, client, items: items_ref, known_revisions: snapshot_ref }.run().await
        }.boxed()), "IAM revision convergence").await;
        converged
    }
}
