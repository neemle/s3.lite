use crate::*;
use crate::prelude::*;
use s3lite_etcd::KeyValue;
use s3lite_ctx::Ctx;
use crate::iam_etcd_store::etcd_kvs::{etcd_kvs_to_set, extract_path_prefix_and_suffix};
use crate::iam_etcd_store::user_ref::UserRef;
use crate::iam_etcd_store::user_key_space::UserKeySpace;

impl IAMEtcdStore {
    pub async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String> {
        let identity = self.load_user_identity(ctx, UserRef { name: user, user_type }).await?;
        if identity.deleted {
            return Err(anyhow::Error::new(IamError::NoSuchUser));
        }
        Ok(identity.credentials.secret_key.clone())
    }

    pub async fn load_user(&self, ctx: &Ctx, user: &str, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> {
        let user = UserRef { name: user, user_type };
        let identity = self.load_user_identity(ctx, user).await?;
        self.add_user(ctx, user, identity, map).await
    }

    pub async fn load_users(&self, ctx: &Ctx, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> {
        let ctx = with_iam_expiration_cleanup(ctx);
        let key_space = UserKeySpace { user_type, base_prefix: iam_users_prefix(user_type) };

        let bounded_ctx = ctx.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
        let _cancel = scopeguard::guard((), |_| bounded_ctx.cancel());

        // Retrieve all keys and values to avoid too many calls to etcd in case of
        // a large number of users
        let entries = self.records_below(&ctx, key_space.base_prefix, false).await?;

        // Parse all users values to create the proper data model
        for user_entry in entries.iter() {
            let Err(error) = self.get_user_kv(&ctx, user_entry, key_space, map).await else { continue };
            if s3lite_errkit::has(&error, &IamError::NoSuchUser) { // err != IamError::NoSuchUser
                continue;
            }
            // One damaged temporary credential must not stop the load of every other identity (the reference aborts the
            // load here).
            if user_type != STS_USER {
                return Err(error);
            }
            iam_log_if(&ctx, Some(&error), &[]);
        }
        Ok(())
    }

    pub async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()> {
        let mut group_info = GroupInfo::default();
        self.load_iam_config(ctx, &mut group_info, &get_group_info_path(group)).await.map_err(|err| absent_as(err, IamError::NoSuchGroup))?;
        if group_info.deleted {
            return Err(anyhow::Error::new(IamError::NoSuchGroup));
        }
        map.insert(group.to_string(), group_info);
        Ok(())
    }

    pub async fn load_groups(&self, ctx: &Ctx, map: &mut HashMap<String, GroupInfo>) -> Result<()> {
        let bounded_ctx = ctx.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
        let _cancel = scopeguard::guard((), |_| bounded_ctx.cancel());

        let entries = self.records_below(ctx, IAM_CONFIG_GROUPS_PREFIX, true).await?;

        let groups = etcd_kvs_to_set(IAM_CONFIG_GROUPS_PREFIX, &entries);

        // Reload config for all groups.
        for group in groups.to_slice() {
            if let Err(error) = self.load_group(ctx, &group, map).await
                && !s3lite_errkit::has(&error, &IamError::NoSuchGroup) { // err != IamError::NoSuchGroup
                    return Err(error);
                }
        }
        Ok(())
    }

    pub async fn load_mapped_policy_with_retry(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap, _retries: i64) -> Result<()> {
        self.load_mapped_policy(ctx, key, mapping).await
    }

    pub async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()> {
        let path = get_mapped_policy_path(key.name, key.user_type, key.is_group);
        let mut policy = MappedPolicy::default();
        self.load_iam_config(ctx, &mut policy, &path).await.map_err(|err| absent_as(err, IamError::NoSuchPolicy))?;
        if !self.index.mapping_allowed(&path, &policy) {
            return Err(anyhow::Error::new(IamError::NoSuchPolicy));
        }
        mapping.insert(key.name.to_string(), policy);
        Ok(())
    }

    pub async fn get_mapped_policy(&self, ctx: &Ctx, entry: &KeyValue, mapping: &MappedPolicyMap, base_prefix: &str) -> Result<()> {
        let mut policy = MappedPolicy::default();
        let key = entry.key.clone();
        self.decode_iam_config(ctx, &mut policy, &entry.value, &key).await.map_err(|err| absent_as(err, IamError::NoSuchPolicy))?;
        let name = extract_path_prefix_and_suffix(&key, base_prefix, ".json");
        if !self.index.mapping_allowed(&key, &policy) {
            return Err(anyhow::Error::new(IamError::NoSuchPolicy));
        }
        mapping.insert(name, policy);
        Ok(())
    }
}
