use crate::{
    BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_VERSIONING_CONFIG, GLOBAL_CONTEXT, HealSchedule, LockContext, ObjectLayer,
    ReplState, SiteReplicationSys, ValidateReplicationDestinationOptions, admin_types,
    current_httpio, merge_context, time_is_zero, wait_for_low_io, wrap_sr_err,
};
use crate::prelude::Result;
use base64::Engine;
use crate::sr_deps_ports::SrDepsPorts;
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use crate::internal::logger;
use crate::site_replication::cors_replication::log_heal_failure;
use crate::site_replication::equal_site::ilm_expiry_replication_enabled;
use crate::site_replication::constants::{REPLICATE_BUCKET_METADATA, SITE_REPLICATION_EDIT};
use crate::site_replication::sr_bucket_stats_summary::SrBucketStatsSummary;
use crate::site_replication::sr_status_info::SrStatusInfo;
use crate::site_replication::latest_peer_state::LatestPeerState;
use crate::site_replication::latest_ilm_expiry_config::LatestIlmExpiryConfig;

impl SiteReplicationSys {
pub async fn start_heal_routine(self: Arc<Self>, replication: &ReplState, ctx: tokio_util::sync::CancellationToken, obj_api: Arc<dyn ObjectLayer>) {
        while !ctx.is_cancelled() {
            let leadership: LockContext;
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                lease = async { self.deps().infra.leader_lock.lock_context_rx.lock().await.recv().await } => {
                    match lease {
                        Some(lease) => leadership = lease,
                        None => return,
                    }
                }
            }
            if leadership.context().is_cancelled() {
                continue;
            }
            let leader_ctx = merge_context(&leadership.context(), &Ctx::from(&ctx));
            let cancel = leader_ctx.clone();
            self.heal_with_leadership(replication, &leader_ctx, obj_api.clone(), HealSchedule::default()).await;
            cancel.cancel();
            // Quorum loss cancels a leadership lease, not the subsystem. Wait
            // for a new lease so revocations can still reach offline sites.
        }
    }

/// Heals the IAM system and the buckets on every tick of the schedule until the context ends.
    pub async fn heal_with_leadership(&self, replication: &ReplState, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, schedule: HealSchedule) {
        let ctx: tokio_util::sync::CancellationToken = ctx.to_token();
        let mut heal_timer = Box::pin(tokio::time::sleep(schedule.interval));
        loop {
            tokio::select! {
                _ = &mut heal_timer => {
                    self.heal_tick(replication, &obj_api, &schedule).await;
                    heal_timer.as_mut().reset(tokio::time::Instant::now() + schedule.interval);
                }
                _ = ctx.cancelled() => return,
            }
        }
    }

/// One refresh: the IAM system first, the buckets subsequently; nothing when site replication is not enabled.
    pub(super) async fn heal_tick(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, schedule: &HealSchedule) {
        if !self.is_enabled() {
            return;
        }
        let refresh_start = std::time::Instant::now();
        let _ = self.heal_iam_system(replication, obj_api).await;
        let _ = self.heal_buckets(obj_api).await;
        let took = refresh_start.elapsed();
        if took > schedule.slow_refresh {
            // Log if we took a lot of time.
            logger::info(&format!("Site replication healing refresh took {:.2}s", took.as_secs_f64()), &[]);
        }
        // wait for 200 millisecond, if we are experience lot of I/O
        wait_for_low_io(num_cpus::get() as i64, Duration::from_millis(200), &|| current_httpio(self.deps().app)).await;
    }
}

impl SiteReplicationSys {
pub async fn heal_ilm_expiry_config(&self, _obj_api: &Arc<dyn ObjectLayer>, info: &SrStatusInfo) -> Result<()> {
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }
        let latest = LatestPeerState::pick(&info.peer_states);
        let latest_peer_name = info.sites.get(&latest.deployment_id).map_or_default(|peer| peer.name.clone());

        for (deployment_id, peer_state) in info.peer_states.iter() {
            // If latest peers ILM expiry flags are equal to current peer, no need to heal; dont apply the self state to self
            if latest.has_same_ilm_expiry_flags(peer_state) || *deployment_id == self.deployment_id() {
                continue;
            }

            // Send details to other sites for healing
            let site_client = state.get_site_client(self.deps(), deployment_id).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;
            let edit_request = admin_types::SRStateEditReq { peers: latest.peers.clone(), updated_at: latest.updated_at };
            if let Err(error) = site_client.edit_state(&edit_request).await {
                let failure = anyhow!("Unable to heal site replication state for peer {} from peer {} : {}", peer_state.name, latest_peer_name, error);
                state.log_peer_failure(&peer_state.name, SITE_REPLICATION_EDIT, failure);
            }
        }
        Ok(())
    }

pub async fn heal_buckets(&self, obj_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        let replication = &self.deps().repl;
        let buckets = self.list_buckets().await?;
        let mut ilm_expiry_cfg_healed = false;
        for bucket_info in buckets.iter() {
            let bucket = bucket_info.name.clone();
            let options = admin_types::SRStatusOptions {
                entity: admin_types::SR_BUCKET_ENTITY,
                entity_value: bucket.clone(),
                show_deleted: true,
                ilm_expiry_rules: true,
                peer_state: true,
                ..Default::default()
            };
            let info = self.compute_site_replication_status(replication, obj_api, options).await?;

            let dbg = self.heal_bucket(obj_api, &bucket, &info).await;
            eprintln!("DBG heal {bucket} created={:?} deleted={:?} -> {:?} stats={:?}", bucket_info.created, bucket_info.deleted, dbg, info.bucket_stats.get(&bucket).map(|m| m.iter().map(|(k, v)| (k.clone(), v.has_bucket, v.bucket_marked_deleted)).collect::<Vec<_>>()));

            if time_is_zero(&bucket_info.deleted) || (!time_is_zero(&bucket_info.created) && bucket_info.deleted < bucket_info.created) {
                self.heal_live_bucket(obj_api, &bucket, &info, &mut ilm_expiry_cfg_healed).await;
            }
            // Notification and ILM are site specific settings.
        }
        Ok(())
    }

/// Heals a live bucket: its configurations, and (once per run) the ILM expiry configuration.
    pub(super) async fn heal_live_bucket(&self, obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo, ilm_expiry_cfg_healed: &mut bool) {
        self.heal_bucket_configs(obj_api, bucket, info).await;
        if !*ilm_expiry_cfg_healed {
            let _ = self.heal_ilm_expiry_config(obj_api, info).await;
            *ilm_expiry_cfg_healed = true;
        }
        self.heal_bucket_ilm_expiry_when_replicated(obj_api, bucket, info).await;
    }

/// Heals the configurations of a live bucket; the errors are ignored.
    pub(super) async fn heal_bucket_configs(&self, obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo) {
        let options = ValidateReplicationDestinationOptions { check_ready: true, ..Default::default() };
        let _ = self.heal_versioning_metadata(obj_api, bucket, info).await;
        let _ = self.heal_o_lock_config_metadata(obj_api, bucket, info).await;
        let _ = self.heal_sse_metadata(obj_api, bucket, info).await;
        let _ = self.heal_cors_metadata(obj_api, bucket, info).await;
        let _ = self.heal_bucket_replication_config(obj_api, bucket, info, &options).await;
        let _ = self.heal_bucket_policies(obj_api, bucket, info).await;
        let _ = self.heal_tag_metadata(obj_api, bucket, info).await;
        let _ = self.heal_bucket_quota_config(obj_api, bucket, info).await;
    }

pub(super) async fn heal_bucket_ilm_expiry_when_replicated(&self, obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo) {
        let (state, ok) = self.state_snapshot();
        if ok && ilm_expiry_replication_enabled(&state.peers) {
            let _ = self.heal_bucket_ilm_expiry(obj_api, bucket, info).await;
        }
    }
}

impl SiteReplicationSys {
pub async fn heal_bucket_ilm_expiry(&self, _obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo) -> Result<()> {
        let empty: HashMap<String, SrBucketStatsSummary> = HashMap::new();
        let bucket_stats = info.bucket_stats.get(bucket).unwrap_or(&empty);

        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }

        let latest = LatestIlmExpiryConfig::pick(bucket_stats);
        let latest_peer_name = info.sites.get(&latest.deployment_id).map_or_default(|peer| peer.name.clone());
        if let Some(config) = &latest.config {
            base64::engine::general_purpose::STANDARD.decode(config)?;
        }

        for (deployment_id, _) in bucket_stats.iter().filter(|(_, status)| !latest.is_held_by(&status.meta)) {
            if *deployment_id == self.deployment_id() {
                self.heal_local_ilm_expiry(bucket, &latest, &latest_peer_name).await;
                continue;
            }

            let site_client = state.get_site_client(self.deps(), deployment_id).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;
            let peer_name = info.sites.get(deployment_id).map_or_default(|peer| peer.name.clone());
            if let Err(error) = site_client.replicate_bucket_meta(latest.bucket_meta_item(bucket)).await {
                let failure = anyhow!("Unable to heal bucket ILM expiry data for peer {peer_name} from peer {latest_peer_name} : {error}");
                state.log_peer_failure(&peer_name, REPLICATE_BUCKET_METADATA, failure);
            }
        }
        Ok(())
    }

/// Merges and persists atomically under metadata.lock so a concurrent lifecycle transition change is not lost
    /// (issue #105). The merged blob is recomputed from the locked current document here rather than from an earlier
    /// unlocked read.
    pub(super) async fn heal_local_ilm_expiry(&self, bucket: &str, latest: &LatestIlmExpiryConfig, latest_peer_name: &str) {
        let updated = self.deps().bucket_metadata_sys().update_expiry_lc_config(&GLOBAL_CONTEXT, bucket, latest.config.as_deref(), latest.updated_at).await;
        log_heal_failure(updated.map(|_| ()), &format!("Unable to heal bucket ILM expiry data from peer site {latest_peer_name}"));
    }

pub async fn heal_tag_metadata(&self, _obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo) -> Result<()> {
        self.heal_bucket_config(&GLOBAL_CONTEXT, bucket, BUCKET_TAGGING_CONFIG, info).await
    }

pub async fn heal_bucket_policies(&self, _obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo) -> Result<()> {
        self.heal_bucket_config(&GLOBAL_CONTEXT, bucket, BUCKET_POLICY_CONFIG, info).await
    }

pub async fn heal_bucket_quota_config(&self, _obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo) -> Result<()> {
        self.heal_bucket_config(&GLOBAL_CONTEXT, bucket, BUCKET_QUOTA_CONFIG_FILE, info).await
    }

pub async fn heal_versioning_metadata(&self, _obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo) -> Result<()> {
        self.heal_bucket_config(&GLOBAL_CONTEXT, bucket, BUCKET_VERSIONING_CONFIG, info).await
    }

pub async fn heal_sse_metadata(&self, _obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo) -> Result<()> {
        self.heal_bucket_config(&GLOBAL_CONTEXT, bucket, BUCKET_SSE_CONFIG, info).await
    }
}
