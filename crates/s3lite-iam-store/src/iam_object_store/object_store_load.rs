use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::domain::kernel::pathx;
use crate::iam_object_store::iam_object_store::IAMObjectStore;
use crate::iam_object_store::iam_config::{log_if_slow, record_name};
use crate::iam_object_store::constants::{GROUPS_LIST_KEY, IAM_LOAD_PARALLELISM, POLICIES_LIST_KEY, POLICY_DBSTS_USERS_LIST_KEY, POLICY_DB_GROUPS_LIST_KEY, POLICY_DB_USERS_LIST_KEY, STS_LIST_KEY, SVC_ACC_LIST_KEY, USERS_LIST_KEY};

// One load of every IAM record of the object store into a cache, in the order `LoadIAMCache()` uses. The cache is
// locked by the caller.
pub(super) struct ObjectStoreLoad<'a> {
    pub(super) store: &'a IAMObjectStore,
    pub(super) ctx: &'a Ctx,
    pub(super) first_time: bool,
    pub(super) listed: HashMap<String, Vec<String>>,
}

impl ObjectStoreLoad<'_> {
    pub(super) fn trace(&self, message: &str) {
        if self.first_time {
            bootstrap_trace_msg(&self.store.auth, message);
        }
    }

    fn slow_after(&self) -> Duration {
        self.store.slow_load_after
    }

    // The listed items stored under one of the `*_LIST_KEY` prefixes.
    fn listed_under(&self, list_key: &str) -> Vec<String> {
        self.listed.get(list_key).cloned().unwrap_or_default()
    }

    pub(super) async fn load(&self, cache: &mut IamCache) -> Result<()> {
        set_default_canned_policies(&mut cache.iam_policy_docs_map);
        self.trace("loading policy documents");
        self.load_policy_docs(cache).await?;
        if self.store.users_sys_type == SRV_USERS_SYS_TYPE.get() {
            self.trace("loading regular IAM users");
            self.load_regular_users(cache).await?;
            self.trace("loading regular IAM groups");
            self.load_regular_groups(cache).await?;
        }
        self.trace("loading user policy mapping");
        self.load_user_policy_mappings(cache).await?;
        self.trace("loading group policy mapping");
        self.load_group_policy_mappings(cache).await?;
        self.trace("loading service accounts");
        let service_accounts = self.load_service_accounts().await?;
        bootstrap_trace_msg(&self.store.auth, "loading STS account policy mapping");
        self.load_sts_parent_mappings(cache, &service_accounts).await?;
        // Copy svcUsersMap to cache.iamUsersMap
        cache.iam_users_map.extend(service_accounts); // maps.Copy
        cache.build_user_group_memberships();
        self.purge_expired_sts(cache).await;
        Ok(())
    }

    pub(super) async fn load_policy_docs(&self, cache: &mut IamCache) -> Result<()> {
        let started = std::time::Instant::now();
        let policies = self.listed_under(POLICIES_LIST_KEY);
        for batch in policies.chunks(IAM_LOAD_PARALLELISM) {
            let (policy_docs, err) = self.store.load_policy_doc_concurrent(self.ctx, batch).await;
            err?;
            let loaded = batch.iter().zip(policy_docs).filter(|(_, policy_doc)| !policy_doc.policy.version.is_empty());
            cache.iam_policy_docs_map.extend(loaded.map(|(item, policy_doc)| (pathx::dir(item), policy_doc)));
        }
        log_if_slow(self.slow_after(), started, |seconds| format!("Policy docs load took {:.2}s (for {} items)", seconds, policies.len()));
        Ok(())
    }

    async fn load_regular_users(&self, cache: &mut IamCache) -> Result<()> {
        let started = std::time::Instant::now();
        let users_list = self.listed_under(USERS_LIST_KEY);
        for batch in users_list.chunks(IAM_LOAD_PARALLELISM) {
            let (users, err) = self.store.load_user_concurrent(self.ctx, REG_USER, batch).await;
            err?;
            let loaded = batch.iter().zip(users).filter(|(_, user)| !user.credentials.access_key.is_empty());
            cache.iam_users_map.extend(loaded.map(|(item, user)| (pathx::dir(item), user)));
        }
        log_if_slow(self.slow_after(), started, |seconds| {
            let expired = users_list.len() as isize - cache.iam_users_map.len() as isize;
            format!("Reg. users load took {:.2}s (for {} items with {} expired items)", seconds, users_list.len(), expired)
        });
        Ok(())
    }

    async fn load_regular_groups(&self, cache: &mut IamCache) -> Result<()> {
        let started = std::time::Instant::now();
        let groups_list = self.listed_under(GROUPS_LIST_KEY);
        for item in &groups_list {
            let group = pathx::dir(item);
            if let Err(err) = self.store.load_group(self.ctx, &group, &mut cache.iam_groups_map).await
                && !s3lite_errkit::has(&err, &IamError::NoSuchGroup) { // err != IamError::NoSuchGroup
                    return Err(err.context("unable to load the group"));
                }
        }
        log_if_slow(self.slow_after(), started, |seconds| format!("Groups load took {:.2}s (for {} items)", seconds, groups_list.len()));
        Ok(())
    }

    async fn load_user_policy_mappings(&self, cache: &mut IamCache) -> Result<()> {
        let started = std::time::Instant::now();
        let mappings_list = self.listed_under(POLICY_DB_USERS_LIST_KEY);
        for batch in mappings_list.chunks(IAM_LOAD_PARALLELISM) {
            let (mapped_policies, err) = self.store.load_mapped_policy_concurrent(self.ctx, REG_USER, false, batch).await;
            err?;
            let loaded = batch.iter().zip(mapped_policies).filter(|(_, mapped_policy)| !mapped_policy.policies.is_empty());
            for (item, mapped_policy) in loaded {
                cache.iam_user_policy_map.insert(record_name(item), mapped_policy);
            }
        }
        log_if_slow(self.slow_after(), started, |seconds| format!("User policy mappings load took {:.2}s (for {} items)", seconds, mappings_list.len()));
        Ok(())
    }

    async fn load_group_policy_mappings(&self, cache: &mut IamCache) -> Result<()> {
        let started = std::time::Instant::now();
        let mappings_list = self.listed_under(POLICY_DB_GROUPS_LIST_KEY);
        for item in &mappings_list {
            let name = record_name(item);
            let key = MappedPolicyKey { name: &name, user_type: REG_USER, is_group: true };
            if let Err(err) = self.store.load_mapped_policy(self.ctx, key, &cache.iam_group_policy_map).await
                && !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) {
                    return Err(err.context("unable to load the policy mapping for the group"));
                }
        }
        log_if_slow(self.slow_after(), started, |seconds| format!("Group policy mappings load took {:.2}s (for {} items)", seconds, mappings_list.len()));
        Ok(())
    }

    // The service accounts of the store; they join the cache once their parents' mappings are loaded.
    async fn load_service_accounts(&self) -> Result<HashMap<String, UserIdentity>> {
        let started = std::time::Instant::now();
        let accounts_list = self.listed_under(SVC_ACC_LIST_KEY);
        let mut service_accounts: HashMap<String, UserIdentity> = HashMap::with_capacity(accounts_list.len());
        for item in &accounts_list {
            let user_name = pathx::dir(item);
            if let Err(err) = self.store.load_user(self.ctx, &user_name, SVC_USER, &mut service_accounts).await
                && !s3lite_errkit::has(&err, &IamError::NoSuchUser) { // err != IamError::NoSuchUser
                    return Err(err.context("unable to load the service account"));
                }
        }
        log_if_slow(self.slow_after(), started, |seconds| {
            let expired = accounts_list.len() as isize - service_accounts.len() as isize;
            format!("Service accounts load took {:.2}s (for {} items with {} expired items)", seconds, accounts_list.len(), expired)
        });
        Ok(service_accounts)
    }

    // If a service account's parent user is not in iamUsersMap, the parent is an STS account. Such accounts may have a
    // policy mapped on the parent user, so we load them. This is not needed for the initial server startup, however,
    // it is needed for the case where the STS account's policy mapping (for example in LDAP mode) may be changed and
    // the user's policy mapping in memory is stale (because the policy change notification was missed by the current
    // server).
    //
    // The "policy not found" error is ignored because the STS account may not have a policy mapped via its parent (for
    // e.g. in OIDC/AssumeRoleWithCustomToken/AssumeRoleWithCertificate).
    async fn load_sts_parent_mappings(&self, cache: &IamCache, service_accounts: &HashMap<String, UserIdentity>) -> Result<()> {
        let started = std::time::Instant::now();
        let mut loaded_count: isize = 0;
        for service_account in service_accounts.values() {
            let parent = &service_account.credentials.parent_user;
            if cache.iam_users_map.contains_key(parent) {
                continue;
            }
            loaded_count += 1;
            let key = MappedPolicyKey { name: parent, user_type: STS_USER, is_group: false };
            if let Err(err) = self.store.load_mapped_policy(self.ctx, key, &cache.iam_sts_policy_map).await
                && !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) {
                    return Err(err.context("unable to load the policy mapping for the STS user"));
                }
        }
        log_if_slow(self.slow_after(), started, |seconds| format!("STS policy mappings load took {:.2}s (for {} items)", seconds, loaded_count));
        Ok(())
    }

    // Scans the STS users on disk and purges the expired ones; failures to expire a user are not errors.
    async fn purge_expired_sts(&self, cache: &mut IamCache) {
        let started = std::time::Instant::now();
        let mut accounts_from_store: HashMap<String, UserIdentity> = HashMap::new();
        let policies_from_store = MappedPolicyMap::new();
        for item in &self.listed_under(STS_LIST_KEY) {
            let user_name = pathx::dir(item);
            // loadUser() will delete expired user during the load.
            if let Err(err) = self.store.load_user(self.ctx, &user_name, STS_USER, &mut accounts_from_store).await
                && !s3lite_errkit::has(&err, &IamError::NoSuchUser) {
                    iam_log_if(self.ctx, Some(&err), &[]);
                }
        }

        // Loading the STS policy mappings from disk ensures that stale entries
        // (removed during loadUser() in the loop above) are removed from memory.
        for item in &self.listed_under(POLICY_DBSTS_USERS_LIST_KEY) {
            let name = record_name(item);
            let key = MappedPolicyKey { name: &name, user_type: STS_USER, is_group: false };
            if let Err(err) = self.store.load_mapped_policy(self.ctx, key, &policies_from_store).await
                && !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) {
                    iam_log_if(self.ctx, Some(&err), &[]);
                }
        }

        log_if_slow(self.slow_after(), started, |seconds| format!("IAM expired STS purge took {seconds:.2}s"));

        // Store the newly populated map in the iam cache. This takes care of
        // removing stale entries from the existing map.
        cache.iam_sts_accounts_map = accounts_from_store;

        for (name, mapped_policy) in snapshot(&policies_from_store) {
            cache.iam_sts_policy_map.insert(name, mapped_policy);
        }
    }
}
