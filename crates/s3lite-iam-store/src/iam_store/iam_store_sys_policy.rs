use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::MappedPolicy;
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader};
use crate::ports::iam::MappedPolicyKey;
use s3lite_time::Timestamp;
use crate::s3_client::pkg::set;
use crate::iam_store::iam_store_sys::IAMStoreSys;

impl IAMStoreSys {
    // PolicyDBUpdate - adds or removes given policies to/from the user or group's
    // policy associations.
    pub async fn policy_db_update(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, policies: Vec<String>, is_attach: bool) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        if key.name.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let mut cache = self.lock().await;

        // Load existing policy mapping
        let mut new_policy_mapping = self.current_policy_mapping(&cache, key).await?;

        // Compute net policy change effect and updated policy mapping
        let (new_policy_set, policies_to_update) = Self::net_policy_change(&cache, new_policy_mapping.policy_set(), policies, is_attach)?;

        let new_policies = new_policy_set.to_slice();
        new_policy_mapping.policies = new_policies.join(",");
        new_policy_mapping.updated_at = utc_now();
        let added_or_removed = policies_to_update.to_slice();

        // In case of detach operation, it is possible that no policies are mapped -
        // in this case, we delete the mapping from the store.
        if new_policies.is_empty() {
            new_policy_mapping.deleted = true;
            if let Err(error) = self.save_mapped_policy(ctx, &mut cache, key, &mut new_policy_mapping).await
                && !s3lite_errkit::has(&error, &IamError::NoSuchPolicy) {
                    return Err(error);
                }
            Self::policy_map_of(&cache, key).remove(key.name);
        } else {
            self.save_mapped_policy(ctx, &mut cache, key, &mut new_policy_mapping).await?;
            Self::policy_map_of(&cache, key).insert(key.name.to_string(), new_policy_mapping.clone());
        }

        cache.updated_at = utc_now();
        Ok((new_policy_mapping.updated_at.clone(), added_or_removed, new_policies))
    }

    // The in-memory policy map a mapping of this kind lives in.
    pub fn policy_map_of<'cache>(cache: &'cache IamCache, key: MappedPolicyKey<'_>) -> &'cache MappedPolicyMap {
        if key.is_group {
            &cache.iam_group_policy_map
        } else if key.user_type == STS_USER {
            &cache.iam_sts_policy_map
        } else {
            &cache.iam_user_policy_map
        }
    }

    // The policy mapping an update starts from (empty when none is stored).
    pub(super) async fn current_policy_mapping(&self, cache: &IamCache, key: MappedPolicyKey<'_>) -> Result<MappedPolicy> {
        if key.is_group && self.get_users_sys_type() == SRV_USERS_SYS_TYPE.get() {
            let Some(group_info) = cache.iam_groups_map.get(key.name) else {
                return Err(anyhow::Error::new(IamError::NoSuchGroup));
            };
            if group_info.status == STATUS_DISABLED {
                return Err(anyhow::Error::new(IamError::GroupDisabled));
            }
        }
        if !key.is_group && key.user_type == STS_USER {
            let sts_map = MappedPolicyMap::new();

            // Attempt to load parent user mapping for STS accounts
            let _ = self.load_mapped_policy(&Ctx::background(), MappedPolicyKey { name: key.name, user_type: STS_USER, is_group: false }, &sts_map).await;

            return Ok(sts_map.get(key.name).map_or_default(|entry| entry.value().clone()));
        }
        Ok(Self::policy_map_of(cache, key).get(key.name).map_or_default(|entry| entry.value().clone()))
    }

    // The policy set after the change, and the policies the change attaches or detaches; a change without effect is an error.
    pub(super) fn net_policy_change(cache: &IamCache, existing_policy_set: set::StringSet, policies: Vec<String>, is_attach: bool) -> Result<(set::StringSet, set::StringSet)> {
        let requested = set::create_string_set(policies);
        let (new_policy_set, policies_to_update) = if is_attach {
            // new policies to attach => inputPolicies - existing (set difference)
            let to_attach = requested.difference(existing_policy_set.clone());
            // validate that new policies to add are defined.
            if to_attach.to_slice().iter().any(|policy| !cache.iam_policy_docs_map.contains_key(policy)) {
                return Err(anyhow::Error::new(IamError::NoSuchPolicy));
            }
            (existing_policy_set.union(to_attach.clone()), to_attach)
        } else {
            // policies to detach => inputPolicies intersect existing
            let to_detach = requested.intersection(existing_policy_set.clone());
            (existing_policy_set.difference(to_detach.clone()), to_detach)
        };
        // We return an error if the requested policy update will have no effect.
        if policies_to_update.is_blank() {
            return Err(anyhow::Error::new(IamError::NoPolicyToAttachOrDetach));
        }
        Ok((new_policy_set, policies_to_update))
    }
}
