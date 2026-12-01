use crate::cmd::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use crate::admin_types;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::cmd::site_replication_types::constants::{ERR_SR_NOT_ENABLED, ERR_SR_NO_RESYNC, SITE_RESYNC_SAVE_INTERVAL};
use crate::cmd::site_replication_types::bucket_sr::{cancel_unfinished_buckets, load_site_resync_metadata, save_site_resync_metadata, save_status_to_disk, site_resync_status};
use crate::cmd::site_replication_types::site_resync_metrics_state::{PendingSave, SiteResyncMetricsState};
use crate::cmd::site_replication_types::resync_state::ResyncState;
use crate::cmd::site_replication_types::site_resync_status::SiteResyncStatus;
use tokio::sync::oneshot::{self, error::TryRecvError};

//msgp:ignore siteResyncMetrics
pub struct SiteResyncMetrics {
    pub rw_mutex: PLRwLock<SiteResyncMetricsState>,
    /// The replication context whose site replication system decides whether resync state is kept.
    pub repl: &'static ReplState,
    /// The infrastructure slots (the object layer the status is loaded from and saved to).
    pub infra: &'static InfraState,
}

impl SiteResyncMetrics {
    // init site resync metrics
    pub async fn init(&self, ctx: &Ctx) {
        // Run the site resync metrics load in a loop
        loop {
            if self.load(self.infra.object_layer()).await.is_ok() {
                ctx.cancelled().await;
                return;
            }
            let duration = std::cmp::max(Duration::from_secs_f64(rand::random::<f64>() * 10.0),
                // Make sure to sleep at least a second to avoid high CPU ticks.
                Duration::from_secs(1));
            tokio::select! {
                () = ctx.cancelled() => return,
                () = tokio::time::sleep(duration) => {}
            }
        }
    }

    // load resync metrics saved on disk into memory
    pub async fn load(&self, obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        let Some(obj_api) = obj_api else { return Err(anyhow::Error::new(PeerError::ServerNotInitialized)) };
        let info = self.repl.site_replication_sys.get_cluster_info().await?;
        if !info.enabled {
            return Ok(());
        }
        self.restore_peers(&info.sites, &self.repl.site_replication_sys.deployment_id(), |deployment_id| {
            let obj_api = &obj_api;
            async move { load_site_resync_metadata(obj_api, &deployment_id).await }
        }).await
    }

    async fn restore_peers<Read>(
        &self,
        sites: &[admin_types::PeerInfo],
        local_deployment: &str,
        mut read: impl FnMut(String) -> Read + Send,
    ) -> Result<()>
    where
        Read: std::future::Future<Output = Result<SiteResyncStatus>> + Send,
    {
        for peer in sites.iter().filter(|peer| peer.deployment_id != local_deployment) {
            let status = match read(peer.deployment_id.clone()).await {
                Ok(status) => status,
                Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => continue,
                Err(error) => return Err(error),
            };
            let mut state = self.rw_mutex.write();
            if !state.peer_resync_map.contains_key(&peer.deployment_id) {
                state.peer_resync_map.insert(peer.deployment_id.clone(), ResyncState { resync_id: status.resync_id.clone(), last_saved: Timestamp::default() });
                state.resync_status.insert(status.resync_id.clone(), status);
            }
        }
        Ok(())
    }

    pub fn report(&self, deployment_id: &str) -> Option<admin_types::SiteResyncMetrics> {
        let state = self.rw_mutex.read();
        let resync_state = state.peer_resync_map.get(deployment_id)?;
        let status = state.resync_status.get(&resync_state.resync_id)?;
        let mut metrics = admin_types::SiteResyncMetrics {
            collected_at: status.last_update,
            start_time: status.start_time,
            last_update: status.last_update,
            resync_status: status.status.string(),
            resync_id: resync_state.resync_id.clone(),
            depl_id: status.depl_id.clone(),
            replicated_size: status.replicated_size,
            replicated_count: status.replicated_count,
            failed_size: status.failed_size,
            failed_count: status.failed_count,
            bucket: status.bucket.clone(),
            object: status.object.clone(),
            num_buckets: status.tot_buckets as i64,
            ..Default::default()
        };
        metrics.failed_buckets.extend(status.bucket_statuses.iter().filter(|(_, bucket_status)| **bucket_status == RESYNC_FAILED).map(|(bucket, _)| bucket.clone()));
        Some(metrics)
    }

    // save in-memory stats to disk
    pub async fn save(&self, ctx: &Ctx) {
        let mut save_timer = Box::pin(tokio::time::sleep(SITE_RESYNC_SAVE_INTERVAL));
        loop {
            tokio::select! {
                _ = &mut save_timer => {
                    if self.repl.site_replication_sys.is_enabled() {
                        // Start the saves under the state lock and release it before awaiting disk I/O.
                        for handle in self.start_pending_saves() {
                            let _ = handle.await;
                        }
                    }
                    save_timer.as_mut().reset(tokio::time::Instant::now() + SITE_RESYNC_SAVE_INTERVAL);
                }
                _ = ctx.cancelled() => {
                    return;
                }
            }
        }
    }

    /// Starts saving the status of every peer whose status changed since it was saved last.
    pub fn start_pending_saves(&self) -> Vec<tokio::task::JoinHandle<()>> {
        self.start_pending_saves_with(|status| save_status_to_disk(self.infra, status))
    }

    fn start_pending_saves_with<Save>(
        &self,
        save: impl Fn(SiteResyncStatus) -> Save,
    ) -> Vec<tokio::task::JoinHandle<()>>
    where
        Save: std::future::Future<Output = Result<()>> + Send + 'static,
    {
        let mut handles = Vec::new();
        let mut state = self.rw_mutex.write();
        let SiteResyncMetricsState { resync_status, peer_resync_map, pending_saves } = &mut *state;
        for (deployment_id, resync_state) in peer_resync_map {
            if let Some(pending) = pending_saves.get_mut(deployment_id) {
                match pending.completion.try_recv() {
                    Ok(()) => {
                        if pending.resync_id == resync_state.resync_id {
                            resync_state.last_saved = pending.saved_update;
                        }
                    }
                    Err(TryRecvError::Empty) => continue,
                    Err(TryRecvError::Closed) => {} // A failed or interrupted write remains eligible.
                }
                pending_saves.remove(deployment_id);
            }
            let Some(status) = resync_status.get(&resync_state.resync_id) else { continue };
            if !(status.status.is_valid() && status.last_update > resync_state.last_saved) {
                continue;
            }
            let (saved, completion) = oneshot::channel();
            pending_saves.insert(
                deployment_id.clone(),
                PendingSave { resync_id: resync_state.resync_id.clone(), saved_update: status.last_update, completion },
            );
            let write = save(status.clone());
            handles.push(tokio::spawn(async move {
                if write.await.is_ok() {
                    let _ = saved.send(());
                }
            }));
        }
        handles
    }

    // update overall site resync state
    pub fn update_state(&self, status: &SiteResyncStatus) -> Result<()> {
        if !self.repl.site_replication_sys.is_enabled() {
            return Ok(());
        }
        let mut state = self.rw_mutex.write(); // defer sm.Unlock()
        match status.status {
            RESYNC_STARTED => {
                state.peer_resync_map.insert(status.depl_id.clone(), ResyncState { resync_id: status.resync_id.clone(), last_saved: Timestamp::default() });
                state.resync_status.insert(status.resync_id.clone(), status.clone());
                Ok(())
            }
            RESYNC_COMPLETED | RESYNC_CANCELED | RESYNC_FAILED => Self::record_finished(&mut state, status, |status| {
                // This method keeps the synchronous status update used by callers.
                let obj_api = self.infra.object_layer().ok_or(PeerError::ServerNotInitialized)?;
                s3lite_rt::block_on(save_site_resync_metadata(status, &obj_api))
            }),
            _ => Ok(()),
        }
    }

    /// Records a resync that ended: an already known status gets the end, an unknown one is added and saved.
    fn record_finished(state: &mut SiteResyncMetricsState, status: &SiteResyncStatus, save: impl FnOnce(&SiteResyncStatus) -> Result<()>) -> Result<()> {
        if let Some(known) = state.resync_status.get_mut(&status.resync_id) {
            known.last_update = status.last_update;
            known.status = status.status;
            if status.status == RESYNC_CANCELED {
                cancel_unfinished_buckets(known);
            }
            return Ok(());
        }
        state.resync_status.insert(status.resync_id.clone(), status.clone());
        let saved = save(status);
        // A cancellation can read the snapshot from disk before the startup loader publishes it.
        // Register the finished resync so that the loader keeps this newer in-memory state.
        state.peer_resync_map.entry(status.depl_id.clone()).or_insert_with(|| ResyncState {
            resync_id: status.resync_id.clone(),
            last_saved: saved.as_ref().map(|_| status.last_update).unwrap_or_default(),
        });
        saved
    }

    // increment SyncedBuckets count
    pub fn inc_bucket(&self, replication: &ReplState, options: &ResyncOpts, bucket_status: ResyncStatusType) {
        if !replication.site_replication_sys.is_enabled() {
            return;
        }
        let mut state = self.rw_mutex.write(); // defer sm.Unlock()
        let Some(status) = state.resync_status.get_mut(&options.resync_id) else { return };
        if status.bucket_statuses.get(&options.bucket) == Some(&RESYNC_CANCELED) {
            return;
        }
        match bucket_status {
            RESYNC_CANCELED => {
                status.bucket_statuses.insert(options.bucket.clone(), RESYNC_CANCELED);
                status.status = RESYNC_CANCELED;
                status.last_update = utc_now();
            }
            RESYNC_COMPLETED | RESYNC_FAILED => {
                status.bucket_statuses.insert(options.bucket.clone(), bucket_status);
                status.status = site_resync_status(status.status, &status.bucket_statuses);
                status.last_update = utc_now();
            }
            _ => {}
        }
    }

    // remove deleted bucket from active resync tracking
    pub fn delete_bucket(&self, replication: &ReplState, bucket: &str) {
        if !replication.site_replication_sys.is_enabled() {
            return;
        }
        self.rw_mutex.write().delete_bucket(bucket);
    }
}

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

#[cfg(test)]
#[path = "site_resync_metrics_tests.rs"]
mod site_resync_metrics_tests;

#[cfg(test)]
#[path = "site_resync_cancel_restore_tests.rs"]
mod site_resync_cancel_restore_tests;
