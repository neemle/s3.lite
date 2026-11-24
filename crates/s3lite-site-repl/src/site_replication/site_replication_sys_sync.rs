use crate::prelude::Result;
use base64::Engine;
use crate::sr_deps_ports::SrDepsPorts;
use s3lite_iam::IamStoreSlots;
use crate::{
    BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BucketInfo, BucketMetadata, BucketOptions, GLOBAL_CONTEXT, GroupInfo, IAMUserType,
    MakeBucketOptions, MappedPolicyMap, OBJECT_LOCK_CONFIG, ObjectLayer, REG_USER, ReplState,
    ReplicationNote, SITE_REPLICATOR_SVC_ACC, STS_USER, SVC_USER, UNKNOWN_IAM_USER_TYPE,
    UserIdentity, admin_types, ensure_bucket_metadata_created,
    initial_bucket_config_replication_event, log_bucket_config_replication, repl_log_if,
    snapshot, wrap_sr_err,
};
use anyhow::anyhow;
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::err_sr::{err_sr_backend_issue, err_sr_bucket_config_error, err_sr_bucket_meta_error, err_sriam_error};
use crate::site_replication::cors_replication::new_bucket_cors_replication_event;
use crate::site_replication::replicated_expiry::expiry_only_lifecycle;

impl SiteReplicationSys {
/// listBuckets returns a consistent common view of latest unique buckets across
    /// sites, this is used for replication.
    pub async fn list_buckets(&self) -> Result<Vec<BucketInfo>> {
        // If local has buckets, enable versioning on them, create them on peers
        // and setup replication rules.
        let obj_api = self.object_layer()?;
        obj_api.list_buckets(&GLOBAL_CONTEXT, BucketOptions { deleted: true, ..Default::default() }).await
    }

/// syncToAllPeers is used for syncing local data to all remote peers, it is
    /// called once during initial "AddPeerClusters" request.
    pub async fn sync_to_all_peers(&self, replication: &ReplState, add_opts: admin_types::SRAddOptions) -> Result<()> {
        let obj_api = self.object_layer()?;

        let buckets = obj_api.list_buckets(&GLOBAL_CONTEXT, BucketOptions::default()).await?;
        for bucket_info in buckets.iter() {
            self.sync_bucket(replication, &obj_api, &bucket_info.name, &add_opts).await?;
        }

        self.sync_iam_to_all_peers().await
    }

/// Syncs the IAM data to all remote peers, in the order the peers need it.
    pub(super) async fn sync_iam_to_all_peers(&self) -> Result<()> {
        // Order matters from now on how the information is synced to remote sites.
        // Policies should be synced first.
        self.sync_policies().await?;
        // Next should be userAccounts those are local users, OIDC and LDAP will not may not have any local users.
        self.sync_user_accounts().await?;
        // Next should be Groups for some of these users, LDAP might have some Group DNs here
        self.sync_groups().await?;
        // Followed by group policy mapping
        self.sync_policy_mappings(UNKNOWN_IAM_USER_TYPE, true).await?;
        // Service accounts are the static accounts that should be synced with valid claims.
        self.sync_service_accounts().await?;
        // Followed by policy mapping for the userAccounts we previously synced.
        self.sync_policy_mappings(REG_USER, false).await?;
        // and finally followed by policy mappings for for STS users.
        self.sync_policy_mappings(STS_USER, false).await
    }

/// Creates the bucket on the peers and replicates its configuration.
    pub(super) async fn sync_bucket(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, bucket: &str, add_opts: &admin_types::SRAddOptions) -> Result<()> {
        let mut metadata = self.bucket_metadata_or_default(bucket).await?;
        if let Err(error) = ensure_bucket_metadata_created(&GLOBAL_CONTEXT, obj_api, &mut metadata).await {
            log_bucket_config_replication(&GLOBAL_CONTEXT, ReplicationNote { bucket, file: "initial-sync", reason: "indeterminate", source_time: Timestamp::default(), created: metadata.created, detail: &error.to_string() });
            return Err(err_sr_backend_issue(error));
        }

        let options = MakeBucketOptions { lock_enabled: metadata.object_locking(), created_at: metadata.created, ..Default::default() };

        // Now call the MakeBucketHook on existing bucket - this will
        // create buckets and replication rules on peer clusters.
        self.make_bucket_hook(bucket, options).await.map_err(err_sr_bucket_config_error)?;
        self.sync_bucket_configs(replication, &metadata, bucket).await?;

        // Replicate ILM expiry rules if needed
        if let Some(lifecycle_config) = metadata.lifecycle_config.as_ref().filter(|lifecycle_config| add_opts.replicate_ilm_expiry && lifecycle_config.has_expiry()) {
            self.sync_expiry_rules(bucket, lifecycle_config).await?;
        }
        Ok(())
    }

pub(super) async fn sync_bucket_configs(&self, replication: &ReplState, metadata: &BucketMetadata, bucket: &str) -> Result<()> {
        // Versioning is bootstrapped by MakeBucketHook and then reconciled by
        // heal. Preserve the existing initial-sync fields during rolling upgrades.
        for file in [BUCKET_POLICY_CONFIG, BUCKET_TAGGING_CONFIG, OBJECT_LOCK_CONFIG, BUCKET_SSE_CONFIG, BUCKET_QUOTA_CONFIG_FILE] {
            let (event, send) = initial_bucket_config_replication_event(replication, metadata.clone(), file).map_err(err_sr_bucket_meta_error)?;
            if send {
                self.bucket_meta_hook(event).await.map_err(err_sr_bucket_meta_error)?;
            }
        }

        // Replicate existing bucket CORS settings
        let (cors_event, ok) = new_bucket_cors_replication_event(bucket, metadata);
        if ok {
            self.bucket_meta_hook(cors_event).await.map_err(err_sr_bucket_meta_error)?;
        }
        Ok(())
    }

pub(super) async fn sync_expiry_rules(&self, bucket: &str, lifecycle_config: &lifecycle::Lifecycle) -> Result<()> {
        let mut expiry_config = expiry_only_lifecycle(lifecycle_config);
        expiry_config.expiry_updated_at = Some(Timestamp::now());
        let config_data = expiry_config.marshal_xml_bytes().map_err(err_sr_bucket_meta_error)?;
        if config_data.is_empty() {
            return Ok(());
        }
        let item = admin_types::SRBucketMeta {
            type_: admin_types::SR_BUCKET_META_LC_CONFIG.to_string(),
            bucket: bucket.to_string(),
            expiry_lc_config: Some(base64::engine::general_purpose::STANDARD.encode(&config_data)),
            updated_at: Timestamp::now(),
            ..Default::default()
        };
        self.bucket_meta_hook(item).await.map_err(err_sr_bucket_meta_error)
    }

/// Replicates the IAM policies on local to all peers.
    pub(super) async fn sync_policies(&self) -> Result<()> {
        let all_policy_docs = self.deps().iam_sys().list_policy_docs(&GLOBAL_CONTEXT, "").await.map_err(err_sr_backend_issue)?;
        for (policy_name, policy_doc) in all_policy_docs.iter() {
            let policy_json = serde_json::to_vec(&policy_doc.policy).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;
            let item = admin_types::SRIAMItem {
                type_: admin_types::SRIAM_ITEM_POLICY.to_string(),
                name: policy_name.clone(),
                policy: policy_json,
                updated_at: policy_doc.update_date,
                ..Default::default()
            };
            self.iam_change_hook(item).await.map_err(err_sriam_error)?;
        }
        Ok(())
    }

pub(super) async fn sync_user_accounts(&self) -> Result<()> {
        let mut user_accounts: HashMap<String, UserIdentity> = HashMap::new();
        self.deps().iam.store().load_users(&GLOBAL_CONTEXT, REG_USER, &mut user_accounts).await.map_err(err_sr_backend_issue)?;
        for account in user_accounts.values() {
            let item = admin_types::SRIAMItem {
                type_: admin_types::SRIAM_ITEM_IAM_USER.to_string(),
                iam_user: Some(admin_types::SRIAMUser {
                    access_key: account.credentials.access_key.clone(),
                    is_delete_req: false,
                    user_req: Some(admin_types::AddOrUpdateUserReq {
                        secret_key: account.credentials.secret_key.clone(),
                        status: account.credentials.status.clone().into(),
                        ..Default::default()
                    }),
                }),
                updated_at: account.updated_at,
                ..Default::default()
            };
            self.iam_change_hook(item).await.map_err(err_sriam_error)?;
        }
        Ok(())
    }

pub(super) async fn sync_groups(&self) -> Result<()> {
        let mut groups: HashMap<String, GroupInfo> = HashMap::new();
        self.deps().iam.store().load_groups(&GLOBAL_CONTEXT, &mut groups).await.map_err(err_sr_backend_issue)?;
        for (group_name, group) in groups.iter() {
            let item = admin_types::SRIAMItem {
                type_: admin_types::SRIAM_ITEM_GROUP_INFO.to_string(),
                group_info: Some(admin_types::SRGroupInfo {
                    update_req: admin_types::GroupAddRemove {
                        group: group_name.clone(),
                        members: group.members.clone(),
                        status: group.status.clone().into(),
                        is_remove: false,
                    },
                }),
                updated_at: group.updated_at,
                ..Default::default()
            };
            self.iam_change_hook(item).await.map_err(err_sriam_error)?;
        }
        Ok(())
    }

/// Replicates the policy mappings of one kind of user (or of the groups) on local to all peers.
    pub(super) async fn sync_policy_mappings(&self, user_type: IAMUserType, is_group: bool) -> Result<()> {
        let policy_map = MappedPolicyMap::new();
        self.deps().iam.store().load_mapped_policies(&GLOBAL_CONTEXT, user_type, is_group, &policy_map).await.map_err(err_sr_backend_issue)?;
        for (user_or_group, mapped_policy) in snapshot(&policy_map) {
            let item = admin_types::SRIAMItem {
                type_: admin_types::SRIAM_ITEM_POLICY_MAPPING.to_string(),
                policy_mapping: Some(admin_types::SRPolicyMapping {
                    user_or_group,
                    user_type: user_type as i32,
                    is_group,
                    policy: mapped_policy.policies.clone(),
                    ..Default::default()
                }),
                updated_at: mapped_policy.updated_at,
                ..Default::default()
            };
            self.iam_change_hook(item).await.map_err(err_sriam_error)?;
        }
        Ok(())
    }

pub(super) async fn sync_service_accounts(&self) -> Result<()> {
        let mut service_accounts: HashMap<String, UserIdentity> = HashMap::new();
        self.deps().iam.store().load_users(&GLOBAL_CONTEXT, SVC_USER, &mut service_accounts).await.map_err(err_sr_backend_issue)?;
        // skip the site replicate svc account as it is already replicated.
        for (user, account) in service_accounts.iter().filter(|(user, _)| *user != SITE_REPLICATOR_SVC_ACC) {
            // The hook sends the account as it is stored (see replicationItem).
            let item = admin_types::SRIAMItem {
                type_: admin_types::SRIAM_ITEM_SVC_ACC.to_string(),
                svc_acc_change: Some(admin_types::SRSvcAccChange {
                    create: Some(admin_types::SRSvcAccCreate { access_key: user.clone(), ..Default::default() }),
                    ..Default::default()
                }),
                updated_at: account.updated_at,
                ..Default::default()
            };
            self.iam_change_hook(item).await.map_err(err_sriam_error)?;
        }
        Ok(())
    }
}

impl SiteReplicationSys {
pub fn site_name(&self) -> String {
        let _g = self.r_lock();
        self.state.read().name.clone()
    }

pub fn annotate_err(&self, annotation: &str, error: Result<()>) -> Result<()> {
        error.map_err(|error| anyhow!("{}: {}: {}", self.site_name(), annotation, error))
    }

pub fn annotate_peer_err(&self, dst_peer: &str, annotation: &str, error: Result<()>) -> Result<()> {
        error.map_err(|error| self.peer_failure(dst_peer, annotation, error))
    }

/// A failure of an action on a peer, annotated with the name of this site, the peer and the action.
    pub fn peer_failure(&self, dst_peer: &str, annotation: &str, failure: anyhow::Error) -> anyhow::Error {
        anyhow!("{}->{}: {}: {}", self.site_name(), dst_peer, annotation, failure)
    }

/// Logs a failure of an action on a peer, annotated with the name of this site, the peer and the action.
    pub fn log_peer_failure(&self, dst_peer: &str, annotation: &str, failure: anyhow::Error) {
        repl_log_if(&GLOBAL_CONTEXT, self.peer_failure(dst_peer, annotation, failure), &[]);
    }

/// isEnabled returns true if site replication is enabled
    pub fn is_enabled(&self) -> bool {
        let _g = self.r_lock();
        *self.enabled.read()
    }
}
