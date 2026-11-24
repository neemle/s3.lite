use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use s3lite_iam::IamStoreSlots;
use crate::{
    BucketInfo, BucketMetadata, BucketOptions, GLOBAL_CONTEXT, MappedPolicyMap,
    ObjectLayer, PolicyDoc, REG_USER, ReplState, SITE_REPLICATOR_SVC_ACC, STS_USER, SVC_USER,
    UserIdentity, admin_types, is_err_bucket_not_found, snapshot, time_is_zero,
};
use std::collections::HashMap;
use std::sync::Arc;
use crate::admin_types::gomap::GoMap;
use s3lite_time::Timestamp;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::err_sr::err_sr_backend_issue;
use crate::site_replication::replicated_expiry::{bucket_is_live, collect_expiry_rules, encoded_config, fill_expiry_lifecycle};
use crate::site_replication::bucket_lookup::BucketLookup;

/// Builds the metadata report of one site (buckets, policies, IAM entities) for one status request.
pub(super) struct SiteMetaInfoCollector<'collector> {
    pub(super) site: &'collector SiteReplicationSys,
    pub(super) replication: &'collector ReplState,
    pub(super) object_layer: &'collector Arc<dyn ObjectLayer>,
    pub(super) options: &'collector admin_types::SRStatusOptions,
}

impl SiteMetaInfoCollector<'_> {
pub(super) fn wants_iam_cache(&self) -> bool {
        self.options.users && self.options.groups && self.options.policies && !self.options.buckets
    }

fn list_options(&self) -> BucketOptions {
        BucketOptions { deleted: self.options.show_deleted, ..Default::default() }
    }

/// The buckets the request is about, `None` when the requested bucket entity does not exist.
    async fn target_buckets(&self) -> Result<Option<Vec<BucketInfo>>> {
        if self.options.entity != admin_types::SR_BUCKET_ENTITY {
            return self.object_layer.list_buckets(&GLOBAL_CONTEXT, self.list_options()).await.map(Some).map_err(err_sr_backend_issue);
        }
        match self.object_layer.get_bucket_info(&GLOBAL_CONTEXT, &self.options.entity_value, self.list_options()).await {
            Ok(bucket_info) => Ok(Some(vec![bucket_info])),
            Err(error) if is_err_bucket_not_found(&error) => Ok(None),
            Err(error) => Err(err_sr_backend_issue(error)),
        }
    }

pub(super) async fn collect_buckets(&self, info: &mut admin_types::SRInfo) -> Result<BucketLookup> {
        let Some(buckets) = self.target_buckets().await? else {
            return Ok(BucketLookup::Missing);
        };
        info.buckets = GoMap::make();
        for bucket_info in buckets.iter() {
            let report = self.bucket_report(bucket_info).await?;
            info.buckets.insert(bucket_info.name.clone(), report);
        }
        Ok(BucketLookup::Found)
    }

async fn bucket_report(&self, bucket_info: &BucketInfo) -> Result<admin_types::SRBucketInfo> {
        let mut report = admin_types::SRBucketInfo {
            bucket: bucket_info.name.clone(),
            created_at: bucket_info.created,
            deleted_at: bucket_info.deleted,
            ..Default::default()
        };
        if !bucket_is_live(bucket_info) {
            return Ok(report);
        }
        let metadata = self.site.bucket_metadata_or_default(&bucket_info.name).await?;
        self.fill_bucket_configs(&mut report, &metadata);
        fill_expiry_lifecycle(&mut report, &metadata);
        Ok(report)
    }

/// Whether a configuration that is gone from the bucket still counts through its deletion time stamp.
    fn is_tombstone(&self, metadata: &BucketMetadata, updated_at: Timestamp) -> bool {
        self.replication.site_replication_metadata_tombstones.load(std::sync::atomic::Ordering::SeqCst) && !time_is_zero(&metadata.created) && updated_at > metadata.created
    }

fn fill_bucket_configs(&self, report: &mut admin_types::SRBucketInfo, metadata: &BucketMetadata) {
        report.policy = metadata.policy_config_json.clone();
        report.policy_updated_at = metadata.policy_config_updated_at;

        if let Some(tags) = encoded_config(&metadata.tagging_config_xml) {
            report.tags = Some(tags);
            report.tag_config_updated_at = metadata.tagging_config_updated_at;
        } else if self.is_tombstone(metadata, metadata.tagging_config_updated_at) {
            report.tag_config_updated_at = metadata.tagging_config_updated_at;
        }

        if let Some(versioning) = encoded_config(&metadata.versioning_config_xml) {
            report.versioning = Some(versioning);
            report.versioning_config_updated_at = metadata.versioning_config_updated_at;
        }

        if let Some(object_lock) = encoded_config(&metadata.object_lock_config_xml) {
            report.object_lock_config = Some(object_lock);
            report.object_lock_config_updated_at = metadata.object_lock_config_updated_at;
        }
        self.fill_remaining_bucket_configs(report, metadata);
    }

fn fill_remaining_bucket_configs(&self, report: &mut admin_types::SRBucketInfo, metadata: &BucketMetadata) {
        if let Some(quota) = encoded_config(&metadata.quota_config_json) {
            report.quota_config = Some(quota);
            report.quota_config_updated_at = metadata.quota_config_updated_at;
        } else if self.is_tombstone(metadata, metadata.quota_config_updated_at) {
            report.quota_config_updated_at = metadata.quota_config_updated_at;
        }

        if let Some(sse) = encoded_config(&metadata.encryption_config_xml) {
            report.sse_config = Some(sse);
            report.sse_config_updated_at = metadata.encryption_config_updated_at;
        } else if self.is_tombstone(metadata, metadata.encryption_config_updated_at) {
            report.sse_config_updated_at = metadata.encryption_config_updated_at;
        }

        report.cors_config_updated_at = metadata.cors_config_updated_at;
        report.cors_config = encoded_config(&metadata.cors_config_xml);

        if let Some(replication) = encoded_config(&metadata.replication_config_xml) {
            report.replication_config = Some(replication);
            report.replication_config_updated_at = metadata.replication_config_updated_at;
        }
    }

async fn collect_policies(&self, info: &mut admin_types::SRInfo) -> Result<()> {
        let deps = self.site.deps();
        let store = deps.iam.store();
        let mut all_policies: HashMap<String, PolicyDoc> = HashMap::new();
        if self.options.entity == admin_types::SR_POLICY_ENTITY {
            if let Ok(policy_doc) = store.get_policy_doc(&self.options.entity_value) {
                all_policies = HashMap::from([(self.options.entity_value.clone(), policy_doc)]);
            }
        } else {
            // Replicate IAM policies on local to all peers.
            // the cached policies are listed from memory, which cannot fail
            all_policies = store.list_cached_policy_docs(&GLOBAL_CONTEXT, "").await.unwrap_or_default();
        }
        info.policies = GoMap::make();
        for (policy_name, policy_doc) in all_policies.iter() {
            let policy_json = serde_json::to_vec(&policy_doc.policy).unwrap_or_default();
            info.policies.insert(policy_name.clone(), admin_types::SRIAMPolicy { policy: policy_json, updated_at: policy_doc.update_date, ..Default::default() });
        }
        Ok(())
    }

async fn collect_ilm_expiry_rules(&self, info: &mut admin_types::SRInfo) -> Result<()> {
        info.ilm_expiry_rules = GoMap::make();
        let buckets = self.object_layer.list_buckets(&GLOBAL_CONTEXT, self.list_options()).await.map_err(err_sr_backend_issue)?;

        let mut all_rules: HashMap<String, admin_types::ILMExpiryRule> = HashMap::new();
        for bucket_info in buckets.iter().filter(|bucket_info| bucket_is_live(bucket_info)) {
            let metadata = self.site.bucket_metadata_or_default(&bucket_info.name).await?;
            collect_expiry_rules(&mut all_rules, &bucket_info.name, &metadata);
        }
        if self.options.entity == admin_types::SRILM_EXPIRY_RULE_ENTITY {
            if let Some(rule) = all_rules.get(&self.options.entity_value) {
                info.ilm_expiry_rules.insert(self.options.entity_value.clone(), rule.clone());
            }
        } else {
            info.ilm_expiry_rules.extend(all_rules);
        }
        Ok(())
    }


async fn collect_user_policy_mappings(&self, info: &mut admin_types::SRInfo) -> Result<()> {
        // Replicate policy mappings on local to all peers.
        let maps = self.load_user_policy_maps().await?;
        info.user_policies = GoMap::make();
        for (user_type, policy_map) in maps.iter() {
            for (user, mapped_policy) in snapshot(policy_map) {
                let mapping = admin_types::SRPolicyMapping {
                    is_group: false,
                    user_or_group: user.clone(),
                    user_type: *user_type as i32,
                    policy: mapped_policy.policies.clone(),
                    updated_at: mapped_policy.updated_at,
                };
                info.user_policies.insert(user, mapping);
            }
        }
        Ok(())
    }

async fn collect_user_accounts(&self, info: &mut admin_types::SRInfo) -> Result<()> {
        let deps = self.site.deps();
        info.user_info_map = GoMap::make();
        if self.options.entity == admin_types::SR_USER_ENTITY {
            if let Ok(user_info) = deps.iam_sys().get_user_info(&GLOBAL_CONTEXT, &self.options.entity_value).await {
                info.user_info_map.insert(self.options.entity_value.clone(), user_info);
            }
            return Ok(());
        }
        let mut user_accounts: HashMap<String, UserIdentity> = HashMap::new();
        for user_type in [REG_USER, SVC_USER, STS_USER] {
            deps.iam.store().load_users(&GLOBAL_CONTEXT, user_type, &mut user_accounts).await.map_err(err_sr_backend_issue)?;
        }
        let root_access_key = deps.iam.active_cred.read().access_key.clone();
        for (access_key, identity) in user_accounts.iter() {
            // Skip the site replicator service account, it is already replicated, and every service account of the root user.
            if access_key == SITE_REPLICATOR_SVC_ACC || (!identity.credentials.parent_user.is_empty() && identity.credentials.parent_user == root_access_key) {
                continue;
            }
            info.user_info_map.insert(
                access_key.clone(),
                admin_types::UserInfo { status: identity.credentials.status.clone().into(), updated_at: identity.updated_at, ..Default::default() },
            );
        }
        Ok(())
    }

async fn collect_group_policy_mappings(&self, info: &mut admin_types::SRInfo) -> Result<()> {
        // Replicate policy mappings on local to all peers.
        let deps = self.site.deps();
        let store = deps.iam.store();
        let group_policy_map = MappedPolicyMap::new();
        if self.options.entity == admin_types::SR_GROUP_ENTITY {
            let (mapped_policy, found) = store.get_mapped_policy(&self.options.entity_value, true);
            if found {
                group_policy_map.insert(self.options.entity_value.clone(), mapped_policy);
            }
        } else {
            store.load_mapped_policies(&GLOBAL_CONTEXT, STS_USER, true, &group_policy_map).await.map_err(err_sr_backend_issue)?;
            store.load_mapped_policies(&GLOBAL_CONTEXT, REG_USER, true, &group_policy_map).await.map_err(err_sr_backend_issue)?;
        }
        info.group_policies = GoMap::make();
        for (group, mapped_policy) in snapshot(&group_policy_map) {
            info.group_policies.insert(
                group.clone(),
                admin_types::SRPolicyMapping {
                    is_group: true,
                    user_or_group: group,
                    policy: mapped_policy.policies.clone(),
                    updated_at: mapped_policy.updated_at,
                    ..Default::default()
                },
            );
        }
        Ok(())
    }

async fn collect_group_descriptions(&self, info: &mut admin_types::SRInfo) -> Result<()> {
        let deps = self.site.deps();
        info.group_desc_map = GoMap::make();
        if self.options.entity == admin_types::SR_GROUP_ENTITY {
            if let Ok(description) = deps.iam_sys().get_group_description(&self.options.entity_value).await {
                info.group_desc_map.insert(self.options.entity_value.clone(), description);
            }
            return Ok(());
        }
        // get users/group info on local.
        let groups = deps.iam.store().list_cached_groups(&GLOBAL_CONTEXT).await.unwrap_or_default();
        let mut group_desc_map: HashMap<String, admin_types::GroupDesc> = HashMap::with_capacity(groups.len());
        for group in groups.iter() {
            let description = deps.iam_sys().get_group_description(group).await.map_err(err_sr_backend_issue)?;
            group_desc_map.insert(group.clone(), description);
        }
        info.group_desc_map.extend(group_desc_map);
        Ok(())
    }

pub(super) async fn collect_iam_entities(&self, info: &mut admin_types::SRInfo) -> Result<()> {
        if self.options.policies || self.options.entity == admin_types::SR_POLICY_ENTITY {
            self.collect_policies(info).await?;
        }
        if self.options.ilm_expiry_rules || self.options.entity == admin_types::SRILM_EXPIRY_RULE_ENTITY {
            self.collect_ilm_expiry_rules(info).await?;
        }
        self.collect_identities(info).await
    }

async fn collect_identities(&self, info: &mut admin_types::SRInfo) -> Result<()> {
        if self.options.users || self.options.entity == admin_types::SR_USER_ENTITY {
            self.collect_user_policy_mappings(info).await?;
            self.collect_user_accounts(info).await?;
        }
        if self.options.groups || self.options.entity == admin_types::SR_GROUP_ENTITY {
            self.collect_group_policy_mappings(info).await?;
            self.collect_group_descriptions(info).await?;
        }
        Ok(())
    }
}
