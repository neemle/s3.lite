use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    BUCKET_META_PREFIX, BucketReplicationConfigNotFound, DELETED_BUCKETS_PREFIX,
    GLOBAL_CONTEXT, NO_ERROR, NO_OP, OBJECT_LOCK_CONFIG, ObjectLayer, PURGE,
    ReplState, SrState, ValidateReplicationDestinationOptions, admin_types, repl_log_once_if,
    validate_replication_destination, wrap_sr_err,
};
use anyhow::anyhow;
use crate::internal::bucket::replication as sreplication;
use std::collections::HashMap;
use std::sync::Arc;
use crate::s3_client::pkg::replication;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::cors_replication::{cors_replication_state_from_info, equal_cors_replication_states, log_heal_failure};
use crate::site_replication::equal_site::latest_cors_config;
use crate::site_replication::constants::{CONFIGURE_REPLICATION, REPLICATE_BUCKET_METADATA};
use crate::site_replication::sr_bucket_stats_summary::SrBucketStatsSummary;
use crate::site_replication::sr_status_info::SrStatusInfo;
use crate::site_replication::bucket_presence::BucketPresence;
use crate::site_replication::bucket_heal::BucketHeal;

impl SiteReplicationSys {
pub async fn heal_cors_metadata(&self, _obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo) -> Result<()> {
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }

        let empty: HashMap<String, SrBucketStatsSummary> = HashMap::new();
        let bucket_stats = info.bucket_stats.get(bucket).unwrap_or(&empty);
        let (latest_id, latest_state, ok) = latest_cors_config(bucket_stats);
        if !ok {
            return Ok(());
        }

        let latest_peer_name = info.sites.get(&latest_id).map_or_default(|peer| peer.name.clone());
        let latest_cors_config = latest_state.encoded_payload();
        let held = |status: &SrBucketStatsSummary| cors_replication_state_from_info(&status.meta.sr_bucket_info).is_ok_and(|current_state| equal_cors_replication_states(&latest_state, &current_state));

        for (deployment_id, _) in bucket_stats.iter().filter(|(_, status)| !held(status)) {
            if *deployment_id == self.deployment_id() {
                let healed = self.peer_bucket_cors_config_handler(bucket, latest_cors_config.clone(), latest_state.updated_at).await;
                log_heal_failure(healed, &format!("Unable to heal CORS metadata from peer site {latest_peer_name}"));
                continue;
            }

            let site_client = state.get_site_client(self.deps(), deployment_id).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;
            let peer_name = info.sites.get(deployment_id).map_or_default(|peer| peer.name.clone());
            let item = admin_types::SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG.to_string(), bucket: bucket.to_string(), cors: latest_cors_config.clone(), updated_at: latest_state.updated_at, ..Default::default() };
            if let Err(error) = site_client.replicate_bucket_meta(item).await {
                let failure = anyhow!("Unable to heal CORS config metadata for peer {peer_name} from peer {latest_peer_name} : {error}");
                state.log_peer_failure(&peer_name, REPLICATE_BUCKET_METADATA, failure);
            }
        }
        Ok(())
    }

pub async fn heal_o_lock_config_metadata(&self, _obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo) -> Result<()> {
        self.heal_bucket_config(&GLOBAL_CONTEXT, bucket, OBJECT_LOCK_CONFIG, info).await
    }

pub async fn purge_deleted_bucket(&self, obj_api: &Arc<dyn ObjectLayer>, bucket: &str) {
        let Some(server_pools) = self.deps().app.infra.pools.clone() else { return };
        let deleted_path = path_join(&[obj_api.sys_dirs().meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, bucket]);
        server_pools.delete_bucket_on_peers(&deleted_path).await;
    }

/// healBucket creates the bucket where it is missing and purges what is left of a deleted one. It deletes no bucket:
    /// what the sites report of each other does not say which bucket a delete meant.
    pub async fn heal_bucket(&self, obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo) -> Result<()> {
        let empty: HashMap<String, SrBucketStatsSummary> = HashMap::new();
        let bucket_stats = info.bucket_stats.get(bucket).unwrap_or(&empty);
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }
        let presence = BucketPresence::survey(bucket_stats);
        // A bucket this site deleted and could not tell every peer of: told again, from its own record. A peer that
        // refuses or cannot be reached keeps the delete owed and does not stop the rest of the healing of the bucket.
        let owed = self.retry_owed_delete(bucket, bucket_stats).await;
        let latest_meta = bucket_stats.get(&presence.latest_id).map_or_default(|summary| summary.meta.clone());
        if presence.latest_id != self.deployment_id() {
            return owed;
        }
        let site_count = state.peers.len();
        let delete_op = if presence.last_update == latest_meta.deleted_at { presence.delete_op(site_count) } else { NO_OP };
        let is_make_bucket = presence.last_update != latest_meta.deleted_at && !presence.missing_bucket.is_empty();
        let heal = BucketHeal { site: self, state, info, bucket, presence, latest_meta };
        let healed = if is_make_bucket {
            heal.create_missing().await
        } else if delete_op == PURGE && owed.is_ok() {
            // What is left of the deleted bucket stays while a peer has still to hear of the delete.
            heal.purge_deleted(obj_api).await
        } else {
            Ok(())
        };
        healed.and(owed)
    }

    async fn retry_owed_delete(&self, bucket: &str, bucket_stats: &HashMap<String, SrBucketStatsSummary>) -> Result<()> {
        let local = bucket_stats.get(&self.deployment_id());
        if local.is_some_and(|summary| summary.bucket_marked_deleted || !summary.has_bucket) {
            return self.delete_bucket_hook(bucket, false).await;
        }
        Ok(())
    }

pub async fn heal_bucket_replication_config(&self, _obj_api: &Arc<dyn ObjectLayer>, bucket: &str, info: &SrStatusInfo, options: &ValidateReplicationDestinationOptions) -> Result<()> {
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }
        let empty: HashMap<String, SrBucketStatsSummary> = HashMap::new();
        let bucket_stats = info.bucket_stats.get(bucket).unwrap_or(&empty);

        if self.replication_config_mismatch(&state, bucket, bucket_stats, options).await? {
            let configured = self.peer_bucket_configure_repl_handler(&self.deps().repl, bucket).await;
            if let Err(error) = state.annotate_err(CONFIGURE_REPLICATION, configured) {
                repl_log_once_if(&GLOBAL_CONTEXT, error, "heal-bucket-relication-config", &[]);
            }
        }
        Ok(())
    }

/// Whether the replication configuration of the bucket must be configured again: the sites disagree, the bucket has
    /// none, a rule points to a stale target ARN or endpoint, or the remote targets do not validate.
    pub(super) async fn replication_config_mismatch(&self, state: &SrState, bucket: &str, bucket_stats: &HashMap<String, SrBucketStatsSummary>, options: &ValidateReplicationDestinationOptions) -> Result<bool> {
        let sites_disagree = bucket_stats.values().any(|summary| summary.replication_cfg_mismatch);
        let config = match self.deps().bucket_metadata_sys().get_replication_config(&GLOBAL_CONTEXT, bucket).await {
            Ok((config, _)) => (*config).clone(),
            Err(error) if s3lite_errkit::find::<_, BucketReplicationConfigNotFound>(&error).is_some() => return Ok(true),
            Err(error) => return Err(error),
        };
        if sites_disagree || self.has_stale_replication_rule(state, bucket, &config) {
            return Ok(true);
        }
        // validate remote targets on current cluster for this bucket
        let (_, api_err) = validate_replication_destination(self.deps().app, &GLOBAL_CONTEXT, bucket, &config, Some(options)).await;
        Ok(api_err != *NO_ERROR)
    }

/// Whether a replication rule of the bucket points to an unknown target ARN, or to a target whose endpoint is not that
    /// of a site (an endpoint change at site level).
    pub(super) fn has_stale_replication_rule(&self, state: &SrState, bucket: &str, config: &sreplication::Config) -> bool {
        let targets: HashMap<String, admin_types::BucketTarget> = self
            .deps()
            .repl
            .bucket_target_sys
            .list_bucket_targets(&GLOBAL_CONTEXT, bucket)
            .map(|listed| listed.targets.into_iter().map(|target| (target.arn.clone(), target)).collect())
            .unwrap_or_default();
        let site_endpoints: std::collections::HashSet<&String> = state.peers.values().map(|peer| &peer.endpoint).collect();
        let disabled = replication::DISABLED.to_string();
        config.rules.iter().filter(|rule| rule.status != disabled).any(|rule| match targets.get(&rule.destination.arn) {
            None => true,
            Some(target) => !site_endpoints.contains(&target.url().to_string()),
        })
    }

pub async fn heal_iam_system(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        // A peer rejecting a deletion must not stop unrelated live updates from
        // reaching healthy peers. Retain and report the error for the next retry.
        let deletion_err = self.heal_iam_deletions(&GLOBAL_CONTEXT).await;
        let options = admin_types::SRStatusOptions { users: true, policies: true, groups: true, ..Default::default() };
        let info = match self.compute_site_replication_status(replication, obj_api, options).await {
            Ok(info) => info,
            Err(error) => {
                // errors.Join(deletionErr, err)
                return match deletion_err {
                    Ok(()) => Err(error),
                    Err(deletion_error) => Err(anyhow!("{deletion_error}\n{error}")),
                };
            }
        };
        self.heal_iam_entities(obj_api, &info).await;
        deletion_err
    }

/// Heals the policies, users, groups and their policy mappings; the errors are ignored.
    pub(super) async fn heal_iam_entities(&self, obj_api: &Arc<dyn ObjectLayer>, info: &SrStatusInfo) {
        for policy in info.policy_stats.keys() {
            let _ = self.heal_policies(obj_api, policy, info).await;
        }
        for user in info.user_stats.keys() {
            let _ = self.heal_users(obj_api, user, info).await;
        }
        for group in info.group_stats.keys() {
            let _ = self.heal_groups(obj_api, group, info).await;
        }
        self.heal_iam_policy_mappings(obj_api, info).await;
    }

pub(super) async fn heal_iam_policy_mappings(&self, obj_api: &Arc<dyn ObjectLayer>, info: &SrStatusInfo) {
        for user in info.user_stats.keys() {
            let _ = self.heal_user_policies(obj_api, user, info).await;
        }
        for group in info.group_stats.keys() {
            let _ = self.heal_group_policies(obj_api, group, info).await;
        }
    }
}
