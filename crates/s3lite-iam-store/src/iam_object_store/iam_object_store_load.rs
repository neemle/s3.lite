use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::domain::kernel::pathx;
use crate::iam_object_store::iam_object_store::IAMObjectStore;
use crate::iam_object_store::iam_config::{absent_as, list_iam_config_items, log_if_slow, policy_db_prefix, split_path};
use crate::iam_object_store::constants::POLICY_DB_PREFIX;
use crate::iam_object_store::object_store_load::ObjectStoreLoad;

impl IAMObjectStore {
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
        let ctx = ctx.child();
        let _cancel = scopeguard::guard((), |_| ctx.cancel());
        let mut items = list_iam_config_items(&ctx, self.obj_api.clone().unwrap(), IAM_CONFIG_GROUPS_PREFIX);
        while let Some(item) = items.recv().await {
            if let Some(error) = item.err {
                return Err(error);
            }

            let group = pathx::dir(&item.item);
            if let Err(error) = self.load_group(&ctx, &group, map).await
                && !s3lite_errkit::has(&error, &IamError::NoSuchGroup) { // err != IamError::NoSuchGroup
                    return Err(error);
                }
        }
        Ok(())
    }

    pub async fn load_mapped_policy_with_retry(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap, mut retries: i64) -> Result<()> {
        let path = get_mapped_policy_path(key.name, key.user_type, key.is_group);
        loop {
            let mut policy = MappedPolicy::default();
            match self.load_iam_config(ctx, &mut policy, &path).await {
                Ok(()) => return self.admit_mapping(&path, key.name, policy, mapping),
                Err(err) if s3lite_errkit::has(&err, &ConfigError::NotFound) => return Err(anyhow::Error::new(IamError::NoSuchPolicy)),
                Err(err) => Self::pause_before_retry(&mut retries, err).await?,
            }
        }
    }

    // Adds a loaded mapping to the map unless the revision index says it is not allowed (a mapping older than a revocation).
    pub(super) fn admit_mapping(&self, path: &str, name: &str, policy: MappedPolicy, mapping: &MappedPolicyMap) -> Result<()> {
        if !self.index.mapping_allowed(path, &policy) {
            return Err(anyhow::Error::new(IamError::NoSuchPolicy));
        }
        mapping.insert(name.to_string(), policy);
        Ok(())
    }
}

impl IAMObjectStore {
    pub async fn load_mapped_policy_internal(&self, ctx: &Ctx, key: MappedPolicyKey<'_>) -> (MappedPolicy, Result<()>) {
        let path = get_mapped_policy_path(key.name, key.user_type, key.is_group);
        let mut policy = MappedPolicy::default();
        if let Err(err) = self.load_iam_config(ctx, &mut policy, &path).await {
            return (policy, Err(absent_as(err, IamError::NoSuchPolicy)));
        }
        if !self.index.mapping_allowed(&path, &policy) {
            return (MappedPolicy::default(), Err(anyhow::Error::new(IamError::NoSuchPolicy)));
        }
        (policy, Ok(()))
    }

    // NOTE(port): errgroup replaced with join_all (see loadUserConcurrent).
    pub async fn load_mapped_policy_concurrent(&self, ctx: &Ctx, user_type: IAMUserType, is_group: bool, users: &[String]) -> (Vec<MappedPolicy>, Result<()>) {
        let mut mapped_policies: Vec<MappedPolicy> = vec![MappedPolicy::default(); users.len()];

        let results = futures::future::join_all((0..users.len()).map(|index| async move {
            let user_name = users[index].strip_suffix(".json").unwrap_or(&users[index]).to_string();
            let (user_policy, err) = self.load_mapped_policy_internal(ctx, MappedPolicyKey { name: &user_name, user_type, is_group }).await;
            if let Err(err) = err
                && !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) {
                    return (index, user_policy, Some(err.context(format!("unable to load the user policy map `{user_name}`"))));
                }
            (index, user_policy, None)
        })).await;
        let mut errs: Vec<Option<Error>> = Vec::new();
        for (index, user_policy, err) in results {
            if err.is_none() {
                mapped_policies[index] = user_policy;
            }
            errs.push(err);
        }

        let err = s3lite_errkit::ErrorSet::join(errs);
        (mapped_policies, err.map_or(Ok(()), Err))
    }

    pub async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()> {
        let (policy, error) = self.load_mapped_policy_internal(ctx, key).await;
        error?;
        mapping.insert(key.name.to_string(), policy);
        Ok(())
    }

    pub async fn load_mapped_policies(&self, ctx: &Ctx, user_type: IAMUserType, is_group: bool, mapping: &MappedPolicyMap) -> Result<()> {
        let base_path = policy_db_prefix(user_type, is_group);
        let ctx = ctx.child();
        let _cancel = scopeguard::guard((), |_| ctx.cancel());
        let mut items = list_iam_config_items(&ctx, self.obj_api.clone().unwrap(), base_path);
        while let Some(item) = items.recv().await {
            if let Some(error) = item.err {
                return Err(error);
            }

            let policy_file = item.item;
            let user_or_group_name = policy_file.strip_suffix(".json").unwrap_or(&policy_file).to_string();
            if let Err(error) = self.load_mapped_policy(&ctx, MappedPolicyKey { name: &user_or_group_name, user_type, is_group }, mapping).await
                && !s3lite_errkit::has(&error, &IamError::NoSuchPolicy) {
                    return Err(error);
                }
        }
        Ok(())
    }
}

impl IAMObjectStore {
    pub async fn list_all_iam_config_items(&self, ctx: &Ctx) -> Result<HashMap<String, Vec<String>>> {
        let mut listed: HashMap<String, Vec<String>> = HashMap::new();
        let ctx = ctx.child();
        let _cancel = scopeguard::guard((), |_| ctx.cancel());
        let mut items = list_iam_config_items(&ctx, self.obj_api.clone().unwrap(), &(IAM_CONFIG_PREFIX.to_string() + SLASH_SEPARATOR));
        while let Some(item) = items.recv().await {
            if let Some(error) = item.err {
                return Err(error);
            }

            let second_index = item.item.starts_with(POLICY_DB_PREFIX);
            let (list_key, trimmed_item) = split_path(&item.item, second_index);
            if list_key == IAM_FORMAT_FILE {
                continue;
            }

            listed.entry(list_key).or_default().push(trimmed_item);
        }

        Ok(listed)
    }

    // NOTE(port): errgroup replaced with join_all (see loadUserConcurrent).
    pub async fn load_policy_doc_concurrent(&self, ctx: &Ctx, policies: &[String]) -> (Vec<PolicyDoc>, Result<()>) {
        let mut policy_docs: Vec<PolicyDoc> = vec![PolicyDoc::default(); policies.len()];

        let results = futures::future::join_all((0..policies.len()).map(|index| async move {
            let policy_name = pathx::dir(&policies[index]);
            let (policy_doc, err) = self.load_policy(ctx, &policy_name).await;
            if let Err(err) = err
                && !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) {
                    return (index, policy_doc, Some(err.context(format!("unable to load the policy doc `{policy_name}`"))));
                }
            (index, policy_doc, None)
        })).await;
        let mut errs: Vec<Option<Error>> = Vec::new();
        for (index, policy_doc, err) in results {
            if err.is_none() {
                policy_docs[index] = policy_doc;
            }
            errs.push(err);
        }

        let err = s3lite_errkit::ErrorSet::join(errs);
        (policy_docs, err.map_or(Ok(()), Err))
    }

    // Assumes cache is locked by caller.
    pub async fn load_all_from_obj_store(&self, ctx: &Ctx, cache: &mut IamCache, first_time: bool) -> Result<()> {
        if self.obj_api.is_none() {
            return Err(anyhow::Error::new(PeerError::ServerNotInitialized));
        }

        let loader = ObjectStoreLoad { store: self, ctx, first_time, listed: HashMap::new() };
        loader.trace("loading all IAM items");

        let started = std::time::Instant::now();
        let listed = match self.list_all_iam_config_items(ctx).await {
            Ok(listed) => listed,
            Err(err) => return Err(err.context("unable to list IAM data")),
        };
        log_if_slow(self.slow_load_after, started, |seconds| {
            let contents: String = listed.iter().map(|(list_key, items)| format!("    {}: {} items\n", list_key, items.len())).collect();
            format!("listAllIAMConfigItems took {seconds:.2}s with contents:\n{contents}")
        });

        // Loads things in the same order as `LoadIAMCache()`
        ObjectStoreLoad { listed, ..loader }.load(cache).await
    }
}
