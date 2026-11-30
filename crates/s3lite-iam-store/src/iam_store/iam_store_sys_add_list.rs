use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::{
    IAM_CONFIG_PREFIX, MappedPolicy, UserIdentity, get_mapped_policy_path,
    get_user_identity_path, new_user_identity,
};
use s3lite_ports::cmd::iam_cache::IamCache;
use s3lite_time::Timestamp;
use crate::s3_client::pkg::set;
use crate::admin_types;
use crate::internal::auth;
use crate::iam_store::iam_format_policy_cache::{passes, sorted_names, updated_service_account_credentials};
use crate::iam_store::iam_store_sys::IAMStoreSys;
use crate::iam_store::name_predicate::NamePredicate;
use crate::iam_store::name_decoder::NameDecoder;
use crate::iam_store::mapping_view::MappingView;
use crate::iam_store::policy_members::PolicyMembers;
use crate::iam_store::stored_identity_key::StoredIdentityKey;

impl IAMStoreSys {
    // Assumes store is locked by caller. If policies is empty, returns all policy mappings.
    pub async fn list_cached_policy_mappings(&self, cache: &IamCache, query_policy_set: set::StringSet, view: MappingView<'_>) -> Vec<admin_types::PolicyEntities> {
        let mut users = PolicyMembers::new(&query_policy_set, view.decode_func);
        for (user, mapped_policy) in snapshot(&cache.iam_user_policy_map).into_iter().filter(|(user, _)| passes(view.user_predicate, user)) {
            users.add(&user, &mapped_policy);
        }
        self.add_object_store_sts_mappings(view, &mut users).await;
        self.add_key_value_store_sts_mappings(view, &mut users).await;

        let mut groups = PolicyMembers::new(&query_policy_set, view.decode_func);
        for (group, mapped_policy) in snapshot(&cache.iam_group_policy_map) {
            if passes(view.group_predicate, &group) {
                groups.add(&group, &mapped_policy);
            }
        }

        Self::policy_entities(&users.members_by_policy, &groups.members_by_policy)
    }

    // The STS user mappings of the object store backend, read one record at a time.
    pub(super) async fn add_object_store_sts_mappings(&self, view: MappingView<'_>, users: &mut PolicyMembers<'_>) {
        let Some(iam_os) = self.iam_storage_api.as_any().downcast_ref::<IAMObjectStore>() else {
            return;
        };
        let mut items = list_iam_config_items(&Ctx::background(), iam_os.obj_api.clone().unwrap(), &(IAM_CONFIG_PREFIX.to_string() + SLASH_SEPARATOR + POLICY_DBSTS_USERS_LIST_KEY));
        while let Some(item) = items.recv().await {
            let user = item.item.strip_suffix(".json").unwrap_or(&item.item).to_string();
            if !passes(view.user_predicate, &user) {
                continue;
            }

            let mut mapped_policy = MappedPolicy::default();
            let _ = self.load_iam_config(&Ctx::background(), &mut mapped_policy, &get_mapped_policy_path(&user, STS_USER, false)).await;
            users.add(&user, &mapped_policy);
        }
    }

    // The STS user mappings of the etcd backend.
    pub(super) async fn add_key_value_store_sts_mappings(&self, view: MappingView<'_>, users: &mut PolicyMembers<'_>) {
        let Some(etcd_store) = self.iam_storage_api.as_any().downcast_ref::<IAMEtcdStore>() else {
            return;
        };
        let sts_map = MappedPolicyMap::new();
        if etcd_store.load_mapped_policies(&Ctx::background(), STS_USER, false, &sts_map).await.is_err() {
            return;
        }
        for (user, mapped_policy) in snapshot(&sts_map) {
            if passes(view.user_predicate, &user) {
                users.add(&user, &mapped_policy);
            }
        }
    }

    // One entry per policy: the groups and the users mapped to it, ordered by policy name.
    pub(super) fn policy_entities(users_by_policy: &HashMap<String, set::StringSet>, groups_by_policy: &HashMap<String, set::StringSet>) -> Vec<admin_types::PolicyEntities> {
        let mut entities_by_policy: HashMap<String, admin_types::PolicyEntities> = HashMap::with_capacity(groups_by_policy.len());
        for (policy, groups) in groups_by_policy {
            entities_by_policy.insert(policy.clone(), admin_types::PolicyEntities {
                policy: policy.clone(),
                groups: sorted_names(groups),
                ..Default::default()
            });
        }
        for (policy, users) in users_by_policy {
            // Update existing value in map
            let entities = entities_by_policy.entry(policy.clone()).or_default();
            entities.policy = policy.clone();
            entities.users = sorted_names(users);
        }

        let mut policy_entities: Vec<admin_types::PolicyEntities> = entities_by_policy.into_values().collect();

        policy_entities.sort_by(|left, right| left.policy.cmp(&right.policy));

        policy_entities
    }

    // ListPolicyMappings - return users/groups mapped to policies.
    pub async fn list_policy_mappings(&self, query: CleanEntitiesQuery,
        user_predicate: NamePredicate<'_>, group_predicate: NamePredicate<'_>, decode_func: NameDecoder<'_>,
    ) -> admin_types::PolicyEntitiesResult {
        let cache = self.rlock();

        let mut result = admin_types::PolicyEntitiesResult::default();

        let is_all_policies_query = query.users.is_empty() && query.groups.is_empty() && query.policies.is_empty();

        if !query.users.is_empty() {
            let user_groups: HashMap<String, set::StringSet> = query.users.iter().map(|(user, groups)| (user.clone(), groups.clone().unwrap_or_default())).collect();
            result.user_mappings = self.list_user_policy_mappings(&cache, &user_groups, user_predicate, decode_func).await;
        }
        if !query.groups.is_empty() {
            result.group_mappings = self.list_group_policy_mappings(&cache, query.groups.clone(), group_predicate, decode_func);
        }
        if !query.policies.is_empty() || is_all_policies_query {
            result.policy_mappings = self.list_cached_policy_mappings(&cache, query.policies.clone(), MappingView { user_predicate, group_predicate, decode_func }).await;
        }
        result
    }

    // SetUserStatus - sets current user status.
    pub async fn set_user_status(&self, ctx: &Ctx, access_key: &str, status: admin_types::AccountStatus) -> Result<Timestamp> {
        if !access_key.is_empty() && status != admin_types::ACCOUNT_ENABLED && status != admin_types::ACCOUNT_DISABLED {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let mut cache = self.lock().await;

        if let Some(identity) = cache.iam_users_map.get(access_key)
            && (identity.credentials.is_temp() || identity.credentials.is_service_account()) {
                return Err(anyhow::Error::new(IamError::IAMActionNotAllowed));
            }
        let edited = self.edit_stored_identity(ctx, &mut cache, StoredIdentityKey::new(access_key, REG_USER), Box::new(move |stored: &mut UserIdentity| -> Result<()> {
            if stored.credentials.is_temp() || stored.credentials.is_service_account() {
                return Err(anyhow::Error::new(IamError::IAMActionNotAllowed));
            }
            stored.credentials.status = auth::ACCOUNT_OFF.to_string();
            if status == admin_types::ACCOUNT_ENABLED {
                stored.credentials.status = auth::ACCOUNT_ON.to_string();
            }
            Ok(())
        })).await;
        match edited {
            Err(error) if s3lite_errkit::has(&error, &IamRevisionError::IdentityGone) => Err(anyhow::Error::new(IamError::NoSuchUser)),
            Err(error) => Err(error),
            Ok((identity, _)) => Ok(identity.updated_at.clone()),
        }
    }

    // AddServiceAccount - add a new service account
    pub async fn add_service_account(&self, ctx: &Ctx, credentials: auth::Credentials) -> Result<Timestamp> {
        let mut cache = self.lock().await;

        let access_key = credentials.access_key.clone();
        let parent_user = credentials.parent_user.clone();

        // Local creates cannot replace an existing key. Replication also sends
        // full snapshots after deletion/recreation, possibly with a new owner;
        // their source revision is compared atomically by saveUserIdentity.
        let (_, replicated) = iam_replication_time(ctx);
        Self::ensure_service_account_key_free(&cache, &access_key, &parent_user, replicated)?;

        let mut identity = new_user_identity(credentials);
        let mut create = IamIdentityCreate { user_identity: identity.clone() };
        self.save_iam_revision(ctx, &mut cache, IamRevisionTarget { path: &get_user_identity_path(&identity.credentials.access_key, SVC_USER), opts: vec![] }, &mut create).await?;
        identity = create.user_identity.clone();

        if let Err(error) = cache.update_user_with_claims(&identity.credentials.access_key, identity.clone(), &|saved| extract_jwt_claims(&self.auth, saved)) {
            // Persistence already replaced the credential. A failed refresh must
            // not leave its superseded secret usable through this node's cache.
            cache.iam_users_map.remove(&access_key);
            cache.updated_at = utc_now();
            return Err(error);
        }

        Ok(identity.updated_at.clone())
    }

    // The access key must be free, and the parent must not be a service account itself.
    pub(super) fn ensure_service_account_key_free(cache: &IamCache, access_key: &str, parent_user: &str, replicated: bool) -> Result<()> {
        let taken = cache.iam_users_map.get(access_key).filter(|existing| !replicated || !existing.credentials.is_service_account());
        if let Some(existing) = taken {
            let reason = if existing.credentials.parent_user == parent_user { "already taken" } else { "is taken by another user" };
            return Err(anyhow!("{}: the service account access key {reason}", IamError::IAMServiceAccountNotAllowed.to_string()));
        }
        if cache.iam_sts_accounts_map.contains_key(access_key) {
            return Err(anyhow!("{}: the service account access key is taken by a temporary credential", IamError::IAMServiceAccountNotAllowed.to_string()));
        }

        // Parent user must not be a service account.
        if let Some(parent) = cache.iam_users_map.get(parent_user)
            && parent.credentials.is_service_account() {
                return Err(anyhow!("{}: unable to create a service account for another service account", IamError::IAMServiceAccountNotAllowed.to_string()));
            }
        Ok(())
    }

    // UpdateServiceAccount - updates a service account on storage.
    pub async fn update_service_account(&self, ctx: &Ctx, access_key: &str, options: UpdateServiceAccountOpts) -> Result<Timestamp> {
        let mut cache = self.lock().await;

        let request_ctx = ctx.clone();
        let access_key_owned = access_key.to_string();
        let auth = self.auth;
        let edited = self.edit_stored_identity(ctx, &mut cache, StoredIdentityKey::new(access_key, SVC_USER), Box::new(move |stored: &mut UserIdentity| -> Result<()> {
            if !stored.credentials.is_service_account() {
                return Err(anyhow::Error::new(IamRevisionError::IdentityGone));
            }
            if !options.parent_user.is_empty() && stored.credentials.parent_user != options.parent_user {
                // Not the account the caller was authorized for: it was
                // deleted and created again for another parent meanwhile.
                return Err(anyhow::Error::new(IamRevisionError::IdentityGone));
            }
            stored.credentials = updated_service_account_credentials(&auth, &request_ctx, &access_key_owned, stored.credentials.clone(), &options)?;
            Ok(())
        })).await;
        match edited {
            Err(error) if s3lite_errkit::has(&error, &IamRevisionError::IdentityGone) => Err(anyhow::Error::new(IamError::NoSuchServiceAccount)),
            Err(error) => Err(error),
            Ok((identity, _)) => Ok(identity.updated_at.clone()),
        }
    }
}

#[cfg(test)]
#[path = "account_status_tests.rs"]
mod account_status_tests;
